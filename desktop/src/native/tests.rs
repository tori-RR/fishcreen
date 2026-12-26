use super::window::{intersection_in_overlay, overlay_dimensions, shell_window_class};
use super::*;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, RegisterClassW, SetTimer,
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WNDCLASSW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    },
};

const PANEL_A: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_A#{GUID}";
const PANEL_B: &str = r"\\?\DISPLAY#DELA0E7#INSTANCE_B#{GUID}";

fn panel(identity: &str) -> ActiveMonitor {
    ActiveMonitor {
        monitor: Monitor {
            stable_id: identity.into(),
            ddc_brightness: None,
            name: "Dell S2417DG".into(),
            gdi_name: "DISPLAY1".into(),
            bounds: Rect {
                left: 0,
                top: 0,
                right: 1440,
                bottom: 2560,
            },
            primary: false,
        },
        handle: null_mut(),
        interface_id: identity.into(),
        model_id: "DELA0E7".into(),
    }
}

#[test]
fn brightness_probe_accepts_endpoints_but_rejects_invalid_ranges() {
    let valid = |minimum, current, maximum| {
        Brightness {
            minimum,
            current,
            maximum,
        }
        .usable()
    };
    assert!(valid(0, 0, 100));
    assert!(valid(5, 100, 100));
    assert!(!valid(0, 0, 0));
    assert!(!valid(10, 5, 100));
    assert!(!valid(10, 110, 100));
    assert!(!valid(100, 50, 1));
}

#[test]
fn concrete_identity_survives_identical_panel_hotplug() {
    let mut single = vec![panel(PANEL_A)];
    distinguish_monitor_names(&mut single);
    let saved = single[0].monitor.stable_id.clone();
    let mut duplicate = vec![panel(PANEL_A), panel(PANEL_B)];
    distinguish_monitor_names(&mut duplicate);
    assert_eq!(duplicate[0].monitor.stable_id, saved);
    assert_ne!(
        duplicate[0].monitor.stable_id,
        duplicate[1].monitor.stable_id
    );
    duplicate.remove(1);
    distinguish_monitor_names(&mut duplicate);
    assert_eq!(duplicate[0].monitor.stable_id, saved);
    assert!(matches_concrete_monitor(&duplicate[0], &saved));
}

#[test]
fn monitor_model_is_never_hardware_identity() {
    let original = panel(PANEL_A);
    let replacement = panel(PANEL_B);
    assert!(!matches_concrete_monitor(&original, "DELA0E7"));
    assert!(!matches_concrete_monitor(&replacement, PANEL_A));
    assert!(matches_concrete_monitor(
        &original,
        &PANEL_A.to_ascii_lowercase()
    ));
    assert!(!is_concrete_monitor_id("DISPLAY1"));
    assert!(!is_concrete_monitor_id(r"\\?\DISPLAY#DELA0E7##{GUID}"));
    assert_eq!(monitor_model_id(PANEL_A), Some("DELA0E7"));
    assert_eq!(monitor_model_id("DELA0E7"), None);
}

#[test]
fn portrait_negative_coordinates_have_exclusive_right_and_bottom_edges() {
    let bounds = Rect {
        left: -1440,
        top: 0,
        right: 0,
        bottom: 2560,
    };
    assert!(bounds.contains(-1440, 0));
    assert!(bounds.contains(-1, 2559));
    assert!(!bounds.contains(0, 200));
    assert!(!bounds.contains(-10, 2560));
    assert!(!bounds.contains(-1441, 100));
}

#[test]
fn foreground_intersection_uses_overlay_local_coordinates_and_clips_cross_screen() {
    let screen = Rect {
        left: -1440,
        top: -200,
        right: 0,
        bottom: 2360,
    };
    let foreground = Rect {
        left: -300,
        top: -400,
        right: 500,
        bottom: 800,
    };
    assert_eq!(
        intersection_in_overlay(&screen, &foreground),
        Some(Rect {
            left: 1140,
            top: 0,
            right: 1440,
            bottom: 1000,
        })
    );
    assert_eq!(
        intersection_in_overlay(&screen, &screen),
        Some(Rect {
            left: 0,
            top: 0,
            right: 1440,
            bottom: 2560,
        })
    );
}

#[test]
fn nonintersecting_and_invalid_foreground_bounds_keep_full_coverage() {
    let screen = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    for foreground in [
        Rect {
            left: 1920,
            top: 0,
            right: 2560,
            bottom: 1080,
        },
        Rect {
            left: 10,
            top: 10,
            right: 10,
            bottom: 300,
        },
        Rect {
            left: 20,
            top: 300,
            right: 10,
            bottom: 10,
        },
    ] {
        assert_eq!(intersection_in_overlay(&screen, &foreground), None);
    }
    assert_eq!(
        overlay_dimensions(&Rect {
            left: i32::MIN,
            top: 0,
            right: i32::MAX,
            bottom: 10,
        }),
        None
    );
}

#[test]
fn desktop_and_taskbar_classes_are_not_treated_as_active_applications() {
    for class in [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
    ] {
        assert!(shell_window_class(class));
    }
    assert!(!shell_window_class("Chrome_WidgetWin_1"));
    assert!(!shell_window_class("ApplicationFrameWindow"));
}

pub(super) struct HiddenWindow(pub(super) HWND);

