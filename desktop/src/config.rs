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
pub const MAX_SLAT_ANGLE: u32 = 40;
pub const MAX_SLATS: u32 = 50;
pub const MIN_CLOSE_MS: u32 = 500;
pub const DEFAULT_BLACKOUT_FADE_MS: u32 = 5_000;
pub const MAX_BLACKOUT_FADE_MS: u32 = 10_000;
pub const MAX_CLOSE_MS: u32 = 10_000;
pub const MAX_BLACKOUT_LEAVE_DELAY_MS: u32 = 180_000;

impl BlackoutStyle {
    pub fn has_slats(self) -> bool {
        matches!(
            self,
            Self::Blinds | Self::PerspectiveBlinds | Self::VintageBlinds
        )
    }
}

// Both saved profiles and the appearance shared by built-in modes used a
// boolean before the perspective dial. Keep their two endpoints exact.
fn read_perspective<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Perspective {
        Legacy(bool),
        Degrees(u32),
    }
    Ok(match Perspective::deserialize(deserializer)? {
        Perspective::Legacy(on) => u32::from(on) * MAX_SLAT_ANGLE,
        Perspective::Degrees(value) => value.min(MAX_SLAT_ANGLE),
    })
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
    pub blackout_fade_milliseconds: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_blackout_fade_milliseconds: Option<u32>,
    pub slat_count: u32,
    #[serde(
        rename = "slatPerspectiveDegrees",
        alias = "slatPerspective",
        deserialize_with = "read_perspective"
    )]
    pub slat_perspective: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_slat_perspective_degrees: Option<u32>,
    pub slat_brightness: u32,
    pub slat_target_brightness: u32,
    pub slat_close_milliseconds: u32,
    pub brightness_fade_frames: u32,
    pub brightness_fade_exponent: f64,
}

impl Default for Profile {
    fn default() -> Self {
        // Keep missing fields in older custom profiles independent of Daily.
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
            blackout_fade_milliseconds: DEFAULT_BLACKOUT_FADE_MS,
            last_blackout_fade_milliseconds: None,
            slat_count: 16,
            slat_perspective: 0,
            last_slat_perspective_degrees: None,
            slat_brightness: 0,
            slat_target_brightness: 0,
            slat_close_milliseconds: 3000,
            brightness_fade_frames: 30,
            brightness_fade_exponent: 2.4,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct BlackoutAppearance {
    blackout_style: BlackoutStyle,
    blackout_fade_milliseconds: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_blackout_fade_milliseconds: Option<u32>,
    slat_count: u32,
    #[serde(
        rename = "slatPerspectiveDegrees",
        alias = "slatPerspective",
        deserialize_with = "read_perspective"
    )]
    slat_perspective: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_slat_perspective_degrees: Option<u32>,
    slat_brightness: u32,
    slat_target_brightness: u32,
    slat_close_milliseconds: u32,
}

impl Default for BlackoutAppearance {
    fn default() -> Self {
        Profile::default().appearance()
    }
}

// Only store a separate value while the feature is off. A round trip
// through zero should leave a named preset identical to its saved profile.
fn set_with_memory(current: &mut u32, last: &mut Option<u32>, next: u32, default: u32) {
    if next != 0 {
        *last = None;
    } else if *current != 0 {
        *last = (*current != default).then_some(*current);
    }
    *current = next;
}

impl Profile {
    fn builtin_defaults() -> Self {
        Self {
            brightness_fade_duration_milliseconds: 100,
            brightness_fade_frames: 30,
            brightness_fade_exponent: 3.0,
            brightness_recovery_frames: 10,
            ..Self::default()
        }
    }

    pub fn daily() -> Self {
        Self {
            leave_delay_milliseconds: 5000,
            idle_blackout_milliseconds: 10_000,
            blackout_recovery_milliseconds: 1000,
            brightness_recovery_milliseconds: 100,
            ..Self::builtin_defaults()
        }
    }

    pub fn movie() -> Self {
        Self {
            leave_delay_milliseconds: 500,
            idle_blackout_milliseconds: 1000,
            blackout_on_leave: true,
            blackout_leave_delay_milliseconds: 1000,
            ..Self::builtin_defaults()
        }
    }

