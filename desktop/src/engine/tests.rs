use super::*;

const PANEL_A: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_A#{GUID}";
const PANEL_B: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_B#{GUID}";

#[test]
fn status_publishes_before_logging_without_holding_the_snapshot_mutex() {
    let shared = Mutex::new(Snapshot {
        settings: AppSettings::default(),
        monitors: Vec::new(),
        status: "before".into(),
        screen_status: Default::default(),
        brightness_dimmed: false,
        overlay_opacity: 0.0,
        recovery_requires_confirmation: None,
    });
    let mut logged = false;
    publish_status(&shared, "after", |message| {
        let snapshot = shared
            .try_lock()
            .expect("logging must not hold the state mutex");
        assert_eq!(snapshot.status, message);
        logged = true;
    });
    assert!(logged);
    publish_status(&shared, "after", |_| {
        panic!("unchanged status must not log again")
    });
}

#[test]
fn display_notifications_coalesce_without_postponing_the_first_refresh() {
    let now = Instant::now();
    let fallback = now + MONITOR_INTERVAL;
    let first = display_refresh_deadline(fallback, now);
    assert_eq!(first, now + Duration::from_millis(250));
    assert_eq!(
        display_refresh_deadline(first, now + Duration::from_millis(100)),
        first
    );
    let sooner = now + Duration::from_millis(20);
    assert_eq!(display_refresh_deadline(sooner, now), sooner);
    assert_eq!(MONITOR_INTERVAL, Duration::from_secs(30));
}

#[test]
fn stable_overlay_relayouts_after_a_monitor_change_without_restarting_animation() {
    let now = Instant::now();
    let mut animator = OverlayAnimator::default();
    animator.set_target(1.0, Duration::ZERO, now);
    assert_eq!(animator.tick(now), Some(1.0));
    assert!(animator.next_deadline().is_none());
    let original = Rect {
        left: -1440,
        top: 0,
        right: 0,
        bottom: 2560,
    };
    let resized = Rect {
        left: -1080,
        top: 0,
        right: 0,
        bottom: 1920,
    };
    assert_eq!(
        overlay_frame_for_target(None, 1.0, Some(&original), &resized),
        Some(1.0)
    );
    assert_eq!(
        overlay_frame_for_target(None, 1.0, Some(&original), &original),
        None
    );
    assert_eq!(
        overlay_frame_for_target(Some(0.5), 1.0, Some(&original), &resized),
        Some(0.5)
    );
    assert_eq!(overlay_frame_for_target(None, 0.0, None, &resized), None);
    assert!(animator.next_deadline().is_none());
}

#[test]
fn controller_waits_for_nearest_deadline_without_idle_animation_wakes() {
    let now = Instant::now();
    let cursor = now + Duration::from_millis(75);
    let monitor = now + Duration::from_secs(3);
    let frame = now + Duration::from_millis(16);
    let retry = now + Duration::from_millis(5);
    assert_eq!(
        controller_wait(now, cursor, monitor, None, None),
        Duration::from_millis(75)
    );
    assert_eq!(
        controller_wait(now, cursor, monitor, Some(frame), None),
        Duration::from_millis(16)
    );
    assert_eq!(
        controller_wait(now, cursor, monitor, Some(frame), Some(retry)),
        Duration::from_millis(5)
    );
    assert_eq!(
        controller_wait(now, cursor, now + Duration::from_millis(3), None, None),
        Duration::from_millis(3)
    );
    assert_eq!(
        controller_wait(now, cursor, monitor, Some(now), None),
        Duration::ZERO
    );
}

#[test]
fn cursor_policy_pauses_during_explicit_recovery_confirmation() {
    for mode in [Mode::Daily, Mode::Movie, Mode::Custom] {
        assert!(cursor_sampling_allowed(mode, false, false));
        assert!(!cursor_sampling_allowed(mode, false, true));
        assert!(!cursor_sampling_allowed(mode, true, false));
    }
    assert!(!cursor_sampling_allowed(Mode::Off, false, false));
}

