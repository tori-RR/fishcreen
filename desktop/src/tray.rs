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
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};

pub const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Daily, "daily", "日常模式"),
    (Mode::Movie, "movie", "观影模式"),
    (Mode::Custom, "custom", "自定义"),
    (Mode::Off, "off", "关闭自动暗屏"),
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
    Mode(Mode),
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
            Self::Mode(mode) => engine.set_mode(mode),
            Self::ToggleStartup => native::set_startup_enabled(!native::startup_enabled()?),
        }
    }
}

fn menu_event(id: &str) -> Event {
    match id {
        "settings" => Event::Open,
        "exit" => Event::Exit,
        "startup" => Event::Run(Operation::ToggleStartup, None),
        "restore" => Event::Run(Operation::Restore, None),
        _ => MODES
            .iter()
            .find(|(_, key, _)| *key == id)
            .map_or(Event::Refresh, |(mode, _, _)| {
                Event::Run(Operation::Mode(*mode), None)
            }),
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
    let modes =
        MODES.map(|(mode, id, label)| (mode, CheckMenuItem::with_id(id, label, true, false, None)));
    for (_, item) in &modes {
        menu.append(item)?;
    }
    let startup = CheckMenuItem::with_id("startup", "开机自动启动", true, false, None);
    let status = MenuItem::new("正在启动…", false, None);
    menu.append_items(&[
        &startup,
        &status,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("restore", "立即恢复副屏", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("exit", "退出", true, None),
    ])?;
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(
            native::appearance::icon_id(dark),
            None,
        )?)
        .with_tooltip("fishcreen")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;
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
            for (mode, item) in &modes {
                item.set_checked(*mode == snapshot.settings.mode);
            }
            status.set_text(&snapshot.status);
            startup.set_checked(native::startup_enabled().unwrap_or(false));
        }
    })
    .detach();
    Ok(())
}