impl HiddenWindow {
    pub(super) fn new() -> Self {
        Self::with_style(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
    }

    pub(super) fn with_style(ex_style: u32) -> Self {
        let class_name = wide("FishcreenOverlayRegionUnitTest");
        let module = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: module,
            lpszClassName: class_name.as_ptr(),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        let window = unsafe {
            CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                wide("fishcreen hidden region test").as_ptr(),
                WS_POPUP,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        assert!(!window.is_null());
        Self(window)
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

#[test]
fn picker_resolves_a_window_at_negative_coordinates_and_skips_itself() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN};
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 4500;
    let app = HiddenWindow::new();
    assert_ne!(
        unsafe {
            SetWindowPos(
                app.0,
                HWND_TOPMOST,
                left,
                0,
                500,
                300,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        },
        0
    );
    let point = (left + 100, 150);
    let (pid, rect) = picker::application_at(point, 0).unwrap();
    assert_eq!(pid, std::process::id());
    assert!(rect.contains(point.0, point.1));
    assert!(picker::application_at(point, pid).is_none());
    unsafe { ShowWindow(app.0, SW_HIDE) };
    assert!(picker::application_at(point, 0).is_none());
}

#[test]
fn both_icon_themes_keep_the_secondary_display_unlit() {
    let decode = |bytes: &[u8]| ico::IconDir::read(std::io::Cursor::new(bytes)).unwrap();
    let light = decode(include_bytes!("../../../assets/fishcreen.ico"));
    let dark = decode(include_bytes!("../../../assets/fishcreen-dark.ico"));
    for side in [16, 24, 32, 48, 64, 256] {
        let sample = |icon: &ico::IconDir| {
            let image = icon
                .entries()
                .iter()
                .find(|e| e.width() == side && e.height() == side)
                .unwrap()
                .decode()
                .unwrap();
            // Center of the portrait screen in the 512 px SVG.
            let offset = ((side * 237 / 512) * side + side * 92 / 512) as usize * 4;
            let rgba: [u8; 4] = image.rgba_data()[offset..offset + 4].try_into().unwrap();
            rgba
        };
        let pixel = sample(&dark);
        assert_eq!(pixel, sample(&light), "secondary screen at {side}px");
        assert!(
            pixel[..3].iter().all(|&v| v < 100) && pixel[3] == 255,
            "{side}px {pixel:?}"
        );
    }
}

#[test]
fn themed_icon_resources_are_distinct_and_reusable() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, ICON_BIG, WM_GETICON};
    let window = HiddenWindow::new();
    let icon = |dark| unsafe {
        appearance::set_window_icon(window.0, dark);
        SendMessageW(window.0, WM_GETICON, ICON_BIG as usize, 0)
    };
    let light = icon(false);
    let dark = icon(true);
    assert_ne!(light, 0);
    assert_ne!(dark, 0);
    assert_ne!(light, dark);
    assert_eq!(light, icon(false));
    for dark in [false, true] {
        tray_icon::Icon::from_resource(appearance::icon_id(dark), None).unwrap();
    }
}

#[test]
#[ignore = "opens native menus on the interactive Windows desktop"]
fn popup_menu_tracks_theme_on_the_same_tray() {
    use std::cell::Cell;
    use tray_icon::{
        menu::{ContextMenu, Menu, MenuItem},
        Icon, TrayIconBuilder,
    };
    use windows_sys::Win32::{
        Graphics::Gdi::{GetDC, GetPixel, ReleaseDC},
        UI::WindowsAndMessaging::{
            EndMenu, GetMenuItemRect, TrackPopupMenu, TPM_NONOTIFY, TPM_RETURNCMD,
        },
    };
    thread_local! {
        static POPUP: Cell<isize> = const { Cell::new(0) };
        static COLOR: Cell<u32> = const { Cell::new(u32::MAX) };
    }
    unsafe extern "system" fn sample(_: HWND, _: u32, timer: usize, _: u32) {
        unsafe {
            KillTimer(null_mut(), timer);
            let mut rect = RECT::default();
            if GetMenuItemRect(null_mut(), POPUP.get() as _, 0, &mut rect) != 0 {
                let dc = GetDC(null_mut());
                COLOR.set(GetPixel(dc, rect.right - 12, (rect.top + rect.bottom) / 2));
                ReleaseDC(null_mut(), dc);
            }
            EndMenu();
        }
    }
    let owner = HiddenWindow::new();
    let menu = Menu::new();
    menu.append(&MenuItem::new("fishcreen · 菜单测试", false, None))
        .unwrap();
    POPUP.set(menu.hpopupmenu());
    let tray = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(1, None).unwrap())
        .with_menu(Box::new(menu))
        .with_tooltip("fishcreen · 菜单测试")
        .build()
        .unwrap();
    for dark in [true, false, true] {
        appearance::set_menu_theme(dark);
        tray.set_icon(Some(
            Icon::from_resource(appearance::icon_id(dark), None).unwrap(),
        ))
        .unwrap();
        COLOR.set(u32::MAX);
        unsafe {
            assert_ne!(SetTimer(null_mut(), 0, 500, Some(sample)), 0);
            TrackPopupMenu(
                POPUP.get() as _,
                TPM_NONOTIFY | TPM_RETURNCMD,
                100,
                100,
                0,
                owner.0,
                null(),
            );
        }
        let color = COLOR.get();
        println!("dark={dark}, menu background {color:06x}");
        assert_ne!(color, u32::MAX);
        assert_eq!((color & 255) < 128, dark);
    }
}
