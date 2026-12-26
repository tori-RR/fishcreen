mod ddc;
mod preview;
use preview::Preview;
pub use preview::PreviewRequest;

use crate::{
    brightness_transition::{run_transition, RealClock, TimingPolicy},
    config::{self, AppSettings, Mode, Profile},
    native::{self, BrightnessHandle, Monitor, Overlay, Rect},
    overlay_animation::{opacity_alpha, OverlayAnimator, OverlayFrame},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const CURSOR_INTERVAL: Duration = Duration::from_millis(75);
// Bridge gaps between keystrokes even for immediate blackout. Longer leave
// delays run from the last input, not from the end of this grace period.
const TYPING_GRACE: Duration = Duration::from_secs(1);
const MONITOR_INTERVAL: Duration = Duration::from_secs(30);
const MONITOR_ERROR_INTERVAL: Duration = Duration::from_secs(3);
const MONITOR_EVENT_DEBOUNCE: Duration = Duration::from_millis(250);
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
const MAX_ATTEMPTS: u8 = 3;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub settings: AppSettings,
    pub monitors: Vec<Monitor>,
    pub status: String,
    pub screen_status: std::collections::HashMap<String, String>,
    pub brightness_dimmed: bool,
    pub overlay_opacity: f64,
    pub recovery_requires_confirmation: Option<String>,
}

pub struct Engine {
    commands: Sender<Command>,
    shared: Arc<Mutex<Snapshot>>,
    stopped: AtomicBool,
    controller: Mutex<Option<JoinHandle<()>>>,
}

enum Command {
    Preview(PreviewRequest),
    Apply(AppSettings, Sender<Result<(), String>>),
    Restore(Sender<Result<(), String>>),
    ConfirmRecovery(String, Sender<Result<(), String>>),
    Refresh(bool),
    Shutdown(Sender<()>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BrightnessIntent {
    Restored,
    Dimmed,
}

struct IntentTracker {
    current: BrightnessIntent,
    generation: Arc<AtomicU64>,
}

impl IntentTracker {
    fn new(generation: Arc<AtomicU64>) -> Self {
        Self {
            current: BrightnessIntent::Restored,
            generation,
        }
    }

    fn transition(&mut self, next: BrightnessIntent, force: bool) -> bool {
        if self.current == next && !force {
            return false;
        }
        self.current = next;
        self.generation.fetch_add(1, Ordering::AcqRel);
        true
    }
}

struct BrightnessRequest {
    generation: u64,
    target: String,
    intent: BrightnessIntent,
    profile: Profile,
    immediate: bool,
}

enum WorkerCommand {
    Change(BrightnessRequest),
    Shutdown(Sender<Result<(), String>>),
    ConfirmRecovery {
        target: String,
        generation: u64,
        reply: Sender<Result<(), String>>,
    },
}

struct Feedback {
    generation: u64,
    intent: BrightnessIntent,
    ddc_failure: Option<ddc::Failure>,
    outcome: Result<bool, String>,
    recovery_requires_confirmation: Option<String>,
    confirmation_reply: Option<Sender<Result<(), String>>>,
}

impl Engine {
    pub fn new(mut settings: AppSettings) -> Result<Arc<Self>, String> {
        settings.normalize();
        let monitors = native::enumerate_monitors().unwrap_or_default();
        let shared = Arc::new(Mutex::new(Snapshot {
            settings: settings.clone(),
            monitors,
            status: "正在启动 Rust 调光核心…".into(),
            screen_status: Default::default(),
            brightness_dimmed: false,
            overlay_opacity: 0.0,
            recovery_requires_confirmation: None,
        }));
        let runtime = Runtime::new(&settings, shared.clone())?;
        let (commands, receiver) = mpsc::channel();
        let engine = Arc::new(Self {
            commands,
            shared,
            stopped: AtomicBool::new(false),
            controller: Mutex::new(None),
        });
        let handle = thread::Builder::new()
            .name("fishcreen-control".into())
            .spawn(move || runtime.run(receiver))
            .map_err(|e| format!("启动调光线程失败：{e}"))?;
        *engine.controller.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        Ok(engine)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn apply_settings(&self, mut settings: AppSettings) -> Result<(), String> {
        if self.stopped.load(Ordering::Acquire) {
            return Err("调光核心已停止".into());
        }
        settings.normalize();
        let (reply, result) = mpsc::channel();
        self.commands
            .send(Command::Apply(settings, reply))
            .map_err(|_| "调光核心未响应".to_string())?;
        result
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "应用设置超时，请稍后重试".to_string())?
    }

    pub fn preview_blackout(&self, request: PreviewRequest) {
        if let Err(mpsc::SendError(Command::Preview(request))) =
            self.commands.send(Command::Preview(request))
        {
            let _ = request.errors.try_send("调光核心已停止".into());
        }
    }

    pub fn force_restore(&self) -> Result<(), String> {
        let (reply, result) = mpsc::channel();
        self.commands
            .send(Command::Restore(reply))
            .map_err(|_| "调光核心未响应".to_string())?;
        result
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "恢复请求超时".to_string())?
    }

    /// Called only after the user explicitly confirms the original physical panel.
    pub fn confirm_recovery_target(&self, target: String) -> Result<(), String> {
        if !native::is_concrete_monitor_id(&target) {
            return Err("请先选择原来的具体屏幕，再确认恢复".into());
        }
        if self.stopped.load(Ordering::Acquire) {
            return Err("调光核心已停止".into());
        }
        let (reply, result) = mpsc::channel();
        self.commands
            .send(Command::ConfirmRecovery(target, reply))
            .map_err(|_| "调光核心未响应".to_string())?;
        result
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| "确认恢复尚未完成，恢复记录已保留，请稍后检查状态".to_string())?
    }

    pub fn refresh_monitors(&self, probe_ddc: bool) {
        let _ = self.commands.send(Command::Refresh(probe_ddc));
    }

    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        let (reply, result) = mpsc::channel();
        if self.commands.send(Command::Shutdown(reply)).is_ok()
            && result.recv_timeout(Duration::from_secs(6)).is_err()
        {
            config::log_error("退出恢复超时；亮度恢复记录仍保留，下次启动继续恢复。");
        }
        if let Some(handle) = self
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// One cursor sample and monitor inventory drive all screens. Animations, DDC
// cancellation, retries and durable original brightness belong to one panel.
struct Runtime {
    preview: Option<Preview>,
    panels: Vec<Controller>,
    probes: ddc::Probes,
    shared: Arc<Mutex<Snapshot>>,
    next_cursor_check: Instant,
    next_monitor_refresh: Instant,
}

impl Runtime {
    fn new(settings: &AppSettings, shared: Arc<Mutex<Snapshot>>) -> Result<Self, String> {
        let mut panels = Vec::<Controller>::new();
        // A removed screen may still need recovery, even after a crash or reorder.
        for slot in recovery_slots(&config::data_dir())? {
            let recovery = load_recovery(slot);
            if matches!(recovery, Ok(None)) {
                continue;
            }
            let id = recovery
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|r| r.target.clone())
                .unwrap_or_default();
            if !id.is_empty() && panels.iter().any(|p| p.id.eq_ignore_ascii_case(&id)) {
                return Err("同一屏幕存在多份亮度恢复记录，已保留文件并停止自动调光".into());
            }
            let mut panel = Controller::new(settings, id, slot)?;
            panel.may_need_restore = true;
            panel.recovery_requires_confirmation = recovery
                .ok()
                .flatten()
                .and_then(|r| r.confirmation_target());
            panels.push(panel);
        }
        let now = Instant::now();
        let mut runtime = Self {
            preview: None,
            panels,
            probes: ddc::Probes::default(),
            shared,
            next_cursor_check: now,
            next_monitor_refresh: now,
        };
        runtime.panels.extend(runtime.prepare(settings)?);
        for panel in &mut runtime.panels {
            if panel.may_need_restore {
                panel.queue_brightness();
            }
        }
        Ok(runtime)
    }

    fn prepare(&self, settings: &AppSettings) -> Result<Vec<Controller>, String> {
        let mut added = Vec::new();
        for id in settings.targets() {
            if self.panels.iter().any(|p| p.id.eq_ignore_ascii_case(id)) {
                continue;
            }
            let slot = (0..)
                .find(|slot| self.panels.iter().chain(&added).all(|p| p.slot != *slot))
                .unwrap();
            added.push(Controller::new(settings, id.to_owned(), slot)?);
        }
        Ok(added)
    }

    fn apply(&mut self, mut settings: AppSettings) -> Result<(), String> {
        settings.normalize();
        let added = self.prepare(&settings)?;
        config::save(&settings)?;
        for panel in &mut self.panels {
            let next = settings.for_screen(&panel.id);
            let changed = panel.active != next.enabled
                || panel.settings.screen != next.screen
                || panel.settings.get_effective_profile() != next.get_effective_profile();
            if changed {
                panel.restore();
                panel.active = next.enabled;
                panel.window_policy = native::WindowPolicy::new(&next);
                if !panel.may_need_restore {
                    panel.status(mode_status(next.mode));
                }
            }
            panel.settings = next;
        }
        self.panels.extend(added);
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings = settings;
        self.refresh_monitors(false);
        self.publish();
        Ok(())
    }

    fn register_screens(&self, monitors: &[native::Monitor]) {
        let mut settings = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .clone();
        if settings.register_screens(monitors.iter().map(|m| m.stable_id.as_str())) {
            // Registration must not persist a temporary --paused override.
            if let Err(e) = config::load().and_then(|mut saved| {
                saved.register_screens(monitors.iter().map(|m| m.stable_id.as_str()));
                config::save(&saved)
            }) {
                config::log_error(&format!("保存新增屏幕失败：{e}"));
            }
            self.shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings = settings;
        }
    }

    fn refresh_monitors(&mut self, probe_ddc: bool) {
        let delay = match native::enumerate_monitors() {
            Ok(mut monitors) => {
                self.register_screens(&monitors);
                self.probes.refresh(&mut monitors, probe_ddc, |id| {
                    self.panels
                        .iter()
                        .any(|panel| panel.id.eq_ignore_ascii_case(id) && panel.operation_pending)
                });
                for panel in &mut self.panels {
                    panel.update_monitor(&monitors);
                }
                self.shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .monitors = monitors;
                MONITOR_INTERVAL
            }
            Err(error) => {
                for panel in &mut self.panels {
                    panel.update_monitor(&[]);
                    panel.status_error(&format!("刷新显示器失败：{error}"));
                }
                MONITOR_ERROR_INTERVAL
            }
        };
        self.next_monitor_refresh = Instant::now() + delay;
    }

