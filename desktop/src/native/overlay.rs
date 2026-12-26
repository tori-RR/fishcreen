//! The overlay thread owns its HWND, coverage cache, and message pump.

use super::{
    appearance, apps, slat_paint,
    surfaces::{self, WindowLayer},
    wide, win_error,
    window::{
        application_window, intersection_in_overlay, overlay_dimensions, window_frame, OwnedRegion,
    },
    Rect,
};
use crate::overlay_animation::{BlindFrame, OverlayFrame};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{CombineRgn, GetStockObject, SetWindowRgn, BLACK_BRUSH, RGN_DIFF, RGN_OR},
    System::LibraryLoader::GetModuleHandleW,
    System::Threading::GetCurrentThreadId,
    UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GetAncestor,
        GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        IsWindow, KillTimer, PostQuitMessage, PostThreadMessageW, RegisterClassW,
        SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        TranslateMessage, CREATESTRUCTW, DBT_DEVNODES_CHANGED, GA_ROOT, GWLP_USERDATA, GWL_EXSTYLE,
        GW_HWNDPREV, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA, MA_NOACTIVATE, MSG,
        PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WM_APP, WM_CLOSE, WM_DESTROY,
        WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_MOUSEACTIVATE, WM_NCCREATE,
        WM_NCHITTEST, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_THEMECHANGED,
        WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_TRANSPARENT, WS_POPUP,
    },
};

const OVERLAY_MESSAGE: u32 = WM_APP + 17;
const COVERAGE_TIMER: usize = 1;
const FOREGROUND_POLL_MILLISECONDS: u32 = 33;
const COVERAGE_POLL_MILLISECONDS: u32 = 100;

enum OverlayCommand {
    Cover(
        Rect,
        OverlayFrame,
        WindowPolicy,
        mpsc::SyncSender<Result<(), String>>,
    ),
    Hide(mpsc::SyncSender<Result<(), String>>),
    Stop,
}

#[derive(Clone, Copy, Debug)]
pub enum SystemEvent {
    Suspend,
    Resume,
    SessionEnding,
    OverlayInvalidated,
    DisplayChanged,
}

pub struct Overlay {
    sender: mpsc::Sender<OverlayCommand>,
    thread_id: u32,
    thread: Mutex<Option<JoinHandle<()>>>,
    system_events: Mutex<Option<mpsc::Receiver<SystemEvent>>>,
}

fn publish_system_event(window: HWND, event: SystemEvent) {
    let sender =
        unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const mpsc::Sender<SystemEvent>;
    if !sender.is_null() {
        // The Box backing this pointer stays alive until DestroyWindow returns.
        let _ = unsafe { &*sender }.send(event);
    }
}

