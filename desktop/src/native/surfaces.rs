//! Transparent windows have no rectangular "visible area". Let DWM blend
//! their live pixels onto the curtain instead of cutting through to the desktop.
use super::{window::intersection_in_overlay, Rect};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{
        DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
        DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
    },
    UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, GWL_EXSTYLE, GWL_STYLE, WS_EX_LAYERED,
        WS_EX_NOREDIRECTIONBITMAP, WS_EX_TRANSPARENT, WS_POPUP,
    },
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct WindowLayer {
    pub rect: Rect,
    pub reveal: bool,
}

#[derive(Default)]
pub(super) struct Plan {
    pub layers: Vec<WindowLayer>,
    pub tiles: Vec<Tile>,
    blend_over: Vec<Rect>,
}

impl Plan {
    #[cfg(test)]
    pub fn sources_at(&self, x: i32, y: i32) -> Vec<HWND> {
        self.tiles
            .iter()
            .filter(|tile| tile.dest.contains(x, y))
            .map(|tile| tile.window)
            .collect()
    }

    // Visit front to back. A click-through HUD may span the whole desktop.
    // It must neither hide lower widgets nor leak through their openings.
    pub fn visit(&mut self, window: HWND, bounds: &Rect, rect: Rect, reveal: bool) {
        let ex = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        let layered = ex & WS_EX_LAYERED != 0;
        let direct = ex & WS_EX_NOREDIRECTIONBITMAP != 0;
        let click_through = (layered || direct) && ex & WS_EX_TRANSPARENT != 0;
        let widget = reveal
            && (layered
                || (direct
                    && unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_POPUP != 0));
        // A listed widget can have transparent margins even when it accepts
        // clicks. Keep the curtain intact and blend listed content behind it.
        let blend = click_through || widget;
        let composite = reveal
            && (blend
                || self
                    .blend_over
                    .iter()
                    .any(|r| intersection_in_overlay(r, &rect).is_some()));
        if composite {
            let mut source = RECT::default();
            if unsafe { GetWindowRect(window, &mut source) } != 0 {
                self.add_tiles(window, bounds, &rect, source);
            }
        }
        if blend {
            self.blend_over.push(rect);
        } else {
            // An ordinary window drawn behind a widget still occludes deeper
            // windows. An unlisted interactive widget remains a blocker too.
            self.layers.push(WindowLayer {
                rect,
                reveal: reveal && !composite,
            });
        }
    }

    fn add_tiles(&mut self, window: HWND, bounds: &Rect, rect: &Rect, source: RECT) {
        let mut parts = vec![rect.clone()];
        for higher in &self.layers {
            parts = parts
                .into_iter()
                .flat_map(|part| subtract(part, &higher.rect))
                .collect();
            // Bound DWM resources on very fragmented desktops. Fail covered.
            if parts.is_empty() || parts.len() > 64 {
                return;
            }
        }
        for dest in parts {
            let x = bounds.left + dest.left - source.left;
            let y = bounds.top + dest.top - source.top;
            self.tiles.push(Tile {
                window,
                src: Rect {
                    left: x,
                    top: y,
                    right: x + (dest.right - dest.left),
                    bottom: y + (dest.bottom - dest.top),
                },
                dest,
            });
        }
    }
}

fn subtract(r: Rect, mask: &Rect) -> Vec<Rect> {
    let left = r.left.max(mask.left);
    let right = r.right.min(mask.right);
    let top = r.top.max(mask.top);
    let bottom = r.bottom.min(mask.bottom);
    if left >= right || top >= bottom {
        return vec![r];
    }
    [
        Rect { bottom: top, ..r },
        Rect { top: bottom, ..r },
        Rect {
            top,
            bottom,
            right: left,
            ..r
        },
        Rect {
            top,
            bottom,
            left: right,
            ..r
        },
    ]
    .into_iter()
    .filter(|r| r.left < r.right && r.top < r.bottom)
    .collect()
}

#[derive(Debug, PartialEq)]
pub(super) struct Tile {
    window: HWND,
    src: Rect,
    dest: Rect,
}

struct Thumbnail(isize);

impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

impl Tile {
    fn register(&self, overlay: HWND) -> Option<Thumbnail> {
        let mut handle = 0;
        if unsafe { DwmRegisterThumbnail(overlay, self.window, &mut handle) } < 0 {
            return None;
        }
        let thumbnail = Thumbnail(handle);
        let native = |r: &Rect| RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE,
            rcSource: native(&self.src),
            rcDestination: native(&self.dest),
            fVisible: 1,
            ..Default::default()
        };
        (unsafe { DwmUpdateThumbnailProperties(handle, &properties) } >= 0).then_some(thumbnail)
    }
}

#[derive(Default)]
pub(super) struct Surfaces {
    tiles: Vec<Tile>,
    handles: Vec<Option<Thumbnail>>,
}

impl Surfaces {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn sync(&mut self, overlay: HWND, tiles: Vec<Tile>) {
        if tiles != self.tiles {
            self.handles.clear();
            self.tiles = tiles;
            self.handles.resize_with(self.tiles.len(), || None);
        }
        // Register back to front. DWM keeps the content live without frame copies.
        for (tile, handle) in self.tiles.iter().zip(&mut self.handles).rev() {
            if handle.is_none() {
                *handle = tile.register(overlay);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn cropped_widget_uses_source_pixels_without_stretching_or_drawing_over_blockers() {
        let bounds = Rect {
            left: -1440,
            top: 0,
            right: 0,
            bottom: 2560,
        };
        let dest = Rect {
            left: 0,
            top: 100,
            right: 200,
            bottom: 200,
        };
        let blocker = Rect {
            left: 60,
            top: 120,
            right: 160,
            bottom: 180,
        };
        let mut plan = Plan::default();
        plan.layers.push(WindowLayer {
            rect: blocker.clone(),
            reveal: false,
        });
        plan.add_tiles(
            null_mut(),
            &bounds,
            &dest,
            RECT {
                left: -1490,
                top: 100,
                right: -1240,
                bottom: 200,
            },
        );
        assert_eq!(plan.tiles.len(), 4);
        for y in 100..200 {
            for x in 0..200 {
                let mut count = 0;
                for tile in &plan.tiles {
                    if tile.dest.contains(x, y) {
                        count += 1;
                        assert_eq!(tile.src.left + x - tile.dest.left, x + 50);
                        assert_eq!(tile.src.top + y - tile.dest.top, y - 100);
                    }
                }
                assert_eq!(count, usize::from(!blocker.contains(x, y)));
            }
        }
    }
}
