use super::*;
use gpui_kit::base::{ElementExt, TestSupportExt};
use std::cell::Cell;

/// A clipped label that keeps icons and row actions stationary.
#[derive(IntoElement)]
pub(super) struct HoverLabel(pub SharedString);

#[derive(Default)]
struct Hover {
    available: Cell<Pixels>,
    started: Option<Instant>,
}

fn offset(distance: f32, elapsed: f32) -> f32 {
    // Pause at both ends so the first and last characters can be read.
    let travel = distance / 42.;
    let leg = 0.65 + travel;
    let phase = elapsed % (leg * 2.);
    let progress = |time: f32| ((time - 0.65) * 42.).clamp(0., distance);
    if phase < leg {
        progress(phase)
    } else {
        distance - progress(phase - leg)
    }
}

impl RenderOnce for HoverLabel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = self.0;
        let state = window.use_keyed_state(label.clone(), cx, |_, _| Hover::default());
        let hover = state.read(cx);
        let available = hover.available.get();
        let shift = hover
            .started
            .filter(|_| available > px(0.) && !cx.reduce_motion())
            .and_then(|start| {
                let style = window.text_style();
                let line = window.text_system().shape_line(
                    label.clone(),
                    style.font_size.to_pixels(window.rem_size()),
                    &[style.to_run(label.len())],
                    None,
                );
                let overflow = line.width - available;
                if overflow <= px(0.) {
                    return None;
                }
                window.request_animation_frame();
                let elapsed = (cx.background_executor().now() - start).as_secs_f32();
                Some((px(offset(overflow.into(), elapsed)), line.width))
            });
        let measure = state.clone();
        div()
            .id(label.clone())
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .on_prepaint(move |bounds, _, cx| measure.read(cx).available.set(bounds.size.width))
            .on_hover(move |over, _, cx| {
                state.update(cx, |hover, cx| {
                    hover.started = over.then(|| cx.background_executor().now());
                    cx.notify();
                });
            })
            .child(match shift {
                Some((shift, width)) => div()
                    .relative()
                    .left(-shift)
                    .w(width)
                    .whitespace_nowrap()
                    .id("hover-scroll-text")
                    .child(label)
                    .test_support()
                    .into_any_element(),
                None => div().truncate().child(label).into_any_element(),
            })
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{offset, sample, Duration, Settings};
    use gpui_kit::{base::Root, px, size, test::TestWindowExt, AppContext, TestAppContext};

    #[test]
    fn ends_pause_before_reversing() {
        for (seconds, expected) in [
            (0., 0.),
            (0.6, 0.),
            (1.65, 42.),
            (2.9, 84.),
            (4.3, 42.),
            (5.3, 0.),
        ] {
            assert!((offset(84., seconds) - expected).abs() < 0.01);
        }
    }

    #[gpui_kit::test]
    fn hover_moves_only_the_long_screen_label_then_resets(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, _rx) = async_channel::unbounded();
        const LONG: &str = "Generic PnP Monitor (GSM8 Test Device 1234567890)";
        let window = cx.open_window(size(px(572.), px(850.)), |window, cx| {
            let mut snapshot = sample();
            snapshot.monitors[1].name = LONG.into();
            snapshot.monitors[1].primary = false;
            let view = cx.new(|cx| Settings::new(snapshot, false, tx, window, cx));
            Root::new(view, window, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            cx.set_reduce_motion(false);
            window.render_frame(cx);
            assert!(window.find_all("menu-ddc").is_empty());
            window.click("monitor", cx);
        })
        .unwrap();
        // Wait for the popup's own entrance animation before measuring the rows.
        cx.executor().advance_clock(Duration::from_millis(500));
        let badges = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.hover(LONG, cx);
                window.render_frame(cx);
                assert!(window.find("hover-scroll-text").visible());
                let badges = window.find_all("menu-ddc");
                assert_eq!(badges.len(), 4);
                let name = window.find(LONG).bounds();
                assert!(badges.iter().any(|b| {
                    b.visible()
                        && b.bounds().top() >= name.bottom()
                        && b.bounds().bottom() < window.find("显示器 3").bounds().top()
                        && b.bounds().right() <= name.right()
                }));
                badges.into_iter().map(|b| b.bounds()).collect::<Vec<_>>()
            })
            .unwrap();
        cx.executor().advance_clock(Duration::from_millis(1600));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let text = window.find("hover-scroll-text").bounds();
            let clip = window.find(LONG).bounds();
            assert!(text.left() < clip.left() - px(30.), "{text:?} vs {clip:?}");
            assert!(text.size.width > clip.size.width);
            assert_eq!(
                badges,
                window
                    .find_all("menu-ddc")
                    .into_iter()
                    .map(|b| b.bounds())
                    .collect::<Vec<_>>()
            );
            window.hover("显示器 3", cx);
            window.render_frame(cx);
            assert!(window.find_all("hover-scroll-text").is_empty());
            window.hover(LONG, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("hover-scroll-text").bounds().left(),
                clip.left()
            );
            cx.set_reduce_motion(true);
            window.render_frame(cx);
            assert!(window.find_all("hover-scroll-text").is_empty());
        })
        .unwrap();
    }
}