unsafe extern "system" fn overlay_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCCREATE => {
            let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
            unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize) };
            1
        }
        slat_paint::WM_ERASEBKGND if slat_paint::active() => 1,
        slat_paint::WM_PAINT if slat_paint::active() => {
            slat_paint::paint(window);
            0
        }
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            // The overlay receives broadcasts even while the settings window is closed.
            appearance::notify_change();
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_DISPLAYCHANGE => {
            publish_system_event(window, SystemEvent::DisplayChanged);
            0
        }
        WM_DEVICECHANGE if wparam as u32 == DBT_DEVNODES_CHANGED => {
            publish_system_event(window, SystemEvent::DisplayChanged);
            1
        }
        WM_POWERBROADCAST => {
            match wparam as u32 {
                PBT_APMSUSPEND => publish_system_event(window, SystemEvent::Suspend),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                    publish_system_event(window, SystemEvent::Resume)
                }
                _ => {}
            }
            1
        }
        WM_QUERYENDSESSION => {
            publish_system_event(window, SystemEvent::SessionEnding);
            1
        }
        WM_ENDSESSION => {
            publish_system_event(
                window,
                if wparam != 0 {
                    SystemEvent::SessionEnding
                } else {
                    SystemEvent::Resume
                },
            );
            0
        }
        WM_CLOSE => {
            unsafe { DestroyWindow(window) };
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct WindowPolicy {
    active: bool,
    paths: Arc<HashSet<String>>,
}

impl WindowPolicy {
    pub fn new(settings: &crate::config::AppSettings) -> Self {
        let mut policy = Self {
            active: settings.show_active_window,
            ..Default::default()
        };
        if settings.show_whitelisted_apps {
            policy.paths = Arc::new(
                settings
                    .app_whitelist
                    .iter()
                    .map(|p| p.to_lowercase())
                    .collect(),
            );
        }
        policy
    }

    fn tracking(&self) -> bool {
        self.active || !self.paths.is_empty()
    }

    fn plan(&self, overlay: HWND, bounds: &Rect) -> surfaces::Plan {
        let foreground = if self.active {
            unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }
        } else {
            null_mut()
        };
        if self.paths.is_empty() && foreground.is_null() {
            return surfaces::Plan::default();
        }
        self.plan_for_windows(overlay, bounds, foreground, &windows_above(null_mut()))
    }

    // The snapshot is in front-to-back order. Visibility is checked at use time.
    fn plan_for_windows(
        &self,
        overlay: HWND,
        bounds: &Rect,
        foreground: HWND,
        windows: &[HWND],
    ) -> surfaces::Plan {
        let mut plan = surfaces::Plan::default();
        let mut matches = HashMap::new();
        let mut buffer = Vec::new();
        let mut listed = |window| {
            if self.paths.is_empty() {
                return false;
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(window, &mut pid) };
            pid != 0
                && *matches.entry(pid).or_insert_with(|| {
                    buffer.resize(32768, 0);
                    apps::image_path(pid, &mut buffer)
                        .is_some_and(|path| self.paths.contains(&path.to_lowercase()))
                })
        };
        for &window in windows {
            let Some(rect) = visible_frame(window, overlay, bounds) else {
                continue;
            };
            let active = window == foreground && unsafe { GetForegroundWindow() } == foreground;
            let reveal = application_window(window) && (active || listed(window));
            plan.visit(window, bounds, rect, reveal);
            if self.paths.is_empty() && window == foreground {
                break;
            }
        }
        // Windows below the last opening can't affect the result.
        while plan.layers.last().is_some_and(|layer| !layer.reveal) {
            plan.layers.pop();
        }
        plan
    }
}

// Pass a null stop handle for the full desktop (whitelist clipping).
fn windows_above(stop: HWND) -> Vec<HWND> {
    struct Scan {
        stop: HWND,
        windows: Vec<HWND>,
    }
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        // EnumWindows calls synchronously, from front to back.
        let scan = unsafe { &mut *(data as *mut Scan) };
        if hwnd == scan.stop {
            scan.stop = null_mut();
            return 0;
        }
        scan.windows.push(hwnd);
        1
    }
    let mut scan = Scan {
        stop,
        windows: Vec::new(),
    };
    let completed = unsafe { EnumWindows(Some(collect), (&mut scan as *mut Scan) as LPARAM) } != 0;
    if (stop.is_null() && !completed) || !scan.stop.is_null() {
        return Vec::new();
    }
    scan.windows
}

// The cached bounds only describe geometry. The overlay may lose WS_EX_TOPMOST
// or fall behind a newer topmost window without any change to its bounds.
fn maintain_z_order(window: HWND, bounds: &Rect) -> Result<(), String> {
    let topmost = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } & WS_EX_TOPMOST as isize != 0;
    if topmost {
        if unsafe { GetWindow(window, GW_HWNDPREV) }.is_null() {
            return Ok(());
        }
        // Include taskbars and tool windows, but leave other displays alone.
        if !windows_above(window)
            .into_iter()
            .any(|other| visible_frame(other, window, bounds).is_some())
        {
            return Ok(());
        }
    }
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER;
    if unsafe { SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, flags) } == 0 {
        return Err(win_error("恢复黑幕置顶失败"));
    }
    Ok(())
}

