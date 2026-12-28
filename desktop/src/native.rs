//! Windows-only monitor access and a WebView-free, click-through black overlay.
//!
//! Physical monitor handles never escape the DDC worker that opened them. Window
//! messages and layered-window updates belong to a separate message-pump thread.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    },
    Foundation::{LPARAM, POINT, RECT},
    Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR,
        MONITORINFO, MONITORINFOEXW,
    },
    UI::HiDpi::{
        SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    },
    UI::WindowsAndMessaging::{GetCursorPos, EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY},
};

pub mod appearance;
pub mod apps;
pub mod github;
pub mod keyboard;
mod overlay;
pub mod picker;
mod slat_paint;
mod startup;
mod surfaces;
mod window;

pub use overlay::{Overlay, SystemEvent, WindowPolicy};
pub use startup::{set_startup_enabled, startup_enabled, SingleInstanceGuard};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn from_wide(text: &[u16]) -> String {
    let length = text
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..length])
}

fn win_error(context: &str) -> String {
    format!("{context}：{}", std::io::Error::last_os_error())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub stable_id: String,
    /// None until a background brightness read has completed.
    #[serde(default)]
    pub ddc_brightness: Option<bool>,
    pub name: String,
    pub gdi_name: String,
    pub bounds: Rect,
    pub primary: bool,
}

#[derive(Clone)]
struct ActiveMonitor {
    monitor: Monitor,
    handle: HMONITOR,
    interface_id: String,
    model_id: String,
}

/// Windows device-interface identity, not the model token shared by identical panels.
pub fn is_concrete_monitor_id(value: &str) -> bool {
    let mut parts = value.split('#');
    parts
        .next()
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\DISPLAY"))
        && parts.next().is_some_and(|part| !part.is_empty())
        && parts.next().is_some_and(|part| !part.is_empty())
        && parts.next().is_some_and(|part| !part.is_empty())
}

pub fn monitor_model_id(value: &str) -> Option<&str> {
    is_concrete_monitor_id(value)
        .then(|| value.split('#').nth(1))
        .flatten()
}

unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _dc: HDC,
    _rectangle: *mut RECT,
    data: LPARAM,
) -> i32 {
    let monitors = unsafe { &mut *(data as *mut Vec<ActiveMonitor>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) } == 0
    {
        return 1;
    }

    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    if unsafe {
        EnumDisplayDevicesW(
            info.szDevice.as_ptr(),
            0,
            &mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    } == 0
    {
        return 1;
    }

    // A display with a stable identity can still use the overlay when Windows
    // cannot open a physical monitor. Only BrightnessHandle needs that handle.
    let interface_id = from_wide(&device.DeviceID);
    if !is_concrete_monitor_id(&interface_id) {
        // A model or GDI label is not enough evidence to identify a physical panel.
        return 1;
    }
    let gdi_name = from_wide(&info.szDevice);
    let model_id = interface_id
        .split('#')
        .nth(1)
        .filter(|value| !value.is_empty())
        .unwrap_or(&gdi_name)
        .to_owned();
    let description = from_wide(&device.DeviceString);
    let name = match model_id.as_str() {
        "DELA0E7" => "Dell S2417DG".to_owned(),
        _ if description.is_empty() => model_id.clone(),
        _ => format!("{description} ({model_id})"),
    };
    let bounds = info.monitorInfo.rcMonitor;
    monitors.push(ActiveMonitor {
        monitor: Monitor {
            stable_id: interface_id.clone(),
            ddc_brightness: None,
            name,
            gdi_name,
            bounds: Rect {
                left: bounds.left,
                top: bounds.top,
                right: bounds.right,
                bottom: bounds.bottom,
            },
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        },
        handle,
        interface_id,
        model_id,
    });
    1
}

fn active_monitors() -> Result<Vec<ActiveMonitor>, String> {
    let mut monitors: Vec<ActiveMonitor> = Vec::new();
    if unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect_monitor),
            &mut monitors as *mut Vec<ActiveMonitor> as LPARAM,
        )
    } == 0
    {
        return Err(win_error("枚举显示器失败"));
    }

    distinguish_monitor_names(&mut monitors);
    Ok(monitors)
}