    fn publish(&self) {
        let mut snapshot = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        snapshot.brightness_dimmed = self.panels.iter().any(|p| p.dimmed);
        snapshot
            .screen_status
            .retain(|id, _| self.panels.iter().any(|p| p.active && p.id == *id));
        for panel in self.panels.iter().filter(|p| p.active) {
            if snapshot.screen_status.get(&panel.id) != Some(&panel.status) {
                snapshot
                    .screen_status
                    .insert(panel.id.clone(), panel.status.clone());
            }
        }
        snapshot.overlay_opacity = self.panels.iter().map(|p| p.opacity).fold(0., f64::max);
        snapshot.recovery_requires_confirmation = self
            .panels
            .iter()
            .find_map(|p| p.recovery_requires_confirmation.clone());
        let count = self.panels.iter().filter(|p| p.active).count();
        let error = self
            .panels
            .iter()
            .find(|p| p.error && (p.active || p.may_need_restore));
        let message = if let Some(p) = error {
            if count == 1 && p.active {
                p.status.clone()
            } else {
                format!(
                    "{} · {}",
                    p.monitor.as_ref().map_or("未连接屏幕", |m| m.name.as_str()),
                    p.status
                )
            }
        } else if count > 1 {
            let online = self
                .panels
                .iter()
                .filter(|p| p.active && p.monitor.is_some())
                .count();
            let dimmed = self.panels.iter().filter(|p| p.active && p.dimmed).count();
            if dimmed > 0 {
                format!("{online}/{count} 块屏幕在线 · {dimmed} 块已调暗")
            } else {
                format!("{online}/{count} 块屏幕在线")
            }
        } else {
            self.panels
                .iter()
                .find(|p| p.active)
                .map(|p| p.status.clone())
                .unwrap_or_else(|| mode_status(Mode::Off).to_owned())
        };
        drop(snapshot);
        publish_status(
            &self.shared,
            &message,
            if error.is_some() {
                config::log_error
            } else {
                config::log
            },
        );
    }

    fn stop_preview(&mut self) {
        if let Some(preview) = self.preview.take() {
            for panel in &mut self.panels {
                if preview.covers(&panel.id) {
                    panel.reset_activity();
                }
            }
        }
    }

    fn start_preview(&mut self, request: PreviewRequest) {
        if request.errors.is_closed() {
            return;
        }
        self.stop_preview();
        let errors = request.errors.clone();
        match native::enumerate_monitors().and_then(|monitors| Preview::start(request, &monitors)) {
            Ok(preview) => {
                for panel in &mut self.panels {
                    if preview.covers(&panel.id) {
                        panel.hide_overlay();
                    }
                }
                self.preview = Some(preview);
            }
            Err(error) => {
                let _ = errors.try_send(error);
            }
        }
    }

    fn run(mut self, commands: Receiver<Command>) {
        self.refresh_monitors(true);
        let mut shutdown_reply = None;
        loop {
            let mut ddc_changed = self.probes.poll();
            for panel in &mut self.panels {
                panel.poll_events(&mut self.next_monitor_refresh);
                if let Some(failure) = panel.ddc_failure.take() {
                    self.probes.failed(&panel.id, failure);
                    ddc_changed = true;
                }
            }
            self.panels.retain(|p| p.active || p.may_need_restore);
            if Instant::now() >= self.next_monitor_refresh {
                self.refresh_monitors(false);
            } else if ddc_changed {
                let mut snapshot = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                for monitor in snapshot
                    .monitors
                    .iter_mut()
                    .chain(self.panels.iter_mut().filter_map(|p| p.monitor.as_mut()))
                {
                    monitor.ddc_brightness = self.probes.status(&monitor.stable_id);
                }
            }
            let now = Instant::now();
            if self
                .preview
                .as_mut()
                .is_some_and(|preview| !preview.advance(now))
            {
                self.stop_preview();
            }
            if now >= self.next_cursor_check {
                self.next_cursor_check = now + CURSOR_INTERVAL;
                let keyboard = native::keyboard::take_activity();
                let paused = self.panels.iter().any(|p| p.confirming_recovery);
                if !paused && self.panels.iter().any(|p| p.sampling()) {
                    let cursor = native::cursor_position();
                    let blocked = self
                        .panels
                        .iter()
                        .any(|p| p.may_need_restore && !native::is_concrete_monitor_id(&p.id));
                    for panel in &mut self.panels {
                        if panel.sampling()
                            && !self.preview.as_ref().is_some_and(|p| p.covers(&panel.id))
                        {
                            if let Some(point) = keyboard {
                                panel.keyboard_activity(now, point);
                            }
                            panel.check_cursor(now, &cursor, blocked);
                        }
                    }
                }
            }
            for panel in &mut self.panels {
                panel.animate_overlay(Instant::now());
                if !panel.operation_pending
                    && panel.attempts < MAX_ATTEMPTS
                    && panel.retry_after.is_some_and(|at| Instant::now() >= at)
                {
                    panel.retry_brightness();
                }
            }
            self.publish();
            let now = Instant::now();
            let timeout = self
                .panels
                .iter()
                .map(|p| p.next_wait(now, self.next_cursor_check, self.next_monitor_refresh))
                .chain(
                    self.preview
                        .as_ref()
                        .and_then(Preview::deadline)
                        .map(|at| at.saturating_duration_since(now).min(CURSOR_INTERVAL)),
                )
                .min()
                .unwrap_or(CURSOR_INTERVAL);
            match commands.recv_timeout(timeout) {
                Ok(Command::Preview(request)) => self.start_preview(request),
                Ok(Command::Apply(settings, reply)) => {
                    self.stop_preview();
                    let _ = reply.send(self.apply(settings));
                }
                Ok(Command::Restore(reply)) => {
                    self.stop_preview();
                    for panel in &mut self.panels {
                        panel.restore();
                    }
                    let _ = reply.send(Ok(()));
                }
                Ok(Command::ConfirmRecovery(target, reply)) => {
                    self.stop_preview();
                    if self
                        .panels
                        .iter()
                        .any(|p| p.id.eq_ignore_ascii_case(&target) && p.may_need_restore)
                    {
                        let _ = reply.send(Err("所选屏幕已有待恢复的亮度记录".into()));
                    } else if let Some(panel) = self
                        .panels
                        .iter_mut()
                        .find(|p| p.recovery_requires_confirmation.is_some())
                    {
                        panel.confirm_recovery(target, reply);
                    } else {
                        let _ = reply.send(Err("没有待确认的旧亮度恢复记录".into()));
                    }
                }
                Ok(Command::Refresh(probe_ddc)) => self.refresh_monitors(probe_ddc),
                Ok(Command::Shutdown(reply)) => {
                    shutdown_reply = Some(reply);
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        // Dispatch all restores before waiting, so slow displays share one deadline.
        self.stop_preview();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut results = Vec::new();
        for panel in &mut self.panels {
            panel.generation.fetch_add(1, Ordering::AcqRel);
            let (done, result) = mpsc::channel();
            let _ = panel.worker.send(WorkerCommand::Shutdown(done));
            results.push(result);
        }
        for panel in &mut self.panels {
            panel.hide_overlay();
        }
        for result in results {
            match result.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Ok(())) => config::log("退出亮度恢复完成。"),
                Ok(Err(error)) => config::log_error(&format!("退出恢复失败：{error}")),
                Err(_) => config::log_error("DDC 退出恢复未在 5 秒内完成；保留恢复记录。"),
            }
        }
        if let Some(reply) = shutdown_reply {
            let _ = reply.send(());
        }
    }
}

struct Controller {
    settings: AppSettings,
    window_policy: native::WindowPolicy,
    overlay: Overlay,
    slot: usize,
    id: String,
    active: bool,
    monitor: Option<Monitor>,
    dimmed: bool,
    ddc_failure: Option<ddc::Failure>,
    recovery_requires_confirmation: Option<String>,
    status: String,
    error: bool,
    generation: Arc<AtomicU64>,
    worker: Sender<WorkerCommand>,
    feedback: Receiver<Feedback>,
    previous_cursor: Option<(i32, i32)>,
    last_activity: Instant,
    typing_until: Instant,
    outside_since: Option<Instant>,
    intent: IntentTracker,
    operation_pending: bool,
    may_need_restore: bool,
    attempts: u8,
    retry_after: Option<Instant>,
    immediate_restore: bool,
    opacity: f64,
    overlay_bounds: Option<Rect>,
    overlay_animation: OverlayAnimator,
    input_available: bool,
    system_events: Option<Receiver<native::SystemEvent>>,
    suspended: bool,
    confirming_recovery: bool,
}

impl Controller {
    fn new(settings: &AppSettings, id: String, slot: usize) -> Result<Self, String> {
        let mut overlay = Overlay::new()?;
        let system_events = overlay.take_system_events();
        let (worker, requests) = mpsc::channel();
        let (feedback_sender, feedback) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = generation.clone();
        thread::Builder::new()
            .name(format!("fishcreen-ddc-{slot}"))
            .spawn(move || brightness_worker(slot, requests, feedback_sender, worker_generation))
            .map_err(|e| format!("启动 DDC 线程失败：{e}"))?;
        let now = Instant::now();
        let settings = settings.for_screen(&id);
        Ok(Self {
            active: settings.enabled,
            slot,
            id,
            monitor: None,
            dimmed: false,
            ddc_failure: None,
            recovery_requires_confirmation: None,
            status: mode_status(settings.mode).to_owned(),
            error: false,
            window_policy: native::WindowPolicy::new(&settings),
            settings,
            overlay,
            generation: generation.clone(),
            worker,
            feedback,
            previous_cursor: None,
            last_activity: now,
            typing_until: now,
            outside_since: None,
            intent: IntentTracker::new(generation),
            operation_pending: false,
            may_need_restore: false,
            attempts: 0,
            retry_after: None,
            immediate_restore: true,
            opacity: 0.0,
            overlay_bounds: None,
            overlay_animation: OverlayAnimator::default(),
            input_available: true,
            system_events,
            suspended: false,
            confirming_recovery: false,
        })
    }

    fn restore(&mut self) {
        self.transition(BrightnessIntent::Restored, true, true);
        self.hide_overlay();
        self.reset_activity();
    }