fn visible_frame(window: HWND, overlay: HWND, bounds: &Rect) -> Option<Rect> {
    intersection_in_overlay(bounds, &window_frame(window, overlay)?)
}

fn overlay_region(
    bounds: &Rect,
    blinds: Option<BlindFrame>,
    layers: &[WindowLayer],
) -> Result<OwnedRegion, String> {
    let (width, height) = overlay_dimensions(bounds).ok_or_else(|| "黑幕范围无效".to_owned())?;
    let cover = if let Some(frame) = blinds {
        OwnedRegion::blinds(width, height, frame)?
    } else {
        OwnedRegion::rectangle(0, 0, width, height)?
    };
    if !layers.is_empty() {
        // Reconstruct only exposed portions, so a window in front of a
        // whitelisted app doesn't inherit its opening in the blackout.
        let hole = OwnedRegion::rectangle(0, 0, 0, 0)?;
        for layer in layers.iter().rev() {
            let r = &layer.rect;
            let area = OwnedRegion::rectangle(r.left, r.top, r.right, r.bottom)?;
            let operation = if layer.reveal { RGN_OR } else { RGN_DIFF };
            if unsafe { CombineRgn(hole.0, hole.0, area.0, operation) } == 0 {
                return Err(win_error("计算窗口可见区域失败"));
            }
        }
        // NULLREGION (1) is valid: a maximized foreground window can fill the screen.
        if unsafe { CombineRgn(cover.0, cover.0, hole.0, RGN_DIFF) } == 0 {
            return Err(win_error("计算黑幕覆盖区域失败"));
        }
    }
    Ok(cover)
}

#[derive(Default)]
struct OverlayCoverage {
    bounds: Option<Rect>,
    blinds: Option<BlindFrame>,
    policy: WindowPolicy,
    layers: Vec<WindowLayer>,
    surfaces: surfaces::Surfaces,
    region_current: bool,
    tracking: bool,
    last_refresh_error: Option<String>,
    last_alpha: Option<u8>,
    positioned_bounds: Option<Rect>,
}

impl OverlayCoverage {
    fn clear_render_cache(&mut self) {
        self.last_alpha = None;
        self.positioned_bounds = None;
    }

    fn needs_alpha_update(&self, alpha: u8) -> bool {
        self.last_alpha != Some(alpha)
    }

    fn needs_position_update(&self, bounds: &Rect) -> bool {
        self.positioned_bounds.as_ref() != Some(bounds)
    }

    fn stop_tracking(&mut self, window: HWND) {
        if self.tracking {
            unsafe { KillTimer(window, COVERAGE_TIMER) };
            self.tracking = false;
        }
    }

    fn hide(&mut self, window: HWND) {
        self.stop_tracking(window);
        self.clear_render_cache();
        self.bounds = None;
        self.blinds = None;
        slat_paint::clear();
        self.policy = WindowPolicy::default();
        self.surfaces = surfaces::Surfaces::default();
        self.layers.clear();
        self.region_current = false;
        self.last_refresh_error = None;
        unsafe { ShowWindow(window, SW_HIDE) };
    }

    fn clear_region(&mut self, window: HWND) -> Result<(), String> {
        self.region_current = false;
        if unsafe { SetWindowRgn(window, null_mut(), 1) } == 0 {
            return Err(win_error("恢复完整黑幕覆盖失败"));
        }
        self.layers.clear();
        self.region_current = true;
        Ok(())
    }

    fn refresh_region(&mut self, window: HWND, scan: bool) -> Result<(), String> {
        let Some(bounds) = self.bounds.as_ref() else {
            return Ok(());
        };
        if scan {
            let plan = self.policy.plan(window, bounds);
            self.surfaces.sync(window, plan.tiles);
            self.region_current &= self.layers == plan.layers;
            self.layers = plan.layers;
        }
        if self.region_current {
            return Ok(());
        }
        if self.blinds.is_some() || !self.layers.is_empty() {
            let applied = overlay_region(bounds, self.blinds, &self.layers)
                .and_then(|region| region.transfer_to_window(window));
            if let Err(error) = applied {
                // Do not leave a stale opening on a previous foreground window.
                let _ = self.clear_region(window);
                return Err(error);
            }
            self.region_current = true;
            Ok(())
        } else {
            self.clear_region(window)
        }
    }

