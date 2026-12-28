mod dial;
mod fields;
mod hover_label;
use hover_label::HoverLabel;
mod presets;
use presets::{ModeChoice, PresetEdit};
mod release;
mod scroll;
pub(crate) mod theme;
mod view;

use crate::{
    config::{AppSettings, BlackoutAppearance, BlackoutStyle, Mode, Preset, Profile, ThemeMode},
    engine::{Engine, PreviewRequest, Snapshot},
    native::{self, Monitor},
    tray::{Event, Operation, MODES},
};
use async_channel::Sender;
use fields::{Field, Spec, FIELDS};
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState},
        select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
        slider::{Slider, SliderEvent, SliderState, SliderValue},
        WindowExt,
    },
    *,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{sync::Arc, time::Duration};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowVisible, ShowWindowAsync, SW_SHOW};

gpui_kit::actions!(fishcreen, [Apply]);
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-s", Apply, Some("Fishcreen"))]);
}

fn options(cx: &App) -> WindowOptions {
    let height = cx.primary_display().map_or(px(850.), |d| {
        (d.visible_bounds().size.height - px(68.)).clamp(px(520.), px(850.))
    });
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(572.), height), cx)),
        window_min_size: Some(size(px(420.), px(520.))),
        ..Default::default()
    }
}

// STARTUPINFO can override GPUI's first ShowWindow with SW_HIDE. Only retry
// explicit opens, leaving minimization and frame scheduling to GPUI.
fn show_if_hidden(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(win) = handle.as_raw() {
        let hwnd = win.hwnd.get() as _;
        // Borrow the live HWND and post the show so it cannot reenter this update.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                ShowWindowAsync(hwnd, SW_SHOW);
            }
        }
    }
}

async fn finish_open(
    opening: Task<gpui_kit::Result<(AnyWindowHandle, Entity<Settings>)>>,
    cx: &mut AsyncApp,
) -> gpui_kit::Result<()> {
    let (handle, _) = opening.await?;
    handle.update(cx, |_, window, _| show_if_hidden(window))
}