    fn poll_events(&mut self, next_monitor_refresh: &mut Instant) {
        while let Ok(feedback) = self.feedback.try_recv() {
            self.receive_feedback(feedback);
            if !self.operation_pending
                && self
                    .monitor
                    .as_ref()
                    .is_some_and(|m| m.ddc_brightness.is_none())
            {
                // The first probe may have been deferred during startup recovery.
                *next_monitor_refresh = Instant::now();
            }
        }
        let events: Vec<_> = self
            .system_events
            .as_ref()
            .map(|events| events.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            match event {
                native::SystemEvent::Suspend | native::SystemEvent::SessionEnding => {
                    self.suspended = true;
                    self.hide_overlay();
                    self.transition(BrightnessIntent::Restored, true, true);
                }
                native::SystemEvent::Resume => {
                    self.suspended = false;
                    self.reset_activity();
                    *next_monitor_refresh = Instant::now();
                    if self.may_need_restore {
                        self.transition(BrightnessIntent::Restored, true, true);
                    }
                }
                native::SystemEvent::OverlayInvalidated => {
                    // The native thread already hid the failed overlay. Drop the
                    // cached frame so the next idle check can recreate it.
                    self.opacity = 0.0;
                    self.overlay_bounds = None;
                    self.overlay_animation.reset();
                    self.status_error("黑幕区域更新失败，将自动重试");
                }
                native::SystemEvent::DisplayChanged => {
                    *next_monitor_refresh =
                        display_refresh_deadline(*next_monitor_refresh, Instant::now());
                }
            }
        }
    }

    fn confirm_recovery(&mut self, target: String, reply: Sender<Result<(), String>>) {
        self.hide_overlay();
        self.reset_activity();
        self.intent.transition(BrightnessIntent::Restored, true);
        self.immediate_restore = true;
        self.operation_pending = true;
        self.confirming_recovery = true;
        self.may_need_restore = true;
        self.attempts = 1;
        self.retry_after = None;
        self.status("正在确认原屏幕并恢复记录的亮度…");
        if let Err(error) = self.worker.send(WorkerCommand::ConfirmRecovery {
            target,
            generation: self.generation.load(Ordering::Acquire),
            reply,
        }) {
            self.operation_pending = false;
            self.confirming_recovery = false;
            if let WorkerCommand::ConfirmRecovery { reply, .. } = error.0 {
                let _ = reply.send(Err("DDC 线程已停止".into()));
            }
        }
    }

    fn status(&mut self, message: &str) {
        self.error = false;
        self.status = message.to_owned();
    }

    fn status_error(&mut self, message: &str) {
        self.status(message);
        self.error = true;
    }

    fn reset_activity(&mut self) {
        self.last_activity = Instant::now();
        self.typing_until = self.last_activity;
        self.outside_since = None;
        self.previous_cursor = None;
    }

    fn update_monitor(&mut self, monitors: &[Monitor]) {
        let previous = self.monitor.is_some();
        self.monitor = monitors
            .iter()
            .find(|m| m.stable_id.eq_ignore_ascii_case(&self.id))
            .cloned();
        if previous && self.monitor.is_none() {
            self.restore();
        } else if !previous && self.monitor.is_some() {
            self.reset_activity();
            if self.may_need_restore && !self.operation_pending {
                self.transition(BrightnessIntent::Restored, true, true);
            } else if !self.may_need_restore {
                self.status(mode_status(self.settings.mode));
            }
        }
        if self.active && self.monitor.is_none() && !self.may_need_restore {
            self.status(if native::is_concrete_monitor_id(&self.id) {
                "未找到已选择的屏幕，已暂停自动暗屏"
            } else {
                "旧版屏幕选择需在设置中重新选择具体屏幕，已暂停自动暗屏"
            });
        }
    }

    fn sampling(&self) -> bool {
        self.active
            && self.monitor.is_some()
            && cursor_sampling_allowed(self.settings.mode, self.suspended, self.confirming_recovery)
    }

    fn keyboard_activity(&mut self, now: Instant, (x, y): (i32, i32)) {
        if self
            .monitor
            .as_ref()
            .is_some_and(|m| m.bounds.contains(x, y))
        {
            self.last_activity = now;
            self.typing_until = now + TYPING_GRACE;
            self.outside_since = None;
        }
    }

    fn check_cursor(&mut self, now: Instant, sample: &Result<(i32, i32), String>, blocked: bool) {
        let cursor = match sample {
            Ok(cursor) => {
                if !self.input_available {
                    self.reset_activity();
                    self.input_available = true;
                }
                *cursor
            }
            Err(error) => {
                if self.input_available {
                    self.input_available = false;
                    self.hide_overlay();
                    self.transition(BrightnessIntent::Restored, true, true);
                    self.status_error(&format!("输入桌面不可用，已暂停暗屏：{error}"));
                }
                return;
            }
        };
        let Some(target) = self.monitor.as_ref() else {
            return;
        };
        let inside = target.bounds.contains(cursor.0, cursor.1);
        let profile = self.settings.get_effective_profile();
        if self.previous_cursor != Some(cursor) {
            self.previous_cursor = Some(cursor);
            self.last_activity = now;
        }
        let outside_ms = if inside {
            self.outside_since = None;
            0
        } else {
            now.duration_since(*self.outside_since.get_or_insert(now))
                .as_millis() as u64
        };
        let idle_ms = now.duration_since(self.last_activity).as_millis() as u64;
        let focused = inside || now < self.typing_until;
        let actions = cursor_actions(&self.settings, focused, outside_ms, idle_ms, &profile);
        if let Some(intent) = actions.brightness.filter(|_| !blocked) {
            self.transition(intent, false, false);
        }
        // Decide once per sample. Movement on another screen must not
        // reverse and restart an in-progress leave animation.
        if actions.blackout {
            let started =
                if let Some(left) = self.outside_since.filter(|_| profile.blackout_on_leave) {
                    left + Duration::from_millis(profile.blackout_leave_delay_milliseconds.into())
                } else {
                    self.last_activity
                        + Duration::from_millis(profile.idle_blackout_milliseconds.into())
                };
            self.overlay_animation.set_target(
                1.0,
                profile.close_duration(),
                started.max(self.typing_until),
            );
        } else {
            let recovery = Duration::from_millis(profile.blackout_recovery_milliseconds.into());
            self.overlay_animation.set_target(0.0, recovery, now);
        }
    }

    fn can_dim(&self) -> bool {
        self.active
            && self.settings.hardware_dimming_enabled
            && self
                .monitor
                .as_ref()
                .is_some_and(|m| m.ddc_brightness == Some(true))
    }

    fn transition(&mut self, intent: BrightnessIntent, immediate: bool, force: bool) {
        if intent == BrightnessIntent::Dimmed && !self.can_dim() {
            return;
        }
        // Repeated cursor samples are not a new operation and must not cancel restoration.
        if !self.intent.transition(intent, force) {
            return;
        }
        self.immediate_restore = immediate;
        self.confirming_recovery = false;
        self.operation_pending = false;
        self.attempts = 0;
        self.retry_after = None;
        if intent == BrightnessIntent::Dimmed {
            self.may_need_restore = true;
        }
        // A forced transition cancels in-flight work even when dimming is now off.
        // Only send a restore if a dim was attempted or a recovery record exists.
        if self.may_need_restore {
            self.queue_brightness();
        }
    }

    fn retry_brightness(&mut self) {
        // A manual DDC refresh can invalidate a queued dim retry. A previous
        // attempt may still need to restore the original hardware brightness.
        if self.intent.current == BrightnessIntent::Dimmed && !self.can_dim() {
            self.transition(BrightnessIntent::Restored, true, true);
        } else {
            self.queue_brightness();
        }
    }

    fn queue_brightness(&mut self) {
        self.operation_pending = true;
        self.retry_after = None;
        self.attempts += 1;
        let request = BrightnessRequest {
            generation: self.generation.load(Ordering::Acquire),
            target: self.id.clone(),
            intent: self.intent.current,
            profile: self.settings.get_effective_profile(),
            immediate: self.immediate_restore,
        };
        self.status(match self.intent.current {
            BrightnessIntent::Dimmed => "正在降低目标屏幕亮度…",
            BrightnessIntent::Restored => "正在恢复目标屏幕亮度…",
        });
        if self.worker.send(WorkerCommand::Change(request)).is_err() {
            self.operation_pending = false;
            self.status_error("DDC 线程已停止，请重新启动 fishcreen");
        }
    }

    fn receive_feedback(&mut self, feedback: Feedback) {
        if feedback.generation != self.generation.load(Ordering::Acquire) {
            if let Some(reply) = feedback.confirmation_reply {
                let _ = reply.send(Err(
                    "确认恢复被较新的操作取消，请检查当前状态；未完成时记录仍保留".into(),
                ));
            }
            return;
        }
        self.operation_pending = false;
        self.confirming_recovery = false;
        if let Some(failure) = feedback.ddc_failure {
            // A monitor can report a valid range and still reject writes.
            // Stop new dim attempts, but preserve any outstanding recovery.
            self.ddc_failure = Some(failure);
            self.transition(BrightnessIntent::Restored, true, true);
            return;
        }
        let confirmation_result = match &feedback.outcome {
            Ok(true) => Ok(()),
            Ok(false) => Err("确认恢复已取消，未完成的恢复记录仍保留".into()),
            Err(error) => Err(error.clone()),
        };
        let requires_confirmation = feedback.recovery_requires_confirmation.is_some();
        self.recovery_requires_confirmation = feedback.recovery_requires_confirmation;
        match feedback.outcome {
            Ok(completed) => {
                if completed {
                    let dimmed = feedback.intent == BrightnessIntent::Dimmed;
                    self.dimmed = dimmed;
                    if !dimmed {
                        self.may_need_restore = false;
                    }
                    self.status(if dimmed {
                        "目标屏幕已调至最低亮度"
                    } else {
                        "目标屏幕亮度已恢复"
                    });
                }
            }
            Err(error) => {
                if requires_confirmation {
                    self.attempts = MAX_ATTEMPTS;
                    self.retry_after = None;
                    self.status_error(&format!("{error}；请在设置中选择原屏幕并确认恢复"));
                } else if self.attempts < MAX_ATTEMPTS {
                    self.retry_after = Some(Instant::now() + RETRY_INTERVAL);
                    self.status_error(&format!(
                        "{error}；2 秒后重试（{}/{MAX_ATTEMPTS}）",
                        self.attempts
                    ));
                } else {
                    self.status_error(&format!("{error}；已停止重试，可点击立即恢复"));
                }
            }
        }
        if let Some(reply) = feedback.confirmation_reply {
            let _ = reply.send(confirmation_result);
        }
    }

