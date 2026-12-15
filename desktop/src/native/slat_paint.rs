use crate::overlay_animation::{vintage::Finish, BlindFrame};
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::{null, null_mut},
};
pub(super) use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ERASEBKGND, WM_PAINT};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        BeginPaint, EndPaint, FillRect, GetStockObject, RedrawWindow, StretchDIBits, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLACK_BRUSH, DIB_RGB_COLORS, HDC, PAINTSTRUCT, RDW_ERASE,
        RDW_INVALIDATE, RDW_UPDATENOW, SRCCOPY,
    },
};

// Each overlay owns one dedicated window thread. Keep the latest finish here
// so WM_PAINT can redraw newly exposed areas after an application cutout moves.
thread_local! {
    static SURFACE: RefCell<Option<Finish>> = const { RefCell::new(None) };
}

pub(super) fn active() -> bool {
    SURFACE.with_borrow(Option::is_some)
}

pub(super) fn clear() -> bool {
    SURFACE.take().is_some()
}

pub(super) fn prepare(blinds: Option<BlindFrame>, width: i32, height: i32) -> bool {
    let Some(frame) = blinds.filter(|f| f.vintage()) else {
        // Repaint with the class's black brush on reaching full closure.
        return clear();
    };
    SURFACE.with_borrow_mut(|slot| {
        slot.get_or_insert_with(Finish::default)
            .render(frame, width, height);
    });
    true
}

pub(super) fn redraw(window: HWND) {
    unsafe {
        RedrawWindow(
            window,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW,
        );
    }
}

fn draw(dc: HDC, finish: &Finish) -> bool {
    let stride = finish.stride() as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: stride,
            biHeight: -finish.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // The DC is clipped by the full-resolution window region, including
    // all the active and designated application cutouts.
    unsafe {
        StretchDIBits(
            dc,
            0,
            0,
            finish.width,
            finish.height,
            0,
            0,
            stride,
            finish.height,
            finish.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    }
}

pub(super) fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    unsafe {
        let dc = BeginPaint(window, &mut paint);
        if !dc.is_null() && !SURFACE.with_borrow(|slot| slot.as_ref().is_some_and(|f| draw(dc, f)))
        {
            FillRect(dc, &paint.rcPaint, GetStockObject(BLACK_BRUSH));
        }
        EndPaint(window, &paint);
    }
}