    pub fn appearance(&self) -> BlackoutAppearance {
        BlackoutAppearance {
            blackout_style: self.blackout_style,
            blackout_fade_milliseconds: self.blackout_fade_milliseconds,
            last_blackout_fade_milliseconds: self.last_blackout_fade_milliseconds,
            slat_count: self.slat_count,
            slat_perspective: self.slat_perspective,
            last_slat_perspective_degrees: self.last_slat_perspective_degrees,
            slat_brightness: self.slat_brightness,
            slat_target_brightness: self.slat_target_brightness,
            slat_close_milliseconds: self.slat_close_milliseconds,
        }
    }

    pub fn with_appearance(mut self, appearance: BlackoutAppearance) -> Self {
        self.blackout_style = appearance.blackout_style;
        self.blackout_fade_milliseconds = appearance.blackout_fade_milliseconds;
        self.last_blackout_fade_milliseconds = appearance.last_blackout_fade_milliseconds;
        self.slat_count = appearance.slat_count;
        self.slat_perspective = appearance.slat_perspective;
        self.last_slat_perspective_degrees = appearance.last_slat_perspective_degrees;
        self.slat_brightness = appearance.slat_brightness;
        self.slat_target_brightness = appearance.slat_target_brightness;
        self.slat_close_milliseconds = appearance.slat_close_milliseconds;
        self
    }

    pub fn enable_slat_perspective(&mut self, enabled: bool) {
        if enabled != (self.slat_perspective > 0) {
            let degrees = self.last_slat_perspective_degrees.unwrap_or(MAX_SLAT_ANGLE);
            self.set_slat_perspective(if enabled { degrees } else { 0 });
        }
    }

    pub fn set_slat_perspective(&mut self, degrees: u32) {
        set_with_memory(
            &mut self.slat_perspective,
            &mut self.last_slat_perspective_degrees,
            degrees.min(MAX_SLAT_ANGLE),
            MAX_SLAT_ANGLE,
        );
    }

    pub fn enable_blackout_fade(&mut self, enabled: bool) {
        if enabled != (self.blackout_fade_milliseconds > 0) {
            let ms = self
                .last_blackout_fade_milliseconds
                .unwrap_or(DEFAULT_BLACKOUT_FADE_MS);
            self.set_blackout_fade(if enabled { ms } else { 0 });
        }
    }

    pub fn set_blackout_fade(&mut self, milliseconds: u32) {
        set_with_memory(
            &mut self.blackout_fade_milliseconds,
            &mut self.last_blackout_fade_milliseconds,
            milliseconds.min(MAX_BLACKOUT_FADE_MS),
            DEFAULT_BLACKOUT_FADE_MS,
        );
        self.blackout_style = if milliseconds == 0 {
            BlackoutStyle::Instant
        } else {
            BlackoutStyle::Fade
        };
    }

    pub fn normalize(&mut self) {
        // Older Instant profiles inherit the serde default of five seconds.
        if self.blackout_style == BlackoutStyle::Instant {
            self.blackout_fade_milliseconds = 0;
        }
        if self.blackout_fade_milliseconds > 0 {
            self.blackout_fade_milliseconds = self
                .blackout_fade_milliseconds
                .clamp(100, MAX_BLACKOUT_FADE_MS);
        } else if self.blackout_style == BlackoutStyle::Fade {
            self.blackout_style = BlackoutStyle::Instant;
        }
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
            self.slat_perspective = MAX_SLAT_ANGLE;
            self.slat_brightness = if self.blackout_style == BlackoutStyle::VintageBlinds {
                100
            } else {
                0
            };
            self.blackout_style = BlackoutStyle::Blinds;
        }
        self.slat_perspective = self.slat_perspective.min(MAX_SLAT_ANGLE);
        self.last_slat_perspective_degrees = self
            .last_slat_perspective_degrees
            .filter(|v| self.slat_perspective == 0 && (1..MAX_SLAT_ANGLE).contains(v));
        self.last_blackout_fade_milliseconds = self.last_blackout_fade_milliseconds.filter(|v| {
            self.blackout_fade_milliseconds == 0
                && (100..=MAX_BLACKOUT_FADE_MS).contains(v)
                && *v != DEFAULT_BLACKOUT_FADE_MS
        });
        self.slat_brightness = self.slat_brightness.min(100);
        self.slat_target_brightness = self.slat_target_brightness.min(self.slat_brightness);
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
            Self::default().brightness_fade_exponent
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
    #[serde(flatten)]
    pub screen: ScreenSettings,
    pub presets: Vec<Preset>,
    pub theme_mode: ThemeMode,
    #[serde(skip)]
    pub other_screens: Vec<ScreenSettings>,
    // Only read from version 1, before each target had its own settings.
    #[serde(skip_serializing)]
    pub additional_targets: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenSettings {
    pub target_stable_id: String,
    pub enabled: bool,
    pub mode: Mode,
    pub selected_preset: Option<u64>,
    pub hardware_dimming_enabled: bool,
    pub idle_blackout_enabled: bool,
    pub show_active_window: bool,
    pub show_whitelisted_apps: bool,
    #[serde(skip_serializing)]
    pub app_whitelist: Vec<String>,
    pub custom_profile: Profile,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin_appearance: Option<BlackoutAppearance>,
}

impl Default for ScreenSettings {
    fn default() -> Self {
        Self {
            target_stable_id: "DELA0E7".into(),
            enabled: true,
            mode: Mode::Daily,
            selected_preset: None,
            hardware_dimming_enabled: true,
            idle_blackout_enabled: true,
            show_active_window: false,
            show_whitelisted_apps: false,
            app_whitelist: Vec::new(),
            custom_profile: Profile::default(),
            builtin_appearance: None,
        }
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            screen: ScreenSettings::default(),
            other_screens: Vec::new(),
            additional_targets: Vec::new(),
            presets: Vec::new(),
            theme_mode: ThemeMode::Dark,
        }
    }
}

