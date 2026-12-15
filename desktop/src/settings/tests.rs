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
        assert_eq!(
            window.find("blackout-style").bounds().left(),
            window.find("theme").bounds().left()
        );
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
        window.click("blackout-style", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            view.read(cx).draft().custom_profile.blackout_style,
            BlackoutStyle::PerspectiveBlinds
        );
        window.click("apply", cx);
    })
    .unwrap();
    let Event::Run(Operation::Apply(edits), Some(reply)) = rx.try_recv().unwrap() else {
        panic!("expected profile update");
    };
    let mut applied = sample();
    applied.settings = edits.merge(applied.settings);
    assert_eq!(
        applied.settings.get_effective_profile().blackout_style,
        BlackoutStyle::PerspectiveBlinds
    );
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
fn minimum_window_keeps_actions_visible(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(420.), px(520.)), |window, cx| {
        let content =
            cx.new(|cx| Settings::new(sample(), false, async_channel::unbounded().0, window, cx));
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
