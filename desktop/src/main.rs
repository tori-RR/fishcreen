#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_log;
mod brightness_transition;
mod config;
mod engine;
mod native;
mod overlay_animation;
mod settings;
mod tray;

use config::AppSettings;
use engine::Engine;
use gpui_kit::QuitMode;

// The default GPUI Kit bundle contains the component icons only.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [Crosshair, Cpu, PencilLine, Save, SaveCheck, Check, X]
);
struct AppAssets;
impl gpui_kit::AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        let mut icons = gpui_kit::assets::Assets.list(path)?;
        icons.extend(ExtraIcons.list(path)?);
        Ok(icons)
    }
}

fn main() {
    native::set_dpi_awareness();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|v| v == "--preview") {
        gpui_kit::application().with_assets(AppAssets).run(|cx| {
            gpui_kit::init(cx);
            settings::bind_keys(cx);
            settings::preview(cx);
        });
        return;
    }
    if args.iter().any(|v| v == "--diagnose") {
        let diagnostics = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "shell": "GPUI",
            "settings": config::diagnostic_settings(),
            "monitors": native::enumerate_monitors(),
            "startupEnabled": native::startup_enabled()
        });
        let path = config::data_dir().join("diagnostics.json");
        let _ = std::fs::create_dir_all(config::data_dir());
        let _ = std::fs::write(
            path,
            serde_json::to_string_pretty(&diagnostics).unwrap_or_default(),
        );
        return;
    }
    let _instance = match native::SingleInstanceGuard::acquire() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(e) => {
            config::log_error(&e);
            return;
        }
    };
    let mut settings = match config::load() {
        Ok(value) => value,
        Err(e) => {
            config::log_error(&e);
            return;
        }
    };
    if args.iter().any(|v| v == "--paused") {
        settings.enabled = false;
        for screen in &mut settings.other_screens {
            screen.enabled = false;
        }
    }
    let engine = match Engine::new(settings) {
        Ok(engine) => engine,
        Err(e) => {
            config::log_error(&e);
            return;
        }
    };
    let recovery_engine = engine.clone();

    std::panic::set_hook(Box::new(move |info| {
        config::log_error(&format!("Rust panic: {info}"));
        let _ = recovery_engine.force_restore();
    }));
    let should_show = args.iter().any(|v| v == "--settings");
    let service = engine.clone();
    gpui_kit::application()
        .with_assets(AppAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            settings::bind_keys(cx);
            if let Err(e) = tray::start(service, should_show, cx) {
                config::log_error(&format!("托盘启动失败：{e}"));
                cx.quit();
            }
        });
    engine.shutdown();
}

fn apply_settings(
    engine: &Engine,
    settings: AppSettings,
    startup: Option<bool>,
) -> Result<(), String> {
    let change = update_startup_preference(
        startup,
        native::startup_enabled,
        native::set_startup_enabled,
    )?;
    if let Err(error) = engine.apply_settings(settings) {
        if let Some((old, desired)) = change {
            if native::startup_enabled().ok() == Some(desired) {
                if let Err(e) = native::set_startup_enabled(old) {
                    return Err(format!("{error}。开机启动回滚失败：{e}"));
                }
            }
        }
        return Err(error);
    }
    Ok(())
}
fn update_startup_preference(
    requested: Option<bool>,
    read: impl FnOnce() -> Result<bool, String>,
    write: impl FnOnce(bool) -> Result<(), String>,
) -> Result<Option<(bool, bool)>, String> {
    let Some(desired) = requested else {
        return Ok(None);
    };
    let old = read()?;
    if old == desired {
        return Ok(None);
    }
    write(desired)?;
    Ok(Some((old, desired)))
}

#[cfg(test)]
mod command_tests {
    use super::*;

    #[test]
    fn picker_refresh_and_cpu_icons_are_bundled() {
        use gpui_kit::{assets::IconName, AssetSource};
        for icon in [IconName::Crosshair, IconName::RotateCw, IconName::Cpu] {
            let data = AppAssets.load(&icon.path()).unwrap().unwrap();
            assert!(!data.is_empty());
        }
    }

    #[test]
    fn preset_button_icons_are_in_the_application_bundle() {
        use gpui_kit::{assets::IconName, AssetSource};
        for icon in [IconName::PencilLine, IconName::Save, IconName::SaveCheck] {
            let path = icon.path();
            assert!(
                super::AppAssets
                    .load(&path)
                    .unwrap()
                    .is_some_and(|svg| !svg.is_empty()),
                "{path}"
            );
        }
    }

    #[test]
    fn untouched_startup_preference_never_reads_or_writes_the_registry() {
        let result = update_startup_preference(
            None,
            || panic!("untouched field must not be read"),
            |_| panic!("untouched field must not be written"),
        );
        assert_eq!(result, Ok(None));
    }

    #[test]
    fn unchanged_explicit_startup_preference_does_not_write() {
        assert_eq!(
            update_startup_preference(Some(true), || Ok(true), |_| panic!("no change")),
            Ok(None)
        );
    }

    #[test]
    fn explicitly_edited_startup_preference_writes_the_requested_value() {
        let mut actual = None;
        let result = update_startup_preference(
            Some(false),
            || Ok(true),
            |value| {
                actual = Some(value);
                Ok(())
            },
        );
        assert_eq!(actual, Some(false));
        assert_eq!(result, Ok(Some((true, false))));
    }

    #[test]
    fn startup_failure_is_returned_before_settings_are_applied() {
        assert_eq!(
            update_startup_preference(Some(true), || Ok(false), |_| Err("denied".into())),
            Err("denied".into())
        );
    }
}