    fn tick(&mut self, window: HWND) {
        // A queued timer message may arrive after hide() has cancelled it.
        let Some(bounds) = self.bounds.as_ref() else {
            return;
        };
        let order = maintain_z_order(window, bounds);
        let region = self.refresh_region(window, self.policy.tracking());
        match region.and(order) {
            Ok(()) => self.last_refresh_error = None,
            Err(error) => {
                if !self.region_current {
                    // If even restoring a full rectangle failed, hide rather than
                    // leave a stale opening belonging to a previous window.
                    self.hide(window);
                    publish_system_event(window, SystemEvent::OverlayInvalidated);
                }
                if self.last_refresh_error.as_ref() != Some(&error) {
                    crate::config::log_error(&error);
                    self.last_refresh_error = Some(error);
                }
            }
        }
    }
}

fn cover_window(
    window: HWND,
    bounds: Rect,
    frame: OverlayFrame,
    policy: WindowPolicy,
    coverage: &mut OverlayCoverage,
) -> Result<(), String> {
    let Some((width, height)) = overlay_dimensions(&bounds) else {
        coverage.hide(window);
        return Err("黑幕范围无效".to_owned());
    };
    if frame.alpha == 0 {
        coverage.hide(window);
        return Ok(());
    }
    let moved = coverage.bounds.as_ref() != Some(&bounds);
    if moved {
        // A new monitor has a different local region coordinate space.
        unsafe { ShowWindow(window, SW_HIDE) };
        coverage.region_current = false;
    }
    let repaint = slat_paint::prepare(frame.blinds, width, height);
    coverage.bounds = Some(bounds.clone());
    if coverage.blinds != frame.blinds {
        coverage.blinds = frame.blinds;
        coverage.region_current = false;
    }
    let scan = moved || coverage.policy != policy;
    coverage.policy = policy;
    if let Err(error) = coverage.refresh_region(window, scan) {
        coverage.hide(window);
        return Err(error);
    }
    // A stationary, fully opaque overlay receives no further animation frames.
    // Keep checking its Z order even when both window exceptions are disabled.
    if !coverage.tracking {
        let interval = if coverage.policy.active {
            FOREGROUND_POLL_MILLISECONDS
        } else {
            COVERAGE_POLL_MILLISECONDS
        };
        if unsafe { SetTimer(window, COVERAGE_TIMER, interval, None) } == 0 {
            let error = win_error("启动黑幕覆盖检查失败");
            let _ = coverage.clear_region(window);
            coverage.hide(window);
            return Err(error);
        }
        coverage.tracking = true;
    }
    let alpha = frame.alpha;
    if coverage.needs_alpha_update(alpha) {
        if unsafe { SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA) } == 0 {
            let error = win_error("更新黑幕透明度失败");
            coverage.hide(window);
            return Err(error);
        }
        coverage.last_alpha = Some(alpha);
    }
    if coverage.needs_position_update(&bounds) {
        if unsafe {
            SetWindowPos(
                window,
                HWND_TOPMOST,
                bounds.left,
                bounds.top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        } == 0
        {
            let error = win_error("更新黑幕位置失败");
            coverage.hide(window);
            return Err(error);
        }
        coverage.positioned_bounds = Some(bounds);
    }
    if repaint {
        slat_paint::redraw(window);
    }
    Ok(())
}

