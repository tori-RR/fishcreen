//! GPUI-Fast owns mouse capture. Keep the preview frame and cursor local to
//! the settings thread, and resolve the executable only on button release.
use super::{
    apps, cursor_position, wide, win_error,
    window::{application_window, overlay_dimensions, window_frame, OwnedRegion},
    Rect,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{CombineRgn, COLOR_HIGHLIGHT, RGN_DIFF},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, VK_ESCAPE, VK_RBUTTON},
        WindowsAndMessaging::*,
    },
};

pub(super) fn application_at((x, y): (i32, i32), exclude: u32) -> Option<(u32, Rect)> {
    // Match the top-level owner used by WindowPolicy, even over child controls.
    let window = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    let rect = window_frame(window, null_mut())?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    (pid != 0 && pid != exclude && application_window(window)).then_some((pid, rect))
}

const REORDER: u32 = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER;

pub struct WindowPicker {
    host: HWND,
    origin: (i32, i32),
    dragging: bool,
    lowered: bool,
    outline: Outline,
    highlighted: Option<Rect>,
    previous_cursor: HCURSOR,
}

impl WindowPicker {
    pub fn start() -> Result<Self, String> {
        let host = unsafe { GetCapture() };
        if host.is_null() {
            return Err("未捕获鼠标，请按住准星拖动".into());
        }
        let origin = cursor_position()?;
        let cross = unsafe { LoadCursorW(null_mut(), IDC_CROSS) };
        if cross.is_null() {
            return Err(win_error("加载准星失败"));
        }
        Ok(Self {
            host,
            origin,
            dragging: false,
            lowered: false,
            outline: Outline(null_mut()),
            highlighted: None,
            previous_cursor: unsafe { SetCursor(cross) },
        })
    }

    fn cancelled(&self) -> bool {
        unsafe {
            GetForegroundWindow() != self.host
                || GetAsyncKeyState(VK_ESCAPE.into()) < 0
                || GetAsyncKeyState(VK_RBUTTON.into()) < 0
        }
    }

    fn past_threshold(&self, point: (i32, i32)) -> bool {
        let dx = point.0.abs_diff(self.origin.0);
        let dy = point.1.abs_diff(self.origin.1);
        dx >= unsafe { GetSystemMetrics(SM_CXDRAG) } as u32
            || dy >= unsafe { GetSystemMetrics(SM_CYDRAG) } as u32
    }

    pub fn update(&mut self) -> Result<bool, String> {
        if self.cancelled() || unsafe { GetCapture() } != self.host {
            return Ok(false);
        }
        let point = cursor_position()?;
        if !self.dragging {
            if !self.past_threshold(point) {
                return Ok(true);
            }
            self.dragging = true;
            self.lowered =
                unsafe { SetWindowPos(self.host, HWND_BOTTOM, 0, 0, 0, 0, REORDER) } != 0;
        }
        let next = application_at(point, std::process::id()).map(|(_, rect)| rect);
        if self.highlighted != next {
            if let Some(rect) = &next {
                self.outline
                    .show(rect, unsafe { GetDpiForWindow(self.host) })?;
            } else {
                self.outline.hide();
            }
            self.highlighted = next;
        }
        Ok(true)
    }

    pub fn finish(self) -> Result<Option<String>, String> {
        // GPUI releases capture before dispatching MouseUp. Recheck the point
        // instead of accepting a stale preview if the window moved or closed.
        if self.cancelled() {
            return Ok(None);
        }
        let point = cursor_position()?;
        if !self.dragging && !self.past_threshold(point) {
            return Ok(None);
        }
        self.outline.hide();
        let (pid, _) = application_at(point, std::process::id())
            .ok_or("未选中应用窗口，请拖到目标窗口后松开")?;
        apps::image_path(pid, &mut vec![0; 32768])
            .map(Some)
            .ok_or_else(|| "无法读取该窗口的程序路径，请从进程列表选择".into())
    }
}

impl Drop for WindowPicker {
    fn drop(&mut self) {
        unsafe {
            if self.lowered && GetForegroundWindow() == self.host {
                SetWindowPos(self.host, HWND_TOP, 0, 0, 0, 0, REORDER);
            }
            SetCursor(self.previous_cursor);
        }
    }
}

struct Outline(HWND);

impl Outline {
    fn hide(&self) {
        if !self.0.is_null() {
            unsafe { ShowWindow(self.0, SW_HIDE) };
        }
    }

    fn show(&mut self, rect: &Rect, dpi: u32) -> Result<(), String> {
        if self.0.is_null() {
            let name = wide("FishcreenPickerOutline");
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: unsafe { GetModuleHandleW(null()) },
                hbrBackground: (COLOR_HIGHLIGHT + 1) as _,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            unsafe { RegisterClassW(&class) };
            self.0 = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    name.as_ptr(),
                    null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    class.hInstance,
                    null(),
                )
            };
            if self.0.is_null()
                || unsafe { SetLayeredWindowAttributes(self.0, 0, 255, LWA_ALPHA) } == 0
            {
                return Err(win_error("创建拾取边框失败"));
            }
        }
        let (w, h) = overlay_dimensions(rect).ok_or("窗口范围无效")?;
        let thickness = (dpi as i32 * 3 / 96).max(2);
        let ring = OwnedRegion::rectangle(0, 0, w, h)?;
        if w > 2 * thickness && h > 2 * thickness {
            let inside =
                OwnedRegion::rectangle(thickness, thickness, w - thickness, h - thickness)?;
            if unsafe { CombineRgn(ring.0, ring.0, inside.0, RGN_DIFF) } == 0 {
                return Err(win_error("计算拾取边框失败"));
            }
        }
        ring.transfer_to_window(self.0)?;
        if unsafe {
            SetWindowPos(
                self.0,
                HWND_TOPMOST,
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        } == 0
        {
            return Err(win_error("显示拾取边框失败"));
        }
        Ok(())
    }
}

impl Drop for Outline {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyWindow(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{GetWindowRgn, PtInRegion};

    #[test]
    fn outline_is_hollow_nonactivating_and_destroyed_on_cancel() {
        let mut outline = Outline(null_mut());
        let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 5400;
        let rect = Rect {
            left,
            top: 100,
            right: left + 420,
            bottom: 300,
        };
        outline.show(&rect, 144).unwrap();
        let hwnd = outline.0;
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let required = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        assert_eq!(style & required, required);
        let region = OwnedRegion::rectangle(0, 0, 0, 0).unwrap();
        assert_ne!(unsafe { GetWindowRgn(hwnd, region.0) }, 0);
        assert_ne!(unsafe { PtInRegion(region.0, 2, 90) }, 0);
        assert_eq!(unsafe { PtInRegion(region.0, 210, 100) }, 0);
        assert_ne!(unsafe { GetForegroundWindow() }, hwnd);
        outline.hide();
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        outline.show(&rect, 96).unwrap();
        assert_eq!(outline.0, hwnd);
        drop(outline);
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }
}
