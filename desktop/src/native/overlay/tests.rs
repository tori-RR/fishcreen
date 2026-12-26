use super::*;
use crate::native::{from_wide, tests::HiddenWindow};
use windows_sys::Win32::{
    Graphics::Gdi::{GetWindowRgn, PtInRegion},
    UI::WindowsAndMessaging::{GetClassNameW, IsWindowVisible},
};

#[test]
fn overlay_render_cache_deduplicates_alpha_and_position_independently() {
    let bounds = Rect {
        left: -1440,
        top: 0,
        right: 0,
        bottom: 2560,
    };
    let mut coverage = OverlayCoverage::default();
    assert!(coverage.needs_alpha_update(128));
    assert!(coverage.needs_position_update(&bounds));
    coverage.last_alpha = Some(128);
    coverage.positioned_bounds = Some(bounds.clone());
    assert!(!coverage.needs_alpha_update(128));
    assert!(!coverage.needs_position_update(&bounds));
    assert!(coverage.needs_alpha_update(129));
    let moved = Rect {
        left: 0,
        top: 0,
        right: 1440,
        bottom: 2560,
    };
    assert!(coverage.needs_position_update(&moved));
    assert!(!coverage.needs_alpha_update(128));
    // Hiding invalidates both caches: showing the same frame must show and
    // position the native window again, not silently suppress the command.
    coverage.clear_render_cache();
    assert!(coverage.needs_alpha_update(128));
    assert!(coverage.needs_position_update(&bounds));
}

fn opening(rect: &Rect) -> WindowLayer {
    WindowLayer {
        rect: rect.clone(),
        reveal: true,
    }
}

#[test]
fn whitelist_switch_and_foreground_switch_are_independent() {
    use crate::config::AppSettings;
    for show_active_window in [false, true] {
        for show_whitelisted_apps in [false, true] {
            let mut settings = AppSettings {
                screen: crate::config::ScreenSettings {
                    show_active_window,
                    show_whitelisted_apps,
                    ..Default::default()
                },
                ..Default::default()
            };
            assert_eq!(WindowPolicy::new(&settings).tracking(), show_active_window);
            settings.app_whitelist.push(r"C:\Apps\Player.exe".into());
            let policy = WindowPolicy::new(&settings);
            assert_eq!(policy.active, show_active_window);
            assert_eq!(
                policy.paths.contains(r"c:\apps\player.exe"),
                show_whitelisted_apps
            );
            assert!(!policy.paths.contains(r"d:\apps\player.exe"));
            assert_eq!(
                policy.tracking(),
                show_active_window || show_whitelisted_apps
            );
        }
    }
}

#[test]
fn multiple_openings_respect_overlapping_unlisted_windows_and_blinds() {
    use crate::config::BlackoutStyle::*;
    let stripe = |left, right| Rect {
        left,
        right,
        top: 0,
        bottom: 480,
    };
    let layers = [
        opening(&stripe(200, 300)),
        WindowLayer {
            rect: stripe(150, 350),
            reveal: false,
        },
        opening(&stripe(50, 400)),
        opening(&stripe(450, 500)),
    ];
    for style in [Fade, Instant, Blinds, PerspectiveBlinds, VintageBlinds] {
        let region = overlay_region(
            &stripe(0, 640),
            OverlayFrame::new(style, 190, 16).blinds,
            &layers,
        )
        .unwrap();
        for (x, covered) in [
            (10, true),
            (100, false),
            (175, true),
            (250, false),
            (325, true),
            (375, false),
            (425, true),
            (475, false),
        ] {
            assert_eq!(
                unsafe { PtInRegion(region.0, x, 12) } != 0,
                covered,
                "{style:?} at {x}"
            );
        }
    }
}