fn recovery_v2() -> Recovery {
    Recovery {
        version: 2,
        target: PANEL_A.into(),
        brightness: 75,
        range: Some(BrightnessRange {
            minimum: 0,
            maximum: 100,
        }),
        legacy_source: None,
    }
}

struct RecoveryTestDirectory(PathBuf);

impl RecoveryTestDirectory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "fishcreen-recovery-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for RecoveryTestDirectory {
    fn drop(&mut self) {
        // Only the unique directory created by this test is ever removed.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn brightness_curve_keeps_unique_frames_and_exact_endpoint() {
    let values = brightness_frames(100, 0, 300, 30, 3.3);
    assert_eq!(values.len(), 30);
    assert_eq!(values.last(), Some(&0));
    assert!(values.windows(2).all(|v| v[0] > v[1]));
    assert!(values[0] < 97);
    let restore = brightness_frames(0, 100, 500, 30, 1.0);
    assert!(restore.windows(2).all(|v| v[0] < v[1]));
    assert_eq!(restore.last(), Some(&100));
    assert_eq!(brightness_frames(99, 100, 1000, 30, 1.0), vec![100]);
    assert_eq!(brightness_frames(0, 100, 0, 30, 1.0), vec![100]);
}

#[test]
fn mouse_on_main_only_wakes_overlay_not_hardware() {
    let settings = AppSettings::default();
    let profile = settings.get_effective_profile();
    assert_eq!(
        cursor_actions(&settings, false, 20_000, 0, &profile).brightness,
        Some(BrightnessIntent::Dimmed)
    );
    assert_eq!(
        cursor_actions(&settings, true, 0, 0, &profile).brightness,
        Some(BrightnessIntent::Restored)
    );
    assert_eq!(
        cursor_actions(&settings, true, 0, 30_000, &profile).brightness,
        Some(BrightnessIntent::Dimmed)
    );
    assert_eq!(
        cursor_actions(&settings, false, 4999, 0, &profile).brightness,
        None
    );
}

#[test]
fn movie_dims_after_half_a_second_and_blacks_out_after_one_second() {
    let movie = AppSettings {
        screen: crate::config::ScreenSettings {
            mode: Mode::Movie,
            ..Default::default()
        },
        ..Default::default()
    };
    let profile = movie.get_effective_profile();
    for (inside, outside, idle, brightness, blackout) in [
        (false, 499, 0, None, false),
        (false, 500, 0, Some(BrightnessIntent::Dimmed), false),
        (false, 999, 0, Some(BrightnessIntent::Dimmed), false),
        (false, 1000, 0, Some(BrightnessIntent::Dimmed), true),
        (true, 0, 999, Some(BrightnessIntent::Restored), false),
        (true, 0, 1000, Some(BrightnessIntent::Dimmed), true),
        (true, 0, 0, Some(BrightnessIntent::Restored), false),
    ] {
        let actions = cursor_actions(&movie, inside, outside, idle, &profile);
        assert_eq!(
            (actions.brightness, actions.blackout),
            (brightness, blackout)
        );
    }
}

