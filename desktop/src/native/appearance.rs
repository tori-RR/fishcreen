use std::{mem::size_of, ptr::null_mut, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::HWND,
    System::{
        LibraryLoader::{
            GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        },
        SystemInformation::{GetVersionExW, OSVERSIONINFOW},
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            LoadImageW, SendMessageW, SystemParametersInfoW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
            LR_DEFAULTSIZE, LR_SHARED, SPI_GETHIGHCONTRAST, WM_SETICON,
        },
    },
};

static NOTIFY: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn on_change(notify: impl Fn() + Send + Sync + 'static) {
    let _ = NOTIFY.set(Box::new(notify));
}

pub(super) fn notify_change() {
    if let Some(notify) = NOTIFY.get() {
        notify();
    }
}

pub fn icon_id(dark: bool) -> u16 {
    if dark {
        2
    } else {
        1
    }
}

/// The caller owns this live settings HWND. Windows retains the shared resource.
pub unsafe fn set_window_icon(hwnd: HWND, dark: bool) {
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let icon = LoadImageW(
            module,
            icon_id(dark) as usize as _,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        );
        if !icon.is_null() {
            for kind in [ICON_BIG, ICON_SMALL] {
                SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemes = unsafe extern "system" fn();

fn menu_functions() -> Option<(SetPreferredAppMode, FlushMenuThemes)> {
    let mut os = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // Undocumented uxtheme exports. Ordinal 135 had a different ABI before 1903.
    // Keep the system DLL loaded for the lifetime of the cached function pointers.
    unsafe {
        if GetVersionExW(&mut os) == 0 || os.dwBuildNumber < 18362 {
            return None;
        }
        let module = LoadLibraryExW(
            windows_sys::core::w!("uxtheme.dll"),
            null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return None;
        }
        let set = GetProcAddress(module, 135usize as _)?;
        let flush = GetProcAddress(module, 136usize as _)?;
        Some((
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreferredAppMode>(set),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FlushMenuThemes>(flush),
        ))
    }
}

pub(crate) fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        let ok = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&mut contrast as *mut HIGHCONTRASTW).cast(),
            0,
        );
        ok == 0 || contrast.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

pub fn set_menu_theme(dark: bool) {
    static FUNCTIONS: OnceLock<Option<(SetPreferredAppMode, FlushMenuThemes)>> = OnceLock::new();
    let Some((set, flush)) = FUNCTIONS.get_or_init(menu_functions) else {
        return;
    };
    // Only affect menus in this process. Leave accessible colors under Windows control.
    unsafe {
        let mode = if high_contrast() {
            0 // Default
        } else if dark {
            2
        } else {
            3
        }; // ForceDark / ForceLight
        set(mode);
        flush();
    }
}
