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
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("apply").disabled(), Some(true));
        assert!(window.find("cancel").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn cancel_restores_the_last_apply_across_screens_and_keeps_editing(cx: &mut TestAppContext) {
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
        window.click("active", cx);
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected apply");
    };
    let mut applied = sample();
    applied.settings = edits.merge(applied.settings);
    reply.try_send(Ok((applied, false))).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("active", cx);
        view.update(cx, |s, cx| s.switch_screen("sample-1", window, cx));
        window.render_frame(cx);
        window.click("screen-enabled", cx);
        window.click("idle", cx);
        window.press("ctrl-a", cx);
        window.input("bad", cx);
        window.click("cancel", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let s = view.read(cx);
        assert!(!s.dirty());
        assert!(s.error.is_none() && s.feedback.is_none());
        assert_eq!(s.draft().target_stable_id, "sample-1");
        assert!(s.draft().for_screen("sample").show_active_window);
        assert_eq!(window.find("screen-enabled").checked(), Some(false));
        assert_eq!(window.find("idle").value(), Some("10"));
        assert_eq!(window.find("apply").disabled(), Some(true));
        window.click("add-preset", cx);
        window.input("draft", cx);
        window.click("cancel", cx);
        assert!(window.find_all("preset-name").is_empty());
        window.click("screen-enabled", cx);
        assert!(view.read(cx).dirty());
    })
    .unwrap();
    assert!(rx.is_empty());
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
fn monitor_indicator_tracks_applied_mode_independently_of_ddc(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (tx, _rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(850.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, tx, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        let view = view.unwrap();
        window.render_frame(cx);
        let live = window.find("live-status");
        assert!(live.bounds().right() < window.find("cancel").bounds().left());
        assert!(live.bounds().top() > window.find("cancel").bounds().top() - px(5.));
        assert!(window.find_all("menu-ddc").is_empty());
        window.click("screen-enabled", cx);
        assert_eq!(
            window.find("monitor").value(),
            Some("Dell S2417DG · 1440 × 2560 · 副屏 · 运行模式已生效 · DDC 可用")
        );
        let mut next = sample();
        next.settings.enabled = false;
        view.update(cx, |s, cx| s.refresh(next, false, true, window, cx));
        window.render_frame(cx);
        assert_eq!(
            window.find("monitor").value(),
            Some("Dell S2417DG · 1440 × 2560 · 副屏 · 运行模式未生效 · DDC 可用")
        );
        assert_eq!(window.find("live-status").label(), Some("此屏幕已停用"));
        let mut next = sample();
        next.monitors[0].ddc_brightness = Some(false);
        view.update(cx, |s, cx| s.refresh(next, false, false, window, cx));
        window.render_frame(cx);
        assert_eq!(
            window.find("monitor").value(),
            Some("Dell S2417DG · 1440 × 2560 · 副屏 · 运行模式已生效 · DDC 不可用")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn switching_screens_keeps_separate_unsaved_edits(cx: &mut TestAppContext) {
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
        let style = window.find("blackout-style").bounds();
        assert_eq!(screen.size.width, px(216.));
        assert_eq!(screen.size.width, style.size.width);
        for id in ["refresh-ddc", "add-preset"] {
            let button = window.find(id).bounds();
            assert_eq!(button.size, size(px(32.), px(32.)));
            assert_eq!(button.right(), style.right());
            assert_eq!(button.left() - screen.right(), px(8.));
        }
        assert!(window.find_all("add-screen").is_empty());
        let toggle = window.find("screen-enabled").bounds();
        let mode = window.find("mode").bounds();
        assert_eq!(screen.left() - toggle.right(), px(8.));
        assert_eq!(toggle.center().y, screen.center().y);
        let info = window.find("screen-info");
        assert_eq!(info.label(), Some("1440 × 2560 · 副屏"));
        assert!((info.bounds().center().y - mode.center().y).abs() <= px(0.5));
        assert!(window.find("selected-ddc").bounds().right() < mode.left());
        assert_eq!((mode.left(), mode.right()), (screen.left(), screen.right()));
        window.click("mode", cx);
        let check = window.find("mode-check").bounds();
        assert!(check.left() >= mode.left() && check.right() < mode.left() + px(40.));
        window.press("escape", cx);
        assert!(window.find("open-config").visible());
        window.click("refresh-ddc", cx);
        assert!(matches!(rx.try_recv(), Ok(Event::ProbeDdc)));
        assert!(!view.read(cx).dirty());
        window.click("active", cx);
        window.click("idle", cx);
        window.press("ctrl-a", cx);
        window.input("17", cx);
        window.click("monitor", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().target_stable_id, "sample-1");
        assert_eq!(
            window.find("screen-info").label(),
            Some("1920 × 1080 · 主屏")
        );
        assert_eq!(window.find("screen-enabled").checked(), Some(false));
        assert_eq!(window.find("active").checked(), Some(false));
        assert_eq!(window.find("idle").value(), Some("10"));
        window.click("screen-enabled", cx);
        assert_eq!(window.find("hardware-dimming").disabled(), Some(true));
        assert_eq!(window.find("hardware-dimming").checked(), Some(false));
        window.click("monitor", cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("idle").value(), Some("17"));
        assert_eq!(
            window.find("screen-info").label(),
            Some("1440 × 2560 · 副屏")
        );
        assert_eq!(window.find("active").checked(), Some(true));
        assert_eq!(window.find("hardware-dimming").checked(), Some(true));
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected screen edits")
    };
    let applied = edits.merge(sample().settings);
    assert_eq!(applied.mode, Mode::Custom);
    assert_eq!(
        applied.targets().collect::<Vec<_>>(),
        ["sample", "sample-1"]
    );
    let other = applied.find_screen("sample-1").unwrap();
    assert!(other.hardware_dimming_enabled && !other.show_active_window);
    assert_eq!(other.mode, Mode::Daily);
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
fn ddc_lock_preserves_preferences_and_leaves_blackout_available(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, _rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(2000.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        let view = view.unwrap();
        window.render_frame(cx);
        window.click("advanced", cx);
        for capability in [Some(false), None, Some(true)] {
            let mut next = sample();
            next.monitors[0].ddc_brightness = capability;
            view.update(cx, |s, cx| s.refresh(next, false, false, window, cx));
            window.render_frame(cx);
            let locked = capability != Some(true);
            assert_eq!(window.find("hardware-dimming").checked(), Some(!locked));
            for id in ["hardware-dimming", "advanced", "fade-enabled"] {
                assert_eq!(window.find(id).disabled() == Some(true), locked, "{id}");
            }
            for field in [
                super::Field::Leave,
                super::Field::Restore,
                super::Field::Fade,
                super::Field::FadeFrames,
                super::Field::Exponent,
                super::Field::RestoreFrames,
            ] {
                let input = &view.read(cx).numbers[field as usize].input;
                assert_eq!(input.read(cx).is_editable(), !locked, "{field:?}");
            }
            assert!(view.read(cx).numbers[super::Field::Idle as usize]
                .input
                .read(cx)
                .is_editable());
            for id in ["blackout-style", "refresh-ddc", "screen-enabled"] {
                assert_ne!(window.find(id).disabled(), Some(true), "{id}");
            }
            assert!(view.read(cx).draft().hardware_dimming_enabled);
            assert!(!view.read(cx).dirty());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn idle_switch_collapses_only_blackout_and_preserves_the_profile(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let handle = cx.open_window(size(px(572.), px(1900.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(sample(), false, sender, window, cx));
        Root::new(content, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("idle-blackout").checked(), Some(true));
        assert_eq!(
            window.find("idle-blackout").bounds().right(),
            window.find("hardware-dimming").bounds().right()
        );
        window.click("idle-blackout", cx);
        assert_eq!(window.find("idle-blackout").checked(), Some(false));
        assert!(window.find_all("idle").is_empty());
        assert!(window.find_all("preview-blackout").is_empty());
        assert_eq!(window.find("hardware-dimming").checked(), Some(true));
        window.click("idle-blackout", cx);
        assert_eq!(window.find("idle").value(), Some("10"));
        assert_eq!(window.find("apply").disabled(), Some(true));
        window.click("idle-blackout", cx);
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected screen edits")
    };
    let applied = edits.merge(sample().settings);
    assert!(!applied.idle_blackout_enabled);
    assert!(applied.hardware_dimming_enabled);
    assert_eq!(
        applied.get_effective_profile(),
        sample().settings.get_effective_profile()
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
        let monitor = window.find("monitor").bounds();
        assert_eq!(
            (mode.left(), mode.right()),
            (monitor.left(), monitor.right())
        );
        assert!(mode.right() <= window.find("add-preset").bounds().left());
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
    assert_eq!(edits.screen.profile.unwrap().leave_delay_milliseconds, 1800);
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
fn slat_dial_taps_drags_and_discards_a_cancelled_hold(cx: &mut TestAppContext) {
    use gpui_kit::{
        point, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    };
    cx.update(gpui_kit::init);
    let (sender, _rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(2000.)), |window, cx| {
        let mut initial = sample();
        initial.settings.mode = Mode::Custom;
        initial.settings.custom_profile.blackout_style = super::BlackoutStyle::Blinds;
        let content = cx.new(|cx| Settings::new(initial, false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    let mid = cx
        .update_window(handle.into(), |_, window, cx| {
            cx.set_reduce_motion(true);
            window.render_frame(cx);
            let dial = window.find("slat-dial").bounds();
            for (x, expected) in [(dial.size.width * 0.75, 40.), (dial.size.width * 0.25, 0.)] {
                window.click_at("slat-dial", point(x, dial.size.height * 0.5), cx);
                assert_eq!(
                    view.read(cx).perspective.read(cx).value(),
                    super::SliderValue::Single(expected)
                );
                assert_eq!(
                    view.read(cx)
                        .draft()
                        .get_effective_profile()
                        .slat_perspective,
                    expected as u32
                );
            }
            let mid = dial.center();
            let track = view.read(cx).perspective.read(cx).bounds();
            let thumb = window.find("slat-selection").bounds();
            assert!((thumb.size.width - track.size.width * 0.5).abs() < px(1.));
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: thumb.center(),
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: mid,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            mid
        })
        .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(320));
    let position = cx
        .update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find_all("slat-wheel").is_empty());
            assert!((window.find("slat-selection").bounds().center().x - mid.x).abs() < px(1.));
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: mid,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            assert_eq!(
                view.read(cx)
                    .draft()
                    .get_effective_profile()
                    .slat_perspective,
                20
            );
            window.render_frame(cx);
            assert!((window.find("slat-selection").bounds().center().x - mid.x).abs() < px(1.));
            let track = view.read(cx).perspective.read(cx).bounds();
            window.drag(mid, mid + point(track.size.width * 0.0875, px(0.)), cx);
            assert_eq!(
                view.read(cx)
                    .draft()
                    .get_effective_profile()
                    .slat_perspective,
                27
            );
            assert!(view.read(cx).dial.is_none());
            let position = mid - point(px(45.), px(0.));
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.render_frame(cx);
            assert!(view.read(cx).dial.is_some());
            assert!(window.find_all("slat-wheel").is_empty());
            position
        })
        .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(320));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).dial_angle(0), 27);
        assert!(window.find("slat-wheel").visible());
        assert!(window.find("slat-wheel").bounds().size.width > px(180.));
        assert_eq!(
            window.find("slat-wheel").bounds(),
            window.find("slat-dial").bounds()
        );
        let track = view.read(cx).perspective.read(cx).bounds();
        for (dx, expected) in [(0.1, 31), (-0.1, 23)] {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: position + point(track.size.width * dx, px(0.)),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(view.read(cx).dial_angle(0), expected);
        }
        window.press("escape", cx);
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.render_frame(cx);
        assert!(window.find_all("slat-wheel").is_empty());
        assert_eq!(
            view.read(cx)
                .draft()
                .get_effective_profile()
                .slat_perspective,
            27
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn slat_brightness_controls_follow_the_edited_endpoint(cx: &mut TestAppContext) {
    use super::{
        Field::{SlatBrightness, SlatTargetBrightness},
        SliderValue, FIELDS,
    };
    cx.update(gpui_kit::init);
    let (sender, _rx) = async_channel::unbounded();
    let mut view = None;
    let handle = cx.open_window(size(px(420.), px(2400.)), |window, cx| {
        let mut initial = sample();
        initial.settings.mode = Mode::Custom;
        initial.settings.custom_profile.blackout_style = super::BlackoutStyle::Blinds;
        let content = cx.new(|cx| Settings::new(initial, false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    for (edited, value, start, target) in [
        (SlatBrightness, 80, 80, 0),
        (SlatTargetBrightness, 20, 80, 20),
        (SlatBrightness, 15, 15, 15),
        (SlatTargetBrightness, 65, 65, 65),
        (SlatTargetBrightness, 0, 65, 0),
    ] {
        cx.update_window(handle.into(), |_, window, cx| {
            view.update(cx, |s, cx| {
                s.change_number(&FIELDS[edited as usize], value, window, cx)
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, _, cx| {
            let settings = view.read(cx);
            let p = settings.draft().get_effective_profile();
            assert_eq!(
                (p.slat_brightness, p.slat_target_brightness),
                (start, target)
            );
            for (field, expected) in [(SlatBrightness, start), (SlatTargetBrightness, target)] {
                let n = &settings.numbers[field as usize];
                assert_eq!(
                    n.slider.read(cx).value(),
                    SliderValue::Single(expected as f32)
                );
                assert_eq!(n.input.read(cx).value().as_ref(), expected.to_string());
            }
        })
        .unwrap();
    }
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
        window.click("active", cx);
        let track = view.read(cx).perspective.read(cx).bounds();
        let start = window.find("slat-selection").bounds().center();
        window.drag(
            start,
            start + gpui_kit::point(track.size.width * 0.375, px(0.)),
            cx,
        );
        window.click("slat-brightness", cx);
        window.press("ctrl-a", cx);
        window.input("48", cx);
        window.click("slat-target-brightness", cx);
        window.press("ctrl-a", cx);
        window.input("20", cx);
        window.click("preview-blackout", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(request) = rx.try_recv().unwrap() else {
        panic!("expected preview")
    };
    assert_eq!(request.targets, ["sample"]);
    assert_eq!(request.profile.slat_perspective, 30);
    assert_eq!(request.profile.slat_brightness, 48);
    assert_eq!(request.profile.slat_target_brightness, 20);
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
        window.click("preview-blackout", cx);
        window.click("cancel", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(discarded) = rx.try_recv().unwrap() else {
        panic!("expected preview")
    };
    assert!(discarded.errors.is_closed());
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(!view.read(cx).dirty());
        window.click("active", cx);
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
        window.click("blackout-leave-delay", cx);
        window.press("ctrl-a", cx);
        window.input("180", cx);
        window.press("enter", cx);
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
    assert_eq!(profile.blackout_leave_delay_milliseconds, 180_000);
}

#[gpui_kit::test]
fn blackout_method_and_time_follow_each_other_and_feed_preview(cx: &mut TestAppContext) {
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
        assert_eq!(window.find("blackout-fade").value(), Some("5.0"));
        window.within("blackout-kind").click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(window.find("blackout-fade").value(), Some("0.0"));
        assert_eq!(
            view.read(cx).draft().get_effective_profile().blackout_style,
            BlackoutStyle::Instant
        );
        window.within("blackout-kind").click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(window.find("blackout-fade").value(), Some("5.0"));
    })
    .unwrap();
    cx.run_until_parked();
    for (seconds, style) in [("0", BlackoutStyle::Instant), ("2.4", BlackoutStyle::Fade)] {
        cx.update_window(handle.into(), |_, window, cx| {
            window.click("blackout-fade", cx);
            window.press("ctrl-a", cx);
            window.input(seconds, cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, _, cx| {
            let draft = view.read(cx).draft();
            assert_eq!(draft.mode, Mode::Daily);
            assert_eq!(draft.get_effective_profile().blackout_style, style);
        })
        .unwrap();
    }
    cx.update_window(handle.into(), |_, window, cx| {
        window.within("blackout-style").click(1usize, cx);
        window.render_frame(cx);
        assert!(window.find_all("blackout-fade").is_empty());
        window.within("blackout-style").click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(window.find("blackout-fade").value(), Some("2.4"));
        window.click("preview-blackout", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let Event::PreviewBlackout(request) = rx.try_recv().unwrap() else {
        panic!("expected preview");
    };
    assert_eq!(
        request.profile.close_duration(),
        std::time::Duration::from_millis(2400)
    );
}

#[gpui_kit::test]
fn blackout_tabs_keep_builtin_modes_and_custom_profile_independent(cx: &mut TestAppContext) {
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
        assert_eq!(
            style.left() - window.find("preview-blackout").bounds().right(),
            px(8.)
        );
        let kind = window.find("blackout-kind").bounds();
        assert_eq!((style.left(), style.right()), (kind.left(), kind.right()));
        assert!(window.find("idle").bounds().bottom() < window.find("uncover").bounds().top());
        assert!(window.find("uncover").bounds().bottom() < style.top());
        assert_eq!(
            view.read(cx).draft().get_effective_profile().blackout_style,
            BlackoutStyle::Fade
        );
        window.within("blackout-style").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.mode, Mode::Daily);
        assert_eq!(
            draft.get_effective_profile().blackout_style,
            BlackoutStyle::Blinds
        );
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
        assert_eq!(view.read(cx).draft().get_effective_profile().slat_count, 47);
        assert_eq!(window.find("slat-close").value(), Some("3.0"));
        assert_eq!(window.find("slat-brightness").value(), Some("0"));
        let thumb = window.find("slat-selection").bounds();
        window.drag(
            thumb.center(),
            window.find("slat-dial").bounds().center(),
            cx,
        );
        for (id, value) in [
            ("slat-close", "5.7"),
            ("slat-brightness", "62"),
            ("slat-target-brightness", "20"),
        ] {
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
        let profile = view.read(cx).draft().get_effective_profile();
        assert_eq!(
            (profile.slat_close_milliseconds, profile.slat_brightness),
            (5700, 62)
        );
        window.within("blackout-style").click(0usize, cx);
        window.render_frame(cx);
        window.within("blackout-kind").click(0usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            view.read(cx).draft().get_effective_profile().blackout_style,
            BlackoutStyle::Instant
        );
        assert!(window.find_all("slat-dial").is_empty());
        assert!(window.find_all("slat-close").is_empty());
        window.within("blackout-style").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("slat-count").value(), Some("47"));
        assert_eq!(window.find("slat-brightness").value(), Some("62"));
        assert_eq!(window.find("slat-target-brightness").value(), Some("20"));
        assert_eq!(window.find("slat-close").value(), Some("5.7"));
        assert_eq!(view.read(cx).draft().mode, Mode::Daily);
        window.click("mode", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().mode, Mode::Movie);
        assert_eq!(view.read(cx).draft().get_effective_profile().slat_count, 47);
        assert_eq!(window.find("idle").value(), Some("1"));
        assert_eq!(window.find("blackout-on-leave").checked(), Some(true));
        assert_eq!(window.find("blackout-leave-delay").value(), Some("1.0"));
        assert_eq!(window.find("uncover").value(), Some("0.5"));
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected profile update");
    };
    let mut applied = sample();
    applied.settings = edits.merge(applied.settings);
    assert_eq!(applied.settings.get_effective_profile().slat_count, 47);
    assert_eq!(applied.settings.mode, Mode::Movie);
    assert_eq!(
        applied.settings.custom_profile,
        sample().settings.custom_profile
    );
    assert!(!applied.settings.hardware_dimming_enabled);
    let profile = applied.settings.get_effective_profile();
    assert_eq!(profile.blackout_style, BlackoutStyle::Blinds);
    assert_eq!(profile.slat_perspective, 20);
    assert_eq!(profile.slat_brightness, 62);
    assert_eq!(profile.slat_target_brightness, 20);
    assert_eq!(profile.slat_close_milliseconds, 5700);
    reply.try_send(Ok((applied, false))).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(!view.read(cx).dirty());
        window.click("mode", cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, _, cx| {
        assert_eq!(view.read(cx).draft().mode, Mode::Daily);
        assert_eq!(
            view.read(cx).draft().get_effective_profile().blackout_style,
            BlackoutStyle::Blinds
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn saving_daily_as_a_named_preset_snapshots_the_style(cx: &mut TestAppContext) {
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
        window.within("blackout-style").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("add-preset", cx);
        window.click("save-preset", cx);
    })
    .unwrap();
    let Event::Run(Operation::Presets(items), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected preset");
    };
    assert_eq!(items[0].mode, Mode::Daily);
    assert_eq!(
        items[0].profile.blackout_style,
        super::BlackoutStyle::Blinds
    );
    let mut saved = sample();
    saved.settings.replace_presets(items);
    reply.try_send(Ok((saved, false))).unwrap();
    cx.run_until_parked();
    let choose = |cx: &mut TestAppContext, mode, preset| {
        cx.update(|cx| {
            view.read(cx).mode.clone().update(cx, |_, cx| {
                cx.emit(super::SelectEvent::<super::presets::ModeList>::Confirm(
                    Some((mode, preset)),
                ));
            });
        });
        cx.run_until_parked();
    };
    choose(cx, Mode::Movie, None);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("leave").value(), Some("0.5"));
        assert_eq!(window.find("restore-time").value(), Some("0.5"));
        assert_eq!(window.find("fade-enabled").checked(), Some(true));
        window.click("advanced", cx);
        assert_eq!(window.find("fade").value(), Some("0.1"));
        assert_eq!(window.find("fade-frames").value(), Some("30"));
        assert_eq!(window.find("exponent").value(), Some("3.0"));
        assert_eq!(window.find("restore-frames").value(), Some("10"));
        window.click("advanced", cx);
        assert_eq!(
            view.read(cx).draft().get_effective_profile().blackout_style,
            super::BlackoutStyle::Blinds
        );
        window.within("blackout-style").click(0usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.mode, Mode::Movie);
        assert_eq!(
            draft.get_effective_profile().blackout_style,
            super::BlackoutStyle::Fade
        );
    });
    choose(cx, Mode::Daily, Some(1));
    choose(cx, Mode::Daily, None);
    cx.update(|cx| {
        let draft = view.read(cx).draft();
        assert_eq!(draft.mode, Mode::Daily);
        assert_eq!(draft.selected_preset, None);
        assert_eq!(
            draft.get_effective_profile().blackout_style,
            super::BlackoutStyle::Blinds
        );
    });
}

#[gpui_kit::test]
fn named_profile_edits_keep_the_selection_and_confirm_only_after_save(cx: &mut TestAppContext) {
    use super::{BlackoutStyle, Preset, Profile};
    use std::time::Duration;
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut saved = sample();
    saved.settings.presets.push(Preset {
        id: 7,
        name: "Cus".into(),
        mode: Mode::Daily,
        profile: Profile::daily(),
    });
    saved.settings.select_mode(Mode::Daily, Some(7));
    let original = saved.settings.custom_profile.clone();
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(1900.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(saved.clone(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let pencil = window.find("rename-preset").bounds();
        window.click("fade-enabled", cx);
        assert_eq!(window.find("update-preset").bounds(), pencil);
        window.click("fade-enabled", cx);
        assert_eq!(window.find("rename-preset").bounds(), pencil);
        assert!(!view.read(cx).dirty());
        window.within("blackout-style").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("leave", cx);
        window.press("ctrl-a", cx);
        window.input("2.5", cx);
        window.click("update-preset", cx);
    })
    .unwrap();
    let Event::Run(Operation::Presets(items), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected preset save")
    };
    assert_eq!(items[0].id, 7);
    assert_eq!(items[0].name, "Cus");
    assert_eq!(items[0].profile.blackout_style, BlackoutStyle::Blinds);
    assert_eq!(items[0].profile.leave_delay_milliseconds, 2500);
    reply.try_send(Err("写入失败".into())).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find_all("preset-saved").is_empty());
        assert_eq!(view.read(cx).draft().selected_preset, Some(7));
        window.click("update-preset", cx);
    })
    .unwrap();
    let Event::Run(Operation::Presets(retry), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected retry")
    };
    assert_eq!(retry, items);
    saved.settings.replace_presets(retry);
    reply.try_send(Ok((saved.clone(), false))).unwrap();
    cx.run_until_parked();
    for (ms, button) in [
        (0, "preset-saved"),
        (999, "preset-saved"),
        (1, "rename-preset"),
    ] {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(button).visible());
            let s = view.read(cx);
            assert!(!s.dirty());
            assert_eq!(s.draft().selected_preset, Some(7));
            assert_eq!(s.draft().custom_profile, original);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn preset_button_saves_one_shared_profile_and_footer_applies_remaining_edits(
    cx: &mut TestAppContext,
) {
    use super::{Preset, Profile};
    cx.update(gpui_kit::init);
    let (sender, rx) = async_channel::unbounded();
    let mut saved = sample();
    for (target, id) in [("sample-2", 2), ("sample", 1)] {
        saved.settings.presets.push(Preset {
            id,
            name: format!("Cus {id}"),
            mode: Mode::Movie,
            profile: Profile::movie(),
        });
        saved.settings.select_screen(target);
        saved.settings.select_mode(Mode::Movie, Some(id));
    }
    saved.settings.select_screen("sample-1");
    saved.settings.select_mode(Mode::Movie, Some(1));
    saved.settings.select_screen("sample");
    let mut view = None;
    let handle = cx.open_window(size(px(572.), px(1600.)), |window, cx| {
        let content = cx.new(|cx| Settings::new(saved.clone(), false, sender, window, cx));
        view = Some(content.clone());
        Root::new(content, window, cx)
    });
    let view = view.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("fade-enabled", cx);
        view.update(cx, |s, cx| s.switch_screen("sample-2", window, cx));
        window.render_frame(cx);
        window.click("fade-enabled", cx);
        view.update(cx, |s, cx| s.switch_screen("sample", window, cx));
        window.render_frame(cx);
        window.click("update-preset", cx);
    })
    .unwrap();
    let Event::Run(Operation::Presets(items), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected single preset save")
    };
    saved.settings.replace_presets(items);
    for target in ["sample", "sample-1", "sample-2"] {
        assert_eq!(
            saved
                .settings
                .for_screen(target)
                .get_effective_profile()
                .brightness_fade_enabled,
            target == "sample-2"
        );
    }
    reply.try_send(Ok((saved.clone(), false))).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |s, cx| s.switch_screen("sample-2", window, cx));
        window.render_frame(cx);
        assert!(window.find("update-preset").visible());
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), _) = rx.try_recv().unwrap() else {
        panic!("expected apply")
    };
    let applied = edits.merge(saved.settings);
    assert_eq!(applied.selected_preset, Some(2));
    assert!(!applied.get_effective_profile().brightness_fade_enabled);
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
        assert!(
            window.find("rename-preset").bounds().right() <= window.find("mode").bounds().left()
        );
        let monitor = window.find("monitor").bounds();
        let mode = window.find("mode").bounds();
        assert_eq!(
            (mode.left(), mode.right()),
            (monitor.left(), monitor.right())
        );
        window.click("rename-preset", cx);
        let name = window.find("preset-name").bounds();
        assert_eq!(
            window.find("save-preset").bounds().right(),
            window.find("refresh-ddc").bounds().right()
        );
        assert_eq!(
            window.find("save-preset").bounds().size,
            size(px(32.), px(32.))
        );
        assert_eq!(
            (name.left(), name.right()),
            (monitor.left(), monitor.right())
        );
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
        assert_eq!(window.find("preset-name").value(), Some("自定义 2"));
        window.press("ctrl-a", cx);
        window.input("自定义 1", cx);
        window.click("save-preset", cx);
        assert!(view.read(cx).error.is_some());
        window.click("preset-name", cx);
        window.press("ctrl-a", cx);
        window.input("Reading", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    accept(&["自定义 1", "Reading"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find_all(("delete-preset", 1usize)).is_empty(),
            "popup still open after rename"
        );
        window.click("mode", cx);
        let delete = window.find(("delete-preset", 1usize)).bounds();
        let check = window.find("mode-check").bounds();
        let selected_delete = window.find(("delete-preset", 2usize)).bounds();
        assert!(
            check.right() < selected_delete.left()
                && check.center().y == selected_delete.center().y
        );
        let mode = window.find("mode").bounds();
        assert!(
            (mode.right() - delete.center().x - px(19.)).abs() <= px(2.)
                && delete.center().x == selected_delete.center().x
                && delete.right() <= mode.right(),
            "delete={delete:?}, mode={mode:?}"
        );
        window.click(("delete-preset", 1usize), cx);
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
    })
    .unwrap();
    accept(&["Reading"]);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().selected_preset, Some(2));
        window.render_frame(cx);
        assert!(window.find(("delete-preset", 2usize)).visible());
        window.press("escape", cx);
        window.click("fade-enabled", cx);
        let draft = view.read(cx).draft();
        assert_eq!(draft.selected_preset, Some(2));
        assert!(draft.get_effective_profile().brightness_fade_enabled);
        assert!(
            !view.read(cx).snapshot.settings.presets[0]
                .profile
                .brightness_fade_enabled
        );
        window.render_frame(cx);
        assert!(window.find("update-preset").visible());
        window.click("mode", cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).draft().selected_preset, None);
        assert!(!view.read(cx).draft().custom_profile.brightness_fade_enabled);
        window.click("mode", cx);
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
        for id in [
            "monitor", "mode", "github", "restore", "cancel", "apply", "save",
        ] {
            let node = window.find(id);
            assert!(node.visible(), "{id}");
            assert!(
                node.bounds().right() <= px(420.) && node.bounds().bottom() <= px(520.),
                "{id}"
            );
        }
        let mode = window.find("mode").bounds();
        let screen = window.find("monitor").bounds();
        assert!(window.find_all("menu-ddc").is_empty());
        assert!(window.find("screen-enabled").bounds().right() < screen.left());
        assert!(window.find("selected-ddc").bounds().right() < mode.left());
        let style = window.find("blackout-style").bounds();
        assert_eq!(screen.size.width, style.size.width);
        assert_eq!(window.find("refresh-ddc").bounds().right(), style.right());
        assert!(window.find("preview-blackout").bounds().right() < style.left());
        assert_eq!((mode.left(), mode.right()), (screen.left(), screen.right()));
        assert!(window.find("add-preset").bounds().right() <= px(420.));
        assert!(window.find("github").bounds().right() < window.find("restore").bounds().left());
        window.click("github", cx);
    })
    .unwrap();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/tori-RR/fishcreen")
    );
}
