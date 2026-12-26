use super::*;
use crate::config::MAX_SLAT_ANGLE;
use gpui_kit::{
    base::{spring, Slider as BaseSlider, SliderIndicator, Spring, TestSupportExt},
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
    wheel: bool,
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

    fn press_dial(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || event.button != MouseButton::Left {
            return;
        }
        let track = self.perspective.read(cx).bounds();
        if track.size.width <= px(0.) {
            return;
        }
        // A short press chooses a label on release. Moving first grabs the
        // capsule, while a stationary hold switches to the fine wheel.
        cx.stop_propagation();
        window.focus(&self.perspective_focus, cx);
        let hold = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(g) = this.dial.as_mut().filter(|g| g.angle.is_none()) {
                    g.wheel = true;
                    g.angle = Some(g.start);
                    cx.notify();
                }
            });
        });
        self.dial = Some(Gesture {
            start: Self::profile(&self.draft()).slat_perspective as f32,
            track,
            origin: event.position,
            angle: None,
            wheel: false,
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
        // The capsule occupies half the track. The fine wheel uses the
        // entire width for the same range, at half the sensitivity.
        let travel = g.track.size.width * if g.wheel { 1. } else { 0.5 };
        let angle = (g.start + dx / travel * max).clamp(0., max);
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
            let stop = if g.origin.x < g.track.center().x {
                0
            } else {
                MAX_SLAT_ANGLE
            };
            self.set_angle(stop, window, cx);
        }
        cx.notify();
    }

    pub(super) fn slat_dial(&self, width: Rems, cx: &Context<Self>) -> impl IntoElement {
        let drag = self.dial.as_ref().and_then(|g| g.angle);
        let angle = drag.unwrap_or_else(|| self.perspective.read(cx).value().end());
        let track = SliderIndicator::new(&self.perspective)
            .relative()
            .size_full()
            .flex()
            .items_center()
            .child(Selection {
                fraction: angle / MAX_SLAT_ANGLE as f32,
                tracking: drag.is_some(),
            })
            .children(
                ["垂直", "立体"]
                    .map(|label| h_flex().flex_1().justify_center().text_sm().child(label)),
            );
        h_flex()
            .id("slat-dial")
            .relative()
            .w(width)
            .h_8()
            .capture_any_mouse_down(cx.listener(Self::press_dial))
            .child(
                BaseSlider::new(&self.perspective)
                    .size_full()
                    .p_1()
                    .rounded_full()
                    .bg(cx.theme().tab_bar_segmented)
                    .track_focus(&self.perspective_focus.clone().tab_stop(!self.busy))
                    .accessibility_label("叶片风格")
                    .disabled(self.busy)
                    .child(track),
            )
            .when(self.dial.as_ref().is_some_and(|g| g.wheel), |el| {
                el.child(dial_face(angle, cx))
            })
            .when(self.busy, |el| el.opacity(0.6))
            .test_support()
    }
}

#[derive(IntoElement)]
struct Selection {
    fraction: f32,
    tracking: bool,
}

impl RenderOnce for Selection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = if self.tracking || cx.reduce_motion() {
            Spring::new(Duration::ZERO)
        } else {
            cx.theme().motion_tokens().spring_move
        };
        let offset = spring("slat-position", self.fraction, motion, window, cx);
        div()
            .id("slat-selection")
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(offset.clamp(0., 1.) * 0.5))
            .w(relative(0.5))
            .rounded_full()
            .bg(cx.theme().background)
            .shadow_sm()
            .test_support()
    }
}

// Project equally spaced grooves on a cylinder. Near the sides the marks
// appear closer together, thinner, shorter and more softly lit.
fn groove(index: i32, angle: f32) -> (f32, f32) {
    // Dragging right increases the angle and carries each mark to the right.
    let theta = (index as f32 + angle) * 0.065;
    (theta.sin(), theta.cos().max(0.))
}

#[cfg(test)]
mod tests {
    use super::groove;
    #[test]
    fn the_same_major_mark_follows_the_drag_across_a_five_degree_boundary() {
        let left = groove(-25, 24.75).0;
        let center = groove(-25, 25.).0;
        let right = groove(-25, 25.25).0;
        assert!(left < center && center < right);
        assert_eq!(center, 0.);
    }

    #[test]
    fn grooves_compress_symmetrically_toward_the_ends() {
        let (center, depth) = groove(0, 0.);
        assert_eq!((center, depth), (0., 1.));
        let (edge, edge_depth) = groove(19, 0.);
        assert_eq!(groove(-19, 0.), (-edge, edge_depth));
        assert!(edge_depth < depth && edge - groove(18, 0.).0 < groove(1, 0.).0);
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
                    let nearest = -angle.round() as i32;
                    for i in nearest - 24..=nearest + 24 {
                        let (x, depth) = groove(i, angle);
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
