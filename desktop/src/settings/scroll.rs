use super::Settings;
use gpui_kit::{px, Context, Pixels, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, Window};
use std::time::Instant;

// Chromium's wheel easing, with a shorter single-notch duration for this panel.
const X1: f32 = 0.42;
const X2: f32 = 0.58;

// Value and derivative of a cubic Bézier axis with endpoints 0 and 1.
fn cubic(u: f32, p: f32, q: f32) -> (f32, f32) {
    let v = 1. - u;
    let value = 3. * u * v * (v * p + u * q) + u * u * u;
    let derivative = 3. * (v * v * p + 2. * u * v * (q - p) + u * u * (1. - q));
    (value, derivative)
}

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
    seconds: f32,
    y1: f32,
}

impl Motion {
    fn new(start: Pixels, target: Pixels, velocity: f32, scale: f32, started: Instant) -> Self {
        let distance = (target - start).as_f32();
        // Ramp from 170 to 100 ms for remaining distances of 120..480 device pixels.
        let ramp = ((distance.abs() * scale - 120.) / 360.).clamp(0., 1.);
        let mut seconds = 0.170 - 0.070 * ramp;
        let mut y1 = 0.;
        if distance * velocity > 0. {
            // Preserve dy/dt at the join. Shorten the segment if y1 would overshoot.
            seconds = seconds.min(distance / (X1 * velocity));
            y1 = (X1 * velocity * seconds / distance).clamp(0., 1.);
        }
        Self {
            start,
            last: start,
            target,
            started,
            seconds,
            y1,
        }
    }

    /// Position and signed velocity in logical pixels per second.
    fn sample(&self, now: Instant) -> (Pixels, f32) {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        if elapsed >= self.seconds {
            return (self.target, 0.);
        }
        // Solve Bx(u) = elapsed fraction. These x controls keep dx/du positive.
        let t = elapsed / self.seconds;
        let mut u = t;
        for _ in 0..5 {
            let (x, dx) = cubic(u, X1, X2);
            u = (u - (x - t) / dx).clamp(0., 1.);
        }
        let (_, dx) = cubic(u, X1, X2);
        let (y, dy) = cubic(u, self.y1, 1.);
        let delta = self.target - self.start;
        (
            self.start + delta * y,
            delta.as_f32() * dy / (dx * self.seconds),
        )
    }
}

impl SettingsScroll {
    fn push(&mut self, delta: Pixels, scale: f32, now: Instant) {
        let current = self.handle.offset().y;
        let active = self.motion.as_ref().filter(|m| m.last == current);
        let continuing = active.filter(|m| (m.target > current) == (delta > px(0.)));
        let mut target = active.map_or(current, |m| m.target) + delta;
        // Subtract reverse steps from the queued target so equal steps cancel.
        // If a long queue would still move forward, discard it and turn immediately.
        if (target - current).as_f32() * delta.as_f32() < 0. {
            target = current + delta;
        }
        target = target.clamp(-self.handle.max_offset().y, px(0.));
        if continuing.is_some_and(|m| m.target == target) {
            return;
        }
        let (start, velocity) = continuing.map_or((current, 0.), |m| m.sample(now));
        self.motion = (target != current).then(|| Motion {
            last: current,
            ..Motion::new(start, target, velocity, scale, now)
        });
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
        let min_y = -self.handle.max_offset().y;
        offset.y = motion.sample(now).0.clamp(min_y, px(0.));
        let changed = offset.y != motion.last;
        if changed {
            self.handle.set_offset(offset);
        }
        if offset.y != motion.target.max(min_y) {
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
        self.scroll.push(
            window.line_height() * lines,
            window.scale_factor(),
            Instant::now(),
        );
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
    use std::time::Duration;

    #[test]
    fn single_notch_eases_in_and_out_and_larger_deltas_finish_sooner() {
        let now = Instant::now();
        let motion = Motion::new(px(0.), px(-78.), 0., 1.25, now);
        assert_eq!(motion.sample(now), (px(0.), 0.));
        let at = |ms| motion.sample(now + Duration::from_millis(ms));
        assert!((at(85).0.as_f32() + 39.).abs() < 0.001);
        assert!(at(40).1.abs() < at(85).1.abs());
        assert!(at(130).1.abs() < at(85).1.abs());
        assert_eq!(at(170), (px(-78.), 0.));
        let medium = Motion::new(px(0.), px(-240.), 0., 1.25, now);
        let long = Motion::new(px(0.), px(-500.), 0., 1.25, now);
        assert!((medium.seconds - 0.135).abs() < 0.0001);
        assert!((long.seconds - 0.100).abs() < 0.0001);
    }

    #[test]
    fn high_speed_near_an_edge_stays_monotonic() {
        let now = Instant::now();
        for sign in [-1., 1.] {
            let motion = Motion::new(px(0.), px(10. * sign), 2000. * sign, 1., now);
            let mut last = 0.;
            for i in 0..=100 {
                let (position, velocity) = motion.sample(now + Duration::from_micros(i * 150));
                let distance = position.as_f32() * sign;
                assert!((last..=10.).contains(&distance));
                assert!(velocity * sign >= 0.);
                last = distance;
            }
            assert_eq!(last, 10.);
        }
    }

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
                let segment = scroll.motion.as_ref().unwrap();
                assert_eq!(segment.target, -line * 2.);
                let start = segment.started;
                let join = start + Duration::from_millis(60);
                let (position, velocity) = segment.sample(join);
                assert!(velocity < 0.);
                scroll.push(-line, 1., join);
                let next = scroll.motion.as_ref().unwrap();
                assert_eq!(next.target, -line * 3.);
                assert_eq!(next.sample(join).0, position);
                assert!((next.sample(join).1 - velocity).abs() < 0.001);
                let turn = join + Duration::from_millis(95);
                scroll.advance(turn);
                let midway = handle.offset().y;
                assert!(midway < -line * 2.);
                scroll.push(line, 1., turn);
                assert_eq!(scroll.motion.as_ref().unwrap().sample(turn), (midway, 0.));
                scroll.advance(turn + Duration::from_millis(200));
                assert_eq!(handle.offset().y, -line * 2.);
                assert!(scroll.motion.is_none());
                // An early reversal also takes effect if several notches are pending.
                scroll.push(-line * 2., 1., start);
                scroll.push(line, 1., start);
                scroll.advance(start + Duration::from_millis(200));
                assert_eq!(handle.offset().y, -line);
                // A full round trip should not drift when the last notch is interrupted.
                scroll.push(-line, 1., start);
                scroll.advance(join);
                scroll.push(line, 1., join);
                scroll.advance(join + Duration::from_millis(200));
                assert_eq!(handle.offset().y, -line);
                scroll.push(-handle.max_offset().y, 1., start);
                scroll.push(-line, 1., join);
                assert_eq!(scroll.motion.as_ref().unwrap().started, start);
                scroll.advance(start + Duration::from_millis(200));
                assert_eq!(handle.offset().y, -handle.max_offset().y);
                scroll.push(line, 1., start);
                handle.set_offset(point(px(0.), px(0.)));
                assert!(!scroll.advance(start + Duration::from_millis(200)));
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