#[test]
fn leave_blackout_stays_closed_during_external_movement_and_recovers_on_return() {
    let settings = AppSettings {
        screen: crate::config::ScreenSettings {
            target_stable_id: PANEL_A.into(),
            mode: Mode::Custom,
            custom_profile: Profile {
                blackout_on_leave: true,
                idle_blackout_milliseconds: 1000,
                blackout_style: crate::config::BlackoutStyle::Blinds,
                slat_close_milliseconds: 2000,
                ..Profile::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
    let (tx, rx) = mpsc::channel();
    panel.worker = tx;
    panel.update_monitor(&[Monitor {
        stable_id: PANEL_A.into(),
        name: "Test".into(),
        gdi_name: "DISPLAY1".into(),
        primary: false,
        bounds: Rect {
            left: -100,
            top: 0,
            right: 0,
            bottom: 100,
        },
        ddc_brightness: Some(true),
    }]);
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    panel.check_cursor(start, &Ok((-50, 50)), false);
    panel.check_cursor(at(100), &Ok((0, 50)), false);
    assert!(panel.overlay_animation.next_deadline().unwrap() < at(200));
    panel.check_cursor(at(600), &Ok((50, 25)), false);
    assert_eq!(panel.overlay_animation.tick(at(600)), Some(0.25));
    panel.check_cursor(at(1100), &Ok((75, 25)), false);
    assert_eq!(panel.overlay_animation.tick(at(1100)), Some(0.5));
    assert!(
        rx.try_recv().is_err(),
        "early blackout must not bypass the DDC delay"
    );
    panel.check_cursor(at(2100), &Ok((90, 25)), false);
    assert_eq!(panel.overlay_animation.tick(at(2100)), Some(1.));
    let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(request.intent, BrightnessIntent::Dimmed);
    panel.check_cursor(at(2200), &Ok((80, 25)), false);
    assert!(panel.overlay_animation.next_deadline().is_none());
    panel.check_cursor(at(2300), &Ok((-10, 25)), false);
    assert_eq!(panel.overlay_animation.tick(at(2550)), Some(0.5));
    assert_eq!(panel.overlay_animation.tick(at(2800)), Some(0.));
    // The idle timer still works when the pointer is on this screen.
    panel.check_cursor(at(3299), &Ok((-10, 25)), false);
    assert!(panel.overlay_animation.next_deadline().is_none());
    panel.check_cursor(at(3300), &Ok((-10, 25)), false);
    assert_eq!(panel.overlay_animation.tick(at(4300)), Some(0.5));
}

#[test]
fn typing_wakes_only_its_screen_and_restarts_leave_and_idle_timers() {
    let settings = AppSettings {
        screen: crate::config::ScreenSettings {
            target_stable_id: PANEL_A.into(),
            mode: Mode::Custom,
            custom_profile: Profile {
                blackout_style: crate::config::BlackoutStyle::Instant,
                blackout_on_leave: true,
                blackout_leave_delay_milliseconds: 0,
                blackout_recovery_milliseconds: 0,
                ..Profile::movie()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
    let (tx, rx) = mpsc::channel();
    panel.worker = tx;
    panel.update_monitor(&[Monitor {
        stable_id: PANEL_A.into(),
        name: "Test".into(),
        gdi_name: "DISPLAY1".into(),
        primary: false,
        bounds: Rect {
            left: -100,
            top: 0,
            right: 0,
            bottom: 100,
        },
        ddc_brightness: Some(true),
    }]);
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let outside = Ok((50, 50));
    panel.check_cursor(start, &outside, false);
    assert_eq!(panel.overlay_animation.tick(start), Some(1.));
    panel.keyboard_activity(at(500), (0, 0));
    panel.check_cursor(at(500), &outside, false);
    assert!(
        matches!(rx.try_recv(),Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Dimmed)
    );
    assert!(panel.overlay_animation.next_deadline().is_none());
    panel.keyboard_activity(at(600), (-100, 0));
    panel.check_cursor(at(600), &outside, false);
    assert_eq!(panel.overlay_animation.tick(at(600)), Some(0.));
    assert!(
        matches!(rx.try_recv(),Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Restored)
    );
    panel.keyboard_activity(at(1400), (-100, 0));
    panel.check_cursor(at(1400), &outside, false);
    panel.check_cursor(at(2399), &outside, false);
    assert!(panel.overlay_animation.next_deadline().is_none());
    assert!(rx.try_recv().is_err());
    panel.check_cursor(at(2400), &outside, false);
    assert_eq!(panel.overlay_animation.tick(at(2400)), Some(1.));

    // A stationary pointer on the typing screen should not cause idle blackout.
    let inside = Ok((-50, 50));
    panel.check_cursor(at(2500), &inside, false);
    assert_eq!(panel.overlay_animation.tick(at(2500)), Some(0.));
    panel.keyboard_activity(at(3300), (-100, 0));
    panel.check_cursor(at(3300), &inside, false);
    panel.check_cursor(at(4299), &inside, false);
    assert!(panel.overlay_animation.next_deadline().is_none());
    panel.check_cursor(at(4300), &inside, false);
    assert_eq!(panel.overlay_animation.tick(at(4300)), Some(1.));
}

#[test]
fn leave_delay_restarts_after_return_and_ignores_shorter_idle_timeout() {
    let settings = AppSettings {
        screen: crate::config::ScreenSettings {
            target_stable_id: PANEL_A.into(),
            mode: Mode::Custom,
            hardware_dimming_enabled: false,
            custom_profile: Profile {
                blackout_on_leave: true,
                blackout_leave_delay_milliseconds: 2300,
                idle_blackout_milliseconds: 1000,
                blackout_style: crate::config::BlackoutStyle::Instant,
                ..Profile::daily()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
    panel.update_monitor(&[Monitor {
        stable_id: PANEL_A.into(),
        name: "Test".into(),
        gdi_name: "DISPLAY1".into(),
        primary: false,
        bounds: Rect {
            left: -100,
            top: 0,
            right: 0,
            bottom: 100,
        },
        ddc_brightness: Some(false),
    }]);
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    for (ms, x) in [
        (0, -5),
        (100, 5),
        (1100, 5),
        (2200, -5),
        (2300, 5),
        (2400, 10),
        (4599, 20),
    ] {
        panel.check_cursor(at(ms), &Ok((x, 50)), false);
        assert!(
            panel.overlay_animation.next_deadline().is_none(),
            "at {ms} ms"
        );
    }
    panel.check_cursor(at(4600), &Ok((25, 50)), false);
    assert_eq!(panel.overlay_animation.tick(at(4600)), Some(1.0));

    panel
        .settings
        .custom_profile
        .blackout_leave_delay_milliseconds = 180_000;
    panel.keyboard_activity(at(5000), (-100, 0));
    panel.check_cursor(at(5000), &Ok((25, 50)), false);
    assert_eq!(panel.overlay_animation.tick(at(6000)), Some(0.));
    panel.keyboard_activity(at(180_000), (-100, 0));
    panel.check_cursor(at(180_000), &Ok((25, 50)), false);
    panel.check_cursor(at(359_999), &Ok((25, 50)), false);
    assert!(panel.overlay_animation.next_deadline().is_none());
    panel.check_cursor(at(360_000), &Ok((25, 50)), false);
    assert_eq!(panel.overlay_animation.tick(at(360_000)), Some(1.));
}

#[test]
fn unavailable_and_unchecked_panels_still_black_out_and_restore_safely() {
    let settings = AppSettings {
        screen: crate::config::ScreenSettings {
            target_stable_id: PANEL_A.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
    let (tx, rx) = mpsc::channel();
    panel.worker = tx;
    let mut monitor = Monitor {
        stable_id: PANEL_A.into(),
        name: "Test".into(),
        gdi_name: "DISPLAY1".into(),
        primary: false,
        bounds: Rect {
            left: 0,
            top: 0,
            right: 100,
            bottom: 100,
        },
        ddc_brightness: None,
    };
    for status in [None, Some(false)] {
        monitor.ddc_brightness = status;
        panel.update_monitor(std::slice::from_ref(&monitor));
        let start = Instant::now();
        let idle = start + Duration::from_secs(36);
        panel.check_cursor(start, &Ok((-50, 50)), false);
        panel.check_cursor(idle, &Ok((-50, 50)), false);
        assert_eq!(panel.overlay_animation.tick(idle), Some(1.));
        assert!(rx.try_recv().is_err());
        panel.restore();
        assert!(rx.try_recv().is_err());
    }
    // A dim request made before a capability refresh must not be retried
    // against an unavailable device, even with the setting still enabled.
    assert!(panel.settings.hardware_dimming_enabled);
    monitor.ddc_brightness = Some(true);
    panel.update_monitor(std::slice::from_ref(&monitor));
    panel.transition(BrightnessIntent::Dimmed, false, false);
    assert!(
        matches!(rx.try_recv(), Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Dimmed)
    );
    monitor.ddc_brightness = Some(false);
    panel.update_monitor(&[monitor]);
    panel.operation_pending = false;
    panel.retry_brightness();
    assert!(
        matches!(rx.try_recv(), Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Restored && req.immediate)
    );
    panel.restore();
    let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(request.intent, BrightnessIntent::Restored);
}

#[test]
fn controllers_use_their_own_profile_even_when_another_screen_is_selected() {
    let mut settings = AppSettings::default();
    settings.target_stable_id = PANEL_A.into();
    settings.mode = Mode::Movie;
    let second = PANEL_A.replace("INSTANCE_A", "INSTANCE_B");
    settings.select_screen(&second);
    settings.enabled = true;
    settings.hardware_dimming_enabled = false;
    settings.mode = Mode::Custom;
    settings.custom_profile.idle_blackout_milliseconds = 2000;
    let a = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
    let b = Controller::new(&settings, second, 1).unwrap();
    assert!(a.active && b.active);
    assert!(a.settings.hardware_dimming_enabled && !b.settings.hardware_dimming_enabled);
    let actions = |p: &Controller| {
        cursor_actions(
            &p.settings,
            true,
            0,
            1000,
            &p.settings.get_effective_profile(),
        )
    };
    assert!(actions(&a).blackout);
    assert!(!actions(&b).blackout);
}

#[test]
fn four_panels_track_the_cursor_and_restore_independently() {
    let monitors: Vec<_> = (0..4)
        .map(|i| Monitor {
            ddc_brightness: Some(true),
            stable_id: PANEL_A.replace("INSTANCE_A", &format!("INSTANCE_{i}")),
            name: "identical panels".into(),
            gdi_name: format!("DISPLAY{i}"),
            primary: i == 0,
            bounds: Rect {
                left: (i - 1) * 100,
                right: i * 100,
                top: 0,
                bottom: 100,
            },
        })
        .collect();
    let mut settings = AppSettings {
        screen: crate::config::ScreenSettings {
            mode: Mode::Movie,
            custom_profile: Profile {
                blackout_style: crate::config::BlackoutStyle::Instant,
                ..Profile::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    settings.set_targets(
        &monitors
            .iter()
            .map(|m| m.stable_id.clone())
            .collect::<Vec<_>>(),
    );
    let mut panels: Vec<_> = monitors
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut panel = Controller::new(&settings, m.stable_id.clone(), i).unwrap();
            // Capture requests without sending any to a real DDC worker.
            let (sender, rx) = mpsc::channel();
            panel.worker = sender;
            panel.update_monitor(&monitors);
            (panel, rx)
        })
        .collect();
    let now = Instant::now();
    let away = now + Duration::from_secs(1);
    for (i, (panel, rx)) in panels.iter_mut().enumerate() {
        panel.check_cursor(now, &Ok((-50, 50)), false);
        // Keep the first screen active while the other three reach the leave delay.
        panel.check_cursor(away, &Ok((-40, 50)), false);
        if i == 0 {
            assert!(rx.try_recv().is_err());
            assert_eq!(panel.overlay_animation.tick(away), None);
        } else {
            let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(request.target, monitors[i].stable_id);
            assert_eq!(request.intent, BrightnessIntent::Dimmed);
            assert_eq!(panel.overlay_animation.tick(away), Some(1.));
        }
    }
    for (i, (panel, rx)) in panels.iter_mut().enumerate() {
        panel.check_cursor(away, &Ok((150, 50)), false);
        if i == 2 {
            let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(request.target, monitors[i].stable_id);
            assert_eq!(request.intent, BrightnessIntent::Restored);
        } else {
            assert!(rx.try_recv().is_err());
        }
    }
    panels[3].0.update_monitor(&monitors[..3]);
    assert!(!panels[3].0.sampling());
    assert!(panels[1].0.sampling());
    assert_eq!(panels[1].0.intent.current, BrightnessIntent::Dimmed);
    assert_eq!(panels[3].0.intent.current, BrightnessIntent::Restored);
}

#[test]
fn a_missing_slot_does_not_hide_or_clear_other_panels_recovery() {
    let dir = RecoveryTestDirectory::new();
    let path = |slot| dir.0.join(recovery_paths(slot)[0].file_name().unwrap());
    let mut a = recovery_v2();
    a.target = PANEL_A.into();
    let mut b = a.clone();
    b.target = PANEL_B.into();
    b.brightness = 37;
    save_recovery_at(&path(0), &a).unwrap();
    save_recovery_at(&path(3), &b).unwrap();
    assert_eq!(recovery_slots(&dir.0).unwrap(), [0, 3]);
    clear_recovery_at(&[path(0)], &a).unwrap();
    assert_eq!(
        parse_recovery(&fs::read_to_string(path(3)).unwrap()).unwrap(),
        b
    );
    assert_eq!(recovery_slots(&dir.0).unwrap(), [0, 3]);
    clear_recovery_at(&[path(3)], &b).unwrap();
    assert_eq!(recovery_slots(&dir.0).unwrap(), [0]);
}

#[test]
fn disabling_blackout_ignores_idle_and_leave_but_keeps_hardware_dimming() {
    for mode in [Mode::Daily, Mode::Movie, Mode::Custom] {
        let mut settings = AppSettings::default();
        settings.mode = mode;
        settings.idle_blackout_enabled = false;
        let profile = settings.get_effective_profile();
        let idle = u64::from(profile.idle_blackout_milliseconds);
        let at_rest = cursor_actions(&settings, true, 0, idle, &profile);
        assert!(!at_rest.blackout);
        assert_eq!(at_rest.brightness, Some(BrightnessIntent::Restored));
        let away = cursor_actions(&settings, false, 300_000, idle, &profile);
        assert!(!away.blackout);
        assert_eq!(away.brightness, Some(BrightnessIntent::Dimmed));
        settings.hardware_dimming_enabled = false;
        let neither = cursor_actions(&settings, false, 300_000, idle, &profile);
        assert!(!neither.blackout);
        assert_eq!(neither.brightness, None);
    }
}

#[test]
fn disabling_hardware_only_suppresses_brightness_actions() {
    for mode in [Mode::Daily, Mode::Custom, Mode::Movie, Mode::Off] {
        let settings = AppSettings {
            screen: crate::config::ScreenSettings {
                mode,
                hardware_dimming_enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let profile = settings.get_effective_profile();
        let idle = u64::from(profile.idle_blackout_milliseconds);
        let delay = u64::from(profile.leave_delay_milliseconds);
        for (inside, outside_ms, idle_ms, blackout) in [
            (true, 0, 0, false),
            (false, delay - 1, 0, false),
            (false, delay, 0, false),
            (false, 1000, 0, mode == Mode::Movie),
            (true, 0, idle, mode != Mode::Off),
            (false, 1000, idle, mode != Mode::Off),
        ] {
            let actions = cursor_actions(&settings, inside, outside_ms, idle_ms, &profile);
            assert_eq!(actions.brightness, None);
            assert_eq!(actions.blackout, blackout);
        }
    }
}

#[test]
fn generation_changes_cancel_operations_but_repeated_samples_do_not() {
    let generation = Arc::new(AtomicU64::new(0));
    let mut intent = IntentTracker::new(generation.clone());
    assert!(intent.transition(BrightnessIntent::Dimmed, false));
    assert!(intent.transition(BrightnessIntent::Restored, false));
    let restoring_generation = generation.load(Ordering::Acquire);
    for _ in 0..20 {
        assert!(!intent.transition(BrightnessIntent::Restored, false));
    }
    assert!(!cancelled(Some((&generation, restoring_generation))));
    assert!(intent.transition(BrightnessIntent::Dimmed, false));
    assert!(cancelled(Some((&generation, restoring_generation))));
    assert!(intent.transition(BrightnessIntent::Dimmed, true));
}

#[test]
fn recovery_record_retains_identity_and_rejects_malformed_value() {
    assert_eq!(
        parse_recovery("DELA0E7\r\n100\r\n").unwrap(),
        Recovery {
            version: 1,
            target: "DELA0E7".into(),
            brightness: 100,
            range: None,
            legacy_source: None,
        }
    );
    assert!(parse_recovery("DELA0E7\ninvalid").is_err());
    assert!(parse_recovery("\n100").is_err());
}

#[test]
fn legacy_model_recovery_requires_explicit_binding_but_interface_does_not() {
    let legacy = parse_recovery("DELA0E7\n75").unwrap();
    assert_eq!(legacy.confirmation_target(), Some("DELA0E7".into()));
    let concrete = parse_recovery(&format!("{PANEL_A}\n75")).unwrap();
    assert_eq!(concrete.confirmation_target(), None);
    assert_eq!(recovery_v2().confirmation_target(), None);
}

#[test]
fn explicit_binding_checks_model_and_preserves_legacy_provenance() {
    let legacy = parse_recovery("DELA0E7\n75").unwrap();
    let brightness = native::Brightness {
        minimum: 0,
        current: 0,
        maximum: 100,
    };
    let rebound = bind_legacy_recovery(&legacy, PANEL_A, &brightness).unwrap();
    assert_eq!(rebound.target, PANEL_A);
    assert_eq!(rebound.brightness, 75);
    assert!(may_clear_recovery(&legacy, &rebound));
    assert!(!may_clear_recovery(
        &parse_recovery("DELA0E7\n76").unwrap(),
        &rebound
    ));
    assert!(bind_legacy_recovery(&legacy, "DELA0E7", &brightness).is_err());
    assert!(
        bind_legacy_recovery(&legacy, r"\\?\DISPLAY#OTHER#INSTANCE#{GUID}", &brightness).is_err()
    );
    assert!(bind_legacy_recovery(&rebound, PANEL_B, &brightness).is_err());
}

#[test]
fn versioned_recovery_roundtrips_and_rejects_invalid_identity_or_range() {
    let record = recovery_v2();
    let json = serde_json::to_string(&record).unwrap();
    assert_eq!(parse_recovery(&json), Ok(record.clone()));
    let mut invalid = record.clone();
    invalid.version = 3;
    assert!(parse_recovery(&serde_json::to_string(&invalid).unwrap()).is_err());
    invalid = record.clone();
    invalid.target = "DELA0E7".into();
    assert!(invalid.validate().is_err());
    invalid = record.clone();
    invalid.range = None;
    assert!(invalid.validate().is_err());
    invalid = record;
    invalid.range = Some(BrightnessRange {
        minimum: 100,
        maximum: 0,
    });
    assert!(invalid.validate().is_err());
    assert!(parse_recovery("{\"version\":2}").is_err());
    assert!(parse_recovery("DELA0E7\n75\nextra").is_err());
}

#[test]
fn restore_rejects_changed_range_instead_of_clamping_to_another_scale() {
    let record = recovery_v2();
    assert!(record
        .validate_range(&native::Brightness {
            minimum: 0,
            current: 0,
            maximum: 100
        })
        .is_ok());
    assert!(record
        .validate_range(&native::Brightness {
            minimum: 0,
            current: 0,
            maximum: 255
        })
        .is_err());
    assert!(record
        .validate_range(&native::Brightness {
            minimum: 80,
            current: 80,
            maximum: 100
        })
        .is_err());
    assert!(record
        .validate_range(&native::Brightness {
            minimum: 100,
            current: 100,
            maximum: 0
        })
        .is_err());
}

#[test]
fn failed_or_cancelled_restore_never_clears_original_record() {
    let record = recovery_v2();
    let mut original = Some(record.clone());
    for outcome in [Err("DDC failed".into()), Ok(false)] {
        let mut cleared = false;
        let result = complete_recovery(&mut original, &record, outcome, |_| {
            cleared = true;
            Ok(())
        });
        assert!(!cleared);
        assert_eq!(original, Some(record.clone()));
        assert!(result.is_err() || result == Ok(false));
    }
    assert!(complete_recovery(&mut original, &record, Ok(true), |_| Err(
        "cleanup failed".into()
    ))
    .is_err());
    assert_eq!(original, Some(record.clone()));
    assert_eq!(
        complete_recovery(&mut original, &record, Ok(true), |_| Ok(())),
        Ok(true)
    );
    assert!(original.is_none());
}

#[test]
fn migration_keeps_legacy_file_until_verified_cleanup_and_preserves_replacements() {
    let directory = RecoveryTestDirectory::new();
    let new_path = directory.0.join("brightness-recovery-v2.json");
    let old_path = directory.0.join("brightness-recovery.txt");
    let legacy_text = "DELA0E7\r\n75\r\n";
    fs::write(&old_path, legacy_text).unwrap();
    let legacy = parse_recovery(legacy_text).unwrap();
    let rebound = bind_legacy_recovery(
        &legacy,
        PANEL_A,
        &native::Brightness {
            minimum: 0,
            current: 0,
            maximum: 100,
        },
    )
    .unwrap();
    save_recovery_at(&new_path, &rebound).unwrap();
    assert_eq!(fs::read_to_string(&old_path).unwrap(), legacy_text);
    assert_eq!(
        parse_recovery(&fs::read_to_string(&new_path).unwrap()),
        Ok(rebound.clone())
    );
    fs::write(&old_path, "DELA0E7\n76").unwrap();
    clear_recovery_at(&[new_path.clone(), old_path.clone()], &rebound).unwrap();
    assert!(old_path.exists());
    assert!(!new_path.exists());
    fs::write(&old_path, legacy_text).unwrap();
    save_recovery_at(&new_path, &rebound).unwrap();
    clear_recovery_at(&[new_path.clone(), old_path.clone()], &rebound).unwrap();
    assert!(!old_path.exists());
    assert!(!new_path.exists());
}

#[test]
fn recovery_write_failure_does_not_overwrite_existing_evidence() {
    let directory = RecoveryTestDirectory::new();
    let path = directory.0.join("record.json");
    let record = recovery_v2();
    fs::write(&path, "unparseable original").unwrap();
    assert!(save_recovery_at(&path, &record).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "unparseable original");
    let blocked_parent = directory.0.join("not-a-directory");
    fs::write(&blocked_parent, "keep me").unwrap();
    assert!(save_recovery_at(&blocked_parent.join("record.json"), &record).is_err());
    assert_eq!(fs::read_to_string(&blocked_parent).unwrap(), "keep me");
}

#[test]
fn legacy_confirmation_backup_survives_successful_cleanup() {
    let directory = RecoveryTestDirectory::new();
    let old_path = directory.0.join("brightness-recovery.txt");
    let new_path = directory.0.join("brightness-recovery-v2.json");
    let original_bytes = b"DELA0E7\r\n75\r\n";
    fs::write(&old_path, original_bytes).unwrap();
    let legacy = parse_recovery(std::str::from_utf8(original_bytes).unwrap()).unwrap();
    let backups = backup_legacy_recovery_at(std::slice::from_ref(&old_path), &legacy).unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), original_bytes);
    assert_eq!(fs::read(&old_path).unwrap(), original_bytes);
    let rebound = bind_legacy_recovery(
        &legacy,
        PANEL_A,
        &native::Brightness {
            minimum: 0,
            current: 0,
            maximum: 100,
        },
    )
    .unwrap();
    save_recovery_at(&new_path, &rebound).unwrap();
    clear_recovery_at(&[new_path, old_path.clone()], &rebound).unwrap();
    assert!(!old_path.exists());
    assert_eq!(fs::read(&backups[0]).unwrap(), original_bytes);
    assert!(backup_legacy_recovery_at(&[old_path], &legacy).is_err());
}