fn test_overlay_window(overlay: &Overlay) -> HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::EnumThreadWindows;
    // Only touch the window owned by this test's overlay thread, even
    // when the installed application is running on the same desktop.
    unsafe extern "system" fn find(window: HWND, data: LPARAM) -> i32 {
        let mut class = [0; 128];
        unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
        if from_wide(&class) == "FishcreenRustOverlayWindow" {
            unsafe { *(data as *mut HWND) = window };
            return 0;
        }
        1
    }
    let mut window: HWND = null_mut();
    unsafe {
        EnumThreadWindows(
            overlay.thread_id,
            Some(find),
            (&mut window as *mut HWND) as LPARAM,
        )
    };
    assert!(!window.is_null());
    window
}

#[test]
fn vintage_overlay_paints_a_dark_lip_and_returns_to_black_offscreen() {
    use crate::config::{BlackoutStyle, Profile};
    use windows_sys::Win32::{
        Graphics::Gdi::{GetDC, GetPixel, ReleaseDC},
        UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN},
    };
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 3500;
    let bounds = Rect {
        left,
        top: 0,
        right: left + 640,
        bottom: 1000,
    };
    let overlay = Overlay::new().unwrap();
    let window = test_overlay_window(&overlay);
    let paint = |progress: u8, target| {
        let profile = Profile {
            blackout_style: BlackoutStyle::Blinds,
            slat_count: 10,
            slat_perspective: 40,
            slat_brightness: 100,
            slat_target_brightness: target,
            ..Profile::daily()
        };
        overlay
            .cover(
                bounds.clone(),
                OverlayFrame::from_profile(&profile, f64::from(progress) / 255.),
                WindowPolicy::default(),
            )
            .unwrap();
        unsafe {
            let dc = GetDC(window);
            let colors = [10, 114, 117, 118, 130].map(|y| GetPixel(dc, 200, y));
            ReleaseDC(window, dc);
            colors
        }
    };
    let colors = paint(155, 0);
    assert!(!colors.contains(&u32::MAX), "{colors:?}");
    let [top, lip, line, shadow, below] = colors.map(|c| c & 255);
    assert!(top > lip && lip > line && shadow < below, "{colors:?}");
    let held = paint(255, 20);
    let [top, _, line, _, _] = held.map(|c| c & 255);
    assert!(top <= 51 && top > line && line > 0, "{held:?}");
    assert_eq!(paint(255, 0), [0; 5]);
    assert_eq!(paint(155, 0), colors);
    overlay.hide().unwrap();
}

#[test]
fn idle_overlay_recovers_from_demotion_and_late_topmost_windows() {
    use std::time::Instant;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindow, GWL_EXSTYLE, GW_HWNDPREV, HWND_NOTOPMOST, SM_XVIRTUALSCREEN,
        SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
    };
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 3500;
    let bounds = Rect {
        left,
        top: 0,
        right: left + 640,
        bottom: 480,
    };
    let overlay = Overlay::new().unwrap();
    overlay
        .cover(
            bounds,
            OverlayFrame::new(crate::config::BlackoutStyle::Instant, 255, 16),
            WindowPolicy::default(),
        )
        .unwrap();
    let window = test_overlay_window(&overlay);
    let topmost =
        || unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST as isize != 0 };
    let wait_for = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() && start.elapsed() < Duration::from_secs(1) {
            thread::sleep(Duration::from_millis(10));
        }
        ready()
    };
    assert!(topmost());
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    assert_ne!(
        unsafe { SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, flags) },
        0
    );
    assert!(
        wait_for(&topmost),
        "idle overlay stayed below ordinary windows"
    );

    let popup = HiddenWindow::new();
    let popup_above = || {
        let mut other = window;
        for _ in 0..1024 {
            other = unsafe { GetWindow(other, GW_HWNDPREV) };
            if other.is_null() || other == popup.0 {
                return other == popup.0;
            }
        }
        panic!("unstable Z order");
    };
    // A widget on another screen must not cause a Z-order fight.
    assert_ne!(
        unsafe {
            SetWindowPos(
                popup.0,
                HWND_TOPMOST,
                left + 700,
                20,
                200,
                120,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        },
        0
    );
    // Joining the topmost group need not put a non-activating popup
    // above an existing topmost window. Establish the test order explicitly.
    if !popup_above() {
        assert_ne!(
            unsafe { SetWindowPos(window, popup.0, 0, 0, 0, 0, flags) },
            0
        );
    }
    assert!(
        wait_for(&|| topmost() && popup_above()),
        "failed to arrange test windows"
    );
    thread::sleep(Duration::from_millis(250));
    assert!(popup_above());
    assert_ne!(
        unsafe {
            SetWindowPos(
                popup.0,
                HWND_TOPMOST,
                left + 20,
                20,
                200,
                120,
                SWP_NOACTIVATE,
            )
        },
        0
    );
    assert!(
        wait_for(&|| !popup_above()),
        "late popup stayed above the blackout"
    );
    assert_ne!(unsafe { IsWindowVisible(popup.0) }, 0);
    assert_ne!(unsafe { GetForegroundWindow() }, window);
    overlay.hide().unwrap();
    assert_eq!(unsafe { IsWindowVisible(window) }, 0);
}

