use crate::config::ThemeMode;
use gpui_kit::{
    component::{Theme, ThemeMode as Appearance},
    px, rgb, App, Window, WindowAppearance,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

pub(crate) fn resolve(mode: ThemeMode, system: WindowAppearance) -> Appearance {
    match mode {
        ThemeMode::Dark => Appearance::Dark,
        ThemeMode::Light => Appearance::Light,
        ThemeMode::System => system.into(),
    }
}

pub(crate) fn screen_dot_color(active: bool, dark: bool) -> u32 {
    match (active, dark) {
        (false, _) => 0x808080,
        (true, true) => 0x92c8a6,
        (true, false) => 0x347851,
    }
}

pub(super) fn apply(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    let appearance = resolve(mode, window.appearance());
    let dark = appearance.is_dark();
    Theme::change(appearance, Some(window), cx);
    Theme::update(cx, |theme| {
        let color = |night, day| rgb(if dark { night } else { day }).into();
        theme.font_size = px(16.);
        theme.radius = px(8.);
        theme.radius_lg = px(14.);
        // Clear the settings header (size_12 logo and py_5 on both sides).
        theme.notification.margins.top = theme.font_size * 5.5;
        theme.notification.width = px(320.);
        let c = &mut theme.colors;
        c.background = color(0x101010, 0xf7f7f7);
        c.group_box = color(0x1c1c1c, 0xffffff);
        c.foreground = color(0xededed, 0x222222);
        c.muted_foreground = color(0xa6a6a6, 0x636363);
        c.border = color(0x303030, 0xe5e5e5);
        c.secondary = color(0x282828, 0xededed);
        c.secondary_foreground = c.foreground;
        c.secondary_hover = color(0x383838, 0xe1e1e1);
        c.secondary_active = color(0x424242, 0xd6d6d6);
        c.primary = color(0xe5e5e5, 0x2b2b2b);
        c.primary_foreground = color(0x171717, 0xffffff);
        c.primary_hover = color(0xffffff, 0x414141);
        c.primary_active = color(0xcccccc, 0x161616);
        c.ring = color(0x9ac7ff, 0x2864aa);
        c.slider_bar = c.primary;
        c.slider_thumb = c.primary;
        c.switch = color(0x626262, 0x999999);
        c.switch_thumb = c.background;
        c.success = rgb(screen_dot_color(true, dark)).into();
        c.danger = color(0xffb3b7, 0xa72e35);
    });
    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(win) = handle.as_raw() {
            let enabled = i32::from(dark);
            // The HWND is borrowed from this live window. Older Windows versions ignore this hint.
            unsafe {
                crate::native::appearance::set_window_icon(win.hwnd.get() as _, dark);
                DwmSetWindowAttribute(
                    win.hwnd.get() as _,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as _,
                    (&enabled as *const i32).cast(),
                    size_of::<i32>() as u32,
                );
            }
        }
    }
}