impl std::ops::Deref for AppSettings {
    type Target = ScreenSettings;
    fn deref(&self) -> &Self::Target {
        &self.screen
    }
}

impl std::ops::DerefMut for AppSettings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.screen
    }
}

impl AppSettings {
    pub fn screens(&self) -> impl Iterator<Item = &ScreenSettings> {
        std::iter::once(&self.screen).chain(&self.other_screens)
    }

    pub fn targets(&self) -> impl Iterator<Item = &str> {
        self.screens()
            .filter(|s| s.enabled)
            .map(|s| s.target_stable_id.as_str())
    }

    pub fn find_screen(&self, id: &str) -> Option<&ScreenSettings> {
        self.screens()
            .find(|s| s.target_stable_id.eq_ignore_ascii_case(id))
    }

    pub fn active_screen(&self, id: &str) -> Option<&ScreenSettings> {
        self.find_screen(id)
            .filter(|s| s.enabled && s.mode != Mode::Off)
    }

    pub fn select_screen(&mut self, id: &str) {
        if self.target_stable_id.eq_ignore_ascii_case(id) {
            return;
        }
        if let Some(screen) = self
            .other_screens
            .iter_mut()
            .find(|s| s.target_stable_id.eq_ignore_ascii_case(id))
        {
            std::mem::swap(&mut self.screen, screen);
        } else {
            let next = ScreenSettings {
                target_stable_id: id.to_owned(),
                enabled: false,
                ..Default::default()
            };
            self.other_screens
                .push(std::mem::replace(&mut self.screen, next));
        }
    }

