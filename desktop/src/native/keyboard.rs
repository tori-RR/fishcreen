//! Keyboard activity belongs to the foreground window's monitor. Use the
//! existing tray message pump and never request the raw key data.
use super::win_error;
use std::{mem::size_of, ptr::null_mut, sync::Mutex};
use tray_icon::TrayIcon;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL,
};
use windows_sys::Win32::UI::{
    Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE},
    Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    WindowsAndMessaging::{GetForegroundWindow, WM_INPUT, WM_NCDESTROY},
};

// Coalesce input between engine samples. Only a point on the monitor crosses
// threads; no key, window handle or process identifier is retained.
static ACTIVITY: Mutex<Option<(i32, i32)>> = Mutex::new(None);

pub fn take_activity() -> Option<(i32, i32)> {
    ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn foreground_screen() -> Option<(i32, i32)> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if monitor.is_null() || unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    Some((info.rcMonitor.left, info.rcMonitor.top))
}

fn register(window: HWND) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: 0x01, // Generic Desktop
        usUsage: 0x06,     // Keyboard
        dwFlags: if window.is_null() {
            RIDEV_REMOVE
        } else {
            RIDEV_INPUTSINK
        },
        hwndTarget: window,
    };
    unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}

pub fn install(tray: &TrayIcon) -> Result<(), String> {
    let window = tray.window_handle();
    if unsafe { SetWindowSubclass(window, Some(input_proc), 1, 0) } == 0 {
        return Err(win_error("无法监听键盘活动，继续使用鼠标判断失焦"));
    }
    if !register(window) {
        let error = win_error("无法注册键盘活动，继续使用鼠标判断失焦");
        unsafe { RemoveWindowSubclass(window, Some(input_proc), 1) };
        return Err(error);
    }
    Ok(())
}

unsafe extern "system" fn input_proc(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            if let Some(point) = foreground_screen() {
                *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(point);
            }
        }
        WM_NCDESTROY => {
            register(null_mut());
            unsafe { RemoveWindowSubclass(window, Some(input_proc), id) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, msg, wp, lp) }
}
