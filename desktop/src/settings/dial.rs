use super::*;
use crate::config::MAX_SLAT_ANGLE;
use gpui_kit::{
    base::TestSupportExt,
    component::{
        button::{Button, ButtonVariants},
        h_flex, ActiveTheme, Disableable,
    },
    prelude::FluentBuilder,
};

const STOPS: [(u32, &str); 5] = [
    (0, "slat-0"),
    (10, "slat-10"),
    (20, "slat-20"),
    (30, "slat-30"),
    (40, "slat-40"),
];

// Keep the tentative angle local until release. Escape and focus loss can
// discard the gesture without undoing earlier edits to a named preset.
pub(super) struct Gesture {
    start: u32,
    stop: u32,
    origin: Point<Pixels>,
    angle: Option<u32>,
    _hold: Task<()>,
}

impl Settings {
    pub(super) fn dial_angle(&self, current: u32) -> u32 {
        self.dial.as_ref().and_then(|g| g.angle).unwrap_or(current)
    }

    fn set_angle(&mut self, degrees: u32, window: &mut Window, cx: &mut Context<Self>) {
        let mut profile = Self::profile(&self.draft());
        if !self.busy && profile.blackout_style.has_slats() && profile.slat_perspective != degrees {
            profile.slat_perspective = degrees;
            self.change_appearance(profile, window, cx);
        }
    }

    fn press_dial(&mut self, stop: u32, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.busy || event.button != MouseButton::Left {
            return;
        }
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
            start: Self::profile(&self.draft()).slat_perspective,
            stop,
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
        let angle = (g.start as f32 + dx / px(4.))
            .round()
            .clamp(0., MAX_SLAT_ANGLE as f32) as u32;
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
            self.set_angle(angle, window, cx);
        } else if (event.position.x - g.origin.x).abs() < px(4.)
            && (event.position.y - g.origin.y).abs() < px(6.)
        {
            self.set_angle(g.stop, window, cx);
        }
        cx.notify();
    }

    pub(super) fn slat_dial(
        &self,
        angle: u32,
        width: Rems,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let accent = rgb(if dark { 0xffd55a } else { 0x925000 });
        let open = self.dial.as_ref().is_some_and(|g| g.angle.is_some());
        h_flex()
            .id("slat-dial")
            .relative()
            .w(width)
            .h_9()
            .justify_between()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let next = match event.keystroke.key.as_str() {
                    "left" => angle.saturating_sub(1),
                    "right" => (angle + 1).min(MAX_SLAT_ANGLE),
                    _ => return,
                };
                if this.dial.is_none() {
                    this.set_angle(next, window, cx);
                    cx.stop_propagation();
                }
            }))
            .children(STOPS.map(|(stop, id)| {
                let active = (angle + 5) / 10 * 10 == stop;
                let value = if active { angle } else { stop };
                h_flex()
                    .flex_1()
                    .h_full()
                    .justify_center()
                    .capture_any_mouse_down(cx.listener(move |this, event, _, cx| {
                        this.press_dial(stop, event, cx);
                    }))
                    .child(
                        Button::new(id)
                            .ghost()
                            .compact()
                            .rounded(px(20.))
                            .size_8()
                            .disabled(self.busy)
                            .accessibility_label(format!("叶片风格 {stop} 度，当前 {angle} 度"))
                            .child(
                                div()
                                    .size_8()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .when(active, |el| {
                                        el.bg(cx.theme().background)
                                            .text_color(accent)
                                            .font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .child(format!("{value}°")),
                            )
                            // Mouse gestures commit only on release, so Escape cannot
                            // fall through to the shortcut under the cursor.
                            .on_click(cx.listener(move |this, event, window, cx| {
                                if !matches!(event, ClickEvent::Mouse(_)) {
                                    this.set_angle(stop, window, cx);
                                }
                            })),
                    )
            }))
            .when(open, |el| el.child(deferred(dial_face(angle, cx))))
    }
}

fn dial_face(angle: u32, cx: &App) -> impl IntoElement {
    let gold = rgb(0xffd55a);
    let face = div()
        .id("slat-arc")
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .h(rems(4.75))
        .rounded_lg()
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x353539), 0.),
            linear_color_stop(rgb(0x121214), 1.),
        ))
        .border_1()
        .border_color(rgb(0x414145))
        .shadow_lg()
        .flex()
        .items_end()
        .justify_center()
        .pb_2()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let radius = bounds.size.width * 0.61;
                    let center = point(bounds.center().x, bounds.top() + radius + px(6.));
                    // A lit bevel and an inner shadow separate the rim from the hub.
                    for (offset, color) in [(3., 0x646466), (-21., 0x0d0d0f)] {
                        let mut rim = PathBuilder::stroke(px(1.));
                        let r = radius + px(offset);
                        for step in -42..=42 {
                            let theta = step as f32 * 0.02;
                            let p = point(center.x + r * theta.sin(), center.y - r * theta.cos());
                            if step == -42 {
                                rim.move_to(p);
                            } else {
                                rim.line_to(p);
                            }
                        }
                        if let Ok(path) = rim.build() {
                            window.paint_path(path, rgb(color));
                        }
                    }
                    // Rotate the graduated rim under a fixed brass index.
                    for major in [false, true] {
                        let mut ticks = PathBuilder::stroke(px(if major { 1.6 } else { 1. }));
                        for mark in 0..=MAX_SLAT_ANGLE {
                            if (mark % 5 == 0) != major || mark == angle {
                                continue;
                            }
                            let theta = (mark as f32 - angle as f32) * 0.065;
                            if theta.abs() > 0.85 {
                                continue;
                            }
                            let at =
                                |r| point(center.x + r * theta.sin(), center.y - r * theta.cos());
                            let height = if mark % 10 == 0 {
                                19.
                            } else if major {
                                14.
                            } else {
                                8.
                            };
                            ticks.move_to(at(radius));
                            ticks.line_to(at(radius - px(height)));
                        }
                        if let Ok(path) = ticks.build() {
                            window.paint_path(path, rgb(if major { 0xf3f2ef } else { 0x88888e }));
                        }
                    }
                    let mut needle = PathBuilder::fill();
                    let top = bounds.top() + px(5.);
                    needle.move_to(point(center.x - px(3.5), top));
                    needle.line_to(point(center.x + px(3.5), top));
                    needle.line_to(point(center.x, top + px(18.)));
                    needle.close();
                    if let Ok(path) = needle.build() {
                        window.paint_path(path, gold);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::MEDIUM)
                .text_color(gold)
                .child(format!("{angle}°")),
        );
    let face = face.test_support();
    if cx.reduce_motion() {
        face.into_any_element()
    } else {
        face.with_animation(
            "slat-open",
            Animation::new(Duration::from_millis(130)),
            |el, t| el.opacity(t).bottom(px(-6. * (1. - t))),
        )
        .into_any_element()
    }
}