#[test]
fn listed_widget_blends_over_listed_content_without_opening_the_desktop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP;
    let bounds = Rect {
        left: 0,
        top: 0,
        right: 640,
        bottom: 480,
    };
    let area = Rect {
        left: 100,
        top: 100,
        right: 388,
        bottom: 248,
    };
    let browser = HiddenWindow::new();
    let blocker = HiddenWindow::new();
    for style in [WS_EX_NOREDIRECTIONBITMAP, WS_EX_LAYERED] {
        let widget = HiddenWindow::with_style(style);
        for (show_widget, show_browser, blocked) in [
            (true, true, false),
            (true, false, false),
            (false, true, false),
            (true, true, true),
        ] {
            let mut plan = surfaces::Plan::default();
            plan.visit(widget.0, &bounds, area.clone(), show_widget);
            if blocked {
                plan.visit(blocker.0, &bounds, area.clone(), false);
            }
            plan.visit(browser.0, &bounds, bounds.clone(), show_browser);
            let region = overlay_region(&bounds, None, &plan.layers).unwrap();
            // The desktop stays covered even at a transparent corner.
            assert_ne!(unsafe { PtInRegion(region.0, 101, 101) }, 0);
            let mut expected = Vec::new();
            if show_widget {
                expected.push(widget.0);
                if show_browser && !blocked {
                    expected.push(browser.0);
                }
            }
            assert_eq!(plan.sources_at(101, 101), expected);
        }
    }
}

#[test]
fn transparent_hud_does_not_punch_a_hole_or_block_a_listed_widget() {
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP;
    let hud = HiddenWindow::with_style(WS_EX_LAYERED | WS_EX_TRANSPARENT);
    let widget = HiddenWindow::with_style(WS_EX_NOREDIRECTIONBITMAP);
    let overlay = HiddenWindow::new();
    let bounds = Rect {
        left: 0,
        top: 0,
        right: 640,
        bottom: 480,
    };
    let area = Rect {
        left: 100,
        top: 100,
        right: 388,
        bottom: 248,
    };
    for (show_hud, show_widget, count) in [
        (true, true, 2),
        (false, true, 1),
        (true, false, 1),
        (false, false, 0),
    ] {
        let mut plan = surfaces::Plan::default();
        plan.visit(hud.0, &bounds, bounds.clone(), show_hud);
        plan.visit(widget.0, &bounds, area.clone(), show_widget);
        assert_eq!(plan.tiles.len(), count);
        let region = overlay_region(&bounds, None, &plan.layers).unwrap();
        for (x, y) in [(10, 400), (200, 150)] {
            assert_ne!(unsafe { PtInRegion(region.0, x, y) }, 0);
        }
    }
    let mut coverage = OverlayCoverage::default();
    let mut plan = surfaces::Plan::default();
    plan.visit(widget.0, &bounds, area, true);
    assert_eq!(plan.tiles.len(), 1);
    coverage.surfaces.sync(overlay.0, plan.tiles);
    assert_eq!(coverage.surfaces.len(), 1);
    coverage.hide(overlay.0);
    assert_eq!(coverage.surfaces.len(), 0);
}

