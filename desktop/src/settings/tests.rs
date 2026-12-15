use super::{bind_keys, sample, Edits, Event, Mode, Operation, Settings, ThemeMode};
use gpui_kit::{base::Root, px, size, test::TestWindowExt, AppContext, TestAppContext};

#[test]
fn explicit_theme_overrides_system_and_system_tracks_both_modes() {
    use gpui_kit::WindowAppearance::{Dark, Light};
    for system in [Dark, Light] {
        assert!(super::theme::resolve(ThemeMode::Dark, system).is_dark());
        assert!(!super::theme::resolve(ThemeMode::Light, system).is_dark());
        assert_eq!(
            super::theme::resolve(ThemeMode::System, system).is_dark(),
            system == Dark
        );
    }
}

#[gpui_kit::test]
fn cancelling_theme_preview_restores_tray_preference(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut picker = None;
    let handle = cx.open_window(size(px(572.), px(850.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        picker = Some(content.read(cx).appearance.clone());
        Root::new(content, window, cx)
    });
    cx.update(|cx| {
        picker.unwrap().update(cx, |_, cx| {
            cx.emit(
                super::SelectEvent::<Vec<super::Choice<ThemeMode>>>::Confirm(Some(
                    ThemeMode::Light,
                )),
            );
        });
    });
    cx.run_until_parked();
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::PreviewTheme(Some(ThemeMode::Light)))
    ));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("cancel", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(matches!(rx.try_recv(), Ok(Event::PreviewTheme(None))));
}

#[test]
fn applying_only_edited_fields_preserves_new_tray_state() {
    let mut latest = sample().settings;
    latest.mode = Mode::Movie;
    let edits = Edits {
        theme: Some(ThemeMode::Light),
        ..Default::default()
    };
    let result = edits.merge(latest);
    assert_eq!(result.mode, Mode::Movie);
    assert_eq!(result.theme_mode, ThemeMode::Light);
    assert_eq!(edits.startup, None);
}

#[gpui_kit::test]
fn screen_controls_add_swap_and_remove_without_changing_mode(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(1800.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let screen = window.find("monitor").bounds();
        let refresh = window.find("refresh-ddc").bounds();
        assert_eq!(screen.size.width, px(264.));
        assert!(refresh.left() >= screen.right());
        assert!(window.find("add-screen").bounds().left() >= refresh.right());
        assert!(rx.is_empty());
        window.click("refresh-ddc", cx);
        assert!(matches!(rx.try_recv(), Ok(Event::ProbeDdc)));
        assert!(!view.read(cx).dirty());
        for _ in 0..3 {
            window.click("add-screen", cx);
        }
        assert_eq!(window.find("add-screen").disabled(), Some(true));
        assert_eq!(
            view.read(cx).draft().targets().collect::<Vec<_>>(),
            ["sample", "sample-2", "sample-3", "sample-1"]
        );
        window.click("monitor", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            view.read(cx).draft().targets().collect::<Vec<_>>(),
            ["sample-1", "sample-2", "sample-3", "sample"]
        );
        window.click(("remove-screen", 1usize), cx);
        assert_ne!(window.find("add-screen").disabled(), Some(true));
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected screen edits")
    };
    let applied = edits.merge(sample().settings);
    assert_eq!(applied.mode, Mode::Daily);
    assert_eq!(
        applied.targets().collect::<Vec<_>>(),
        ["sample-1", "sample-3", "sample"]
    );
}