fn overlay_thread(
    receiver: mpsc::Receiver<OverlayCommand>,
    ready: mpsc::SyncSender<Result<u32, String>>,
    system_events: mpsc::Sender<SystemEvent>,
) {
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let class_name = wide("FishcreenRustOverlayWindow");
    let title = wide("fishcreen native overlay");
    let module = unsafe { GetModuleHandleW(null()) };
    let class = WNDCLASSW {
        lpfnWndProc: Some(overlay_proc),
        hInstance: module,
        hbrBackground: unsafe { GetStockObject(BLACK_BRUSH) },
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        // Re-creating an overlay after a settings restart can reuse its class.
        const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
        if unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
            let _ = ready.send(Err(win_error("注册黑幕窗口失败")));
            return;
        }
    }
    let mut event_sender = Box::new(system_events);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            module,
            (&mut *event_sender as *mut mpsc::Sender<SystemEvent>).cast::<c_void>(),
        )
    };
    if window.is_null() {
        let _ = ready.send(Err(win_error("创建原生黑幕失败")));
        return;
    }
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() {
        unsafe { DestroyWindow(window) };
        return;
    }

    let mut message = MSG::default();
    let mut coverage = OverlayCoverage::default();
    'messages: loop {
        let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        if message.message == OVERLAY_MESSAGE {
            while let Ok(command) = receiver.try_recv() {
                match command {
                    OverlayCommand::Cover(bounds, frame, policy, response) => {
                        let _ = response.send(cover_window(
                            window,
                            bounds,
                            frame,
                            policy,
                            &mut coverage,
                        ));
                    }
                    OverlayCommand::Hide(response) => {
                        coverage.hide(window);
                        let _ = response.send(Ok(()));
                    }
                    OverlayCommand::Stop => break 'messages,
                }
            }
        } else if message.hwnd == window
            && message.message == WM_TIMER
            && message.wParam == COVERAGE_TIMER
        {
            coverage.tick(window);
        } else {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    coverage.stop_tracking(window);
    if unsafe { IsWindow(window) } != 0 {
        unsafe { DestroyWindow(window) };
    }
}

impl Overlay {
    pub fn new() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let (events_sender, events_receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("fishcreen-overlay".to_owned())
            .spawn(move || overlay_thread(receiver, ready_sender, events_sender))
            .map_err(|error| format!("启动原生黑幕线程失败：{error}"))?;
        match ready_receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(thread_id)) => Ok(Self {
                sender,
                thread_id,
                thread: Mutex::new(Some(thread)),
                system_events: Mutex::new(Some(events_receiver)),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => Err(format!("等待原生黑幕初始化失败：{error}")),
        }
    }

    pub fn take_system_events(&mut self) -> Option<mpsc::Receiver<SystemEvent>> {
        self.system_events.lock().ok()?.take()
    }

    fn wake(&self) -> Result<(), String> {
        if unsafe { PostThreadMessageW(self.thread_id, OVERLAY_MESSAGE, 0, 0) } == 0 {
            return Err(win_error("唤醒黑幕线程失败"));
        }
        Ok(())
    }

    pub fn cover(
        &self,
        bounds: Rect,
        frame: OverlayFrame,
        policy: WindowPolicy,
    ) -> Result<(), String> {
        let (response, result) = mpsc::sync_channel(1);
        self.sender
            .send(OverlayCommand::Cover(bounds, frame, policy, response))
            .map_err(|_| "黑幕线程已经关闭".to_owned())?;
        self.wake()?;
        result
            .recv_timeout(Duration::from_secs(2))
            .map_err(|error| format!("等待黑幕更新失败：{error}"))?
    }

    pub fn hide(&self) -> Result<(), String> {
        let (response, result) = mpsc::sync_channel(1);
        self.sender
            .send(OverlayCommand::Hide(response))
            .map_err(|_| "黑幕线程已经关闭".to_owned())?;
        self.wake()?;
        result
            .recv_timeout(Duration::from_secs(2))
            .map_err(|error| format!("等待黑幕隐藏失败：{error}"))?
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = self.sender.send(OverlayCommand::Stop);
        let _ = self.wake();
        if let Ok(mut thread) = self.thread.lock() {
            if let Some(thread) = thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests;
