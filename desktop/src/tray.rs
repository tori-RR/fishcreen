mod screen_rows;

use crate::{
    config::{self, Mode, ThemeMode},
    engine::{Engine, Snapshot},
    native,
    settings::{self, Edits},
};
use async_channel::Sender;
use gpui_kit::{App, AppContext as _};
use std::sync::Arc;
use tray_icon::{
    menu::{
        BadIcon, CheckMenuItem, Icon as MenuIcon, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
        Submenu,
    },
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};

pub const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Daily, "daily", "日常模式"),
    (Mode::Movie, "movie", "观影模式"),
    (Mode::Custom, "custom", "自定义"),
    (Mode::Off, "off", "停用"),
];

pub enum Event {
    Open,
    Refresh,
    ProbeDdc,
    PreviewBlackout(crate::engine::PreviewRequest),
    SystemAppearanceChanged,
    PreviewTheme(Option<ThemeMode>),
    Exit,
    Run(Operation, Option<Sender<Result<(Snapshot, bool), String>>>),
}

pub enum Operation {
    Apply(Edits),
    Presets(Vec<config::Preset>),
    Restore,
    Confirm { target: String, model: String },
    ScreenMode(String, Mode, Option<u64>),
    ToggleStartup,
}

impl Operation {
    fn execute(self, engine: &Engine) -> Result<(), String> {
        match self {
            Self::Apply(edits) => {
                let settings = edits.merge(engine.snapshot().settings);
                crate::apply_settings(engine, settings, edits.startup)
            }
            Self::Presets(presets) => {
                let mut settings = engine.snapshot().settings;
                settings.replace_presets(presets);
                engine.apply_settings(settings)
            }
            Self::Confirm { target, model } => {
                let latest = engine.snapshot();
                if latest.recovery_requires_confirmation.as_ref() != Some(&model)
                    || !latest.monitors.iter().any(|m| m.stable_id == target)
                {
                    return Err("屏幕连接或恢复记录已变化，请重新确认".into());
                }
                engine.confirm_recovery_target(target)
            }
            Self::Restore => engine.force_restore(),
            Self::ScreenMode(id, mode, preset) => {
                let mut snapshot = engine.snapshot();
                if !snapshot
                    .monitors
                    .iter()
                    .any(|m| m.stable_id.eq_ignore_ascii_case(&id))
                {
                    return Err("屏幕已断开".into());
                }
                set_screen_mode(&mut snapshot.settings, &id, mode, preset)?;
                engine.apply_settings(snapshot.settings)
            }
            Self::ToggleStartup => native::set_startup_enabled(!native::startup_enabled()?),
        }
    }
}

fn menu_event(id: &str) -> Event {
    match id {
        "settings" => Event::Open,
        "exit" => Event::Exit,
        "startup" => Event::Run(Operation::ToggleStartup, None),
        _ => {
            let Some((key, id)) = id.split_once(':') else {
                return Event::Refresh;
            };
            let (mode, preset) =
                if let Some((mode, _, _)) = MODES.iter().find(|(_, k, _)| *k == key) {
                    (*mode, None)
                } else if let Ok(preset) = key.parse::<u64>() {
                    (Mode::Custom, Some(preset))
                } else {
                    return Event::Refresh;
                };
            Event::Run(Operation::ScreenMode(id.to_owned(), mode, preset), None)
        }
    }
}

fn set_screen_mode(
    settings: &mut config::AppSettings,
    id: &str,
    mode: Mode,
    preset: Option<u64>,
) -> Result<(), String> {
    let mode = if let Some(pid) = preset {
        settings
            .presets
            .iter()
            .find(|p| p.id == pid)
            .ok_or("预设已删除")?
            .mode
    } else {
        mode
    };
    let original = settings.target_stable_id.clone();
    settings.select_screen(id);
    settings.enabled = mode != Mode::Off;
    if settings.enabled {
        settings.select_mode(mode, preset);
    }
    settings.select_screen(&original);
    Ok(())
}