pub(crate) fn sample() -> Snapshot {
    Snapshot {
        settings: AppSettings {
            screen: crate::config::ScreenSettings {
                target_stable_id: "sample".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        monitors: vec![Monitor {
            stable_id: "sample".into(),
            ddc_brightness: Some(true),
            name: "Dell S2417DG".into(),
            gdi_name: "DISPLAY2".into(),
            bounds: native::Rect {
                left: -1440,
                top: 0,
                right: 0,
                bottom: 2560,
            },
            primary: false,
        }]
        .into_iter()
        .chain((1..=3).map(|i| Monitor {
            stable_id: format!("sample-{i}"),
            ddc_brightness: Some(i == 2),
            name: format!("显示器 {}", i + 1),
            gdi_name: format!("DISPLAY{}", i + 1),
            bounds: native::Rect {
                left: (i - 1) * 1920,
                top: 0,
                right: i * 1920,
                bottom: 1080,
            },
            primary: i == 1,
        }))
        .collect(),
        status: "界面预览 · 修改不会写入设置".into(),
        screen_status: Default::default(),
        brightness_dimmed: false,
        overlay_opacity: 0.,
        recovery_requires_confirmation: None,
    }
}

// This path has no engine, tray, registry access, single-instance lock or file storage.
pub fn preview(cx: &mut App) {
    let (tx, rx) = async_channel::unbounded();
    let mut snapshot = sample();
    let initial = snapshot.clone();
    let opening = gpui_kit::open_window(options(cx), cx, move |window, cx| {
        window.set_window_title("fishcreen 设置预览 · GPUI-Fast");
        cx.new(|cx| Settings::new(initial, false, tx, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(error) = finish_open(opening, cx).await {
            eprintln!("{error}");
            cx.update(|cx| cx.quit());
            return;
        }
        let mut startup = false;
        while let Ok(event) = rx.recv().await {
            if let Event::PreviewBlackout(request) = event {
                let _ = request
                    .errors
                    .try_send("独立界面预览不会操作真实显示器".into());
                continue;
            }
            let Event::Run(op, Some(reply)) = event else {
                continue;
            };
            let result = if let Operation::Apply(edits) = op {
                snapshot.settings = edits.merge(snapshot.settings);
                startup = edits.startup.unwrap_or(startup);
                Ok((snapshot.clone(), startup))
            } else if let Operation::Presets(presets) = op {
                snapshot.settings.replace_presets(presets);
                Ok((snapshot.clone(), startup))
            } else {
                Err("预览模式不会操作真实显示器".into())
            };
            let _ = reply.try_send(result);
        }
    })
    .detach();
}

pub async fn show(
    engine: Arc<Engine>,
    sender: Sender<Event>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    if let Some(handle) = cx.update(|cx| cx.windows().first().copied()) {
        return handle
            .update(cx, |_, window, _| {
                show_if_hidden(window);
                window.activate_window();
            })
            .map_err(|e| e.to_string());
    }
    engine.refresh_monitors(false);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(options(cx), cx, move |window, cx| {
            window.set_window_title("fishcreen 设置");
            let settings = cx.new(|cx| {
                Settings::new(
                    engine.snapshot(),
                    native::startup_enabled().unwrap_or(false),
                    sender,
                    window,
                    cx,
                )
            });
            let weak = settings.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                weak.read_with(cx, |s, _| !s.busy).unwrap_or(true)
            });
            let weak = settings.downgrade();
            window
                .spawn(cx, async move |cx| loop {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    if weak
                        .update_in(cx, |this, window, cx| {
                            if !this.busy {
                                this.refresh(
                                    engine.snapshot(),
                                    native::startup_enabled().unwrap_or(this.startup),
                                    false,
                                    window,
                                    cx,
                                );
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                })
                .detach();
            settings
        })
    });
    finish_open(opening, cx).await.map_err(|e| e.to_string())
}

#[derive(Default, Clone, PartialEq)]
pub struct Edits {
    selected: String,
    screen: ScreenEdits,
    others: std::collections::BTreeMap<String, ScreenEdits>,
    // A named preset is shared, including its draft across screen switches.
    preset_profiles: std::collections::BTreeMap<u64, Profile>,
    theme: Option<ThemeMode>,
    pub startup: Option<bool>,
}

#[derive(Default, Clone, PartialEq)]
struct ScreenEdits {
    enabled: Option<bool>,
    mode: Option<Mode>,
    selected_preset: Option<u64>,
    profile: Option<Profile>,
    builtin_appearance: Option<BlackoutAppearance>,
    hardware_dimming: Option<bool>,
    idle_blackout: Option<bool>,
    active: Option<bool>,
    show_whitelisted_apps: Option<bool>,
    app_whitelist: Option<Vec<String>>,
}

impl ScreenEdits {
    fn apply(&self, base: &mut AppSettings) {
        if let Some(enabled) = self.enabled {
            base.enabled = enabled;
        }
        if let Some(mode) = self.mode {
            base.mode = mode;
            base.selected_preset = self.selected_preset;
        }
        if let Some(profile) = &self.profile {
            base.custom_profile.clone_from(profile);
        }
        if let Some(appearance) = self.builtin_appearance {
            base.builtin_appearance = Some(appearance);
        }
        if let Some(enabled) = self.hardware_dimming {
            base.hardware_dimming_enabled = enabled;
        }
        if let Some(enabled) = self.idle_blackout {
            base.idle_blackout_enabled = enabled;
        }
        if let Some(active) = self.active {
            base.show_active_window = active;
        }
        if let Some(enabled) = self.show_whitelisted_apps {
            base.show_whitelisted_apps = enabled;
        }
        if let Some(paths) = &self.app_whitelist {
            base.app_whitelist.clone_from(paths);
        }
    }

    fn reconcile(&mut self, presets: &[Preset], previous: &[Preset]) {
        if let Some(id) = self.selected_preset {
            if !presets.iter().any(|p| p.id == id) {
                self.selected_preset = None;
                if let Some(active) = previous.iter().find(|p| p.id == id) {
                    if active.mode == Mode::Custom {
                        self.profile = Some(active.profile.clone());
                    } else {
                        self.builtin_appearance = Some(active.profile.appearance());
                    }
                }
            }
        }
    }
}

impl Edits {
    pub fn merge(&self, mut base: AppSettings) -> AppSettings {
        for (id, edits) in &self.others {
            base.select_screen(id);
            edits.apply(&mut base);
        }
        if !self.selected.is_empty() {
            base.select_screen(&self.selected);
        }
        self.screen.apply(&mut base);
        for preset in &mut base.presets {
            if let Some(profile) = self.preset_profiles.get(&preset.id) {
                preset.profile.clone_from(profile);
            }
        }
        if let Some(theme) = self.theme {
            base.theme_mode = theme;
        }
        base
    }
}

#[derive(Clone, PartialEq)]
struct Choice<T>(T, SharedString);
impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = T;
    fn title(&self) -> SharedString {
        self.1.clone()
    }
    fn value(&self) -> &T {
        &self.0
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .w(rems(46.))
            .max_w_full()
            .child(HoverLabel(self.1.clone()))
    }
}
type Picker<T> = Entity<SelectState<Vec<Choice<T>>>>;
type ProcessChoices = SearchableVec<Choice<String>>;

fn app_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn process_choices(mut apps: Vec<(String, u32)>) -> ProcessChoices {
    apps.sort_by_cached_key(|(path, _)| app_name(path).to_lowercase());
    ProcessChoices::new(
        apps.into_iter()
            .map(|(path, pid)| {
                let title = format!("{} · {pid}", app_name(&path));
                Choice(path, title.into())
            })
            .collect::<Vec<_>>(),
    )
}

fn picker<T: SelectItem + 'static>(
    choices: Vec<T>,
    selected: &T::Value,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<T>>> {
    let index = choices
        .iter()
        .position(|c| c.value() == selected)
        .map(component::IndexPath::new);
    cx.new(|cx| SelectState::new(choices, index, window, cx).searchable(false))
}

#[derive(Clone, IntoElement)]
struct ScreenChoice {
    id: String,
    label: SharedString,
    active: bool,
    info: ScreenInfo,
}

#[derive(Clone)]
struct ScreenInfo {
    detail: SharedString,
    ddc: Option<bool>,
}

impl ScreenInfo {
    fn new(monitor: Option<&Monitor>) -> Self {
        let detail = monitor.map_or_else(
            || "未连接".into(),
            |m| {
                let b = &m.bounds;
                format!(
                    "{} × {} · {}",
                    b.right - b.left,
                    b.bottom - b.top,
                    if m.primary { "主屏" } else { "副屏" }
                )
                .into()
            },
        );
        Self {
            detail,
            ddc: monitor.and_then(|m| m.ddc_brightness),
        }
    }
}

impl SelectItem for ScreenChoice {
    type Value = String;

    fn title(&self) -> SharedString {
        let status = match self.info.ddc {
            Some(true) => "DDC 可用",
            Some(false) => "DDC 不可用",
            None => "DDC 未确认",
        };
        let mode = if self.active {
            "运行模式已生效"
        } else {
            "运行模式未生效"
        };
        format!("{} · {} · {mode} · {status}", self.label, self.info.detail).into()
    }

    fn value(&self) -> &String {
        &self.id
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.clone().into_any_element())
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.menu_row(cx)
    }
}

fn targets(monitors: &[Monitor], settings: &AppSettings) -> Vec<ScreenChoice> {
    let target = &settings.target_stable_id;
    let mut choices: Vec<_> = monitors
        .iter()
        .map(|m| {
            let mut label = m.name.clone();
            if monitors.iter().filter(|other| other.name == m.name).count() > 1 {
                label.push_str(&format!(" · {}", m.gdi_name.trim_start_matches(r"\\.\")));
            }
            ScreenChoice {
                id: m.stable_id.clone(),
                label: label.into(),
                active: settings.active_screen(&m.stable_id).is_some(),
                info: ScreenInfo::new(Some(m)),
            }
        })
        .collect();
    if let Some(choice) = choices
        .iter_mut()
        .find(|c| c.id.eq_ignore_ascii_case(target))
    {
        choice.id = target.to_owned();
    } else {
        choices.push(ScreenChoice {
            id: target.clone(),
            label: "未连接或需重新绑定".into(),
            active: false,
            info: ScreenInfo::new(None),
        });
    }
    choices
}

struct Number {
    spec: &'static Spec,
    slider: Entity<SliderState>,
    input: Entity<InputState>,
    pending: bool,
}

struct Settings {
    snapshot: Snapshot,
    startup: bool,
    edits: Edits,
    monitor: Entity<SelectState<Vec<ScreenChoice>>>,
    advanced: bool,
    mode: Entity<SelectState<presets::ModeList>>,
    preset_edit: Option<PresetEdit>,
    preset_saved: Option<(u64, Task<()>)>,
    preset_name: Entity<InputState>,
    blackout_preview: Option<Task<()>>,
    processes: Entity<SelectState<ProcessChoices>>,
    window_pick: Option<(native::picker::WindowPicker, Task<()>)>,
    loading_processes: bool,
    appearance: Picker<ThemeMode>,
    dial: Option<dial::Gesture>,
    perspective: Entity<SliderState>,
    perspective_focus: FocusHandle,
    numbers: Vec<Number>,
    sender: Sender<Event>,
    busy: bool,
    checking_release: bool,
    release_notice: Option<release::ReleaseNotice>,
    error: Option<String>,
    feedback: Option<(&'static str, Task<()>)>,
    logo: Arc<Image>,
    focus: FocusHandle,
    scroll: scroll::SettingsScroll,
    _subscriptions: Vec<Subscription>,
}

impl Drop for Settings {
    fn drop(&mut self) {
        if self.edits.theme.is_some() {
            let _ = self.sender.try_send(Event::PreviewTheme(None));
        }
    }
}

impl Settings {
    fn new(
        snapshot: Snapshot,
        startup: bool,
        sender: Sender<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut snapshot = snapshot;
        if !snapshot.monitors.iter().any(|m| {
            m.stable_id
                .eq_ignore_ascii_case(&snapshot.settings.target_stable_id)
        }) {
            if let Some(m) = snapshot.monitors.iter().min_by_key(|m| {
                (
                    !snapshot
                        .settings
                        .find_screen(&m.stable_id)
                        .is_some_and(|s| s.enabled),
                    m.primary,
                )
            }) {
                snapshot.settings.select_screen(&m.stable_id);
            }
        }
        let settings = &snapshot.settings;
        let monitor = picker(
            targets(&snapshot.monitors, settings),
            &settings.target_stable_id,
            window,
            cx,
        );
        let selected = settings.target_stable_id.clone();
        theme::apply(settings.theme_mode, window, cx);
        let (mode, mode_subscription) = Self::mode_picker(settings, window, cx);
        let preset_name = cx.new(|cx| InputState::new(window, cx));
        let profile = Self::profile(settings);
        let appearance = picker(
            vec![
                Choice(ThemeMode::System, "跟随系统".into()),
                Choice(ThemeMode::Light, "明亮".into()),
                Choice(ThemeMode::Dark, "黑暗".into()),
            ],
            &settings.theme_mode,
            window,
            cx,
        );
        let processes = cx.new(|cx| {
            SelectState::new(ProcessChoices::new(vec![]), None, window, cx).searchable(true)
        });
        let perspective = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(crate::config::MAX_SLAT_ANGLE as f32)
                .step(1.)
                .default_value(profile.slat_perspective as f32)
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&perspective, window, |this, _, event, window, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    this.set_angle(value.round() as u32, window, cx);
                }
            }),
            mode_subscription,
            cx.subscribe_in(&monitor, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(id)) = event {
                    this.switch_screen(id, window, cx);
                }
            }),
            cx.subscribe_in(&processes, window, |this, picker, event, window, cx| {
                if let SelectEvent::Confirm(Some(path)) = event {
                    picker.update(cx, |state, cx| state.set_selected_index(None, window, cx));
                    this.add_app(path.clone(), cx);
                }
            }),
            cx.subscribe_in(&preset_name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_preset(window, cx);
                }
            }),
            cx.subscribe_in(&appearance, window, |this, _, event, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    this.edits.theme = Some(*value);
                    theme::apply(*value, window, cx);
                    let _ = this.sender.try_send(Event::PreviewTheme(Some(*value)));
                    this.changed(cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.dial.take().is_some() {
                    cx.notify();
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(this.draft().theme_mode, window, cx);
            }),
        ];
        let numbers = FIELDS
            .iter()
            .map(|spec| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(spec.min as f32)
                        .max(spec.max as f32)
                        .step(1.)
                        .default_value(spec.ticks(&profile) as f32)
                });
                let input =
                    cx.new(|cx| InputState::new(window, cx).default_value(spec.display(&profile)));
                input.update(cx, |state, cx| state.set_text_align(TextAlign::Right, cx));
                subscriptions.push(cx.subscribe_in(
                    &slider,
                    window,
                    move |this, _, event, window, cx| {
                        if let SliderEvent::Change(SliderValue::Single(value)) = event {
                            this.change_number(spec, value.round() as u32, window, cx);
                        }
                    },
                ));
                subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |this, input, event, window, cx| match event {
                        InputEvent::Change => {
                            // set_value can queue Change after a reset. Compare the
                            // current text, so restoring a value never creates an edit.
                            let expected = spec.display(&Self::profile(&this.draft()));
                            let pending = input.read(cx).value().as_ref() != expected;
                            let number = &mut this.numbers[spec.field as usize];
                            if pending || number.pending {
                                number.pending = pending;
                                this.changed(cx);
                            }
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            this.commit_number(spec, window, cx);
                        }
                        _ => {}
                    },
                ));
                Number {
                    spec,
                    slider,
                    input,
                    pending: false,
                }
            })
            .collect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            snapshot,
            startup,
            edits: Edits {
                selected,
                ..Default::default()
            },
            monitor,
            advanced: false,
            mode,
            preset_edit: None,
            preset_saved: None,
            preset_name,
            blackout_preview: None,
            processes,
            window_pick: None,
            loading_processes: false,
            appearance,
            dial: None,
            perspective,
            perspective_focus: cx.focus_handle().tab_stop(true),
            numbers,
            sender,
            busy: false,
            checking_release: false,
            release_notice: None,
            error: None,
            feedback: None,
            focus,
            scroll: Default::default(),
            _subscriptions: subscriptions,
            logo: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../../assets/fishcreen.png").to_vec(),
            )),
        };
        this.sync_targets(window, cx);
        if this.snapshot.settings.show_whitelisted_apps {
            this.refresh_processes(window, cx);
        }
        this
    }

    fn set_whitelist(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.edits.screen.app_whitelist =
            (paths != self.snapshot.settings.app_whitelist).then_some(paths);
        self.changed(cx);
    }

    fn add_app(&mut self, path: String, cx: &mut Context<Self>) {
        let mut draft = self.draft();
        if self.busy || !draft.show_whitelisted_apps {
            return;
        }
        let key = path.to_lowercase();
        if draft
            .app_whitelist
            .iter()
            .any(|item| item.to_lowercase() == key)
        {
            self.error = None;
            self.show_feedback("应用已在白名单中", cx);
            cx.notify();
            return;
        }
        draft.app_whitelist.push(path);
        self.set_whitelist(draft.screen.app_whitelist, cx);
    }

    fn start_window_pick(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.busy || self.window_pick.is_some() {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        self.changed(cx);
        let picker = match native::picker::WindowPicker::start() {
            Ok(picker) => picker,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        // Sample in screen coordinates while captured, even outside the GPUI window.
        let task = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let active = this.update_in(cx, |this, _, cx| {
                let Some((picker, _)) = &mut this.window_pick else {
                    return false;
                };
                match picker.update() {
                    Ok(true) => return true,
                    Ok(false) => {}
                    Err(error) => this.error = Some(error),
                }
                this.window_pick = None;
                cx.notify();
                false
            });
            if !matches!(active, Ok(true)) {
                break;
            }
        });
        self.window_pick = Some((picker, task));
    }

    fn finish_window_pick(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((picker, _)) = self.window_pick.take() else {
            return;
        };
        cx.stop_propagation();
        cx.notify();
        if event.button == MouseButton::Left {
            match picker.finish() {
                Ok(Some(path)) => self.add_app(path, cx),
                Ok(None) => self.show_feedback("按住准星拖到目标窗口，松开添加", cx),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn refresh_processes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading_processes {
            return;
        }
        self.loading_processes = true;
        self.error = None;
        cx.notify();
        let scan = cx.background_spawn(async { native::apps::running_apps() });
        cx.spawn_in(window, async move |this, cx| {
            let result = scan.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading_processes = false;
                match result {
                    Ok(apps) => this.processes.update(cx, |state, cx| {
                        state.set_items(process_choices(apps), window, cx);
                    }),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn draft(&self) -> AppSettings {
        self.edits.merge(self.snapshot.settings.clone())
    }
    fn selected_monitor(&self) -> Option<&Monitor> {
        self.snapshot
            .monitors
            .iter()
            .find(|monitor| monitor.stable_id.eq_ignore_ascii_case(&self.edits.selected))
    }
    fn ddc_available(&self) -> bool {
        self.selected_monitor()
            .is_some_and(|m| m.ddc_brightness == Some(true))
    }
    fn profile(settings: &AppSettings) -> Profile {
        match settings.mode {
            Mode::Off => settings.custom_profile.clone(),
            _ => settings.get_effective_profile(),
        }
    }
    fn dirty(&self) -> bool {
        self.edits.screen != ScreenEdits::default()
            || !self.edits.others.is_empty()
            || !self.edits.preset_profiles.is_empty()
            || self.edits.theme.is_some()
            || self.edits.startup.is_some()
            || self.numbers.iter().any(|n| n.pending)
    }
    fn show_feedback(&mut self, message: &'static str, cx: &mut Context<Self>) {
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.feedback = None;
                cx.notify();
            });
        });
        self.feedback = Some((message, expire));
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.feedback = None;
        cx.notify();
    }
    fn refresh(
        &mut self,
        mut next: Snapshot,
        startup: bool,
        reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        next.settings.select_screen(&self.edits.selected);
        let previous = self.draft();
        let same_inventory = self.snapshot.monitors == next.monitors;
        if !reset
            && same_inventory
            && self.snapshot.status == next.status
            && self.snapshot.screen_status == next.screen_status
            && self.snapshot.recovery_requires_confirmation == next.recovery_requires_confirmation
            && self.snapshot.settings == next.settings
            && self.startup == startup
        {
            return;
        }
        let presets_changed = self.snapshot.settings.presets != next.settings.presets;
        let targets_changed =
            !same_inventory || !self.snapshot.settings.targets().eq(next.settings.targets());
        if presets_changed {
            self.edits.preset_profiles.retain(|id, profile| {
                next.settings
                    .presets
                    .iter()
                    .any(|p| p.id == *id && p.profile != *profile)
            });
            for edits in
                std::iter::once(&mut self.edits.screen).chain(self.edits.others.values_mut())
            {
                edits.reconcile(&next.settings.presets, &self.snapshot.settings.presets);
            }
        }
        self.snapshot = next;
        self.startup = startup;
        if reset {
            self.edits = Edits {
                selected: self.snapshot.settings.target_stable_id.clone(),
                ..Default::default()
            };
            for n in &mut self.numbers {
                n.pending = false;
            }
        }
        let draft = self.draft();
        if presets_changed {
            let items = ModeChoice::items(&draft, cx);
            self.mode.update(cx, |state, cx| {
                state.set_items(items, window, cx);
                state.set_selected_value(&ModeChoice::selection(&draft), window, cx);
            });
        }
        if previous.theme_mode != draft.theme_mode {
            theme::apply(draft.theme_mode, window, cx);
            self.appearance.update(cx, |state, cx| {
                state.set_selected_value(&draft.theme_mode, window, cx)
            });
        }
        if targets_changed {
            self.sync_targets(window, cx);
        }
        self.sync_controls(&draft, window, cx);
        cx.notify();
    }
    fn sync_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dots reflect applied settings, even while another screen has pending edits.
        let settings = &self.snapshot.settings;
        let items = targets(&self.snapshot.monitors, settings);
        self.monitor.update(cx, |state, cx| {
            state.set_items(items, window, cx);
            state.set_selected_value(&settings.target_stable_id, window, cx);
        });
    }

    fn switch_screen(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.edits.selected.eq_ignore_ascii_case(id) {
            return;
        }
        if self.busy || self.preset_edit.is_some() || !self.validate_numbers(window, cx) {
            self.sync_targets(window, cx);
            return;
        }
        self.blackout_preview = None;
        self.window_pick = None;
        self.dial = None;
        self.preset_saved = None;
        let previous = std::mem::replace(&mut self.edits.selected, id.to_owned());
        let edits = std::mem::take(&mut self.edits.screen);
        if edits != ScreenEdits::default() {
            self.edits.others.insert(previous, edits);
        }
        self.edits.screen = self.edits.others.remove(id).unwrap_or_default();
        self.snapshot.settings.select_screen(id);
        for n in &mut self.numbers {
            n.pending = false;
        }
        self.sync_targets(window, cx);
        self.sync(window, cx);
        if self.draft().show_whitelisted_apps {
            self.refresh_processes(window, cx);
        }
    }

    fn toggle_advanced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.advanced {
            for field in [
                Field::Fade,
                Field::FadeFrames,
                Field::Exponent,
                Field::RestoreFrames,
            ] {
                if !self.commit_number(&FIELDS[field as usize], window, cx) {
                    return;
                }
            }
        }
        self.advanced = !self.advanced;
        cx.notify();
    }
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_controls(&self.draft(), window, cx);
        self.changed(cx);
    }
    fn sync_controls(&mut self, draft: &AppSettings, window: &mut Window, cx: &mut Context<Self>) {
        let selection = ModeChoice::selection(draft);
        if self.mode.read(cx).selected_value() != Some(&selection) {
            self.mode.update(cx, |state, cx| {
                state.set_selected_value(&selection, window, cx)
            });
        }
        let p = Self::profile(draft);
        let angle = p.slat_perspective as f32;
        if self.perspective.read(cx).value() != SliderValue::Single(angle) {
            self.perspective
                .update(cx, |state, cx| state.set_value(angle, window, cx));
        }
        let hardware = self.ddc_available() && draft.hardware_dimming_enabled;
        for n in &mut self.numbers {
            let ticks = n.spec.ticks(&p) as f32;
            if n.slider.read(cx).value() != SliderValue::Single(ticks) {
                n.slider
                    .update(cx, |state, cx| state.set_value(ticks, window, cx));
            }
            if !n.spec.enabled(&p, hardware, draft.idle_blackout_enabled) {
                n.pending = false;
            }
            let text = n.spec.display(&p);
            if !n.pending && n.input.read(cx).value().as_ref() != text {
                n.input
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
    }
    fn change_appearance(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft();
        if draft.selected_preset.is_none() && matches!(draft.mode, Mode::Daily | Mode::Movie) {
            self.edits.screen.builtin_appearance = Some(profile.appearance());
            self.sync(window, cx);
        } else {
            self.edit_profile(profile, window, cx);
        }
    }
    fn edit_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.draft().selected_preset {
            self.preset_saved = None;
            if let Some(saved) = self.snapshot.settings.presets.iter().find(|p| p.id == id) {
                if saved.profile == profile {
                    self.edits.preset_profiles.remove(&id);
                } else {
                    self.edits.preset_profiles.insert(id, profile);
                }
            }
        } else {
            self.edits.screen.mode = Some(Mode::Custom);
            self.edits.screen.selected_preset = None;
            self.edits.screen.profile = Some(profile);
        }
        self.sync(window, cx);
    }
    fn change_number(
        &mut self,
        spec: &Spec,
        value: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A second input may already contain a new value while its Change
        // event is still queued. Preserve it when syncing the first field.
        let (mut p, hardware, blackout) = self.capture_number_edits(cx);
        self.numbers[spec.field as usize].pending = false;
        if !spec.enabled(&p, hardware, blackout) {
            return;
        }
        if spec.ticks(&p) != value {
            spec.write(&mut p, value);
            match spec.field {
                Field::BlackoutFade
                | Field::SlatCount
                | Field::SlatClose
                | Field::SlatBrightness
                | Field::SlatTargetBrightness => self.change_appearance(p, window, cx),
                _ => self.edit_profile(p, window, cx),
            }
        } else {
            self.sync(window, cx);
        }
    }
    fn commit_number(&mut self, spec: &Spec, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let n = &self.numbers[spec.field as usize];
        if !n.pending {
            return true;
        }
        match spec.parse(&n.input.read(cx).value()) {
            Ok(value) => {
                self.change_number(spec, value, window, cx);
                true
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                false
            }
        }
    }
    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blackout_preview.take().is_some() {
            cx.notify();
            return;
        }
        if self.busy || self.window_pick.is_some() {
            return;
        }
        self.capture_number_edits(cx);
        for field in [
            Field::BlackoutFade,
            Field::SlatCount,
            Field::SlatClose,
            Field::SlatBrightness,
            Field::SlatTargetBrightness,
            Field::Uncover,
        ] {
            if !self.commit_number(&FIELDS[field as usize], window, cx) {
                self.numbers[field as usize]
                    .input
                    .update(cx, |s, cx| s.focus(window, cx));
                return;
            }
        }
        let draft = self.draft();
        let (errors, result) = async_channel::bounded(1);
        let request = PreviewRequest {
            targets: vec![draft.target_stable_id.clone()],
            profile: Self::profile(&draft),
            policy: native::WindowPolicy::new(&draft),
            errors,
        };
        if self
            .sender
            .try_send(Event::PreviewBlackout(request))
            .is_err()
        {
            self.error = Some("调光核心未响应".into());
            cx.notify();
            return;
        }
        // The task owns the cancellation channel. Closing settings, pressing
        // Escape or pressing Stop drops it without blocking the UI thread.
        self.blackout_preview = Some(cx.spawn(async move |this, cx| {
            let error = result.recv().await.ok();
            let _ = this.update(cx, |this, cx| {
                this.blackout_preview = None;
                if let Some(error) = error {
                    this.error = Some(error);
                }
                cx.notify();
            });
        }));
        self.changed(cx);
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.blackout_preview = None;
        self.window_pick = None;
        self.dial = None;
        self.preset_edit = None;
        self.preset_saved = None;
        if self.edits.theme.is_some() {
            let _ = self.sender.try_send(Event::PreviewTheme(None));
        }
        // Use the latest acknowledged state, including Apply and preset-only saves.
        // Discard pending text without validating it or submitting another operation.
        self.refresh(self.snapshot.clone(), self.startup, true, window, cx);
        window.focus(&self.focus, cx);
        self.changed(cx);
    }

    fn apply(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.window_pick.is_some() || window.has_active_dialog(cx) {
            return;
        }
        if self.preset_edit.is_some() {
            self.save_preset(window, cx);
            return;
        }
        if self.validate_numbers(window, cx) {
            self.run(Operation::Apply(self.edits.clone()), close, window, cx);
        }
    }
    fn capture_number_edits(&mut self, cx: &App) -> (Profile, bool, bool) {
        let draft = self.draft();
        let profile = Self::profile(&draft);
        let hardware = self.ddc_available() && draft.hardware_dimming_enabled;
        for n in &mut self.numbers {
            n.pending = n
                .spec
                .enabled(&profile, hardware, draft.idle_blackout_enabled)
                && n.input.read(cx).value().as_ref() != n.spec.display(&profile);
        }
        (profile, hardware, draft.idle_blackout_enabled)
    }
    fn validate_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.capture_number_edits(cx);
        for spec in &FIELDS {
            if !self.commit_number(spec, window, cx) {
                self.numbers[spec.field as usize]
                    .input
                    .update(cx, |state, cx| state.focus(window, cx));
                return false;
            }
        }
        true
    }
    fn run(&mut self, op: Operation, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let reset = matches!(op, Operation::Apply(_));
        let library = matches!(op, Operation::Presets(_));
        let updated = self.draft().selected_preset.filter(|id| {
            let Some(profile) = self.edits.preset_profiles.get(id) else {
                return false;
            };
            match &op {
                Operation::Apply(_) => true,
                Operation::Presets(items) => {
                    items.iter().any(|p| p.id == *id && p.profile == *profile)
                }
                _ => false,
            }
        });
        let message = match &op {
            Operation::Presets(_) if self.preset_edit.is_none() && updated.is_none() => {
                "预设已删除"
            }
            Operation::Presets(_) => "预设已保存",
            Operation::Restore => "已请求恢复屏幕",
            Operation::Confirm { .. } => "已恢复原屏幕亮度",
            _ => "设置已保存",
        };
        let (tx, rx) = async_channel::bounded(1);
        if self.sender.try_send(Event::Run(op, Some(tx))).is_err() {
            self.error = Some("调光核心已停止".into());
            cx.notify();
            return;
        }
        self.busy = true;
        self.changed(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err("调光核心已停止".into()));
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok((snapshot, startup)) => {
                        if library {
                            if let Some(PresetEdit::Create) = this.preset_edit.take() {
                                if let Some(preset) = snapshot.settings.presets.last() {
                                    // Save as a new preset without overwriting its source.
                                    if let Some(id) = this.draft().selected_preset {
                                        this.edits.preset_profiles.remove(&id);
                                    }
                                    this.edits.screen.mode = Some(preset.mode);
                                    this.edits.screen.selected_preset = Some(preset.id);
                                }
                            }
                        }
                        this.refresh(snapshot, startup, reset, window, cx);
                        if let Some(id) = updated {
                            this.confirm_preset_save(id, cx);
                        }
                        this.show_feedback(message, cx);
                        if close {
                            window.remove_window();
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.draft().screen.target_stable_id;
        let Some(monitor) = self
            .snapshot
            .monitors
            .iter()
            .find(|m| m.stable_id == target)
        else {
            return;
        };
        let Some(model) = self.snapshot.recovery_requires_confirmation.clone() else {
            return;
        };
        let description=format!("请确认「{} · {}」是之前被调暗的原屏幕。同型号的其他屏幕也可能出现在列表中。仅恢复记录中的亮度，其他修改不会应用。",monitor.name,monitor.gdi_name);
        let weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (weak, model, target) = (weak.clone(), model.clone(), target.clone());
            dialog
                .confirm()
                .title("确认原来的物理屏幕")
                .description(description.clone())
                .ok_text("确认并恢复")
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.run(
                            Operation::Confirm {
                                target: target.clone(),
                                model: model.clone(),
                            },
                            false,
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }
}

#[cfg(test)]
mod tests;
