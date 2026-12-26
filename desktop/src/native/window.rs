//! Window bounds and region ownership shared by the overlay and the picker.

use super::{from_wide, win_error, Rect};
use crate::overlay_animation::BlindFrame;
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
    Graphics::Gdi::{
        CreatePolyPolygonRgn, CreateRectRgn, DeleteObject, SetWindowRgn, HRGN, WINDING,
    },
    UI::WindowsAndMessaging::{
        GetClassNameW, GetDesktopWindow, GetShellWindow, IsIconic, IsWindow, IsWindowVisible,
    },
};

// A region remains owned here until SetWindowRgn succeeds; after that Windows
// owns and eventually frees it. Temporary cutout regions always stay ours.
pub(super) struct OwnedRegion(pub(super) HRGN);

impl OwnedRegion {
    pub(super) fn blinds(width: i32, height: i32, frame: BlindFrame) -> Result<Self, String> {
        // One region for the whole frame, including any touching closed slats.
        let mut points = [[POINT::default(); 4]; crate::config::MAX_SLATS as usize];
        let mut count = 0;
        for slat in frame.slats(width, height) {
            points[count] = [
                POINT { x: 0, y: slat.top },
                POINT {
                    x: width,
                    y: slat.top,
                },
                POINT {
                    x: width - slat.right_inset,
                    y: slat.bottom,
                },
                POINT {
                    x: 0,
                    y: slat.bottom,
                },
            ];
            count += 1;
        }
        if count == 0 {
            return Self::rectangle(0, 0, 0, 0);
        }
        let sizes = [4; crate::config::MAX_SLATS as usize];
        let region = unsafe {
            CreatePolyPolygonRgn(
                points.as_ptr().cast(),
                sizes.as_ptr(),
                count as i32,
                WINDING,
            )
        };
        if region.is_null() {
            Err(win_error("计算百叶窗区域失败"))
        } else {
            Ok(Self(region))
        }
    }

    pub(super) fn rectangle(left: i32, top: i32, right: i32, bottom: i32) -> Result<Self, String> {
        let region = unsafe { CreateRectRgn(left, top, right, bottom) };
        if region.is_null() {
            Err(win_error("创建黑幕区域失败"))
        } else {
            Ok(Self(region))
        }
    }

    pub(super) fn transfer_to_window(mut self, window: HWND) -> Result<(), String> {
        if unsafe { SetWindowRgn(window, self.0, 1) } == 0 {
            return Err(win_error("更新黑幕覆盖区域失败"));
        }
        self.0 = null_mut();
        Ok(())
    }
}

impl Drop for OwnedRegion {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

pub(super) fn overlay_dimensions(bounds: &Rect) -> Option<(i32, i32)> {
    let width = bounds.right.checked_sub(bounds.left)?;
    let height = bounds.bottom.checked_sub(bounds.top)?;
    (width > 0 && height > 0).then_some((width, height))
}

pub(super) fn intersection_in_overlay(bounds: &Rect, active: &Rect) -> Option<Rect> {
    overlay_dimensions(bounds)?;
    if active.right <= active.left || active.bottom <= active.top {
        return None;
    }
    let left = bounds.left.max(active.left);
    let top = bounds.top.max(active.top);
    let right = bounds.right.min(active.right);
    let bottom = bounds.bottom.min(active.bottom);
    if left >= right || top >= bottom {
        return None;
    }
    Some(Rect {
        left: left.checked_sub(bounds.left)?,
        top: top.checked_sub(bounds.top)?,
        right: right.checked_sub(bounds.left)?,
        bottom: bottom.checked_sub(bounds.top)?,
    })
}

pub(super) fn shell_window_class(name: &str) -> bool {
    matches!(
        name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

pub(super) fn application_window(window: HWND) -> bool {
    let mut class_name = [0u16; 256];
    let length = unsafe { GetClassNameW(window, class_name.as_mut_ptr(), class_name.len() as i32) };
    length > 0 && !shell_window_class(&from_wide(&class_name))
}

pub(super) fn window_frame(window: HWND, overlay: HWND) -> Option<Rect> {
    if window.is_null()
        || window == overlay
        || unsafe { IsWindowVisible(window) } == 0
        || unsafe { IsIconic(window) } != 0
        || window == unsafe { GetDesktopWindow() }
        || window == unsafe { GetShellWindow() }
    {
        return None;
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
    } < 0
        || cloaked != 0
    {
        return None;
    }
    let mut frame = RECT::default();
    if unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut frame as *mut RECT).cast::<c_void>(),
            size_of::<RECT>() as u32,
        )
    } < 0
        || unsafe { IsWindow(window) } == 0
    {
        return None;
    }
    Some(Rect {
        left: frame.left,
        top: frame.top,
        right: frame.right,
        bottom: frame.bottom,
    })
}