fn offscreen_whitelist() -> (Rect, WindowPolicy) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN};
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 1500;
    let bounds = Rect {
        left,
        top: 0,
        right: left + 1400,
        bottom: 480,
    };
    let policy = WindowPolicy::new(&crate::config::AppSettings {
        screen: crate::config::ScreenSettings {
            show_whitelisted_apps: true,
            app_whitelist: vec![apps::image_path(std::process::id(), &mut vec![0; 32768]).unwrap()],
            ..Default::default()
        },
        ..Default::default()
    });
    (bounds, policy)
}

fn show_offscreen(window: &HiddenWindow, x: i32) {
    assert_ne!(
        unsafe {
            SetWindowPos(
                window.0,
                null_mut(),
                x,
                10,
                600,
                400,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        },
        0
    );
}

#[test]
fn whitelist_tracks_multiple_nonactivated_windows_offscreen() {
    let (bounds, policy) = offscreen_whitelist();
    let first = HiddenWindow::new();
    let second = HiddenWindow::new();
    show_offscreen(&first, bounds.left);
    show_offscreen(&second, bounds.left + 700);

    // Offscreen coordinates are still shared with other tests and desktop HUDs.
    // Keep real enumeration and HWND lookups, but isolate this pair of windows.
    let mut windows = windows_above(null_mut());
    windows.retain(|&hwnd| hwnd == first.0 || hwnd == second.0);
    assert_eq!(windows.len(), 2);
    let uncovered = || {
        let plan = policy.plan_for_windows(null_mut(), &bounds, null_mut(), &windows);
        assert!(plan.tiles.is_empty());
        let cover = overlay_region(&bounds, None, &plan.layers).unwrap();
        [300, 650, 1000].map(|x| unsafe { PtInRegion(cover.0, x, 100) == 0 })
    };
    assert_eq!(uncovered(), [true, false, true]);
    unsafe { ShowWindow(first.0, SW_HIDE) };
    assert_eq!(uncovered(), [false, false, true]);
    unsafe { ShowWindow(second.0, SW_HIDE) };
    assert_eq!(uncovered(), [false, false, false]);
}

#[test]
fn whitelist_composites_the_window_under_a_transparent_hud_without_a_hole() {
    let (bounds, policy) = offscreen_whitelist();
    let app = HiddenWindow::new();
    let hud = HiddenWindow::with_style(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
    );
    assert_ne!(
        unsafe { SetLayeredWindowAttributes(hud.0, 0, 128, LWA_ALPHA) },
        0
    );
    show_offscreen(&app, bounds.left + 700);
    show_offscreen(&hud, bounds.left + 700);
    let windows = [hud.0, app.0];
    let plan = policy.plan_for_windows(null_mut(), &bounds, null_mut(), &windows);
    let cover = overlay_region(&bounds, None, &plan.layers).unwrap();
    assert_ne!(unsafe { PtInRegion(cover.0, 1000, 100) }, 0);
    assert_eq!(plan.sources_at(1000, 100), [hud.0, app.0]);

    unsafe { ShowWindow(hud.0, SW_HIDE) };
    let plan = policy.plan_for_windows(null_mut(), &bounds, null_mut(), &windows);
    let cover = overlay_region(&bounds, None, &plan.layers).unwrap();
    assert_eq!(unsafe { PtInRegion(cover.0, 1000, 100) }, 0);
    assert!(plan.tiles.is_empty());
}

#[test]
fn display_and_device_notifications_publish_without_touching_real_displays() {
    let window = HiddenWindow::new();
    let (sender, receiver) = mpsc::channel::<SystemEvent>();
    let mut sender = Box::new(sender);
    let previous = unsafe {
        SetWindowLongPtrW(
            window.0,
            GWLP_USERDATA,
            (&mut *sender as *mut mpsc::Sender<SystemEvent>) as isize,
        )
    };
    unsafe { overlay_proc(window.0, WM_DISPLAYCHANGE, 32, 0) };
    assert!(matches!(
        receiver.try_recv(),
        Ok(SystemEvent::DisplayChanged)
    ));
    unsafe { overlay_proc(window.0, WM_DEVICECHANGE, DBT_DEVNODES_CHANGED as WPARAM, 0) };
    assert!(matches!(
        receiver.try_recv(),
        Ok(SystemEvent::DisplayChanged)
    ));
    unsafe { overlay_proc(window.0, WM_DEVICECHANGE, 0, 0) };
    assert!(receiver.try_recv().is_err());
    unsafe { SetWindowLongPtrW(window.0, GWLP_USERDATA, previous) };
}

#[test]
fn blind_regions_follow_the_selected_count_on_uneven_heights() {
    use crate::config::BlackoutStyle::{Blinds, PerspectiveBlinds, VintageBlinds};
    let height = 1441;
    for style in [Blinds, PerspectiveBlinds, VintageBlinds] {
        for count in 10..=50 {
            let frame = OverlayFrame::new(style, 165, count).blinds.unwrap();
            let region = OwnedRegion::blinds(960, height, frame).unwrap();
            let bands: Vec<_> = frame.slats(960, height).collect();
            assert_eq!(bands.len(), count as usize);
            for (i, band) in bands.iter().enumerate() {
                let top = height * i as i32 / count as i32;
                let next = height * (i + 1) as i32 / count as i32;
                assert_eq!(band.top, top);
                assert!(unsafe { PtInRegion(region.0, 1, top) } != 0);
                if band.bottom < next {
                    assert_eq!(unsafe { PtInRegion(region.0, 1, next - 1) }, 0);
                }
            }
        }
    }
}

#[test]
fn perspective_blinds_slant_only_on_the_right_and_preserve_the_cutout() {
    use crate::config::BlackoutStyle::{Blinds, PerspectiveBlinds};
    let bounds = Rect {
        left: -640,
        top: 0,
        right: 0,
        bottom: 1600,
    };
    let hole = Rect {
        left: 100,
        top: 800,
        right: 400,
        bottom: 890,
    };
    let region = |style, progress| {
        overlay_region(
            &bounds,
            OverlayFrame::new(style, progress, 16).blinds,
            &[opening(&hole)],
        )
        .unwrap()
    };
    let flat = region(Blinds, 130);
    let tilted = region(PerspectiveBlinds, 130);
    let closing = region(PerspectiveBlinds, 184);
    // The ninth slat is half open. Its top corner stays at the right
    // edge, while the bottom corner moves right as the slat closes.
    let inside = |r: &OwnedRegion, x, y| unsafe { PtInRegion(r.0, x, y) != 0 };
    assert!(inside(&flat, 639, 836));
    assert!(inside(&tilted, 635, 802));
    assert!(!inside(&tilted, 615, 836));
    assert!(inside(&closing, 615, 836));
    assert!(inside(&tilted, 0, 836));
    assert!(!inside(&tilted, 300, 836));
    assert!(!inside(&closing, 300, 836));
    for y in 0..400 {
        assert!(inside(&closing, 639, y));
    }
}

#[test]
fn blinds_leave_the_foreground_open_and_clear_the_shape_on_completion() {
    use crate::config::BlackoutStyle;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetLayeredWindowAttributes, GWL_EXSTYLE};
    let window = HiddenWindow::new();
    let bounds = Rect {
        left: -640,
        top: 0,
        right: 0,
        bottom: 480,
    };
    let hole = Rect {
        left: 100,
        top: 10,
        right: 500,
        bottom: 440,
    };
    overlay_region(
        &bounds,
        OverlayFrame::new(BlackoutStyle::Blinds, 165, 16).blinds,
        &[opening(&hole)],
    )
    .unwrap()
    .transfer_to_window(window.0)
    .unwrap();
    let readback = OwnedRegion::rectangle(0, 0, 0, 0).unwrap();
    assert_ne!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    // The first rows are solid, the bottom slat is still closing.
    assert_ne!(unsafe { PtInRegion(readback.0, 50, 29) }, 0);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 29) }, 0);
    assert_ne!(unsafe { PtInRegion(readback.0, 300, 451) }, 0);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 479) }, 0);
    // Exercise the layered window path without positioning or showing it.
    unsafe {
        let style = GetWindowLongPtrW(window.0, GWL_EXSTYLE);
        SetWindowLongPtrW(window.0, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
    }
    let mut coverage = OverlayCoverage {
        positioned_bounds: Some(bounds.clone()),
        ..Default::default()
    };
    let mut draw = |progress| {
        cover_window(
            window.0,
            bounds.clone(),
            OverlayFrame::new(BlackoutStyle::Blinds, progress, 16),
            WindowPolicy::default(),
            &mut coverage,
        )
        .unwrap();
    };
    draw(165);
    let mut alpha = 0;
    assert_ne!(
        unsafe { GetLayeredWindowAttributes(window.0, null_mut(), &mut alpha, null_mut()) },
        0
    );
    assert_eq!(alpha, 255);
    assert_ne!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    assert_ne!(unsafe { PtInRegion(readback.0, 300, 15) }, 0);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 479) }, 0);
    draw(255);
    assert_eq!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    draw(165);
    assert_ne!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 479) }, 0);
    draw(0);
    assert!(coverage.blinds.is_none());
    assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
}

