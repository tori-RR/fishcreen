use super::*;

pub(super) const SETTINGS_VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    version: u32,
    theme_mode: ThemeMode,
    presets: Vec<Preset>,
    // The first ID is the selected screen, independent of which screens are enabled.
    screens: Vec<String>,
}

// Stable FNV-1a filename: Windows device paths contain reserved characters.
// Always validate the full device identity before using or replacing a file.
pub(super) fn screen_path(dir: &Path, id: &str) -> PathBuf {
    let hash = id.bytes().fold(0xcbf29ce484222325u64, |hash, b| {
        (hash ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x100000001b3)
    });
    dir.join("screens").join(format!("{hash:016x}.json"))
}

fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        format!(
            "配置格式错误（第 {} 行，第 {} 列），已保留原文件",
            e.line(),
            e.column()
        )
    })
}

fn read_screen(text: &str, id: &str) -> Result<ScreenSettings, String> {
    #[derive(Deserialize)]
    struct Document {
        version: u32,
        #[serde(flatten)]
        screen: ScreenSettings,
    }
    let doc: Document = decode(text)?;
    if doc.version != 1 || !doc.screen.target_stable_id.eq_ignore_ascii_case(id) {
        return Err("屏幕配置版本或设备标识不匹配，已保留原文件".into());
    }
    Ok(doc.screen)
}

pub(super) fn read(dir: &Path, text: &str, initialize: bool) -> Result<AppSettings, String> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    match decode::<Header>(text)?.version {
        1 => return migrate(dir, decode(text)?, initialize, Some(text)),
        SETTINGS_VERSION => {}
        version => return Err(format!("不支持 settings.json 版本 {version}，已保留原文件")),
    }
    let index: Index = decode(text)?;
    let mut screens = Vec::new();
    let mut seen = HashSet::new();
    for id in index.screens {
        let path = screen_path(dir, &id);
        if id.is_empty() || !seen.insert(path.clone()) {
            return Err("屏幕配置索引存在重复或无效设备".into());
        }
        let text =
            read_optional(&path)?.ok_or_else(|| format!("缺少屏幕配置：{}", path.display()))?;
        screens.push(read_screen(&text, &id)?);
    }
    let mut screens = screens.into_iter();
    let mut settings = AppSettings {
        screen: screens.next().ok_or("缺少屏幕配置索引")?,
        other_screens: screens.collect(),
        theme_mode: index.theme_mode,
        presets: index.presets,
        ..Default::default()
    };
    settings.normalize();
    Ok(settings)
}

pub(super) fn migrate(
    dir: &Path,
    mut settings: AppSettings,
    initialize: bool,
    original: Option<&str>,
) -> Result<AppSettings, String> {
    if settings.mode == Mode::Off {
        settings.enabled = false;
        settings.mode = Mode::Custom;
        settings.selected_preset = None;
    }
    settings.normalize();
    for screen in &mut settings.other_screens {
        if screen.mode == Mode::Off {
            screen.enabled = false;
            screen.mode = Mode::Custom;
            screen.selected_preset = None;
        }
    }
    if initialize {
        if let Some(text) = original {
            let backup = dir.join("settings.v1.json");
            if read_optional(&backup)?.is_none() {
                atomic_write(&backup, text.as_bytes())?;
            }
        }
        write(dir, &settings)?;
    }
    Ok(settings)
}

pub(super) fn save_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    let dir = path.parent().ok_or("无效的设置目录")?;
    if let Some(text) = read_optional(path)? {
        let index: Index = decode(&text)?;
        if index.version != SETTINGS_VERSION {
            return Err("设置版本已变化，请重新启动".into());
        }
        read(dir, &text, false)?;
    }
    let mut settings = settings.clone();
    settings.normalize();
    write(dir, &settings)
}

fn write(dir: &Path, settings: &AppSettings) -> Result<(), String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct LocalScreen<'a> {
        version: u32,
        #[serde(flatten)]
        screen: &'a ScreenSettings,
        app_whitelist: &'a [String],
    }
    let index = Index {
        version: SETTINGS_VERSION,
        theme_mode: settings.theme_mode,
        presets: settings.presets.clone(),
        screens: settings
            .screens()
            .map(|s| s.target_stable_id.clone())
            .collect(),
    };
    let mut changes = Vec::new();
    let mut seen = HashSet::new();
    for screen in settings.screens() {
        let id = &screen.target_stable_id;
        let path = screen_path(dir, id);
        if id.is_empty() || !seen.insert(path.clone()) {
            return Err("屏幕标识冲突".into());
        }
        let old = read_optional(&path)?;
        if let Some(text) = &old {
            if read_screen(text, id)? == *screen {
                continue;
            }
        }
        let json = serde_json::to_string_pretty(&LocalScreen {
            version: 1,
            screen,
            app_whitelist: &screen.app_whitelist,
        })
        .map_err(|e| e.to_string())?;
        changes.push((path, old, json));
    }
    let index_path = dir.join(SETTINGS_FILE);
    let json = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
    let current = read_optional(&index_path)?;
    if current.as_ref() != Some(&json) {
        changes.push((index_path, current, json));
    }
    // Publish the index last. New unreferenced files are harmless on retry.
    for (i, (path, _, text)) in changes.iter().enumerate() {
        if let Err(error) = atomic_write(path, text.as_bytes()) {
            let mut details = error;
            for (path, previous, _) in changes[..i].iter().rev() {
                if let Some(previous) = previous {
                    if let Err(e) = atomic_write(path, previous.as_bytes()) {
                        details.push_str(&format!("；回滚失败：{e}"));
                    }
                }
            }
            return Err(details);
        }
    }
    Ok(())
}