    fn set_overlay(&mut self, target: &Monitor, opacity: f64) {
        if opacity <= 0.0 {
            if self.overlay_bounds.is_some() || self.opacity > 0.0 {
                let _ = self.overlay.hide();
            }
            self.opacity = 0.0;
            self.overlay_bounds = None;
            return;
        }
        let profile = self.settings.get_effective_profile();
        let same_frame = if profile.blackout_style.has_slats() {
            opacity == self.opacity
        } else {
            opacity_alpha(opacity) == opacity_alpha(self.opacity)
        };
        if same_frame && self.overlay_bounds.as_ref() == Some(&target.bounds) {
            return;
        }
        match self.overlay.cover(
            target.bounds.clone(),
            OverlayFrame::from_profile(&profile, opacity),
            self.window_policy.clone(),
        ) {
            Ok(()) => {
                self.opacity = opacity;
                self.overlay_bounds = Some(target.bounds.clone());
            }
            Err(error) => {
                // Clear the animation intent as well as its cached frame, so a
                // failed final frame is retried by the next policy sample.
                self.hide_overlay();
                self.status_error(&format!("黑幕显示失败：{error}"));
            }
        }
    }

    fn hide_overlay(&mut self) {
        self.overlay_animation.reset();
        self.opacity = 0.0;
        self.overlay_bounds = None;
        let _ = self.overlay.hide();
    }

    fn animate_overlay(&mut self, now: Instant) {
        let frame = self.overlay_animation.tick(now);
        if frame.is_none() && self.opacity <= 0.0 {
            return;
        }
        if let Some(target) = self.monitor.clone() {
            if let Some(opacity) = overlay_frame_for_target(
                frame,
                self.opacity,
                self.overlay_bounds.as_ref(),
                &target.bounds,
            ) {
                self.set_overlay(&target, opacity);
            }
        } else {
            self.hide_overlay();
        }
    }

    fn next_wait(&self, now: Instant, cursor: Instant, monitor: Instant) -> Duration {
        let retry = if !self.operation_pending && self.attempts < MAX_ATTEMPTS {
            self.retry_after
        } else {
            None
        };
        controller_wait(
            now,
            cursor,
            monitor,
            self.overlay_animation.next_deadline(),
            retry,
        )
    }
}

fn publish_status(shared: &Mutex<Snapshot>, message: &str, log: impl FnOnce(&str)) {
    let changed = {
        let mut snapshot = shared.lock().unwrap_or_else(|error| error.into_inner());
        if snapshot.status == message {
            false
        } else {
            snapshot.status = message.into();
            true
        }
    };
    // File I/O must never hold the snapshot lock needed by the UI and tray.
    if changed {
        log(message);
    }
}

fn display_refresh_deadline(current: Instant, now: Instant) -> Instant {
    current.min(now + MONITOR_EVENT_DEBOUNCE)
}

fn overlay_frame_for_target(
    animation_frame: Option<f64>,
    current_opacity: f64,
    current_bounds: Option<&Rect>,
    target_bounds: &Rect,
) -> Option<f64> {
    animation_frame.or_else(|| {
        (current_opacity > 0.0 && current_bounds != Some(target_bounds)).then_some(current_opacity)
    })
}

fn controller_wait(
    now: Instant,
    cursor: Instant,
    monitor: Instant,
    animation: Option<Instant>,
    retry: Option<Instant>,
) -> Duration {
    let deadline = animation
        .into_iter()
        .chain(retry)
        .fold(cursor.min(monitor), Instant::min);
    deadline.saturating_duration_since(now)
}

fn mode_status(mode: Mode) -> &'static str {
    match mode {
        Mode::Daily => "日常模式已启用",
        Mode::Movie => "观影模式已启用",
        Mode::Custom => "自定义模式已启用",
        Mode::Off => "自动暗屏已关闭",
    }
}

fn cursor_sampling_allowed(mode: Mode, suspended: bool, confirming_recovery: bool) -> bool {
    mode != Mode::Off && !suspended && !confirming_recovery
}

struct CursorActions {
    brightness: Option<BrightnessIntent>,
    blackout: bool,
}