#[test]
fn hidden_native_region_preserves_cutout_full_restore_and_timer_cleanup() {
    // This test never shows, activates, moves or focuses a window.
    let foreground_before = unsafe { GetForegroundWindow() };
    let window = HiddenWindow::new();
    let bounds = Rect {
        left: -640,
        top: 0,
        right: 0,
        bottom: 480,
    };
    let hole = Rect {
        left: 100,
        top: 100,
        right: 500,
        bottom: 400,
    };
    overlay_region(&bounds, None, &[opening(&hole)])
        .unwrap()
        .transfer_to_window(window.0)
        .unwrap();
    let readback = OwnedRegion::rectangle(0, 0, 0, 0).unwrap();
    assert_ne!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    assert_ne!(unsafe { PtInRegion(readback.0, 10, 10) }, 0);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 200) }, 0);
    assert_ne!(unsafe { PtInRegion(readback.0, 600, 450) }, 0);

    // A foreground window filling the entire monitor leaves an empty region.
    overlay_region(
        &bounds,
        None,
        &[opening(&Rect {
            left: 0,
            top: 0,
            right: 640,
            bottom: 480,
        })],
    )
    .unwrap()
    .transfer_to_window(window.0)
    .unwrap();
    assert_eq!(unsafe { GetWindowRgn(window.0, readback.0) }, 1);
    assert_eq!(unsafe { PtInRegion(readback.0, 300, 200) }, 0);

    let mut coverage = OverlayCoverage {
        bounds: Some(bounds),
        layers: vec![opening(&hole)],
        region_current: true,
        ..Default::default()
    };
    coverage.refresh_region(window.0, true).unwrap();
    assert_eq!(unsafe { GetWindowRgn(window.0, readback.0) }, 0);
    assert!(coverage.layers.is_empty());

    assert_ne!(
        unsafe { SetTimer(window.0, COVERAGE_TIMER, FOREGROUND_POLL_MILLISECONDS, None,) },
        0
    );
    coverage.tracking = true;
    coverage.hide(window.0);
    coverage.tick(window.0);
    assert!(!coverage.tracking);
    assert!(coverage.bounds.is_none());
    assert_eq!(unsafe { KillTimer(window.0, COVERAGE_TIMER) }, 0);
    assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
    assert_eq!(unsafe { GetForegroundWindow() }, foreground_before);
}