    pub fn register_screens<'a>(&mut self, ids: impl Iterator<Item = &'a str>) -> bool {
        let count = self.other_screens.len();
        for id in ids {
            if self.find_screen(id).is_none() {
                self.other_screens.push(ScreenSettings {
                    target_stable_id: id.into(),
                    enabled: false,
                    ..Default::default()
                });
            }
        }
        count != self.other_screens.len()
    }

    pub fn for_screen(&self, id: &str) -> Self {
        Self {
            screen: self
                .find_screen(id)
                .cloned()
                .unwrap_or_else(|| ScreenSettings {
                    target_stable_id: id.into(),
                    enabled: false,
                    ..Default::default()
                }),
            presets: self.presets.clone(),
            theme_mode: self.theme_mode,
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub fn set_targets(&mut self, targets: &[String]) {
        if let Some((first, rest)) = targets.split_first() {
            self.target_stable_id.clone_from(first);
            self.additional_targets = rest.to_vec();
            self.normalize();
        }
    }

    pub fn normalize(&mut self) {
        self.target_stable_id = self.target_stable_id.trim().to_owned();
        for id in std::mem::take(&mut self.additional_targets) {
            let id = id.trim();
            if !id.is_empty() && self.find_screen(id).is_none() {
                self.other_screens.push(ScreenSettings {
                    target_stable_id: id.into(),
                    ..self.screen.clone()
                });
            }
        }
        let mut ids = std::collections::HashSet::new();
        self.presets.retain_mut(|preset| {
            preset.profile.normalize();
            preset.name = preset.name.trim().to_owned();
            !preset.name.is_empty() && ids.insert(preset.id)
        });
        for screen in std::iter::once(&mut self.screen).chain(&mut self.other_screens) {
            let mut seen = HashSet::new();
            screen
                .app_whitelist
                .retain(|path| Path::new(path).is_absolute() && seen.insert(path.to_lowercase()));
            screen.custom_profile.normalize();
            if let Some(appearance) = &mut screen.builtin_appearance {
                let mut profile = Profile::default().with_appearance(*appearance);
                profile.normalize();
                *appearance = profile.appearance();
            }
            if !self
                .presets
                .iter()
                .any(|p| Some(p.id) == screen.selected_preset && p.mode == screen.mode)
            {
                screen.selected_preset = None;
            }
        }
    }

    pub fn active_preset(&self) -> Option<&Preset> {
        let id = self.selected_preset?;
        self.presets
            .iter()
            .find(|p| p.id == id && p.mode == self.mode)
    }

    pub fn replace_presets(&mut self, presets: Vec<Preset>) {
        for screen in std::iter::once(&mut self.screen).chain(&mut self.other_screens) {
            if let Some(active) = self
                .presets
                .iter()
                .find(|p| Some(p.id) == screen.selected_preset)
            {
                if !presets.iter().any(|p| p.id == active.id) {
                    if screen.mode == Mode::Custom {
                        screen.custom_profile = active.profile.clone();
                    } else {
                        screen.builtin_appearance = Some(active.profile.appearance());
                    }
                    screen.selected_preset = None;
                }
            }
        }
        self.presets = presets;
    }

    pub fn select_mode(&mut self, mode: Mode, preset: Option<u64>) {
        if preset.is_none() && matches!(mode, Mode::Daily | Mode::Movie) {
            self.builtin_appearance = Some(self.get_effective_profile().appearance());
        }
        self.mode = mode;
        self.selected_preset = preset;
    }

    pub fn get_effective_profile(&self) -> Profile {
        // A named preset is a snapshot, even when created from Daily or Movie.
        if let Some(preset) = self.active_preset() {
            return preset.profile.clone();
        }
        let profile = match self.mode {
            Mode::Movie => Profile::movie(),
            Mode::Custom => return self.custom_profile.clone(),
            Mode::Daily => Profile::daily(),
            Mode::Off => return Profile::daily(),
        };
        profile.with_appearance(
            self.builtin_appearance
                .unwrap_or_else(|| self.custom_profile.appearance()),
        )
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

mod storage;
use storage::save_to;
const SETTINGS_FILE: &str = "settings.json";

pub fn load() -> Result<AppSettings, String> {
    load_from(&data_dir(), &legacy_data_dir(), true)
}

// Diagnostics run without the single-instance guard and must never migrate or save.
pub fn diagnostic_settings() -> Result<AppSettings, String> {
    load_from(&data_dir(), &legacy_data_dir(), false)
}

fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取设置失败（{}）：{e}", path.display())),
    }
}

fn load_from(directory: &Path, legacy: &Path, initialize: bool) -> Result<AppSettings, String> {
    let path = directory.join(SETTINGS_FILE);
    if let Some(text) = read_optional(&path)? {
        return storage::read(directory, &text, initialize);
    }
    let mut settings = AppSettings::default();
    for source in [directory, legacy] {
        if let Some(text) = read_optional(&source.join("settings.txt"))? {
            settings = parse_legacy_settings(&text);
            break;
        }
    }
    storage::migrate(directory, settings, initialize, None)
}

fn parse_legacy_settings(text: &str) -> AppSettings {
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
        p.slat_perspective = u32::from(perspective) * MAX_SLAT_ANGLE;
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
    save_to(&data_dir().join(SETTINGS_FILE), settings)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败：{e}"))?;
    }
    // Several files may share the same stem (e.g. app.log.1 and app.log.2).
    // Use a distinct staging name for every write, including rapid consecutive saves.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}.{seq}.tmp", std::process::id()));
    let mut file =
        fs::File::create_new(&temporary).map_err(|e| format!("创建临时文件失败：{e}"))?;
    let result = (|| {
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
    // Windows may briefly keep a file busy during consecutive atomic replacements.
    let mut delays = [2, 8, 20].into_iter();
    loop {
        if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 1 | 8) } != 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        match (error.raw_os_error(), delays.next()) {
            (Some(5 | 32), Some(ms)) => std::thread::sleep(std::time::Duration::from_millis(ms)),
            _ => return Err(format!("替换数据文件失败：{error}")),
        }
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
mod tests;