fn distinguish_monitor_names(monitors: &mut [ActiveMonitor]) {
    let mut counts = HashMap::new();
    for monitor in monitors.iter() {
        *counts.entry(monitor.model_id.clone()).or_insert(0usize) += 1;
    }
    for monitor in monitors.iter_mut() {
        if counts.get(&monitor.model_id).copied().unwrap_or(0) > 1 {
            monitor.monitor.name =
                format!("{} · {}", monitor.monitor.name, monitor.monitor.gdi_name);
        }
    }
}

fn matches_concrete_monitor(monitor: &ActiveMonitor, target: &str) -> bool {
    is_concrete_monitor_id(target) && monitor.interface_id.eq_ignore_ascii_case(target)
}

pub fn enumerate_monitors() -> Result<Vec<Monitor>, String> {
    active_monitors().map(|items| items.into_iter().map(|item| item.monitor).collect())
}

pub fn cursor_position() -> Result<(i32, i32), String> {
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return Err(win_error("读取鼠标位置失败"));
    }
    Ok((point.x, point.y))
}

pub fn set_dpi_awareness() {
    // An existing application manifest may already have established this mode.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brightness {
    pub minimum: u32,
    pub current: u32,
    pub maximum: u32,
}

impl Brightness {
    fn usable(&self) -> bool {
        self.minimum < self.maximum && (self.minimum..=self.maximum).contains(&self.current)
    }
}

pub struct BrightnessHandle {
    physical: Vec<PHYSICAL_MONITOR>,
    target_id: String,
    model_id: String,
}

impl BrightnessHandle {
    pub fn open(stable_id: &str) -> Result<Self, String> {
        if !is_concrete_monitor_id(stable_id) {
            return Err(
                "旧版屏幕选择只有型号，请在设置中重新选择具体屏幕；未执行硬件操作".to_owned(),
            );
        }
        let matches: Vec<_> = active_monitors()?
            .into_iter()
            .filter(|item| matches_concrete_monitor(item, stable_id))
            .collect();
        if matches.len() > 1 {
            return Err("显示器设备身份不唯一，已拒绝硬件操作，请检查显示拓扑".to_owned());
        }
        let monitor = matches
            .into_iter()
            .next()
            .ok_or_else(|| "未找到所选显示器，请检查连接和屏幕选择".to_owned())?;

        let mut count = 0;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor.handle, &mut count) } == 0 {
            return Err(win_error("枚举物理显示器失败"));
        }
        if count == 0 {
            return Err("所选屏幕没有可控制的物理显示器".to_owned());
        }
        if count > 1 {
            return Err("所选逻辑屏幕包含多个物理显示器，请改用扩展显示模式后重试".to_owned());
        }
        let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(monitor.handle, count, physical.as_mut_ptr()) }
            == 0
        {
            return Err(win_error("打开物理显示器失败"));
        }
        Ok(Self {
            physical,
            target_id: monitor.interface_id,
            model_id: monitor.model_id,
        })
    }

    pub fn target_id(&self) -> &str {
        &self.target_id
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn read(&self) -> Result<Brightness, String> {
        let mut value = Brightness {
            minimum: 0,
            current: 0,
            maximum: 0,
        };
        let handle = self.physical[0].hPhysicalMonitor;
        if unsafe {
            GetMonitorBrightness(
                handle,
                &mut value.minimum,
                &mut value.current,
                &mut value.maximum,
            )
        } == 0
        {
            return Err(win_error("读取硬件亮度失败，请检查显示器的 DDC/CI 设置"));
        }
        if !value.usable() {
            return Err("显示器返回的亮度范围无效".into());
        }
        Ok(value)
    }

    pub fn set(&self, value: u32) -> Result<(), String> {
        let handle = self.physical[0].hPhysicalMonitor;
        if unsafe { SetMonitorBrightness(handle, value) } == 0 {
            return Err(win_error("设置硬件亮度失败"));
        }
        Ok(())
    }
}

impl Drop for BrightnessHandle {
    fn drop(&mut self) {
        unsafe {
            DestroyPhysicalMonitors(self.physical.len() as u32, self.physical.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests;
