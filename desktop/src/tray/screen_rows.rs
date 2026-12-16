//! Build both lines before Windows measures the popup. Windows then draws
//! the same bitmap for idle, highlighted and expanded rows, including fades.
use std::{cell::RefCell, ptr::null_mut};
use tray_icon::{
    menu::{ContextMenu, Menu},
    TrayIcon,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) fn install(tray: &TrayIcon, menu: &Menu, dark: bool) {
    // Reinstalling the same subclass updates just the theme flag.
    unsafe {
        SetWindowSubclass(
            tray.window_handle(),
            Some(menu_proc),
            menu.hpopupmenu() as usize,
            dark as usize,
        );
    }
}

thread_local! {
    static ROWS: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
}

fn prefer_native_text() -> bool {
    let mut reader = 0i32;
    unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, (&mut reader as *mut i32).cast(), 0) };
    reader != 0 || crate::native::appearance::high_contrast()
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    root: usize,
    dark: usize,
) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if wp == root && matches!(msg, WM_INITMENUPOPUP | WM_UNINITMENUPOPUP) {
        let menu = root as HMENU;
        for row in ROWS.take() {
            row.restore(menu);
        }
        if msg == WM_INITMENUPOPUP && !prefer_native_text() {
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            ROWS.set(make_rows(menu, dpi, dark != 0));
        }
    }
    result
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

struct Row {
    index: u32,
    label: Vec<u16>,
    dot: HBITMAP,
    _image: Bitmap,
}

impl Row {
    fn restore(mut self, menu: HMENU) {
        // Return ownership of the gutter to muda before it next updates its icon.
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_TYPE,
            fType: MFT_STRING,
            dwTypeData: self.label.as_mut_ptr(),
            ..Default::default()
        };
        unsafe {
            SetMenuItemInfoW(menu, self.index, 1, &info);
            info.fMask = MIIM_BITMAP | MIIM_CHECKMARKS;
            info.hbmpItem = self.dot;
            SetMenuItemInfoW(menu, self.index, 1, &info);
        }
    }
}

fn make_rows(menu: HMENU, dpi: u32, dark: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    unsafe {
        if SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
            0,
            dpi,
        ) == 0
        {
            return rows;
        }
        for index in 2..GetMenuItemCount(menu) {
            if GetSubMenu(menu, index).is_null() {
                break;
            }
            let index = index as u32;
            let mut label = vec![0u16; 128];
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_STRING | MIIM_BITMAP,
                dwTypeData: label.as_mut_ptr(),
                cch: label.len() as u32,
                ..Default::default()
            };
            if GetMenuItemInfoW(menu, index, 1, &mut info) == 0
                || info.cch as usize >= label.len() - 1
            {
                continue;
            }
            label.truncate(info.cch as usize + 1);
            let Some(split) = label.iter().position(|&c| c == 0x3000) else {
                continue;
            };
            let Some(image) = render(
                &label[..split],
                &label[split + 1..info.cch as usize],
                metrics.lfMenuFont,
                dpi,
                dark,
            ) else {
                continue;
            };
            // MIIM_BITMAP alone expands the icon gutter of every menu item.
            // MFT_BITMAP replaces only the content of this particular row.
            let dot = info.hbmpItem;
            info.fMask = MIIM_TYPE;
            info.fType = MFT_BITMAP;
            info.dwTypeData = image.0.cast();
            if SetMenuItemInfoW(menu, index, 1, &info) != 0 {
                let row = Row {
                    index,
                    label,
                    dot,
                    _image: image,
                };
                if SetMenuItemBitmaps(menu, index, MF_BYPOSITION, dot, dot) != 0 {
                    rows.push(row);
                } else {
                    row.restore(menu);
                }
            }
        }
    }
    rows
}

