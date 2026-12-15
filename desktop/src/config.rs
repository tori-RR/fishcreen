use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Daily,
    Movie,
    Custom,
    Off,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum BlackoutStyle {
    #[default]
    Fade,
    Blinds,
    // Read legacy settings and preset JSON. Profile::normalize folds these into Blinds.
    PerspectiveBlinds,
    VintageBlinds,
    Instant,
}

pub const MIN_SLATS: u32 = 10;
pub const MAX_SLATS: u32 = 50;
pub const MIN_CLOSE_MS: u32 = 500;
pub const MAX_CLOSE_MS: u32 = 10_000;
pub const MAX_BLACKOUT_LEAVE_DELAY_MS: u32 = 10_000;

impl BlackoutStyle {
    pub fn has_slats(self) -> bool {
        matches!(
            self,
            Self::Blinds | Self::PerspectiveBlinds | Self::VintageBlinds
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub leave_delay_milliseconds: u32,
    pub idle_blackout_milliseconds: u32,
    pub blackout_on_leave: bool,
    pub blackout_leave_delay_milliseconds: u32,
    pub blackout_recovery_milliseconds: u32,
    pub brightness_recovery_milliseconds: u32,
    pub brightness_recovery_frames: u32,
    pub brightness_fade_duration_milliseconds: u32,
    pub brightness_fade_enabled: bool,
    pub blackout_style: BlackoutStyle,
    pub slat_count: u32,
    pub slat_perspective: bool,
    pub slat_brightness: u32,
    pub slat_close_milliseconds: u32,
    pub brightness_fade_frames: u32,
    pub brightness_fade_exponent: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Self::daily()
    }
}

impl Profile {
    pub fn daily() -> Self {
        Self {
            leave_delay_milliseconds: 1500,
            idle_blackout_milliseconds: 30_000,
            blackout_on_leave: false,
            blackout_leave_delay_milliseconds: 0,
            blackout_recovery_milliseconds: 500,
            brightness_recovery_milliseconds: 500,
            brightness_recovery_frames: 5,
            brightness_fade_duration_milliseconds: 300,
            brightness_fade_enabled: true,
            blackout_style: BlackoutStyle::Fade,
            slat_count: 16,
            slat_perspective: false,
            slat_brightness: 0,
            slat_close_milliseconds: 3000,
            brightness_fade_frames: 30,
            brightness_fade_exponent: 2.4,
        }
    }

    pub fn movie() -> Self {
        Self {
            blackout_style: BlackoutStyle::Instant,
            ..Self::daily()
        }
    }

