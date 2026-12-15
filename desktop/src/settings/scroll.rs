use super::Settings;
use gpui_kit::{px, Context, Pixels, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, Window};
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct SettingsScroll {
    pub(super) handle: ScrollHandle,
    motion: Option<Motion>,
    frame_pending: bool,
}

struct Motion {
    start: Pixels,
    last: Pixels,
    target: Pixels,
    started: Instant,
}

impl SettingsScroll {
    fn push(&mut self, delta: Pixels, now: Instant) {
        let current = self.handle.offset().y;
        // Carry forward only the unfinished distance in the same direction.
        let base = self
            .motion
            .take()
            .filter(|m| m.last == current && (m.target > current) == (delta > px(0.)))
            .map_or(current, |m| m.target);
        let target = (base + delta).clamp(-self.handle.max_offset().y, px(0.));
        if target != current {
            self.motion = Some(Motion {
                start: current,
                last: current,
                target,
                started: now,
            });
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        let Some(mut motion) = self.motion.take() else {
            return false;
        };
        let mut offset = self.handle.offset();
        // A scrollbar drag or focus reveal now owns the position.
        if offset.y != motion.last {
            return false;
        }
        let t = (now - motion.started).as_secs_f32() / DURATION.as_secs_f32();
        let remaining = (1. - t).max(0.);
        let target = motion.target.max(-self.handle.max_offset().y);
        offset.y = target + (motion.start - target) * (remaining * remaining);
        let changed = offset.y != motion.last;
        if changed {
            self.handle.set_offset(offset);
        }
        if offset.y != target {
            motion.last = offset.y;
            self.motion = Some(motion);
        }
        changed
    }
}

impl Settings {
    pub(super) fn scroll_settings(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Windows may also deliver high-resolution wheel input as fractional lines.
        let lines = match event.delta {
            ScrollDelta::Lines(d)
                if event.source == ScrollSource::Pointer
                    && d.x == 0.
                    && d.y != 0.
                    && d.y.fract() == 0.
                    && !cx.reduce_motion() =>
            {
                d.y
            }
            _ => {
                self.scroll.motion = None;
                return;
            }
        };
        cx.stop_propagation();
        self.scroll
            .push(window.line_height() * lines, Instant::now());
        self.schedule_scroll(window, cx);
    }

    fn schedule_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scroll.frame_pending || self.scroll.motion.is_none() {
            return;
        }
        self.scroll.frame_pending = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.scroll.frame_pending = false;
            if this.scroll.advance(Instant::now()) {
                cx.notify();
            }
            this.schedule_scroll(window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        base::Root, point, size, test::TestWindowExt, AppContext, PlatformInput, TestAppContext,
    };

    #[gpui_kit::test]
    fn wheel_accumulates_reverses_and_yields_to_direct_input(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (sender, _rx) = async_channel::unbounded();
        let mut settings = None;
        let window = cx.open_window(size(px(572.), px(850.)), |window, cx| {
            let view =
                cx.new(|cx| Settings::new(super::super::sample(), false, sender, window, cx));
            settings = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = settings.unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            cx.set_reduce_motion(false);
            window.render_frame(cx);
            let line = window.line_height();
            let handle = view.read(cx).scroll.handle.clone();
            assert!(handle.max_offset().y > line * 4.);
            let event = |delta| {
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(90.), px(300.)),
                    delta,
                    ..Default::default()
                })
            };
            let down = ScrollDelta::Lines(point(0., -1.));
            window.dispatch_event(event(down), cx);
            window.dispatch_event(event(down), cx);
            assert_eq!(handle.offset().y, px(0.));
            view.update(cx, |view, _| {
                let scroll = &mut view.scroll;
                let start = scroll.motion.as_ref().unwrap().started;
                scroll.advance(start + DURATION / 2);
                let midway = handle.offset().y;
                assert_eq!(midway, -line * 1.5);
                scroll.push(line, start + DURATION / 2);
                scroll.advance(start + DURATION * 2);
                assert_eq!(handle.offset().y, midway + line);
                assert!(scroll.motion.is_none());
                scroll.push(-handle.max_offset().y, start);
                scroll.advance(start + DURATION);
                assert_eq!(handle.offset().y, -handle.max_offset().y);
                scroll.push(line, start);
                handle.set_offset(point(px(0.), px(0.)));
                assert!(!scroll.advance(start + DURATION));
                assert_eq!(handle.offset().y, px(0.));
            });
            window.dispatch_event(event(down), cx);
            window.dispatch_event(event(ScrollDelta::Pixels(point(px(0.), px(-12.)))), cx);
            assert!(view.read(cx).scroll.motion.is_none());
            assert_eq!(handle.offset().y, px(-12.));
            window.dispatch_event(event(ScrollDelta::Lines(point(0., -0.5))), cx);
            assert_eq!(handle.offset().y, px(-12.) - line * 0.5);
            cx.set_reduce_motion(true);
            window.dispatch_event(event(down), cx);
            assert_eq!(handle.offset().y, px(-12.) - line * 1.5);
            assert!(view.read(cx).scroll.motion.is_none());
        })
        .unwrap();
    }
}