fn render(role: &[u16], model: &[u16], mut font: LOGFONTW, dpi: u32, dark: bool) -> Option<Bitmap> {
    if dpi == 0 {
        return None;
    }
    // A twelve-character label can be much wider than twelve average glyphs.
    // Size the bitmap to the actual caption, including any trailing ellipsis.
    font.lfQuality = ANTIALIASED_QUALITY;
    let mut caption = font;
    caption.lfHeight = font.lfHeight * 7 / 8;
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    if dc.is_null() {
        return None;
    }
    let mut measured = RECT::default();
    unsafe {
        let small = CreateFontIndirectW(&caption);
        if small.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, small);
        DrawTextW(
            dc,
            model.as_ptr(),
            model.len() as i32,
            &mut measured,
            DT_CALCRECT | DT_HIDEPREFIX | DT_SINGLELINE,
        );
        SelectObject(dc, previous);
        DeleteObject(small);
    }
    let width = ((94 * dpi / 96) as i32).max(measured.right + 2);
    let half = ((17 * dpi / 96) as i32).max(font.lfHeight.abs() + 3);
    let height = half * 2;
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    unsafe {
        let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let image = Bitmap(bitmap);
        let old = SelectObject(dc, bitmap);
        PatBlt(dc, 0, 0, width, height, BLACKNESS);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0xffffff);
        let mut ok = !old.is_null();
        for (top, line, font) in [(0, role, font), (half, model, caption)] {
            let hfont = CreateFontIndirectW(&font);
            if hfont.is_null() {
                ok = false;
                break;
            }
            let previous = SelectObject(dc, hfont);
            let mut rect = RECT {
                left: 0,
                top,
                right: width,
                bottom: top + half,
            };
            ok &= DrawTextW(
                dc,
                line.as_ptr(),
                line.len() as i32,
                &mut rect,
                DT_LEFT | DT_HIDEPREFIX | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            ) != 0;
            SelectObject(dc, previous);
            DeleteObject(hfont);
        }
        GdiFlush();
        SelectObject(dc, old);
        DeleteDC(dc);
        if !ok {
            return None;
        }
        // Convert grayscale glyph coverage into premultiplied BGRA so the
        // native highlight can show through without an opaque background.
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (width * height) as usize);
        let tones = if dark { [255, 188] } else { [20, 98] };
        for (line, tone) in pixels.chunks_mut((width * half) as usize).zip(tones) {
            for pixel in line {
                let alpha = *pixel & 255;
                *pixel = (alpha << 24) | ((alpha * tone + 127) / 255) * 0x10101;
            }
        }
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::menu::{MenuItem, PredefinedMenuItem, Submenu};

    #[test]
    fn repeated_popups_keep_two_lines_dots_and_submenu_identity() {
        let menu = Menu::new();
        menu.append(&MenuItem::new("Settings", true, None)).unwrap();
        menu.append(&PredefinedMenuItem::separator()).unwrap();
        let label = "副屏1\u{3000}WWWWWWWWWWWW...";
        let screen = Submenu::new(label, true);
        screen.set_icon(Some(crate::tray::screen_dot(0x92c8a6).unwrap()));
        menu.append(&screen).unwrap();
        let root = menu.hpopupmenu() as HMENU;
        let child = unsafe { GetSubMenu(root, 2) };
        assert!(!child.is_null());
        let icon = || {
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP | MIIM_CHECKMARKS,
                ..Default::default()
            };
            assert_ne!(unsafe { GetMenuItemInfoW(root, 2, 1, &mut info) }, 0);
            (info.hbmpItem, info.hbmpUnchecked)
        };
        let dot = icon().0;
        assert!(!dot.is_null());
        for (dpi, dark) in [(96, true), (120, false), (144, true)] {
            let mut rows = make_rows(root, dpi, dark);
            assert_eq!(rows.len(), 1);
            let row = rows.pop().unwrap();
            assert_eq!(icon(), (row._image.0, dot));
            let mut bitmap = BITMAP::default();
            assert_ne!(
                unsafe {
                    GetObjectW(
                        row._image.0,
                        size_of::<BITMAP>() as i32,
                        (&mut bitmap as *mut BITMAP).cast(),
                    )
                },
                0
            );
            let count = (bitmap.bmWidth * bitmap.bmHeight) as usize;
            assert!(bitmap.bmWidth > (94 * dpi / 96) as i32);
            let mut pixels = vec![0u32; count];
            let bytes = (count * 4) as i32;
            assert_eq!(
                unsafe { GetBitmapBits(row._image.0, bytes, pixels.as_mut_ptr().cast()) },
                bytes
            );
            for line in pixels.chunks_exact(count / 2) {
                assert!(line.iter().any(|pixel| pixel >> 24 != 0));
                assert_eq!(line[0], 0);
            }
            row.restore(root);
            assert_eq!(icon(), (dot, null_mut()));
            assert_eq!(unsafe { GetSubMenu(root, 2) }, child);
            let mut text = [0u16; 64];
            let len = unsafe { GetMenuStringW(root, 2, text.as_mut_ptr(), 64, MF_BYPOSITION) };
            assert_eq!(String::from_utf16_lossy(&text[..len as usize]), label);
        }
    }
}
