use super::*;
use crate::config::MAX_SLAT_ANGLE;
use gpui_kit::{
    base::TestSupportExt,
    component::{h_flex, ActiveTheme},
    prelude::FluentBuilder,
};

// Keep the tentative angle local until release. Escape and focus loss can
// discard the gesture without undoing earlier edits to a named preset.
pub(super) struct Gesture {
    start: f32,
    track: Bounds<Pixels>,
    origin: Point<Pixels>,
    angle: Option<f32>,
    _hold: Task<()>,
}

impl Settings {
    pub(super) fn dial_angle(&self, current: u32) -> u32 {
        self.dial
            .as_ref()
            .and_then(|g| g.angle)
            .map_or(current, |v| v.round() as u32)
    }

    pub(super) fn set_angle(&mut self, degrees: u32, window: &mut Window, cx: &mut Context<Self>) {
        let mut profile = Self::profile(&self.draft());
        if !self.busy && profile.blackout_style.has_slats() && profile.slat_perspective != degrees {
            profile.slat_perspective = degrees;
            self.change_appearance(profile, window, cx);
        }
    }

    fn press_dial(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.busy || event.button != MouseButton::Left {
            return;
        }
        let track = self.perspective.read(cx).bounds();
        if track.size.width <= px(0.) {
            return;
        }
        // Defer seeking until mouse-up. A hold anywhere on the track should
        // enter fine adjustment without first jumping to the pointer.
        cx.stop_propagation();
        let hold = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(g) = &mut this.dial {
                    g.angle.get_or_insert(g.start);
                    cx.notify();
                }
            });
        });
        self.dial = Some(Gesture {
            start: Self::profile(&self.draft()).slat_perspective as f32,
            track,
            origin: event.position,
            angle: None,
            _hold: hold,
        });
        cx.notify();
    }

    pub(super) fn move_dial(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(g) = &mut self.dial else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.dial = None;
            cx.notify();
            return;
        }
        let dx = event.position.x - g.origin.x;
        if g.angle.is_none() && dx.abs() < px(4.) {
            return;
        }
        let max = MAX_SLAT_ANGLE as f32;
        if g.angle.is_none() {
            // A direct drag on the bare track seeks like the other sliders.
            // Grabbing the thumb (or holding first) retains its initial offset.
            let thumb = g.track.left() + g.track.size.width * (g.start / max);
            if (g.origin.x - thumb).abs() > px(8.) {
                g.start = (g.origin.x - g.track.left()) / g.track.size.width * max;
            }
        }
        let angle = (g.start + dx / g.track.size.width * max).clamp(0., max);
        if g.angle != Some(angle) {
            g.angle = Some(angle);
            cx.notify();
        }
    }

    pub(super) fn release_dial(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(g) = self.dial.take() else { return };
        if let Some(angle) = g.angle {
            self.set_angle(angle.round() as u32, window, cx);
        } else if (event.position.x - g.origin.x).abs() < px(4.)
            && (event.position.y - g.origin.y).abs() < px(6.)
        {
            let fraction = (g.origin.x - g.track.left()) / g.track.size.width;
            self.set_angle(
                (fraction.clamp(0., 1.) * MAX_SLAT_ANGLE as f32).round() as u32,
                window,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn slat_dial(&self, width: Rems, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .id("slat-dial")
            .relative()
            .w(width)
            .h_8()
            .px_2()
            .capture_any_mouse_down(cx.listener(Self::press_dial))
            .child(
                Slider::new(&self.perspective)
                    .accessibility_label("叶片风格")
                    .disabled(self.busy),
            )
            .when_some(self.dial.as_ref().and_then(|g| g.angle), |el, angle| {
                el.child(dial_face(angle, cx))
            })
            .test_support()
    }
}

// Project equally spaced grooves on a cylinder. Near the sides the marks
// appear closer together, thinner, shorter and more softly lit.
fn groove(offset: f32) -> (f32, f32) {
    let theta = offset * 0.065;
    (theta.sin(), theta.cos().max(0.))
}

#[cfg(test)]
mod tests {
    use super::groove;
    #[test]
    fn grooves_compress_symmetrically_toward_the_ends() {
        let (center, depth) = groove(0.);
        assert_eq!((center, depth), (0., 1.));
        let (edge, edge_depth) = groove(19.);
        assert_eq!(groove(-19.), (-edge, edge_depth));
        assert!(edge_depth < depth && edge - groove(18.).0 < groove(1.).0);
    }
}

fn dial_face(angle: f32, cx: &App) -> impl IntoElement {
    let dark = cx.theme().is_dark();
    let face = div()
        .id("slat-wheel")
        .absolute()
        .inset_0()
        .bg(cx.theme().group_box)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let center = bounds.center();
                    let radius = bounds.size.width * 0.48;
                    let ink = cx.theme().foreground;
                    let phase = angle.rem_euclid(5.);
                    for i in -24..=29 {
                        let offset = i as f32 - phase;
                        let (x, depth) = groove(offset);
                        if depth < 0.14 {
                            continue;
                        }
                        let major = i % 5 == 0;
                        let height = if major { 0.36 } else { 0.225 };
                        let half = bounds.size.height * height * (0.6 + 0.4 * depth);
                        let x = center.x + radius * x;
                        let mut tick = PathBuilder::stroke(px(0.6 + 1.25 * depth * depth));
                        tick.move_to(point(x, center.y - half));
                        tick.line_to(point(x, center.y + half));
                        if let Ok(path) = tick.build() {
                            let light = if major { 0.95 } else { 0.64 };
                            window.paint_path(path, ink.opacity(light * depth));
                        }
                    }
                    let mut index = PathBuilder::stroke(px(2.));
                    index.move_to(point(center.x, bounds.top() + px(1.)));
                    index.line_to(point(center.x, bounds.bottom() - px(1.)));
                    if let Ok(path) = index.build() {
                        window.paint_path(path, rgb(if dark { 0xff625c } else { 0xe13637 }));
                    }
                },
            )
            .size_full(),
        )
        .test_support();
    if cx.reduce_motion() {
        face.into_any_element()
    } else {
        face.with_animation(
            "slat-open",
            Animation::new(Duration::from_millis(110)),
            |el, t| el.opacity(t),
        )
        .into_any_element()
    }
}