fn screen_dot(color: u32) -> Result<MenuIcon, BadIcon> {
    // muda draws Windows menu icons into a 16 × 16 bitmap. Keep the gutter
    // transparent and premultiply the antialiased edge for DrawIconEx.
    let [_, r, g, b] = color.to_be_bytes();
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let distance = (x as f32 - 7.5).hypot(y as f32 - 7.5);
            let coverage = (4.0 - distance).clamp(0., 1.);
            pixels.extend([r, g, b, 255].map(|c| (c as f32 * coverage).round() as u8));
        }
    }
    MenuIcon::from_rgba(pixels, 16, 16)
}

#[derive(Default)]
struct ScreenMenus {
    displays: Vec<(String, String)>,
    presets: Vec<(u64, String)>,
    menus: Vec<(Submenu, Option<u32>)>,
    checks: Vec<(String, Mode, Option<u64>, CheckMenuItem)>,
}

fn short_model(name: &str) -> String {
    use unicode_width::UnicodeWidthChar;
    const PREFIX_WIDTH: usize = 12;
    const FULL_WIDTH: usize = 14;
    let mut width = 0;
    let mut prefix_end = 0;
    let mut model = String::new();
    for ch in name.trim().chars().filter(|c| !c.is_control()) {
        width += ch.width().unwrap_or(0);
        if width > FULL_WIDTH {
            model.truncate(prefix_end);
            model.truncate(model.trim_end().len());
            model.push_str("...");
            break;
        }
        model.push(ch);
        if width <= PREFIX_WIDTH {
            prefix_end = model.len();
        }
    }
    model
}

fn screen_labels(snapshot: &Snapshot) -> Vec<(String, String)> {
    let mut monitors: Vec<_> = snapshot.monitors.iter().collect();
    monitors.sort_by_key(|m| !m.primary);
    let mut secondary = 0;
    monitors
        .into_iter()
        .map(|m| {
            let role = if m.primary {
                "主屏".to_owned()
            } else {
                secondary += 1;
                format!("副屏{secondary}")
            };
            (
                m.stable_id.clone(),
                format!("{role}\u{3000}{}", short_model(&m.name)),
            )
        })
        .collect()
}

impl ScreenMenus {
    fn sync(
        &mut self,
        menu: &Menu,
        snapshot: &Snapshot,
        dark: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let displays = screen_labels(snapshot);
        let presets: Vec<_> = snapshot
            .settings
            .presets
            .iter()
            .map(|p| (p.id, p.name.clone()))
            .collect();
        if self.displays != displays || self.presets != presets {
            for (sub, _) in self.menus.drain(..) {
                menu.remove(&sub)?;
            }
            self.checks.clear();
            for (i, (id, name)) in displays.iter().enumerate() {
                let sub = Submenu::new(name.replace('&', "&&"), true);
                let mut add = |key: &str,
                               label: &str,
                               mode,
                               preset|
                 -> Result<(), Box<dyn std::error::Error>> {
                    let check = CheckMenuItem::with_id(
                        format!("{key}:{id}"),
                        label.replace('&', "&&"),
                        true,
                        false,
                        None,
                    );
                    sub.append(&check)?;
                    self.checks.push((id.clone(), mode, preset, check));
                    Ok(())
                };
                for (mode, key, label) in MODES {
                    if mode == Mode::Off {
                        for (pid, name) in &presets {
                            add(&pid.to_string(), name, Mode::Custom, Some(*pid))?;
                        }
                        sub.append(&PredefinedMenuItem::separator())?;
                    }
                    add(key, label, mode, None)?;
                }
                menu.insert(&sub, 2 + i)?;
                self.menus.push((sub, None));
            }
            self.displays = displays;
            self.presets = presets;
        }
        for ((id, _), (sub, previous)) in self.displays.iter().zip(&mut self.menus) {
            let active = snapshot.settings.active_screen(id).is_some();
            let color = settings::theme::screen_dot_color(active, dark);
            if *previous != Some(color) {
                match screen_dot(color) {
                    Ok(icon) => {
                        sub.set_icon(Some(icon));
                        *previous = Some(color);
                    }
                    Err(e) => config::log_error(&format!("创建屏幕状态图标失败：{e}")),
                }
            }
        }
        for (id, mode, preset, item) in &self.checks {
            let screen = snapshot.settings.active_screen(id);
            item.set_checked(match screen {
                None => *mode == Mode::Off,
                Some(s) if preset.is_some() => s.selected_preset == *preset,
                Some(s) => s.mode == *mode && s.selected_preset.is_none(),
            });
        }
        Ok(())
    }
}