    pub fn normalize(&mut self) {
        self.leave_delay_milliseconds = self.leave_delay_milliseconds.clamp(500, 10_000);
        self.idle_blackout_milliseconds = self.idle_blackout_milliseconds.clamp(1000, 300_000);
        self.blackout_leave_delay_milliseconds = self
            .blackout_leave_delay_milliseconds
            .min(MAX_BLACKOUT_LEAVE_DELAY_MS);
        self.blackout_recovery_milliseconds = self.blackout_recovery_milliseconds.clamp(100, 5000);
        if matches!(
            self.blackout_style,
            BlackoutStyle::PerspectiveBlinds | BlackoutStyle::VintageBlinds
        ) {
            self.slat_perspective = true;
            self.slat_brightness = if self.blackout_style == BlackoutStyle::VintageBlinds {
                100
            } else {
                0
            };
            self.blackout_style = BlackoutStyle::Blinds;
        }
        self.slat_brightness = self.slat_brightness.min(100);
        self.slat_close_milliseconds = self
            .slat_close_milliseconds
            .clamp(MIN_CLOSE_MS, MAX_CLOSE_MS);
        self.slat_count = self.slat_count.clamp(MIN_SLATS, MAX_SLATS);
        self.brightness_recovery_milliseconds = self.brightness_recovery_milliseconds.min(1000);
        self.brightness_recovery_frames = self.brightness_recovery_frames.clamp(1, 30);
        self.brightness_fade_duration_milliseconds =
            self.brightness_fade_duration_milliseconds.min(3000);
        self.brightness_fade_frames = self.brightness_fade_frames.clamp(5, 60);
        self.brightness_fade_exponent = if self.brightness_fade_exponent.is_finite() {
            self.brightness_fade_exponent.clamp(1.0, 4.0)
        } else {
            Self::daily().brightness_fade_exponent
        };
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Preset {
    pub id: u64,
    pub name: String,
    pub mode: Mode,
    pub profile: Profile,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub target_stable_id: String,
    pub additional_targets: Vec<String>,
    pub mode: Mode,
    pub presets: Vec<Preset>,
    pub selected_preset: Option<u64>,
    pub theme_mode: ThemeMode,
    pub hardware_dimming_enabled: bool,
    pub show_active_window: bool,
    pub show_whitelisted_apps: bool,
    // Keep local executable paths in settings.txt, out of exported diagnostics.
    #[serde(skip_serializing)]
    pub app_whitelist: Vec<String>,
    pub custom_profile: Profile,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            target_stable_id: "DELA0E7".into(),
            additional_targets: Vec::new(),
            mode: Mode::Daily,
            presets: Vec::new(),
            selected_preset: None,
            theme_mode: ThemeMode::Dark,
            hardware_dimming_enabled: true,
            show_active_window: false,
            show_whitelisted_apps: false,
            app_whitelist: Vec::new(),
            custom_profile: Profile::daily(),
        }
    }
}

impl AppSettings {
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.target_stable_id.as_str())
            .chain(self.additional_targets.iter().map(String::as_str))
    }

    pub fn set_targets(&mut self, targets: &[String]) {
        if let Some((first, rest)) = targets.split_first() {
            self.target_stable_id.clone_from(first);
            self.additional_targets = rest.to_vec();
        }
    }

    pub fn normalize(&mut self) {
        self.target_stable_id = self.target_stable_id.trim().to_owned();
        let mut ids = HashSet::from([self.target_stable_id.to_ascii_lowercase()]);
        self.additional_targets.retain_mut(|id| {
            *id = id.trim().to_owned();
            !id.is_empty() && ids.insert(id.to_ascii_lowercase())
        });
        let mut seen = HashSet::new();
        self.app_whitelist
            .retain(|path| Path::new(path).is_absolute() && seen.insert(path.to_lowercase()));
        self.custom_profile.normalize();
        let mut ids = std::collections::HashSet::new();
        self.presets.retain_mut(|preset| {
            preset.profile.normalize();
            preset.name = preset.name.trim().to_owned();
            !preset.name.is_empty() && ids.insert(preset.id)
        });
        if self.active_preset().is_none() {
            self.selected_preset = None;
        }
    }

    pub fn active_preset(&self) -> Option<&Preset> {
        let id = self.selected_preset?;
        self.presets
            .iter()
            .find(|p| p.id == id && p.mode == self.mode)
    }

    pub fn replace_presets(&mut self, presets: Vec<Preset>) {
        if let Some(active) = self.active_preset() {
            if !presets.iter().any(|p| p.id == active.id) {
                // Removing a saved name must not change the running behavior.
                if self.mode == Mode::Custom {
                    self.custom_profile = active.profile.clone();
                }
                self.selected_preset = None;
            }
        }
        self.presets = presets;
    }

    pub fn get_effective_profile(&self) -> Profile {
        match self.mode {
            Mode::Movie => Profile::movie(),
            Mode::Custom => self
                .active_preset()
                .map_or(&self.custom_profile, |p| &p.profile)
                .clone(),
            Mode::Daily | Mode::Off => Profile::daily(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    local_data_dir().join("fishcreen")
}

pub(crate) fn legacy_data_dir() -> PathBuf {
    local_data_dir().join("SecondScreenDimmer")
}

fn local_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData/Local")))
        .unwrap_or_else(std::env::temp_dir)
}

pub fn load() -> Result<AppSettings, String> {
    let primary = data_dir().join("settings.txt");
    let legacy = legacy_data_dir().join("settings.txt");
    let path = if primary.exists() { primary } else { legacy };
    match fs::read_to_string(&path) {
        Ok(text) => Ok(parse_settings(&text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AppSettings::default()),
        Err(e) => Err(format!("读取设置失败（{}）：{e}", path.display())),
    }
}

fn parse_settings(text: &str) -> AppSettings {
    let mut settings = AppSettings::default();
    let text = text.trim_start_matches('\u{feff}').trim();
    if !text.contains('=') {
        if let Some(mode) = parse_mode(text) {
            settings.mode = mode;
        }
        return settings;
    }
    let values: HashMap<String, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim()))
        .collect();
    let get = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| values.get(&k.to_ascii_lowercase()).copied())
    };
    if let Some(value) = get(&["TargetStableId"]) {
        settings.target_stable_id = value.to_owned();
    }
    if let Some(value) = get(&["AdditionalTargets"]) {
        settings.additional_targets = serde_json::from_str(value).unwrap_or_default();
    }
    if let Some(mode) = get(&["Mode"]).and_then(parse_mode) {
        settings.mode = mode;
    }
    if let Some(value) = get(&["Presets"]) {
        settings.presets = serde_json::from_str(value).unwrap_or_default();
    }
    settings.selected_preset = get(&["SelectedPreset"]).and_then(|value| value.parse().ok());
    if let Some(theme) = get(&["ThemeMode"]) {
        settings.theme_mode = match theme.to_ascii_lowercase().as_str() {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        };
    }
    if let Some(value) = get(&["HardwareDimmingEnabled"]).and_then(parse_bool) {
        settings.hardware_dimming_enabled = value;
    }
    if let Some(value) = get(&["ShowActiveWindow"]).and_then(parse_bool) {
        settings.show_active_window = value;
    }
    settings.show_whitelisted_apps = get(&["ShowWhitelistedApps"])
        .and_then(parse_bool)
        .unwrap_or(false);
    settings.app_whitelist = get(&["AppWhitelist"])
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default();
    let p = &mut settings.custom_profile;
    macro_rules! number {
        ($field:ident, $($key:literal),+) => {
            if let Some(value) = get(&[$($key),+]).and_then(|v| v.parse::<i64>().ok()) {
                p.$field = value.clamp(0, u32::MAX as i64) as u32;
            }
        };
    }
    number!(
        leave_delay_milliseconds,
        "CustomLeaveDelayMilliseconds",
        "LeaveDelayMilliseconds"
    );
    number!(
        idle_blackout_milliseconds,
        "CustomIdleBlackoutMilliseconds",
        "IdleBlackoutMilliseconds"
    );
    if let Some(value) = get(&["CustomBlackoutOnLeave"]).and_then(parse_bool) {
        p.blackout_on_leave = value;
    }
    number!(
        blackout_leave_delay_milliseconds,
        "CustomBlackoutLeaveDelayMilliseconds"
    );
    number!(
        blackout_recovery_milliseconds,
        "CustomBlackoutRecoveryMilliseconds"
    );
    number!(slat_count, "CustomSlatCount");
    number!(slat_brightness, "CustomSlatBrightness");
    number!(slat_close_milliseconds, "CustomSlatCloseMilliseconds");
    if let Some(perspective) = get(&["CustomSlatPerspective"]).and_then(parse_bool) {
        p.slat_perspective = perspective;
    }
    number!(
        brightness_recovery_milliseconds,
        "CustomBrightnessRecoveryMilliseconds"
    );
    number!(
        brightness_recovery_frames,
        "CustomBrightnessRecoveryFrames",
        "CustomBrightnessRecoverySteps"
    );
    number!(
        brightness_fade_duration_milliseconds,
        "CustomBrightnessFadeDurationMilliseconds"
    );
    number!(
        brightness_fade_frames,
        "CustomBrightnessFadeFrames",
        "CustomBrightnessFadeSteps"
    );
    if let Some(value) =
        get(&["CustomBrightnessFadeEnabled", "BrightnessFadeEnabled"]).and_then(parse_bool)
    {
        p.brightness_fade_enabled = value;
    }
    p.blackout_style = match get(&["CustomBlackoutStyle"])
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("blinds") => BlackoutStyle::Blinds,
        Some("perspectiveblinds") => BlackoutStyle::PerspectiveBlinds,
        Some("vintageblinds") => BlackoutStyle::VintageBlinds,
        Some("instant") => BlackoutStyle::Instant,
        Some("fade") => BlackoutStyle::Fade,
        _ => {
            match get(&["CustomBlackoutFadeEnabled", "BlackoutFadeEnabled"]).and_then(parse_bool) {
                Some(false) => BlackoutStyle::Instant,
                _ => BlackoutStyle::Fade,
            }
        }
    };
    if let Some(value) = get(&["CustomBrightnessFadeExponent"]).and_then(|v| v.parse().ok()) {
        p.brightness_fade_exponent = value;
    }
    settings.normalize();
    settings
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn parse_mode(value: &str) -> Option<Mode> {
    match value.to_ascii_lowercase().as_str() {
        "daily" => Some(Mode::Daily),
        "movie" => Some(Mode::Movie),
        "custom" => Some(Mode::Custom),
        "off" => Some(Mode::Off),
        _ => None,
    }
}