fn cursor_actions(
    settings: &AppSettings,
    inside: bool,
    outside_ms: u64,
    idle_ms: u64,
    profile: &Profile,
) -> CursorActions {
    let away = !inside && outside_ms >= u64::from(profile.leave_delay_milliseconds);
    let idle =
        settings.idle_blackout_enabled && idle_ms >= u64::from(profile.idle_blackout_milliseconds);
    // Outside the screen, a shorter idle timeout must not cut the leave delay short.
    let blackout = settings.idle_blackout_enabled
        && settings.mode != Mode::Off
        && if !inside && profile.blackout_on_leave {
            outside_ms >= u64::from(profile.blackout_leave_delay_milliseconds)
        } else {
            idle
        };
    let brightness = if !settings.hardware_dimming_enabled || settings.mode == Mode::Off {
        None
    } else if away || idle {
        Some(BrightnessIntent::Dimmed)
    } else if inside {
        Some(BrightnessIntent::Restored)
    } else {
        None
    };
    CursorActions {
        brightness,
        blackout,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrightnessRange {
    minimum: u32,
    maximum: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LegacyRecovery {
    target: String,
    brightness: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recovery {
    version: u32,
    target: String,
    brightness: u32,
    range: Option<BrightnessRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_source: Option<LegacyRecovery>,
}

impl Recovery {
    fn confirmation_target(&self) -> Option<String> {
        (self.version == 1 && !native::is_concrete_monitor_id(&self.target))
            .then(|| self.target.clone())
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 2 || !native::is_concrete_monitor_id(&self.target) {
            return Err("亮度恢复记录版本或设备身份无效，已保留原文件".into());
        }
        let Some(range) = &self.range else {
            return Err("亮度恢复记录缺少原量程，已保留原文件".into());
        };
        if range.minimum > range.maximum
            || self.brightness < range.minimum
            || self.brightness > range.maximum
        {
            return Err("亮度恢复记录量程无效，已保留原文件".into());
        }
        if let Some(legacy) = &self.legacy_source {
            if legacy.brightness != self.brightness
                || !native::monitor_model_id(&self.target)
                    .is_some_and(|model| model.eq_ignore_ascii_case(&legacy.target))
            {
                return Err("恢复记录的旧型号绑定无效，已保留原文件".into());
            }
        }
        Ok(())
    }

    fn validate_range(&self, current: &native::Brightness) -> Result<(), String> {
        if current.minimum > current.maximum {
            return Err("显示器返回了无效的亮度量程，未恢复亮度".into());
        }
        if let Some(range) = &self.range {
            if range.minimum != current.minimum || range.maximum != current.maximum {
                return Err("显示器亮度量程与原记录不同，已保留恢复记录，未写入亮度".into());
            }
        }
        if !(current.minimum..=current.maximum).contains(&self.brightness) {
            return Err("原亮度不在当前显示器量程内，已保留恢复记录，未写入亮度".into());
        }
        Ok(())
    }
}

// Slot zero keeps the single-screen format. Additional slots are assigned
// by the controller, never by display order. The record's device ID is authoritative.
fn recovery_slots(dir: &std::path::Path) -> Result<Vec<usize>, String> {
    let mut slots = vec![0];
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(slots),
        Err(e) => return Err(format!("无法枚举亮度恢复记录：{e}")),
    };
    for entry in entries {
        let name = entry
            .map_err(|e| format!("无法读取亮度恢复记录目录：{e}"))?
            .file_name();
        let name = name.to_string_lossy();
        if let Some(slot) = name
            .strip_prefix("brightness-recovery-screen-")
            .and_then(|v| v.strip_suffix(".json"))
            .and_then(|v| v.parse::<usize>().ok())
        {
            if slot > 0 && name == format!("brightness-recovery-screen-{slot}.json") {
                slots.push(slot);
            }
        }
    }
    slots.sort_unstable();
    Ok(slots)
}

fn recovery_paths(slot: usize) -> Vec<PathBuf> {
    if slot != 0 {
        return vec![config::data_dir().join(format!("brightness-recovery-screen-{slot}.json"))];
    }
    vec![
        config::data_dir().join("brightness-recovery-v2.json"),
        config::data_dir().join("brightness-recovery.txt"),
        config::legacy_data_dir().join("brightness-recovery.txt"),
    ]
}

fn load_recovery(slot: usize) -> Result<Option<Recovery>, String> {
    for path in recovery_paths(slot) {
        match fs::read_to_string(&path) {
            Ok(text) => return parse_recovery(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("读取亮度恢复记录失败：{e}")),
        }
    }
    Ok(None)
}

fn parse_recovery(text: &str) -> Result<Recovery, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.starts_with('{') {
        let record: Recovery = serde_json::from_str(text)
            .map_err(|_| "亮度恢复记录损坏，已保留原文件，请检查数据目录".to_string())?;
        record.validate()?;
        return Ok(record);
    }
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let target = lines.next().unwrap_or_default().trim();
    let brightness = lines
        .next()
        .unwrap_or_default()
        .trim()
        .parse::<u32>()
        .map_err(|_| "亮度恢复记录损坏，已保留原文件，请检查数据目录".to_string())?;
    if target.is_empty() || lines.any(|line| !line.trim().is_empty()) {
        return Err("亮度恢复记录没有目标显示器，已保留原文件".into());
    }
    Ok(Recovery {
        version: 1,
        target: target.into(),
        brightness,
        range: None,
        legacy_source: None,
    })
}

fn save_recovery(slot: usize, record: &Recovery) -> Result<(), String> {
    save_recovery_at(&recovery_paths(slot)[0], record)
}

fn save_recovery_at(path: &std::path::Path, record: &Recovery) -> Result<(), String> {
    record.validate()?;
    match fs::read_to_string(path) {
        Ok(text) if parse_recovery(&text).as_ref() == Ok(record) => return Ok(()),
        Ok(_) => return Err("存在不同的未完成恢复记录，已保留原文件，拒绝覆盖".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("读取已有恢复记录失败：{error}")),
    }
    let bytes = serde_json::to_vec_pretty(record).map_err(|error| error.to_string())?;
    config::atomic_write(path, &bytes)
}

fn backup_legacy_recovery_at(paths: &[PathBuf], record: &Recovery) -> Result<Vec<PathBuf>, String> {
    let mut backups = Vec::new();
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%f");
    for path in paths {
        match fs::read(path) {
            Ok(bytes) => {
                let matches = std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| parse_recovery(text).ok())
                    .is_some_and(|candidate| candidate == *record);
                if matches {
                    let backup = path.with_extension(format!("txt.confirmed-{stamp}.bak"));
                    if backup.exists() {
                        return Err("旧恢复记录备份已存在，请稍后重试；原记录未删除".into());
                    }
                    config::atomic_write(&backup, &bytes)?;
                    if fs::read(&backup).map_err(|error| error.to_string())? != bytes {
                        return Err("旧恢复记录备份核对失败，原记录未删除".into());
                    }
                    backups.push(backup);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("备份旧恢复记录失败：{error}")),
        }
    }
    if backups.is_empty() {
        return Err("旧恢复记录原件已变化或不存在，请重新启动并核对；未执行恢复".into());
    }
    Ok(backups)
}

fn may_clear_recovery(candidate: &Recovery, restored: &Recovery) -> bool {
    if candidate == restored {
        return true;
    }
    candidate.version == 1
        && restored.legacy_source.as_ref().is_some_and(|legacy| {
            candidate.target == legacy.target && candidate.brightness == legacy.brightness
        })
}

fn clear_recovery(slot: usize, record: &Recovery) -> Result<(), String> {
    clear_recovery_at(&recovery_paths(slot), record)
}

fn clear_recovery_at(paths: &[PathBuf], record: &Recovery) -> Result<(), String> {
    // Keep the authoritative v2 record until any matching legacy original has
    // been cleared. A failed cleanup can then safely resume using exact identity.
    for path in paths.iter().rev() {
        match fs::read_to_string(path) {
            Ok(text) => {
                // Never remove a record for another monitor or an externally replaced value.
                if parse_recovery(&text)
                    .as_ref()
                    .is_ok_and(|candidate| may_clear_recovery(candidate, record))
                {
                    fs::remove_file(path).map_err(|e| format!("清理亮度恢复记录失败：{e}"))?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("读取恢复记录失败：{e}")),
        }
    }
    Ok(())
}

fn brightness_worker(
    slot: usize,
    requests: Receiver<WorkerCommand>,
    feedback: Sender<Feedback>,
    generation: Arc<AtomicU64>,
) {
    let mut original = None;
    while let Ok(command) = requests.recv() {
        match command {
            WorkerCommand::Change(request) => {
                if generation.load(Ordering::Acquire) != request.generation {
                    continue;
                }
                let mut ddc_failure = None;
                let outcome = brightness_operation(
                    slot,
                    &request,
                    &mut original,
                    &generation,
                    &mut ddc_failure,
                );
                if let Err(error) = &outcome {
                    config::log_error(&format!("DDC 操作失败：{error}"));
                }
                let _ = feedback.send(Feedback {
                    generation: request.generation,
                    intent: request.intent,
                    ddc_failure,
                    outcome,
                    recovery_requires_confirmation: original
                        .as_ref()
                        .and_then(Recovery::confirmation_target),
                    confirmation_reply: None,
                });
            }
            WorkerCommand::ConfirmRecovery {
                target,
                generation: expected,
                reply,
            } => {
                let outcome = if cancelled(Some((&generation, expected))) {
                    Err("确认恢复请求已被较新的操作取消，恢复记录未删除".into())
                } else {
                    confirm_legacy_recovery(slot, &target, &mut original, (&generation, expected))
                };
                let _ = feedback.send(Feedback {
                    generation: expected,
                    intent: BrightnessIntent::Restored,
                    ddc_failure: None,
                    outcome,
                    recovery_requires_confirmation: original
                        .as_ref()
                        .and_then(Recovery::confirmation_target),
                    confirmation_reply: Some(reply),
                });
            }
            WorkerCommand::Shutdown(done) => {
                let result = restore_original(slot, &mut original, 0, 1, None).map(|_| ());
                let _ = done.send(result);
                break;
            }
        }
    }
    if original.is_some() {
        if let Err(error) = restore_original(slot, &mut original, 0, 1, None) {
            config::log_error(&format!("DDC 线程结束时恢复失败，保留恢复记录：{error}"));
        }
    }
}

fn brightness_operation(
    slot: usize,
    request: &BrightnessRequest,
    original: &mut Option<Recovery>,
    generation: &AtomicU64,
    ddc_failure: &mut Option<ddc::Failure>,
) -> Result<bool, String> {
    let cancel = Some((generation, request.generation));
    if request.intent == BrightnessIntent::Restored {
        return restore_original(
            slot,
            original,
            if request.immediate {
                0
            } else {
                request.profile.brightness_recovery_milliseconds
            },
            request.profile.brightness_recovery_frames,
            cancel,
        );
    }
    if original.is_none() {
        *original = load_recovery(slot)?;
    }
    if original
        .as_ref()
        .is_some_and(|r| !r.target.eq_ignore_ascii_case(&request.target))
    {
        // Finish recovery on the previous monitor before capturing another original value.
        restore_original(slot, original, 0, 1, None)?;
    }
    if cancelled(cancel) {
        return Ok(false);
    }
    let handle = BrightnessHandle::open(&request.target)
        .inspect_err(|_| *ddc_failure = Some(ddc::Failure::Read))?;
    let brightness = handle
        .read()
        .inspect_err(|_| *ddc_failure = Some(ddc::Failure::Read))?;
    if original.is_none() {
        let record = Recovery {
            version: 2,
            target: handle.target_id().into(),
            brightness: brightness.current,
            range: Some(BrightnessRange {
                minimum: brightness.minimum,
                maximum: brightness.maximum,
            }),
            legacy_source: None,
        };
        save_recovery(slot, &record)?;
        *original = Some(record);
    }
    let duration = if request.profile.brightness_fade_enabled {
        request.profile.brightness_fade_duration_milliseconds
    } else {
        0
    };
    fade_brightness(
        &handle,
        brightness.current,
        brightness.minimum,
        duration,
        request.profile.brightness_fade_frames,
        request.profile.brightness_fade_exponent,
        TimingPolicy::PreserveSteps,
        cancel,
    )
    .inspect_err(|_| *ddc_failure = Some(ddc::Failure::Write))
}

fn restore_original(
    slot: usize,
    original: &mut Option<Recovery>,
    duration_ms: u32,
    frames: u32,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<bool, String> {
    if original.is_none() {
        *original = load_recovery(slot)?;
    }
    let Some(record) = original.clone() else {
        return Ok(true);
    };
    if cancelled(cancel) {
        return Ok(false);
    }
    if record.confirmation_target().is_some() {
        return Err("旧亮度恢复记录只有型号，无法确认原物理屏幕，已保留记录且未写入亮度".into());
    }
    let handle = BrightnessHandle::open(&record.target)?;
    let current = handle.read()?;
    record.validate_range(&current)?;
    let target = record.brightness;
    let outcome = fade_brightness(
        &handle,
        current.current,
        target,
        duration_ms,
        frames,
        1.0,
        TimingPolicy::SkipExpired,
        cancel,
    );
    if !complete_recovery(original, &record, outcome, |record| {
        clear_recovery(slot, record)
    })? {
        return Ok(false);
    }
    config::log(&format!(
        "已恢复 {} 原亮度 {target}，并读回验证。",
        record.target
    ));
    Ok(true)
}

fn complete_recovery(
    original: &mut Option<Recovery>,
    record: &Recovery,
    verified: Result<bool, String>,
    clear: impl FnOnce(&Recovery) -> Result<(), String>,
) -> Result<bool, String> {
    if !verified? {
        return Ok(false);
    }
    clear(record)?;
    *original = None;
    Ok(true)
}

fn bind_legacy_recovery(
    record: &Recovery,
    target: &str,
    brightness: &native::Brightness,
) -> Result<Recovery, String> {
    if record.confirmation_target().is_none() {
        return Err("当前恢复记录已有具体设备身份，无需重新绑定".into());
    }
    if !native::monitor_model_id(target)
        .is_some_and(|model| model.eq_ignore_ascii_case(&record.target))
    {
        return Err("所选屏幕型号与旧恢复记录不一致，未绑定且未写入亮度".into());
    }
    record.validate_range(brightness)?;
    Ok(Recovery {
        version: 2,
        target: target.into(),
        brightness: record.brightness,
        range: Some(BrightnessRange {
            minimum: brightness.minimum,
            maximum: brightness.maximum,
        }),
        legacy_source: Some(LegacyRecovery {
            target: record.target.clone(),
            brightness: record.brightness,
        }),
    })
}

fn confirm_legacy_recovery(
    slot: usize,
    target: &str,
    original: &mut Option<Recovery>,
    cancel: (&AtomicU64, u64),
) -> Result<bool, String> {
    if original.is_none() {
        *original = load_recovery(slot)?;
    }
    let record = original
        .as_ref()
        .ok_or_else(|| "没有待确认的旧亮度恢复记录".to_string())?;
    // No hardware call is made before establishing that this is a legacy
    // record requiring the explicit user confirmation represented by this API.
    if record.confirmation_target().is_none() {
        return Err("当前恢复记录已有具体设备身份，无需重新绑定".into());
    }
    let handle = BrightnessHandle::open(target)?;
    if !handle.model_id().eq_ignore_ascii_case(&record.target) {
        return Err("所选屏幕型号与旧恢复记录不一致，未绑定且未写入亮度".into());
    }
    let brightness = handle.read()?;
    record.validate_range(&brightness)?;
    if cancelled(Some(cancel)) {
        return Err("确认恢复请求已取消，旧恢复记录保持不变".into());
    }
    let rebound = bind_legacy_recovery(record, handle.target_id(), &brightness)?;
    // The old text file remains intact until the newly bound operation has
    // finished and read back successfully. Failed writes do not alter `original`.
    backup_legacy_recovery_at(&recovery_paths(slot)[1..], record)?;
    save_recovery(slot, &rebound)?;
    *original = Some(rebound);
    restore_original(slot, original, 0, 1, Some(cancel))
}

fn cancelled(cancel: Option<(&AtomicU64, u64)>) -> bool {
    cancel.is_some_and(|(generation, expected)| generation.load(Ordering::Acquire) != expected)
}

#[allow(clippy::too_many_arguments)] // Timing is selected by intent, not brightness direction.
fn fade_brightness(
    handle: &BrightnessHandle,
    start: u32,
    target: u32,
    duration_ms: u32,
    frames: u32,
    exponent: f64,
    timing: TimingPolicy,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<bool, String> {
    let values = brightness_frames(start, target, duration_ms, frames, exponent);
    let frame_count = values.len();
    let report = run_transition(
        &RealClock::new(),
        &values,
        start,
        target,
        Duration::from_millis(duration_ms as u64),
        timing,
        || cancelled(cancel),
        |value| handle.set(value),
        || handle.read().map(|brightness| brightness.current),
    )?;
    if !report.completed {
        return Ok(false);
    }
    config::log(&format!(
        "亮度 {start} → {target}，计划 {frame_count} 帧，实际写入 {} 次，跳过 {} 个样本，耗时 {} ms，已读回验证。",
        report.writes,
        report.skipped,
        report.elapsed.as_millis()
    ));
    Ok(true)
}

fn brightness_frames(
    start: u32,
    target: u32,
    duration_ms: u32,
    frames: u32,
    exponent: f64,
) -> Vec<u32> {
    if start == target {
        return Vec::new();
    }
    if duration_ms == 0 {
        return vec![target];
    }
    let count = frames.clamp(1, 100).min(start.abs_diff(target));
    let exponent = exponent.clamp(1.0, 4.0);
    (1..=count)
        .map(|frame| {
            let progress = frame as f64 / count as f64;
            let eased = 1.0 - (1.0 - progress).powf(exponent);
            let raw = (start as f64 + (target as f64 - start as f64) * eased).round() as u32;
            let remaining = count - frame;
            if target < start {
                raw.max(target + remaining)
            } else {
                raw.min(target - remaining)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL_A: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_A#{GUID}";
    const PANEL_B: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_B#{GUID}";

    #[test]
    fn status_publishes_before_logging_without_holding_the_snapshot_mutex() {
        let shared = Mutex::new(Snapshot {
            settings: AppSettings::default(),
            monitors: Vec::new(),
            status: "before".into(),
            screen_status: Default::default(),
            brightness_dimmed: false,
            overlay_opacity: 0.0,
            recovery_requires_confirmation: None,
        });
        let mut logged = false;
        publish_status(&shared, "after", |message| {
            let snapshot = shared
                .try_lock()
                .expect("logging must not hold the state mutex");
            assert_eq!(snapshot.status, message);
            logged = true;
        });
        assert!(logged);
        publish_status(&shared, "after", |_| {
            panic!("unchanged status must not log again")
        });
    }

    #[test]
    fn display_notifications_coalesce_without_postponing_the_first_refresh() {
        let now = Instant::now();
        let fallback = now + MONITOR_INTERVAL;
        let first = display_refresh_deadline(fallback, now);
        assert_eq!(first, now + Duration::from_millis(250));
        assert_eq!(
            display_refresh_deadline(first, now + Duration::from_millis(100)),
            first
        );
        let sooner = now + Duration::from_millis(20);
        assert_eq!(display_refresh_deadline(sooner, now), sooner);
        assert_eq!(MONITOR_INTERVAL, Duration::from_secs(30));
    }

    #[test]
    fn stable_overlay_relayouts_after_a_monitor_change_without_restarting_animation() {
        let now = Instant::now();
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::ZERO, now);
        assert_eq!(animator.tick(now), Some(1.0));
        assert!(animator.next_deadline().is_none());
        let original = Rect {
            left: -1440,
            top: 0,
            right: 0,
            bottom: 2560,
        };
        let resized = Rect {
            left: -1080,
            top: 0,
            right: 0,
            bottom: 1920,
        };
        assert_eq!(
            overlay_frame_for_target(None, 1.0, Some(&original), &resized),
            Some(1.0)
        );
        assert_eq!(
            overlay_frame_for_target(None, 1.0, Some(&original), &original),
            None
        );
        assert_eq!(
            overlay_frame_for_target(Some(0.5), 1.0, Some(&original), &resized),
            Some(0.5)
        );
        assert_eq!(overlay_frame_for_target(None, 0.0, None, &resized), None);
        assert!(animator.next_deadline().is_none());
    }

    #[test]
    fn controller_waits_for_nearest_deadline_without_idle_animation_wakes() {
        let now = Instant::now();
        let cursor = now + Duration::from_millis(75);
        let monitor = now + Duration::from_secs(3);
        let frame = now + Duration::from_millis(16);
        let retry = now + Duration::from_millis(5);
        assert_eq!(
            controller_wait(now, cursor, monitor, None, None),
            Duration::from_millis(75)
        );
        assert_eq!(
            controller_wait(now, cursor, monitor, Some(frame), None),
            Duration::from_millis(16)
        );
        assert_eq!(
            controller_wait(now, cursor, monitor, Some(frame), Some(retry)),
            Duration::from_millis(5)
        );
        assert_eq!(
            controller_wait(now, cursor, now + Duration::from_millis(3), None, None),
            Duration::from_millis(3)
        );
        assert_eq!(
            controller_wait(now, cursor, monitor, Some(now), None),
            Duration::ZERO
        );
    }

    #[test]
    fn cursor_policy_pauses_during_explicit_recovery_confirmation() {
        for mode in [Mode::Daily, Mode::Movie, Mode::Custom] {
            assert!(cursor_sampling_allowed(mode, false, false));
            assert!(!cursor_sampling_allowed(mode, false, true));
            assert!(!cursor_sampling_allowed(mode, true, false));
        }
        assert!(!cursor_sampling_allowed(Mode::Off, false, false));
    }

    fn recovery_v2() -> Recovery {
        Recovery {
            version: 2,
            target: PANEL_A.into(),
            brightness: 75,
            range: Some(BrightnessRange {
                minimum: 0,
                maximum: 100,
            }),
            legacy_source: None,
        }
    }

    struct RecoveryTestDirectory(PathBuf);

    impl RecoveryTestDirectory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "fishcreen-recovery-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for RecoveryTestDirectory {
        fn drop(&mut self) {
            // Only the unique directory created by this test is ever removed.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn brightness_curve_keeps_unique_frames_and_exact_endpoint() {
        let values = brightness_frames(100, 0, 300, 30, 3.3);
        assert_eq!(values.len(), 30);
        assert_eq!(values.last(), Some(&0));
        assert!(values.windows(2).all(|v| v[0] > v[1]));
        assert!(values[0] < 97);
        let restore = brightness_frames(0, 100, 500, 30, 1.0);
        assert!(restore.windows(2).all(|v| v[0] < v[1]));
        assert_eq!(restore.last(), Some(&100));
        assert_eq!(brightness_frames(99, 100, 1000, 30, 1.0), vec![100]);
        assert_eq!(brightness_frames(0, 100, 0, 30, 1.0), vec![100]);
    }

    #[test]
    fn mouse_on_main_only_wakes_overlay_not_hardware() {
        let settings = AppSettings::default();
        let profile = settings.get_effective_profile();
        assert_eq!(
            cursor_actions(&settings, false, 20_000, 0, &profile).brightness,
            Some(BrightnessIntent::Dimmed)
        );
        assert_eq!(
            cursor_actions(&settings, true, 0, 0, &profile).brightness,
            Some(BrightnessIntent::Restored)
        );
        assert_eq!(
            cursor_actions(&settings, true, 0, 30_000, &profile).brightness,
            Some(BrightnessIntent::Dimmed)
        );
        assert_eq!(
            cursor_actions(&settings, false, 4999, 0, &profile).brightness,
            None
        );
    }

    #[test]
    fn movie_dims_after_half_a_second_and_blacks_out_after_one_second() {
        let movie = AppSettings {
            screen: crate::config::ScreenSettings {
                mode: Mode::Movie,
                ..Default::default()
            },
            ..Default::default()
        };
        let profile = movie.get_effective_profile();
        for (inside, outside, idle, brightness, blackout) in [
            (false, 499, 0, None, false),
            (false, 500, 0, Some(BrightnessIntent::Dimmed), false),
            (false, 999, 0, Some(BrightnessIntent::Dimmed), false),
            (false, 1000, 0, Some(BrightnessIntent::Dimmed), true),
            (true, 0, 999, Some(BrightnessIntent::Restored), false),
            (true, 0, 1000, Some(BrightnessIntent::Dimmed), true),
            (true, 0, 0, Some(BrightnessIntent::Restored), false),
        ] {
            let actions = cursor_actions(&movie, inside, outside, idle, &profile);
            assert_eq!(
                (actions.brightness, actions.blackout),
                (brightness, blackout)
            );
        }
    }

    #[test]
    fn leave_blackout_stays_closed_during_external_movement_and_recovers_on_return() {
        let settings = AppSettings {
            screen: crate::config::ScreenSettings {
                target_stable_id: PANEL_A.into(),
                mode: Mode::Custom,
                custom_profile: Profile {
                    blackout_on_leave: true,
                    idle_blackout_milliseconds: 1000,
                    blackout_style: crate::config::BlackoutStyle::Blinds,
                    slat_close_milliseconds: 2000,
                    ..Profile::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
        let (tx, rx) = mpsc::channel();
        panel.worker = tx;
        panel.update_monitor(&[Monitor {
            stable_id: PANEL_A.into(),
            name: "Test".into(),
            gdi_name: "DISPLAY1".into(),
            primary: false,
            bounds: Rect {
                left: -100,
                top: 0,
                right: 0,
                bottom: 100,
            },
            ddc_brightness: Some(true),
        }]);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        panel.check_cursor(start, &Ok((-50, 50)), false);
        panel.check_cursor(at(100), &Ok((0, 50)), false);
        assert!(panel.overlay_animation.next_deadline().unwrap() < at(200));
        panel.check_cursor(at(600), &Ok((50, 25)), false);
        assert_eq!(panel.overlay_animation.tick(at(600)), Some(0.25));
        panel.check_cursor(at(1100), &Ok((75, 25)), false);
        assert_eq!(panel.overlay_animation.tick(at(1100)), Some(0.5));
        assert!(
            rx.try_recv().is_err(),
            "early blackout must not bypass the DDC delay"
        );
        panel.check_cursor(at(2100), &Ok((90, 25)), false);
        assert_eq!(panel.overlay_animation.tick(at(2100)), Some(1.));
        let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request.intent, BrightnessIntent::Dimmed);
        panel.check_cursor(at(2200), &Ok((80, 25)), false);
        assert!(panel.overlay_animation.next_deadline().is_none());
        panel.check_cursor(at(2300), &Ok((-10, 25)), false);
        assert_eq!(panel.overlay_animation.tick(at(2550)), Some(0.5));
        assert_eq!(panel.overlay_animation.tick(at(2800)), Some(0.));
        // The idle timer still works when the pointer is on this screen.
        panel.check_cursor(at(3299), &Ok((-10, 25)), false);
        assert!(panel.overlay_animation.next_deadline().is_none());
        panel.check_cursor(at(3300), &Ok((-10, 25)), false);
        assert_eq!(panel.overlay_animation.tick(at(4300)), Some(0.5));
    }

    #[test]
    fn typing_wakes_only_its_screen_and_restarts_leave_and_idle_timers() {
        let settings = AppSettings {
            screen: crate::config::ScreenSettings {
                target_stable_id: PANEL_A.into(),
                mode: Mode::Custom,
                custom_profile: Profile {
                    blackout_style: crate::config::BlackoutStyle::Instant,
                    blackout_on_leave: true,
                    blackout_leave_delay_milliseconds: 0,
                    blackout_recovery_milliseconds: 0,
                    ..Profile::movie()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
        let (tx, rx) = mpsc::channel();
        panel.worker = tx;
        panel.update_monitor(&[Monitor {
            stable_id: PANEL_A.into(),
            name: "Test".into(),
            gdi_name: "DISPLAY1".into(),
            primary: false,
            bounds: Rect {
                left: -100,
                top: 0,
                right: 0,
                bottom: 100,
            },
            ddc_brightness: Some(true),
        }]);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let outside = Ok((50, 50));
        panel.check_cursor(start, &outside, false);
        assert_eq!(panel.overlay_animation.tick(start), Some(1.));
        panel.keyboard_activity(at(500), (0, 0));
        panel.check_cursor(at(500), &outside, false);
        assert!(
            matches!(rx.try_recv(),Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Dimmed)
        );
        assert!(panel.overlay_animation.next_deadline().is_none());
        panel.keyboard_activity(at(600), (-100, 0));
        panel.check_cursor(at(600), &outside, false);
        assert_eq!(panel.overlay_animation.tick(at(600)), Some(0.));
        assert!(
            matches!(rx.try_recv(),Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Restored)
        );
        panel.keyboard_activity(at(1400), (-100, 0));
        panel.check_cursor(at(1400), &outside, false);
        panel.check_cursor(at(2399), &outside, false);
        assert!(panel.overlay_animation.next_deadline().is_none());
        assert!(rx.try_recv().is_err());
        panel.check_cursor(at(2400), &outside, false);
        assert_eq!(panel.overlay_animation.tick(at(2400)), Some(1.));

        // A stationary pointer on the typing screen should not cause idle blackout.
        let inside = Ok((-50, 50));
        panel.check_cursor(at(2500), &inside, false);
        assert_eq!(panel.overlay_animation.tick(at(2500)), Some(0.));
        panel.keyboard_activity(at(3300), (-100, 0));
        panel.check_cursor(at(3300), &inside, false);
        panel.check_cursor(at(4299), &inside, false);
        assert!(panel.overlay_animation.next_deadline().is_none());
        panel.check_cursor(at(4300), &inside, false);
        assert_eq!(panel.overlay_animation.tick(at(4300)), Some(1.));
    }

    #[test]
    fn leave_delay_restarts_after_return_and_ignores_shorter_idle_timeout() {
        let settings = AppSettings {
            screen: crate::config::ScreenSettings {
                target_stable_id: PANEL_A.into(),
                mode: Mode::Custom,
                hardware_dimming_enabled: false,
                custom_profile: Profile {
                    blackout_on_leave: true,
                    blackout_leave_delay_milliseconds: 2300,
                    idle_blackout_milliseconds: 1000,
                    blackout_style: crate::config::BlackoutStyle::Instant,
                    ..Profile::daily()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
        panel.update_monitor(&[Monitor {
            stable_id: PANEL_A.into(),
            name: "Test".into(),
            gdi_name: "DISPLAY1".into(),
            primary: false,
            bounds: Rect {
                left: -100,
                top: 0,
                right: 0,
                bottom: 100,
            },
            ddc_brightness: Some(false),
        }]);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for (ms, x) in [
            (0, -5),
            (100, 5),
            (1100, 5),
            (2200, -5),
            (2300, 5),
            (2400, 10),
            (4599, 20),
        ] {
            panel.check_cursor(at(ms), &Ok((x, 50)), false);
            assert!(
                panel.overlay_animation.next_deadline().is_none(),
                "at {ms} ms"
            );
        }
        panel.check_cursor(at(4600), &Ok((25, 50)), false);
        assert_eq!(panel.overlay_animation.tick(at(4600)), Some(1.0));

        panel
            .settings
            .custom_profile
            .blackout_leave_delay_milliseconds = 180_000;
        panel.keyboard_activity(at(5000), (-100, 0));
        panel.check_cursor(at(5000), &Ok((25, 50)), false);
        assert_eq!(panel.overlay_animation.tick(at(6000)), Some(0.));
        panel.keyboard_activity(at(180_000), (-100, 0));
        panel.check_cursor(at(180_000), &Ok((25, 50)), false);
        panel.check_cursor(at(359_999), &Ok((25, 50)), false);
        assert!(panel.overlay_animation.next_deadline().is_none());
        panel.check_cursor(at(360_000), &Ok((25, 50)), false);
        assert_eq!(panel.overlay_animation.tick(at(360_000)), Some(1.));
    }

    #[test]
    fn unavailable_and_unchecked_panels_still_black_out_and_restore_safely() {
        let settings = AppSettings {
            screen: crate::config::ScreenSettings {
                target_stable_id: PANEL_A.into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut panel = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
        let (tx, rx) = mpsc::channel();
        panel.worker = tx;
        let mut monitor = Monitor {
            stable_id: PANEL_A.into(),
            name: "Test".into(),
            gdi_name: "DISPLAY1".into(),
            primary: false,
            bounds: Rect {
                left: 0,
                top: 0,
                right: 100,
                bottom: 100,
            },
            ddc_brightness: None,
        };
        for status in [None, Some(false)] {
            monitor.ddc_brightness = status;
            panel.update_monitor(std::slice::from_ref(&monitor));
            let start = Instant::now();
            let idle = start + Duration::from_secs(36);
            panel.check_cursor(start, &Ok((-50, 50)), false);
            panel.check_cursor(idle, &Ok((-50, 50)), false);
            assert_eq!(panel.overlay_animation.tick(idle), Some(1.));
            assert!(rx.try_recv().is_err());
            panel.restore();
            assert!(rx.try_recv().is_err());
        }
        // A dim request made before a capability refresh must not be retried
        // against an unavailable device, even with the setting still enabled.
        assert!(panel.settings.hardware_dimming_enabled);
        monitor.ddc_brightness = Some(true);
        panel.update_monitor(std::slice::from_ref(&monitor));
        panel.transition(BrightnessIntent::Dimmed, false, false);
        assert!(
            matches!(rx.try_recv(), Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Dimmed)
        );
        monitor.ddc_brightness = Some(false);
        panel.update_monitor(&[monitor]);
        panel.operation_pending = false;
        panel.retry_brightness();
        assert!(
            matches!(rx.try_recv(), Ok(WorkerCommand::Change(req)) if req.intent == BrightnessIntent::Restored && req.immediate)
        );
        panel.restore();
        let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request.intent, BrightnessIntent::Restored);
    }

    #[test]
    fn controllers_use_their_own_profile_even_when_another_screen_is_selected() {
        let mut settings = AppSettings::default();
        settings.target_stable_id = PANEL_A.into();
        settings.mode = Mode::Movie;
        let second = PANEL_A.replace("INSTANCE_A", "INSTANCE_B");
        settings.select_screen(&second);
        settings.enabled = true;
        settings.hardware_dimming_enabled = false;
        settings.mode = Mode::Custom;
        settings.custom_profile.idle_blackout_milliseconds = 2000;
        let a = Controller::new(&settings, PANEL_A.into(), 0).unwrap();
        let b = Controller::new(&settings, second, 1).unwrap();
        assert!(a.active && b.active);
        assert!(a.settings.hardware_dimming_enabled && !b.settings.hardware_dimming_enabled);
        let actions = |p: &Controller| {
            cursor_actions(
                &p.settings,
                true,
                0,
                1000,
                &p.settings.get_effective_profile(),
            )
        };
        assert!(actions(&a).blackout);
        assert!(!actions(&b).blackout);
    }

    #[test]
    fn four_panels_track_the_cursor_and_restore_independently() {
        let monitors: Vec<_> = (0..4)
            .map(|i| Monitor {
                ddc_brightness: Some(true),
                stable_id: PANEL_A.replace("INSTANCE_A", &format!("INSTANCE_{i}")),
                name: "identical panels".into(),
                gdi_name: format!("DISPLAY{i}"),
                primary: i == 0,
                bounds: Rect {
                    left: (i - 1) * 100,
                    right: i * 100,
                    top: 0,
                    bottom: 100,
                },
            })
            .collect();
        let mut settings = AppSettings {
            screen: crate::config::ScreenSettings {
                mode: Mode::Movie,
                custom_profile: Profile {
                    blackout_style: crate::config::BlackoutStyle::Instant,
                    ..Profile::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        settings.set_targets(
            &monitors
                .iter()
                .map(|m| m.stable_id.clone())
                .collect::<Vec<_>>(),
        );
        let mut panels: Vec<_> = monitors
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let mut panel = Controller::new(&settings, m.stable_id.clone(), i).unwrap();
                // Capture requests without sending any to a real DDC worker.
                let (sender, rx) = mpsc::channel();
                panel.worker = sender;
                panel.update_monitor(&monitors);
                (panel, rx)
            })
            .collect();
        let now = Instant::now();
        let away = now + Duration::from_secs(1);
        for (i, (panel, rx)) in panels.iter_mut().enumerate() {
            panel.check_cursor(now, &Ok((-50, 50)), false);
            // Keep the first screen active while the other three reach the leave delay.
            panel.check_cursor(away, &Ok((-40, 50)), false);
            if i == 0 {
                assert!(rx.try_recv().is_err());
                assert_eq!(panel.overlay_animation.tick(away), None);
            } else {
                let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(request.target, monitors[i].stable_id);
                assert_eq!(request.intent, BrightnessIntent::Dimmed);
                assert_eq!(panel.overlay_animation.tick(away), Some(1.));
            }
        }
        for (i, (panel, rx)) in panels.iter_mut().enumerate() {
            panel.check_cursor(away, &Ok((150, 50)), false);
            if i == 2 {
                let WorkerCommand::Change(request) = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(request.target, monitors[i].stable_id);
                assert_eq!(request.intent, BrightnessIntent::Restored);
            } else {
                assert!(rx.try_recv().is_err());
            }
        }
        panels[3].0.update_monitor(&monitors[..3]);
        assert!(!panels[3].0.sampling());
        assert!(panels[1].0.sampling());
        assert_eq!(panels[1].0.intent.current, BrightnessIntent::Dimmed);
        assert_eq!(panels[3].0.intent.current, BrightnessIntent::Restored);
    }

    #[test]
    fn a_missing_slot_does_not_hide_or_clear_other_panels_recovery() {
        let dir = RecoveryTestDirectory::new();
        let path = |slot| dir.0.join(recovery_paths(slot)[0].file_name().unwrap());
        let mut a = recovery_v2();
        a.target = PANEL_A.into();
        let mut b = a.clone();
        b.target = PANEL_B.into();
        b.brightness = 37;
        save_recovery_at(&path(0), &a).unwrap();
        save_recovery_at(&path(3), &b).unwrap();
        assert_eq!(recovery_slots(&dir.0).unwrap(), [0, 3]);
        clear_recovery_at(&[path(0)], &a).unwrap();
        assert_eq!(
            parse_recovery(&fs::read_to_string(path(3)).unwrap()).unwrap(),
            b
        );
        assert_eq!(recovery_slots(&dir.0).unwrap(), [0, 3]);
        clear_recovery_at(&[path(3)], &b).unwrap();
        assert_eq!(recovery_slots(&dir.0).unwrap(), [0]);
    }

    #[test]
    fn disabling_blackout_ignores_idle_and_leave_but_keeps_hardware_dimming() {
        for mode in [Mode::Daily, Mode::Movie, Mode::Custom] {
            let mut settings = AppSettings::default();
            settings.mode = mode;
            settings.idle_blackout_enabled = false;
            let profile = settings.get_effective_profile();
            let idle = u64::from(profile.idle_blackout_milliseconds);
            let at_rest = cursor_actions(&settings, true, 0, idle, &profile);
            assert!(!at_rest.blackout);
            assert_eq!(at_rest.brightness, Some(BrightnessIntent::Restored));
            let away = cursor_actions(&settings, false, 300_000, idle, &profile);
            assert!(!away.blackout);
            assert_eq!(away.brightness, Some(BrightnessIntent::Dimmed));
            settings.hardware_dimming_enabled = false;
            let neither = cursor_actions(&settings, false, 300_000, idle, &profile);
            assert!(!neither.blackout);
            assert_eq!(neither.brightness, None);
        }
    }

    #[test]
    fn disabling_hardware_only_suppresses_brightness_actions() {
        for mode in [Mode::Daily, Mode::Custom, Mode::Movie, Mode::Off] {
            let settings = AppSettings {
                screen: crate::config::ScreenSettings {
                    mode,
                    hardware_dimming_enabled: false,
                    ..Default::default()
                },
                ..Default::default()
            };
            let profile = settings.get_effective_profile();
            let idle = u64::from(profile.idle_blackout_milliseconds);
            let delay = u64::from(profile.leave_delay_milliseconds);
            for (inside, outside_ms, idle_ms, blackout) in [
                (true, 0, 0, false),
                (false, delay - 1, 0, false),
                (false, delay, 0, false),
                (false, 1000, 0, mode == Mode::Movie),
                (true, 0, idle, mode != Mode::Off),
                (false, 1000, idle, mode != Mode::Off),
            ] {
                let actions = cursor_actions(&settings, inside, outside_ms, idle_ms, &profile);
                assert_eq!(actions.brightness, None);
                assert_eq!(actions.blackout, blackout);
            }
        }
    }

    #[test]
    fn generation_changes_cancel_operations_but_repeated_samples_do_not() {
        let generation = Arc::new(AtomicU64::new(0));
        let mut intent = IntentTracker::new(generation.clone());
        assert!(intent.transition(BrightnessIntent::Dimmed, false));
        assert!(intent.transition(BrightnessIntent::Restored, false));
        let restoring_generation = generation.load(Ordering::Acquire);
        for _ in 0..20 {
            assert!(!intent.transition(BrightnessIntent::Restored, false));
        }
        assert!(!cancelled(Some((&generation, restoring_generation))));
        assert!(intent.transition(BrightnessIntent::Dimmed, false));
        assert!(cancelled(Some((&generation, restoring_generation))));
        assert!(intent.transition(BrightnessIntent::Dimmed, true));
    }

    #[test]
    fn recovery_record_retains_identity_and_rejects_malformed_value() {
        assert_eq!(
            parse_recovery("DELA0E7\r\n100\r\n").unwrap(),
            Recovery {
                version: 1,
                target: "DELA0E7".into(),
                brightness: 100,
                range: None,
                legacy_source: None,
            }
        );
        assert!(parse_recovery("DELA0E7\ninvalid").is_err());
        assert!(parse_recovery("\n100").is_err());
    }

    #[test]
    fn legacy_model_recovery_requires_explicit_binding_but_interface_does_not() {
        let legacy = parse_recovery("DELA0E7\n75").unwrap();
        assert_eq!(legacy.confirmation_target(), Some("DELA0E7".into()));
        let concrete = parse_recovery(&format!("{PANEL_A}\n75")).unwrap();
        assert_eq!(concrete.confirmation_target(), None);
        assert_eq!(recovery_v2().confirmation_target(), None);
    }

    #[test]
    fn explicit_binding_checks_model_and_preserves_legacy_provenance() {
        let legacy = parse_recovery("DELA0E7\n75").unwrap();
        let brightness = native::Brightness {
            minimum: 0,
            current: 0,
            maximum: 100,
        };
        let rebound = bind_legacy_recovery(&legacy, PANEL_A, &brightness).unwrap();
        assert_eq!(rebound.target, PANEL_A);
        assert_eq!(rebound.brightness, 75);
        assert!(may_clear_recovery(&legacy, &rebound));
        assert!(!may_clear_recovery(
            &parse_recovery("DELA0E7\n76").unwrap(),
            &rebound
        ));
        assert!(bind_legacy_recovery(&legacy, "DELA0E7", &brightness).is_err());
        assert!(
            bind_legacy_recovery(&legacy, r"\\?\DISPLAY#OTHER#INSTANCE#{GUID}", &brightness)
                .is_err()
        );
        assert!(bind_legacy_recovery(&rebound, PANEL_B, &brightness).is_err());
    }

    #[test]
    fn versioned_recovery_roundtrips_and_rejects_invalid_identity_or_range() {
        let record = recovery_v2();
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(parse_recovery(&json), Ok(record.clone()));
        let mut invalid = record.clone();
        invalid.version = 3;
        assert!(parse_recovery(&serde_json::to_string(&invalid).unwrap()).is_err());
        invalid = record.clone();
        invalid.target = "DELA0E7".into();
        assert!(invalid.validate().is_err());
        invalid = record.clone();
        invalid.range = None;
        assert!(invalid.validate().is_err());
        invalid = record;
        invalid.range = Some(BrightnessRange {
            minimum: 100,
            maximum: 0,
        });
        assert!(invalid.validate().is_err());
        assert!(parse_recovery("{\"version\":2}").is_err());
        assert!(parse_recovery("DELA0E7\n75\nextra").is_err());
    }

    #[test]
    fn restore_rejects_changed_range_instead_of_clamping_to_another_scale() {
        let record = recovery_v2();
        assert!(record
            .validate_range(&native::Brightness {
                minimum: 0,
                current: 0,
                maximum: 100
            })
            .is_ok());
        assert!(record
            .validate_range(&native::Brightness {
                minimum: 0,
                current: 0,
                maximum: 255
            })
            .is_err());
        assert!(record
            .validate_range(&native::Brightness {
                minimum: 80,
                current: 80,
                maximum: 100
            })
            .is_err());
        assert!(record
            .validate_range(&native::Brightness {
                minimum: 100,
                current: 100,
                maximum: 0
            })
            .is_err());
    }

    #[test]
    fn failed_or_cancelled_restore_never_clears_original_record() {
        let record = recovery_v2();
        let mut original = Some(record.clone());
        for outcome in [Err("DDC failed".into()), Ok(false)] {
            let mut cleared = false;
            let result = complete_recovery(&mut original, &record, outcome, |_| {
                cleared = true;
                Ok(())
            });
            assert!(!cleared);
            assert_eq!(original, Some(record.clone()));
            assert!(result.is_err() || result == Ok(false));
        }
        assert!(complete_recovery(&mut original, &record, Ok(true), |_| Err(
            "cleanup failed".into()
        ))
        .is_err());
        assert_eq!(original, Some(record.clone()));
        assert_eq!(
            complete_recovery(&mut original, &record, Ok(true), |_| Ok(())),
            Ok(true)
        );
        assert!(original.is_none());
    }

    #[test]
    fn migration_keeps_legacy_file_until_verified_cleanup_and_preserves_replacements() {
        let directory = RecoveryTestDirectory::new();
        let new_path = directory.0.join("brightness-recovery-v2.json");
        let old_path = directory.0.join("brightness-recovery.txt");
        let legacy_text = "DELA0E7\r\n75\r\n";
        fs::write(&old_path, legacy_text).unwrap();
        let legacy = parse_recovery(legacy_text).unwrap();
        let rebound = bind_legacy_recovery(
            &legacy,
            PANEL_A,
            &native::Brightness {
                minimum: 0,
                current: 0,
                maximum: 100,
            },
        )
        .unwrap();
        save_recovery_at(&new_path, &rebound).unwrap();
        assert_eq!(fs::read_to_string(&old_path).unwrap(), legacy_text);
        assert_eq!(
            parse_recovery(&fs::read_to_string(&new_path).unwrap()),
            Ok(rebound.clone())
        );
        fs::write(&old_path, "DELA0E7\n76").unwrap();
        clear_recovery_at(&[new_path.clone(), old_path.clone()], &rebound).unwrap();
        assert!(old_path.exists());
        assert!(!new_path.exists());
        fs::write(&old_path, legacy_text).unwrap();
        save_recovery_at(&new_path, &rebound).unwrap();
        clear_recovery_at(&[new_path.clone(), old_path.clone()], &rebound).unwrap();
        assert!(!old_path.exists());
        assert!(!new_path.exists());
    }

    #[test]
    fn recovery_write_failure_does_not_overwrite_existing_evidence() {
        let directory = RecoveryTestDirectory::new();
        let path = directory.0.join("record.json");
        let record = recovery_v2();
        fs::write(&path, "unparseable original").unwrap();
        assert!(save_recovery_at(&path, &record).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "unparseable original");
        let blocked_parent = directory.0.join("not-a-directory");
        fs::write(&blocked_parent, "keep me").unwrap();
        assert!(save_recovery_at(&blocked_parent.join("record.json"), &record).is_err());
        assert_eq!(fs::read_to_string(&blocked_parent).unwrap(), "keep me");
    }

    #[test]
    fn legacy_confirmation_backup_survives_successful_cleanup() {
        let directory = RecoveryTestDirectory::new();
        let old_path = directory.0.join("brightness-recovery.txt");
        let new_path = directory.0.join("brightness-recovery-v2.json");
        let original_bytes = b"DELA0E7\r\n75\r\n";
        fs::write(&old_path, original_bytes).unwrap();
        let legacy = parse_recovery(std::str::from_utf8(original_bytes).unwrap()).unwrap();
        let backups = backup_legacy_recovery_at(std::slice::from_ref(&old_path), &legacy).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0]).unwrap(), original_bytes);
        assert_eq!(fs::read(&old_path).unwrap(), original_bytes);
        let rebound = bind_legacy_recovery(
            &legacy,
            PANEL_A,
            &native::Brightness {
                minimum: 0,
                current: 0,
                maximum: 100,
            },
        )
        .unwrap();
        save_recovery_at(&new_path, &rebound).unwrap();
        clear_recovery_at(&[new_path, old_path.clone()], &rebound).unwrap();
        assert!(!old_path.exists());
        assert_eq!(fs::read(&backups[0]).unwrap(), original_bytes);
        assert!(backup_legacy_recovery_at(&[old_path], &legacy).is_err());
    }
}