#[gpui_kit::test]
fn advanced_controls_start_collapsed_and_retain_edits(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let handle = cx.open_window(size(px(572.), px(1800.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let collapsed = window.find("idle").bounds().top();
        assert!(
            window.find("leave").bounds().bottom() < window.find("restore-time").bounds().top()
        );
        assert!(
            window.find("restore-time").bounds().bottom()
                < window.find("fade-enabled").bounds().top()
        );
        window.click("advanced", cx);
        assert!(window.find("idle").bounds().top() > collapsed);
        for field in ["fade", "fade-frames", "exponent", "restore-frames"] {
            assert!(window.find(field).bounds().top() > window.find("advanced").bounds().bottom());
        }
        assert_eq!(window.find("apply").disabled(), Some(true));
        window.click("restore-frames", cx);
        window.press("ctrl-a", cx);
        window.input("11", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("advanced", cx);
        assert!(
            window.find("idle").bounds().top()
                < window.find("advanced").bounds().bottom() + px(150.)
        );
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected advanced edits")
    };
    assert_eq!(
        edits
            .merge(sample().settings)
            .custom_profile
            .brightness_recovery_frames,
        11
    );
}

#[gpui_kit::test]
fn hardware_switch_collapses_only_dimming_and_preserves_the_profile(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let handle = cx.open_window(size(px(572.), px(1900.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("hardware-dimming").checked(), Some(true));
        let expanded = window.find("active").bounds().top();
        window.click("hardware-dimming", cx);
        assert_eq!(window.find("hardware-dimming").checked(), Some(false));
        assert!(window.find("active").bounds().top() < expanded);
        window.click("hardware-dimming", cx);
        assert_eq!(window.find("fade-enabled").checked(), Some(true));
        assert_eq!(window.find("apply").disabled(), Some(true));
        window.click("hardware-dimming", cx);
        window.click("active", cx);
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected hardware dimming update");
    };
    let mut latest = sample().settings;
    latest.mode = Mode::Movie;
    latest.custom_profile.brightness_recovery_frames = 17;
    let applied = edits.merge(latest.clone());
    assert!(!applied.hardware_dimming_enabled);
    assert!(applied.show_active_window);
    assert_eq!(applied.mode, latest.mode);
    assert_eq!(applied.custom_profile, latest.custom_profile);
}

#[gpui_kit::test]
fn settings_controls_and_failed_submission_keep_the_draft(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(850.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let mode = window.find("mode").bounds();
        assert!(mode.left() > px(260.));
        assert!(mode.bottom() < px(305.));
        assert_eq!(window.find("apply").disabled(), Some(true));
        window.click("fade-enabled", cx);
        assert_eq!(window.find("fade-enabled").checked(), Some(false));
        assert_eq!(view.read(cx).draft().mode, Mode::Custom);
        assert!(!view.read(cx).draft().custom_profile.brightness_fade_enabled);
        assert_ne!(window.find("apply").disabled(), Some(true));
        window.click("leave", cx);
        window.press("ctrl-a", cx);
        window.input("bad", cx);
        assert_eq!(window.find("leave").value(), Some("bad"));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(view.read(cx).numbers[0].pending);
        window.press("ctrl-s", cx);
        assert!(rx.is_empty());
        assert!(view.read(cx).error.is_some());
        window.press("ctrl-a", cx);
        window.input("1.75", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let mut latest = sample();
        latest.settings.mode = Mode::Movie;
        latest.status = "已刷新".into();
        view.update(cx, |s, cx| s.refresh(latest, true, false, window, cx));
        assert_eq!(
            view.read(cx).numbers[0].input.read(cx).value().as_ref(),
            "1.75"
        );
        window.press("ctrl-s", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected apply")
    };
    assert_eq!(edits.startup, None);
    assert_eq!(edits.profile.unwrap().leave_delay_milliseconds, 1800);
    reply.try_send(Err("模拟保存失败".into())).unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let s = view.read(cx);
        assert!(!s.busy && s.dirty());
        assert_eq!(s.error.as_deref(), Some("模拟保存失败"));
        assert_eq!(s.draft().custom_profile.leave_delay_milliseconds, 1800);
    });
}

#[gpui_kit::test]
fn crosshair_press_without_native_capture_keeps_the_draft(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut view = None;
    let handle = cx.open_window(size(px(420.), px(2300.)), |window, cx| {
        let mut initial = sample();
        initial.settings.show_whitelisted_apps = true;
        initial
            .settings
            .app_whitelist
            .push(r"C:\Test\Player.exe".into());
        let content =
            cx.new(|cx| Settings::new(initial, false, async_channel::unbounded().0, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let button = window.find("pick-window");
        assert!(button.visible());
        assert!(window.find("refresh-processes").bounds().right() <= px(420.));
        // GPUI's simulated mouse events don't take Win32 capture.
        window.click("pick-window", cx);
        assert!(view
            .read(cx)
            .error
            .as_deref()
            .unwrap()
            .contains("未捕获鼠标"));
        assert!(view.read(cx).window_pick.is_none());
        assert!(!view.read(cx).dirty());
        view.update(cx, |s, cx| s.add_app(r"c:\test\PLAYER.exe".into(), cx));
        assert!(!view.read(cx).dirty());
        view.update(cx, |s, cx| s.add_app(r"D:\Test\Player.exe".into(), cx));
        assert_eq!(view.read(cx).draft().app_whitelist.len(), 2);
        assert_eq!(view.read(cx).snapshot.settings.app_whitelist.len(), 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn process_picker_adds_once_and_keeps_the_list_when_disabled(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(2000.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("whitelist-enabled", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let path = r"C:\Test\Player.exe";
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(!view.read(cx).loading_processes);
        let picker = view.read(cx).processes.clone();
        picker.update(cx, |state, cx| {
            state.set_items(
                super::process_choices(vec![(r"C:\Test\Editor.exe".into(), 64), (path.into(), 42)]),
                window,
                cx,
            );
        });
        window.render_frame(cx);
        let crosshair = window.find("pick-window").bounds();
        let refresh = window.find("refresh-processes").bounds();
        assert!(window.find("process-picker").bounds().right() <= crosshair.left());
        assert!(crosshair.right() <= refresh.left());
        assert_eq!(crosshair.size, refresh.size);
        window.click("process-picker", cx);
        window.input("play", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let settings = view.read(cx);
        assert_eq!(settings.draft().app_whitelist, [path]);
        assert!(settings.processes.read(cx).selected_value().is_none());
        assert!(!settings.draft().show_active_window);
        window.click("process-picker", cx);
        window.input("42", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().app_whitelist, [path]);
        window.render_frame(cx);
        window.click("active", cx);
        window.click("whitelist-enabled", cx);
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected whitelist update");
    };
    let mut applied = sample();
    applied.settings.mode = Mode::Movie;
    applied.settings = edits.merge(applied.settings);
    assert_eq!(applied.settings.mode, Mode::Movie);
    assert!(applied.settings.show_active_window);
    assert!(!applied.settings.show_whitelisted_apps);
    assert_eq!(applied.settings.app_whitelist, [path]);
    reply.try_send(Ok((applied, false))).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(!view.read(cx).dirty());
        window.click("whitelist-enabled", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("remove-app", 0usize), cx);
        assert!(view.read(cx).draft().app_whitelist.is_empty());
        assert_eq!(view.read(cx).snapshot.settings.app_whitelist, [path]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn blackout_preview_uses_unsaved_controls_and_stops_without_applying(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(420.), px(2400.)), |window, cx| {
        let mut initial = sample();
        initial.settings.mode = Mode::Off;
        initial.settings.custom_profile.blackout_style = super::BlackoutStyle::Blinds;
        let content = cx.new(|cx| Settings::new(initial, false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("preview-blackout").bounds().right() <= px(420.));
        window.click("add-screen", cx);
        window.click("active", cx);
        window.within("slat-tabs").click(1usize, cx);
        window.click("slat-brightness", cx);
        window.press("ctrl-a", cx);
        window.input("48", cx);
        window.click("preview-blackout", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(request) = rx.try_recv().unwrap() else {
        panic!("expected preview")
    };
    assert_eq!(request.targets, ["sample", "sample-2"]);
    assert!(request.profile.slat_perspective);
    assert_eq!(request.profile.slat_brightness, 48);
    assert!(!request.errors.is_closed());
    cx.update_window(handle.into(), |_, window, cx| {
        let settings = view.read(cx);
        assert!(settings.dirty() && settings.blackout_preview.is_some());
        assert_eq!(settings.snapshot.settings.mode, Mode::Off);
        assert!(request.policy == crate::native::WindowPolicy::new(&settings.draft()));
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(request.errors.is_closed());
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("preview-blackout", cx);
        window.click("preview-blackout", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(cancelled) = rx.try_recv().unwrap() else {
        panic!("expected preview")
    };
    assert!(cancelled.errors.is_closed());
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("preview-blackout", cx)
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(failed) = rx.try_recv().unwrap() else {
        panic!("expected preview")
    };
    failed.errors.try_send("屏幕断开".into()).unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let settings = view.read(cx);
        assert!(settings.dirty() && settings.blackout_preview.is_none());
        assert_eq!(settings.error.as_deref(), Some("屏幕断开"));
    });
    assert!(rx.is_empty());
}

#[gpui_kit::test]
fn one_second_wait_and_leave_switch_apply_without_hardware_dimming(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let handle = cx.open_window(size(px(572.), px(1800.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("hardware-dimming", cx);
        let toggle = window.find("blackout-on-leave");
        assert_eq!(toggle.checked(), Some(false));
        assert!(window.find("idle").bounds().bottom() < toggle.bounds().top());
        assert!(toggle.bounds().bottom() < window.find("uncover").bounds().top());
        assert!(window.find_all("blackout-leave-delay").is_empty());
        window.click("blackout-on-leave", cx);
        assert_eq!(window.find("blackout-on-leave").checked(), Some(true));
        let delay = window.find("blackout-leave-delay");
        assert_eq!(delay.value(), Some("0.0"));
        assert!(window.find("blackout-on-leave").bounds().bottom() < delay.bounds().top());
        assert!(delay.bounds().bottom() < window.find("uncover").bounds().top());
        window.click("blackout-leave-delay", cx);
        window.press("ctrl-a", cx);
        window.input("2.3", cx);
        window.press("enter", cx);
        window.click("blackout-on-leave", cx);
        assert!(window.find_all("blackout-leave-delay").is_empty());
        window.click("blackout-on-leave", cx);
        assert_eq!(window.find("blackout-leave-delay").value(), Some("2.3"));
        window.click("idle", cx);
        window.press("ctrl-a", cx);
        window.input("1", cx);
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected settings")
    };
    let settings = edits.merge(sample().settings);
    assert_eq!(settings.mode, Mode::Custom);
    assert!(!settings.hardware_dimming_enabled);
    let profile = settings.get_effective_profile();
    assert_eq!(profile.idle_blackout_milliseconds, 1000);
    assert!(profile.blackout_on_leave);
    assert_eq!(profile.blackout_leave_delay_milliseconds, 2300);
}

#[gpui_kit::test]
fn blackout_picker_applies_blinds_as_a_custom_profile(cx: &mut TestAppContext) {
    use super::BlackoutStyle;
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(1800.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let style = window.find("blackout-style").bounds();
        assert!(window.find("preview-blackout").bounds().left() > style.right());
        assert!(window.find("idle").bounds().bottom() < window.find("uncover").bounds().top());
        assert!(window.find("uncover").bounds().bottom() < style.top());
        assert_eq!(
            view.read(cx).blackout_style.read(cx).selected_value(),
            Some(&BlackoutStyle::Fade)
        );
        window.click("blackout-style", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.mode, Mode::Custom);
        assert_eq!(draft.custom_profile.blackout_style, BlackoutStyle::Blinds);
        assert_eq!(window.find("slat-count").value(), Some("16"));
        assert!(
            window.find("slat-count").bounds().top()
                > window.find("blackout-style").bounds().bottom()
        );
        assert!(
            window.find("slat-brightness").bounds().bottom() < window.find("active").bounds().top()
        );
        assert!(
            window.find("active").bounds().bottom()
                < window.find("whitelist-enabled").bounds().top()
        );
        window.click("hardware-dimming", cx);
        window.click("slat-count", cx);
        window.press("ctrl-a", cx);
        window.input("47", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().custom_profile.slat_count, 47);
        assert_eq!(window.find("slat-close").value(), Some("3.0"));
        assert_eq!(window.find("slat-brightness").value(), Some("0"));
        window.within("slat-tabs").click(1usize, cx);
        assert!(view.read(cx).draft().custom_profile.slat_perspective);
        for (id, value) in [("slat-close", "5.7"), ("slat-brightness", "62")] {
            assert!(window.find(id).visible(), "{id} outside the window");
            window.click(id, cx);
            window.press("ctrl-a", cx);
            window.input(value, cx);
            assert_eq!(window.find(id).value(), Some(value), "{id} input");
            window.press("enter", cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let profile = view.read(cx).draft().custom_profile;
        assert_eq!(
            (profile.slat_close_milliseconds, profile.slat_brightness),
            (5700, 62)
        );
        window.click("blackout-style", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            view.read(cx).draft().custom_profile.blackout_style,
            BlackoutStyle::Instant
        );
        assert!(window.find_all("slat-tabs").is_empty());
        assert!(window.find_all("slat-close").is_empty());
        window.click("blackout-style", cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("slat-count").value(), Some("47"));
        assert_eq!(window.find("slat-brightness").value(), Some("62"));
        assert_eq!(window.find("slat-close").value(), Some("5.7"));
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected profile update");
    };
    let mut applied = sample();
    applied.settings = edits.merge(applied.settings);
    assert_eq!(applied.settings.get_effective_profile().slat_count, 47);
    assert!(!applied.settings.hardware_dimming_enabled);
    let profile = applied.settings.get_effective_profile();
    assert_eq!(profile.blackout_style, BlackoutStyle::Blinds);
    assert!(profile.slat_perspective);
    assert_eq!(profile.slat_brightness, 62);
    assert_eq!(profile.slat_close_milliseconds, 5700);
    reply.try_send(Ok((applied, false))).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(!view.read(cx).dirty());
        let mut movie = sample();
        movie.settings.mode = Mode::Movie;
        view.update(cx, |s, cx| s.refresh(movie, false, false, window, cx));
        assert_eq!(
            view.read(cx).blackout_style.read(cx).selected_value(),
            Some(&BlackoutStyle::Instant)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn preset_actions_save_only_the_library_and_do_not_select_the_clicked_row(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(850.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    let mut saved = sample();
    let mut accept = |names: &[&str]| {
        let Event::Run(Operation::Presets(items), Some(reply)) = rx.try_recv().unwrap() else {
            panic!("expected preset-only change");
        };
        assert_eq!(
            items.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            names
        );
        saved.settings.replace_presets(items);
        reply.try_send(Ok((saved.clone(), false))).unwrap();
    };
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("fade-enabled", cx);
        window.click("add-preset", cx);
        window.click("save-preset", cx);
    })
    .unwrap();
    accept(&["自定义 1"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.selected_preset, Some(1));
        assert!(!draft.get_effective_profile().brightness_fade_enabled);
        window.click("add-preset", cx);
        window.click("save-preset", cx);
    })
    .unwrap();
    accept(&["自定义 1", "自定义 2"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("mode", cx);
        window.click(("rename-preset", 1usize), cx);
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
        assert_eq!(window.find("preset-name").value(), Some("自定义 1"));
        window.press("ctrl-a", cx);
        window.input("自定义 2", cx);
        window.click("save-preset", cx);
        assert!(view.read(cx).error.is_some());
        window.click("preset-name", cx);
        window.press("ctrl-a", cx);
        window.input("Reading", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    accept(&["Reading", "自定义 2"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find_all(("delete-preset", 1usize)).is_empty(),
            "popup still open after rename"
        );
        window.click("mode", cx);
        window.click(("delete-preset", 1usize), cx);
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
    })
    .unwrap();
    accept(&["自定义 2"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
        window.click("fade-enabled", cx);
        let draft = view.read(cx).draft();
        assert_eq!(draft.selected_preset, None);
        assert!(!draft.presets[0].profile.brightness_fade_enabled);
        window.render_frame(cx);
        window.click("mode", cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, _, cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.selected_preset, Some(2));
        assert!(!draft.get_effective_profile().brightness_fade_enabled);
    })
    .unwrap();
}

#[gpui_kit::test]
fn minimum_window_keeps_actions_visible(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(420.), px(520.)), |window, cx| {
        let mut initial = sample();
        initial.settings.show_whitelisted_apps = true;
        initial
            .settings
            .app_whitelist
            .push(r"C:\Test\Player.exe".into());
        let content =
            cx.new(|cx| Settings::new(initial, false, async_channel::unbounded().0, window, cx));
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in ["monitor", "mode", "restore", "cancel", "apply", "save"] {
            let node = window.find(id);
            assert!(node.visible(), "{id}");
            assert!(
                node.bounds().right() <= px(420.) && node.bounds().bottom() <= px(520.),
                "{id}"
            );
        }
        assert_eq!(
            window.find("mode").bounds().left(),
            window.find("monitor").bounds().left()
        );
    })
    .unwrap();
}
