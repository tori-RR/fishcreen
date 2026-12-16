//! Preserve the native themed popup (including keyboard navigation, highlights,
//! arrows and screen dots). Owner-drawn rows disable theming for the whole menu.
use tray_icon::{
    menu::{ContextMenu, Menu},
    TrayIcon,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) fn install(tray: &TrayIcon, menu: &Menu) {
    // The tray owns the menu and the subclass, which stores no Rust pointers.
    unsafe {
        SetWindowSubclass(
            tray.window_handle(),
            Some(menu_proc),
            1,
            menu.hpopupmenu() as usize,
        );
    }
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    root: usize,
) -> LRESULT {
    unsafe {
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if msg == WM_ENTERIDLE && wp == MSGF_MENU as usize && lp != 0 {
            let popup = lp as HWND;
            if is_root(popup, root) && !crate::native::appearance::high_contrast() {
                // Windows can report idle while the popup is still fading in.
                // Retry once after the animation, never poll an obscured menu.
                if !draw(popup, root as HMENU) {
                    SetTimer(popup, root, 180, Some(after_fade));
                }
            }
        }
        result
    }
}

unsafe fn is_root(popup: HWND, root: usize) -> bool {
    let mut info = MENUBARINFO {
        cbSize: size_of::<MENUBARINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMenuBarInfo(popup, OBJID_CLIENT, 0, &mut info) != 0 && info.hMenu as usize == root }
}

unsafe extern "system" fn after_fade(popup: HWND, _: u32, root: usize, _: u32) {
    unsafe {
        KillTimer(popup, root);
        if is_root(popup, root) {
            draw(popup, root as HMENU);
        }
    }
}

// Keep the real tab-delimited label available to accessibility tools and
// as the native fallback. Only touch the secondary column, inside the focus ring.
unsafe fn draw(popup: HWND, menu: HMENU) -> bool {
    unsafe {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let dpi = GetDpiForWindow(popup);
        if SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
            0,
            dpi,
        ) == 0
        {
            return true;
        }
        let mut origin = POINT::default();
        ClientToScreen(popup, &mut origin);
        let dc = GetDC(popup);
        if dc.is_null() {
            return true;
        }
        let mut ready = true;
        let saved = SaveDC(dc);
        let mut font = metrics.lfMenuFont;
        font.lfHeight = font.lfHeight * 7 / 8;
        let small = CreateFontIndirectW(&font);
        if saved != 0 && !small.is_null() {
            SelectObject(dc, small);
            SetBkMode(dc, TRANSPARENT as i32);
            for index in 2..GetMenuItemCount(menu) {
                if GetSubMenu(menu, index).is_null() {
                    break;
                }
                let mut text = [0u16; 64];
                let len = GetMenuStringW(menu, index as u32, text.as_mut_ptr(), 64, MF_BYPOSITION);
                let Some(split) = text.iter().position(|&c| c == 9) else {
                    continue;
                };
                let mut rect = RECT::default();
                if GetMenuItemRect(popup, menu, index as u32, &mut rect) == 0 {
                    continue;
                }
                OffsetRect(&mut rect, -origin.x, -origin.y);
                rect.top += 2;
                rect.bottom -= 2;
                rect.left += (76 * dpi / 96) as i32;
                rect.right -= (18 * dpi / 96) as i32;
                if rect.right <= rect.left {
                    continue;
                }
                let bg = GetPixel(dc, rect.left, rect.top);
                if bg == u32::MAX {
                    ready = false;
                    break;
                }
                SetDCBrushColor(dc, bg);
                FillRect(dc, &rect, GetStockObject(DC_BRUSH));
                rect.right -= (10 * dpi / 96) as i32;
                SetTextColor(dc, if (bg & 255) < 128 { 0xbcbcbc } else { 0x626262 });
                DrawTextW(
                    dc,
                    text[split + 1..].as_ptr(),
                    len - split as i32 - 1,
                    &mut rect,
                    DT_RIGHT | DT_HIDEPREFIX | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }
        if saved != 0 {
            RestoreDC(dc, saved);
        }
        if !small.is_null() {
            DeleteObject(small);
        }
        ReleaseDC(popup, dc);
        ready
    }
}