pub fn save(settings: &AppSettings) -> Result<(), String> {
    let mut settings = settings.clone();
    settings.normalize();
    let directory = data_dir();
    fs::create_dir_all(&directory).map_err(|e| format!("创建设置目录失败：{e}"))?;
    let path = directory.join("settings.txt");
    let backup = directory.join("settings.before-gpui.txt");
    if path.exists() && !backup.exists() {
        fs::copy(&path, &backup).map_err(|e| format!("备份原版设置失败：{e}"))?;
    }
    atomic_write(&path, settings_text(&settings).as_bytes())
}

fn settings_text(settings: &AppSettings) -> String {
    let p = &settings.custom_profile;
    format!(
        concat!(
            "TargetStableId={}\r\nAdditionalTargets={}\r\nMode={:?}\r\nThemeMode={:?}\r\n",
            "Presets={}\r\nSelectedPreset={}\r\n",
            "HardwareDimmingEnabled={}\r\nShowActiveWindow={}\r\n",
            "ShowWhitelistedApps={}\r\nAppWhitelist={}\r\n",
            "CustomLeaveDelayMilliseconds={}\r\nCustomIdleBlackoutMilliseconds={}\r\n",
            "CustomBlackoutOnLeave={}\r\n",
            "CustomBlackoutLeaveDelayMilliseconds={}\r\n",
            "CustomBlackoutRecoveryMilliseconds={}\r\nCustomBrightnessRecoveryMilliseconds={}\r\n",
            "CustomBrightnessRecoveryFrames={}\r\nCustomBrightnessFadeDurationMilliseconds={}\r\n",
            "CustomBrightnessFadeEnabled={}\r\nCustomBlackoutFadeEnabled={}\r\n",
            "CustomBlackoutStyle={:?}\r\nCustomSlatCount={}\r\n",
            "CustomSlatPerspective={}\r\nCustomSlatBrightness={}\r\nCustomSlatCloseMilliseconds={}\r\n",
            "CustomBrightnessFadeFrames={}\r\nCustomBrightnessFadeExponent={:.1}\r\n"
        ),
        settings.target_stable_id,
        serde_json::to_string(&settings.additional_targets).expect("screen IDs are serializable"),
        settings.mode,
        settings.theme_mode,
        serde_json::to_string(&settings.presets).expect("presets are serializable"),
        settings
            .selected_preset
            .map(|id| id.to_string())
            .unwrap_or_default(),
        settings.hardware_dimming_enabled,
        settings.show_active_window,
        settings.show_whitelisted_apps,
        serde_json::to_string(&settings.app_whitelist).expect("string list is JSON serializable"),
        p.leave_delay_milliseconds,
        p.idle_blackout_milliseconds,
        p.blackout_on_leave,
        p.blackout_leave_delay_milliseconds,
        p.blackout_recovery_milliseconds,
        p.brightness_recovery_milliseconds,
        p.brightness_recovery_frames,
        p.brightness_fade_duration_milliseconds,
        p.brightness_fade_enabled,
        p.blackout_style != BlackoutStyle::Instant,
        p.blackout_style,
        p.slat_count,
        p.slat_perspective,
        p.slat_brightness,
        p.slat_close_milliseconds,
        p.brightness_fade_frames,
        p.brightness_fade_exponent,
    )
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败：{e}"))?;
    }
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file =
            fs::File::create(&temporary).map_err(|e| format!("创建临时文件失败：{e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时文件失败：{e}"))?;
        file.sync_all().map_err(|e| format!("保存数据失败：{e}"))?;
        drop(file);
        replace_file(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 1 | 8) } == 0 {
        Err(format!(
            "替换数据文件失败：{}",
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    fs::rename(source, destination).map_err(|e| format!("替换数据文件失败：{e}"))
}

pub fn log(message: &str) {
    crate::app_log::write(
        &data_dir(),
        crate::app_log::Level::Info,
        message,
        &chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    );
}

pub fn log_error(message: &str) {
    crate::app_log::write(
        &data_dir(),
        crate::app_log::Level::Error,
        message,
        &chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_round_trip_rename_and_delete_preserve_running_profile() {
        let mut settings = AppSettings {
            mode: Mode::Custom,
            selected_preset: Some(4),
            presets: vec![Preset {
                id: 4,
                name: "阅读 = 夜间".into(),
                mode: Mode::Custom,
                profile: Profile {
                    slat_count: 31,
                    ..Profile::daily()
                },
            }],
            ..AppSettings::default()
        };
        assert_eq!(parse_settings(&settings_text(&settings)), settings);
        let mut renamed = settings.presets.clone();
        renamed[0].name = "工作".into();
        settings.replace_presets(renamed);
        assert_eq!(settings.active_preset().unwrap().name, "工作");
        assert_eq!(settings.get_effective_profile().slat_count, 31);
        assert_ne!(settings.custom_profile.slat_count, 31);
        settings.replace_presets(vec![]);
        assert_eq!(settings.selected_preset, None);
        assert_eq!(settings.get_effective_profile().slat_count, 31);
        assert_eq!(parse_settings(&settings_text(&settings)), settings);
    }

    #[test]
    fn leave_blackout_is_opt_in_and_one_second_survives_settings_and_presets() {
        let old = parse_settings("Mode=Custom\nCustomIdleBlackoutMilliseconds=5000\n");
        assert!(!old.custom_profile.blackout_on_leave);
        assert_eq!(old.custom_profile.idle_blackout_milliseconds, 5000);
        let mut settings = parse_settings(
            "Mode=Custom\nCustomIdleBlackoutMilliseconds=250\nCustomBlackoutOnLeave=True\n",
        );
        assert_eq!(settings.custom_profile.idle_blackout_milliseconds, 1000);
        assert!(settings.custom_profile.blackout_on_leave);
        assert_eq!(settings.custom_profile.blackout_leave_delay_milliseconds, 0);
        settings.custom_profile.blackout_leave_delay_milliseconds = 2300;
        settings.presets.push(Preset {
            id: 1,
            name: "离屏".into(),
            mode: Mode::Custom,
            profile: settings.custom_profile.clone(),
        });
        settings.selected_preset = Some(1);
        assert_eq!(parse_settings(&settings_text(&settings)), settings);
        for (input, expected) in [(-1, 0), (10_001, 10_000)] {
            let parsed = parse_settings(&format!("CustomBlackoutLeaveDelayMilliseconds={input}\n"));
            assert_eq!(
                parsed.custom_profile.blackout_leave_delay_milliseconds,
                expected
            );
        }
    }

    #[test]
    fn old_blinds_keep_sixteen_slats_and_custom_counts_round_trip() {
        let old = "Mode=Custom\nCustomBlackoutStyle=Blinds\n";
        assert_eq!(parse_settings(old).get_effective_profile().slat_count, 16);
        for (value, expected) in [("-1", 10), ("31", 31), ("51", 50), ("bad", 16)] {
            let settings = parse_settings(&format!("{old}CustomSlatCount={value}"));
            assert_eq!(settings.get_effective_profile().slat_count, expected);
            assert_eq!(parse_settings(&settings_text(&settings)), settings);
        }
    }

    #[test]
    fn legacy_blinds_and_saved_presets_migrate_without_losing_their_appearance() {
        for (old, perspective, brightness) in [
            ("Blinds", false, 0),
            ("PerspectiveBlinds", true, 0),
            ("VintageBlinds", true, 100),
        ] {
            let preset = serde_json::json!([{"id":1,"name":"night","mode":"Custom",
                "profile":{"blackoutStyle":old,"slatCount":30}}]);
            let mut settings = parse_settings(&format!(
                "Mode=Custom\nCustomBlackoutStyle={old}\nCustomSlatCount=30\nPresets={preset}\nSelectedPreset=1"
            ));
            assert_eq!(settings.presets.len(), 1);
            assert_eq!(settings.get_effective_profile(), settings.custom_profile);
            let p = &mut settings.custom_profile;
            assert_eq!(p.blackout_style, BlackoutStyle::Blinds);
            assert_eq!(
                (p.slat_perspective, p.slat_brightness),
                (perspective, brightness)
            );
            assert_eq!((p.slat_count, p.slat_close_milliseconds), (30, 3000));
            p.slat_brightness = 37;
            p.slat_close_milliseconds = 6400;
            assert_eq!(parse_settings(&settings_text(&settings)), settings);
        }
    }

    #[test]
    fn blackout_style_migrates_the_switch_and_round_trips_all_choices() {
        use BlackoutStyle::*;
        for (text, style) in [
            ("", Fade),
            ("BlackoutFadeEnabled=True", Fade),
            ("CustomBlackoutFadeEnabled=False", Instant),
            (
                "CustomBlackoutStyle=unknown\nBlackoutFadeEnabled=False",
                Instant,
            ),
            (
                "CustomBlackoutStyle=bLiNdS\nCustomBlackoutFadeEnabled=False",
                Blinds,
            ),
        ] {
            let settings = parse_settings(text);
            assert_eq!(settings.custom_profile.blackout_style, style);
            let saved = settings_text(&settings);
            assert!(saved.contains(&format!(
                "CustomBlackoutFadeEnabled={}\r\n",
                style != Instant
            )));
            assert_eq!(parse_settings(&saved), settings);
        }
    }

    #[test]
    fn ipc_profile_rejects_fractional_integer_fields_before_normalization() {
        for key in [
            "leaveDelayMilliseconds",
            "idleBlackoutMilliseconds",
            "blackoutRecoveryMilliseconds",
            "brightnessRecoveryMilliseconds",
            "brightnessRecoveryFrames",
            "brightnessFadeDurationMilliseconds",
            "brightnessFadeFrames",
        ] {
            let mut payload = serde_json::to_value(Profile::daily()).unwrap();
            payload[key] = serde_json::json!(5.5);
            assert!(serde_json::from_value::<Profile>(payload).is_err(), "{key}");
        }
        let payload = serde_json::json!({
            "brightnessFadeFrames": 6,
            "brightnessFadeDurationMilliseconds": 300,
            "brightnessFadeExponent": 2.4,
        });
        let parsed: Profile = serde_json::from_value(payload).unwrap();
        assert_eq!(parsed.brightness_fade_frames, 6);
        assert_eq!(parsed.brightness_fade_duration_milliseconds, 300);
        assert_eq!(parsed.brightness_fade_exponent, 2.4);
    }

    #[test]
    fn legacy_steps_migrate_and_frames_take_precedence() {
        let settings = parse_settings(concat!(
            "\u{feff}Mode=Custom\r\nThemeMode=Dark\r\nTargetStableId=DELA0E7\r\n",
            "CustomBrightnessFadeSteps=15\r\nCustomBrightnessFadeFrames=42\r\n",
            "CustomBrightnessRecoverySteps=9\r\nCustomBrightnessRecoveryMilliseconds=0\r\n"
        ));
        assert_eq!(settings.mode, Mode::Custom);
        assert_eq!(settings.theme_mode, ThemeMode::Dark);
        assert_eq!(settings.custom_profile.brightness_fade_frames, 42);
        assert_eq!(settings.custom_profile.brightness_recovery_frames, 9);
        assert_eq!(settings.custom_profile.brightness_recovery_milliseconds, 0);
        assert_eq!(parse_settings(&settings_text(&settings)), settings);
    }

    #[test]
    fn custom_changes_do_not_modify_fixed_presets() {
        let mut settings = AppSettings::default();
        settings
            .custom_profile
            .brightness_fade_duration_milliseconds = 2500;
        settings.custom_profile.brightness_fade_frames = 60;
        assert_eq!(settings.get_effective_profile(), Profile::daily());
        settings.mode = Mode::Movie;
        assert_eq!(settings.get_effective_profile(), Profile::movie());
        settings.mode = Mode::Custom;
        assert_eq!(
            settings
                .get_effective_profile()
                .brightness_fade_duration_milliseconds,
            2500
        );
    }

    #[test]
    fn invalid_legacy_values_are_bounded_without_erasing_target() {
        let settings = parse_settings(concat!(
            "TargetStableId=MISSING\nCustomLeaveDelayMilliseconds=-10\n",
            "CustomBrightnessFadeDurationMilliseconds=99999\n",
            "CustomBrightnessRecoveryFrames=99999\nCustomBrightnessFadeExponent=NaN\n"
        ));
        assert_eq!(settings.target_stable_id, "MISSING");
        assert_eq!(settings.custom_profile.leave_delay_milliseconds, 500);
        assert_eq!(
            settings
                .custom_profile
                .brightness_fade_duration_milliseconds,
            3000
        );
        assert_eq!(settings.custom_profile.brightness_recovery_frames, 30);
        assert_eq!(settings.custom_profile.brightness_fade_exponent, 2.4);
    }

    #[test]
    fn one_line_legacy_mode_and_missing_new_fields_keep_defaults() {
        assert_eq!(parse_settings("movie\r\n").mode, Mode::Movie);
        assert_eq!(
            parse_settings("Mode=Custom\n").custom_profile,
            Profile::daily()
        );
    }

    #[test]
    fn multiple_screens_preserve_legacy_selection_order_and_unique_ids() {
        let mut settings = parse_settings("TargetStableId=panelA\n");
        assert_eq!(settings.targets().collect::<Vec<_>>(), ["panelA"]);
        settings.additional_targets = [" panelB ", "panela", "", "PANELB", "panelC", "panelD"]
            .map(str::to_owned)
            .to_vec();
        let saved = parse_settings(&settings_text(&settings));
        assert_eq!(
            saved.targets().collect::<Vec<_>>(),
            ["panelA", "panelB", "panelC", "panelD"]
        );
        assert_eq!(parse_settings(&settings_text(&saved)), saved);
    }

    #[test]
    fn hardware_dimming_defaults_on_and_stays_off_across_modes() {
        for text in [
            "",
            "movie\r\n",
            "Mode=Custom\nHardwareDimmingEnabled=invalid",
        ] {
            assert!(parse_settings(text).hardware_dimming_enabled);
        }
        assert!(
            serde_json::from_str::<AppSettings>("{}")
                .unwrap()
                .hardware_dimming_enabled
        );
        let mut settings = parse_settings("HardwareDimmingEnabled=False\n");
        assert!(!settings.hardware_dimming_enabled);
        settings.custom_profile.brightness_fade_frames = 41;
        for mode in [Mode::Movie, Mode::Off, Mode::Custom, Mode::Daily] {
            settings.mode = mode;
            assert_eq!(parse_settings(&settings_text(&settings)), settings);
        }
    }

    #[test]
    fn missing_active_window_setting_keeps_full_coverage() {
        assert!(!AppSettings::default().show_active_window);
        for text in [
            "",
            "Movie\r\n",
            "Mode=Custom\n",
            "ShowActiveWindow=invalid\n",
        ] {
            assert!(!parse_settings(text).show_active_window);
        }
        let settings: AppSettings = serde_json::from_str(
            r#"{"mode":"Custom","customProfile":{"brightnessFadeFrames":41}}"#,
        )
        .unwrap();
        assert!(!settings.show_active_window);
        assert_eq!(settings.custom_profile.brightness_fade_frames, 41);
    }

    #[test]
    fn active_window_setting_parses_and_roundtrips_without_losing_custom_values() {
        let settings = parse_settings(concat!(
            "Mode=Custom\nShowActiveWindow=True\nTargetStableId=TEST-MONITOR\n",
            "CustomLeaveDelayMilliseconds=2200\nCustomBrightnessFadeFrames=45\n",
            "CustomBrightnessRecoveryMilliseconds=800\nCustomBlackoutFadeEnabled=False\n"
        ));
        assert!(settings.show_active_window);
        assert_eq!(settings.target_stable_id, "TEST-MONITOR");
        assert_eq!(settings.custom_profile.leave_delay_milliseconds, 2200);
        assert_eq!(settings.custom_profile.brightness_fade_frames, 45);
        assert_eq!(
            settings.custom_profile.brightness_recovery_milliseconds,
            800
        );
        assert_eq!(
            settings.custom_profile.blackout_style,
            BlackoutStyle::Instant
        );
        let persisted = settings_text(&settings);
        assert!(persisted.contains("ShowActiveWindow=true\r\n"));
        assert_eq!(parse_settings(&persisted), settings);
        assert!(!parse_settings("ShowActiveWindow=FALSE\n").show_active_window);

        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["showActiveWindow"], true);
        assert!(json["customProfile"].get("showActiveWindow").is_none());
    }

    #[test]
    fn whitelist_is_global_and_survives_disabling_and_legacy_settings() {
        let mut settings = parse_settings("ShowActiveWindow=true\nAppWhitelist=bad");
        assert!(settings.show_active_window);
        assert!(!settings.show_whitelisted_apps);
        assert!(settings.app_whitelist.is_empty());
        settings.app_whitelist = [
            r"C:\工具,=1\播放器.exe",
            r"c:\工具,=1\播放器.EXE",
            "player.exe",
            r"D:\播放器.exe",
        ]
        .map(String::from)
        .to_vec();
        settings.normalize();
        assert_eq!(
            settings.app_whitelist,
            [r"C:\工具,=1\播放器.exe", r"D:\播放器.exe"]
        );
        for enabled in [true, false] {
            settings.show_whitelisted_apps = enabled;
            assert_eq!(parse_settings(&settings_text(&settings)), settings);
            assert!(serde_json::to_value(&settings)
                .unwrap()
                .get("appWhitelist")
                .is_none());
        }
    }

    #[test]
    fn active_window_setting_is_global_and_does_not_change_presets() {
        let mut settings = AppSettings {
            show_active_window: true,
            ..AppSettings::default()
        };
        for (mode, expected) in [
            (Mode::Daily, Profile::daily()),
            (Mode::Movie, Profile::movie()),
            (Mode::Off, Profile::daily()),
        ] {
            settings.mode = mode;
            assert!(settings.show_active_window);
            assert_eq!(settings.get_effective_profile(), expected);
            assert_eq!(parse_settings(&settings_text(&settings)), settings);
        }
    }
}