pub fn start(
    engine: Arc<Engine>,
    show: bool,
    cx: &mut App,
) -> Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = async_channel::unbounded();
    let mut preview = None;
    let mut dark = settings::theme::resolve(
        engine.snapshot().settings.theme_mode,
        cx.window_appearance(),
    )
    .is_dark();
    native::appearance::set_menu_theme(dark);
    let menu = Menu::new();
    menu.append(&MenuItem::with_id("settings", "设置…", true, None))?;
    menu.append(&PredefinedMenuItem::separator())?;
    let mut screens = ScreenMenus::default();
    screens.sync(&menu, &engine.snapshot(), dark)?;
    menu.append(&PredefinedMenuItem::separator())?;
    let startup = CheckMenuItem::with_id("startup", "开机启动", true, false, None);
    menu.append_items(&[
        &startup,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("exit", "退出", true, None),
    ])?;
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(
            native::appearance::icon_id(dark),
            None,
        )?)
        .with_tooltip("fishcreen")
        .with_menu(Box::new(menu.clone()))
        .with_menu_on_left_click(false)
        .build()?;
    screen_rows::install(&icon, &menu, dark);
    if let Err(error) = native::keyboard::install(&icon) {
        config::log_error(&error);
    }
    let clicks = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button,
            button_state,
            ..
        } = event
        {
            let event = match (button, button_state) {
                (MouseButton::Left, MouseButtonState::Up) => Event::Open,
                (MouseButton::Right, MouseButtonState::Down) => Event::Refresh,
                _ => return,
            };
            let _ = clicks.try_send(event);
        }
    }));
    let commands = tx.clone();
    let themes = tx.clone();
    native::appearance::on_change(move || {
        let _ = themes.try_send(Event::SystemAppearanceChanged);
    });
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = commands.try_send(menu_event(event.id.as_ref()));
    }));
    tx.try_send(Event::Refresh).ok();
    if show {
        tx.try_send(Event::Open).ok();
    }
    config::log("fishcreen · GPUI 调光核心已启动");
    // Serialize tray and form writes. Only the event loop touches native menu handles.
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv().await {
            let system_changed = matches!(event, Event::SystemAppearanceChanged);
            match event {
                Event::Open => {
                    if let Err(e) = settings::show(engine.clone(), tx.clone(), cx).await {
                        config::log_error(&format!("打开设置失败：{e}"));
                    }
                }
                Event::Exit => {
                    let worker = engine.clone();
                    cx.background_spawn(async move { worker.shutdown() }).await;
                    cx.update(|cx| cx.quit());
                    break;
                }
                Event::Run(operation, reply) => {
                    let apply = matches!(operation, Operation::Apply(_));
                    let worker = engine.clone();
                    let result = cx
                        .background_spawn(async move { operation.execute(&worker) })
                        .await;
                    if let Err(e) = &result {
                        config::log_error(e);
                    } else if apply {
                        preview = None;
                    }
                    if let Some(reply) = reply {
                        let _ = reply.try_send(result.map(|_| {
                            (
                                engine.snapshot(),
                                native::startup_enabled().unwrap_or(false),
                            )
                        }));
                    }
                }
                Event::ProbeDdc => engine.refresh_monitors(true),
                Event::PreviewBlackout(request) => engine.preview_blackout(request),
                Event::PreviewTheme(value) => preview = value,
                Event::Refresh | Event::SystemAppearanceChanged => {}
            }
            let snapshot = engine.snapshot();
            let mode = preview.unwrap_or(snapshot.settings.theme_mode);
            let next =
                cx.update(|cx| settings::theme::resolve(mode, cx.window_appearance()).is_dark());
            if system_changed || dark != next {
                native::appearance::set_menu_theme(next);
                screen_rows::install(&icon, &menu, next);
            }
            if dark != next {
                match Icon::from_resource(native::appearance::icon_id(next), None)
                    .map_err(|e| e.to_string())
                    .and_then(|image| icon.set_icon(Some(image)).map_err(|e| e.to_string()))
                {
                    Ok(()) => dark = next,
                    Err(e) => config::log_error(&format!("更新托盘图标失败：{e}")),
                }
            }
            if let Err(e) = screens.sync(&menu, &snapshot, next) {
                config::log_error(&format!("更新屏幕菜单失败：{e}"));
            }
            startup.set_checked(native::startup_enabled().unwrap_or(false));
        }
    })
    .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_up_to_fourteen_columns_stay_intact() {
        for name in [
            "123456789012",
            "1234567890123",
            "12345678901234",
            "12345678901屏",
            "甲乙丙丁戊己庚",
        ] {
            assert_eq!(short_model(name), name);
        }
        assert_eq!(short_model("123456789012345"), "123456789012...");
        assert_eq!(short_model("12345678901屏幕"), "12345678901...");
        assert_eq!(short_model("甲乙丙丁戊己庚辛"), "甲乙丙丁戊己...");
    }

    #[test]
    fn display_roles_follow_primary_and_keep_the_screen_id() {
        let mut snapshot = crate::settings::sample();
        snapshot.monitors[1].name = "Generic PnP Monitor".into();
        snapshot.monitors[2].name = "小米A1".into();
        snapshot.monitors[3].name = "小米显示器".into();
        assert_eq!(
            screen_labels(&snapshot),
            [
                ("sample-1".into(), "主屏\u{3000}Generic PnP...".into()),
                ("sample".into(), "副屏1\u{3000}Dell S2417DG".into()),
                ("sample-2".into(), "副屏2\u{3000}小米A1".into()),
                ("sample-3".into(), "副屏3\u{3000}小米显示器".into()),
            ]
        );
    }

    #[test]
    fn native_screen_dots_follow_applied_modes_and_theme() {
        use tray_icon::menu::ContextMenu;
        use windows_sys::Win32::{
            Graphics::Gdi::GetBitmapBits,
            UI::WindowsAndMessaging::{GetMenuItemInfoW, MENUITEMINFOW, MIIM_BITMAP},
        };
        let root = Menu::new();
        root.append(&MenuItem::new("Settings", true, None)).unwrap();
        root.append(&PredefinedMenuItem::separator()).unwrap();
        let dot = |index: u32| {
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP,
                ..Default::default()
            };
            let mut pixels = [0u32; 16 * 16];
            // Both handles belong to this test menu and stay alive during readback.
            unsafe {
                assert_ne!(
                    GetMenuItemInfoW(root.hpopupmenu() as _, index + 2, 1, &mut info),
                    0
                );
                assert!(!info.hbmpItem.is_null());
                let bytes = size_of_val(&pixels) as i32;
                assert_eq!(
                    GetBitmapBits(info.hbmpItem, bytes, pixels.as_mut_ptr().cast()),
                    bytes
                );
            }
            assert_eq!(pixels[0], 0);
            pixels[8 * 16 + 8]
        };
        let mut snapshot = crate::settings::sample();
        let mut menus = ScreenMenus::default();
        menus.sync(&root, &snapshot, true).unwrap();
        assert_eq!((dot(0), dot(1)), (0xff808080, 0xff92c8a6));
        set_screen_mode(&mut snapshot.settings, "sample-1", Mode::Daily, None).unwrap();
        snapshot.settings.enabled = false;
        menus.sync(&root, &snapshot, true).unwrap();
        assert_eq!((dot(0), dot(1)), (0xff92c8a6, 0xff808080));
        menus.sync(&root, &snapshot, false).unwrap();
        assert_eq!((dot(0), dot(1)), (0xff347851, 0xff808080));
        snapshot.monitors.swap(0, 1);
        menus.sync(&root, &snapshot, false).unwrap();
        assert_eq!((dot(0), dot(1)), (0xff347851, 0xff808080));
    }

    #[test]
    fn tray_keeps_the_selected_presets_blinds_across_builtin_modes() {
        let mut settings = crate::settings::sample().settings;
        let blinds = config::Profile {
            blackout_style: config::BlackoutStyle::Blinds,
            slat_count: 32,
            slat_brightness: 75,
            ..Default::default()
        };
        settings.presets.push(config::Preset {
            id: 1,
            name: "阅读".into(),
            mode: Mode::Custom,
            profile: blinds.clone(),
        });
        set_screen_mode(&mut settings, "sample-1", Mode::Custom, Some(1)).unwrap();
        for mode in [Mode::Daily, Mode::Movie] {
            set_screen_mode(&mut settings, "sample-1", mode, None).unwrap();
            let screen = settings.for_screen("sample-1");
            assert_eq!(screen.mode, mode);
            assert_eq!(screen.selected_preset, None);
            assert_eq!(
                screen.get_effective_profile().appearance(),
                blinds.appearance()
            );
            assert_eq!(settings.get_effective_profile(), config::Profile::daily());
        }
    }

    #[test]
    fn tray_submenus_share_presets_and_only_toggle_the_chosen_screen() {
        let mut snapshot = crate::settings::sample();
        snapshot.settings.presets.push(config::Preset {
            id: 7,
            name: "电影 & 阅读".into(),
            mode: Mode::Custom,
            profile: config::Profile {
                slat_count: 33,
                ..Default::default()
            },
        });
        let root = Menu::new();
        root.append(&MenuItem::new("Settings", true, None)).unwrap();
        root.append(&PredefinedMenuItem::separator()).unwrap();
        let mut menus = ScreenMenus::default();
        menus.sync(&root, &snapshot, true).unwrap();
        assert_eq!(menus.menus.len(), 4);
        for (_, mode, _, item) in &menus.checks {
            if *mode == Mode::Off {
                assert_eq!(item.text(), "停用");
            }
        }
        assert_eq!(
            menus
                .checks
                .iter()
                .filter(|(_, _, id, _)| *id == Some(7))
                .count(),
            4
        );
        let first = snapshot.settings.screen.clone();
        for key in ["7", "off"] {
            let Event::Run(Operation::ScreenMode(id, mode, preset), _) =
                menu_event(&format!("{key}:sample-1"))
            else {
                panic!()
            };
            set_screen_mode(&mut snapshot.settings, &id, mode, preset).unwrap();
            menus.sync(&root, &snapshot, true).unwrap();
            let screen = snapshot.settings.for_screen(&id);
            assert_eq!(screen.enabled, key == "7");
            assert_eq!(screen.get_effective_profile().slat_count, 33);
            assert_eq!(first, snapshot.settings.screen);
            assert_eq!(
                menus
                    .checks
                    .iter()
                    .filter(|(_, _, _, item)| item.is_checked())
                    .count(),
                4
            );
        }
        snapshot.settings.replace_presets(vec![]);
        snapshot.monitors.pop();
        menus.sync(&root, &snapshot, true).unwrap();
        assert_eq!(menus.menus.len(), 3);
        assert_eq!(root.items().len(), 5);
        assert_eq!(menus.checks.len(), 12);
    }
}
