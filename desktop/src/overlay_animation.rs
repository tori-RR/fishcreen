pub(crate) mod vintage;

use crate::config::{BlackoutStyle, MAX_SLATS, MIN_SLATS};
use std::time::{Duration, Instant};

const FRAME_INTERVAL: Duration = Duration::from_millis(16);

impl BlackoutStyle {
    pub fn close_duration(self) -> Duration {
        match self {
            Self::Fade => Duration::from_secs(5),
            Self::Blinds | Self::PerspectiveBlinds | Self::VintageBlinds => {
                Duration::from_millis(1400)
            }
            Self::Instant => Duration::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayFrame {
    pub alpha: u8,
    pub blinds: Option<BlindFrame>,
}

impl OverlayFrame {
    pub fn new(style: BlackoutStyle, progress: u8, slat_count: u32) -> Self {
        // Both endpoints share the normal rectangular overlay. Instant still
        // fades out on recovery, just like the old disabled fade switch.
        if style.has_slats() && (1..255).contains(&progress) {
            Self {
                alpha: 255,
                blinds: Some(BlindFrame {
                    progress,
                    count: slat_count.clamp(MIN_SLATS, MAX_SLATS),
                    style,
                }),
            }
        } else {
            Self {
                alpha: progress,
                blinds: None,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlindFrame {
    progress: u8,
    count: u32,
    style: BlackoutStyle,
}

pub struct Slat {
    pub top: i32,
    pub bottom: i32,
    pub right_inset: i32,
}

impl BlindFrame {
    pub fn vintage(self) -> bool {
        self.style == BlackoutStyle::VintageBlinds
    }

    pub fn progress(self) -> f64 {
        f64::from(self.progress) / 255.0
    }

    /// Stagger the top edges through the first 46% of the timeline. Adjacent
    /// slats overlap in time, so the gaps widen toward the bottom. Sampling the
    /// same shape backwards also handles a wake halfway through closing.
    pub fn slats(self, width: i32, height: i32) -> impl Iterator<Item = Slat> {
        const STAGGER: f64 = 0.46;
        let count = height.clamp(1, self.count as i32);
        let progress = self.progress();
        let edge = move |i: i32| (i64::from(height) * i64::from(i) / i64::from(count)) as i32;
        (0..count).filter_map(move |i| {
            let delay = STAGGER * f64::from(i) / f64::from((count - 1).max(1));
            let t = ((progress - delay) / (1.0 - STAGGER)).clamp(0.0, 1.0);
            let fraction = t * t * (3.0 - 2.0 * t);
            let top = edge(i);
            let pitch = edge(i + 1) - top;
            // The vintage blades are longer than their spacing. Their lower lips
            // pass in front of the next blade during the last part of its turn.
            let length = f64::from(pitch) * if self.vintage() { 1.18 } else { 1.0 };
            let thickness = (length * fraction).round() as i32;
            // A slat pivots around its top edge. Its visible height is length *
            // sin(angle), so its remaining depth is length * cos(angle). Project
            // that depth leftwards at the free corner, using the unrounded height.
            let right_inset = if self.style != BlackoutStyle::Blinds {
                let depth = length * (1.0 - fraction * fraction).sqrt();
                (0.82 * depth).round().min(f64::from(width - 1)) as i32
            } else {
                0
            };
            (thickness > 0).then_some(Slat {
                top,
                bottom: top.saturating_add(thickness),
                right_inset,
            })
        })
    }
}

#[derive(Clone, Copy)]
struct Transition {
    from: f64,
    to: f64,
    started: Instant,
    duration: Duration,
}

/// A time-driven clock shared by both fade directions. Cursor sampling only
/// changes its target; it never decides when an animation frame is rendered.
#[derive(Default)]
pub struct OverlayAnimator {
    value: f64,
    target: f64,
    transition: Option<Transition>,
    next_frame: Option<Instant>,
}

impl OverlayAnimator {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// `started` may precede the current tick: idle fade-in is anchored to the
    /// actual idle threshold, not to whichever cursor sample first notices it.
    pub fn set_target(&mut self, target: f64, duration: Duration, started: Instant) {
        let target = target.clamp(0.0, 1.0);
        if self.target == target {
            return;
        }
        let from = self.value_at(started);
        self.target = target;
        self.value = from;
        if duration.is_zero() || from == target {
            self.value = target;
            self.transition = None;
            self.next_frame = Some(started);
        } else {
            self.transition = Some(Transition {
                from,
                to: target,
                started,
                duration,
            });
            self.next_frame = Some(started + FRAME_INTERVAL.min(duration));
        }
    }

    fn value_at(&self, now: Instant) -> f64 {
        match self.transition {
            Some(transition) => {
                let progress = now
                    .saturating_duration_since(transition.started)
                    .as_secs_f64()
                    / transition.duration.as_secs_f64();
                transition.from + (transition.to - transition.from) * progress.clamp(0.0, 1.0)
            }
            None => self.value,
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.next_frame
    }

    /// Skips stale animation deadlines after a delayed controller iteration.
    pub fn tick(&mut self, now: Instant) -> Option<f64> {
        if now < self.next_frame? {
            return None;
        }
        self.value = self.value_at(now);
        if let Some(transition) = self.transition {
            let end = transition.started + transition.duration;
            if now >= end {
                self.value = transition.to;
                self.transition = None;
                self.next_frame = None;
            } else {
                let elapsed_frames = now.saturating_duration_since(transition.started).as_nanos()
                    / FRAME_INTERVAL.as_nanos();
                // Duration is at most five seconds, so this conversion cannot overflow.
                let next = transition.started + FRAME_INTERVAL * (elapsed_frames as u32 + 1);
                self.next_frame = Some(next.min(end));
            }
        } else {
            self.next_frame = None;
        }
        Some(self.value)
    }
}

/// Match the Win32 adapter: any positive opacity has a minimum visible alpha
/// of one; zero means hidden rather than an allocated transparent black window.
pub fn opacity_alpha(opacity: f64) -> u8 {
    if opacity <= 0.0 {
        0
    } else {
        (opacity.clamp(0.0, 1.0) * 255.0).round().max(1.0) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blind_bands(height: i32, progress: u8) -> impl Iterator<Item = (i32, i32)> {
        BlindFrame {
            progress,
            count: 16,
            style: BlackoutStyle::Blinds,
        }
        .slats(1440, height)
        .map(|s| (s.top, s.bottom))
    }

    #[test]
    fn perspective_only_rotates_the_right_edge_and_reverses_without_a_jump() {
        use BlackoutStyle::{Blinds, PerspectiveBlinds};
        assert_eq!(Blinds.close_duration(), PerspectiveBlinds.close_duration());
        for progress in [0, 255] {
            assert_eq!(
                OverlayFrame::new(Blinds, progress, 16),
                OverlayFrame::new(PerspectiveBlinds, progress, 16)
            );
        }
        let slats = |style, progress| {
            OverlayFrame::new(style, progress, 16)
                .blinds
                .unwrap()
                .slats(1440, 2560)
        };
        let mut last = [i32::MAX; 16];
        for progress in 1..255 {
            for (i, (flat, tilted)) in slats(Blinds, progress)
                .zip(slats(PerspectiveBlinds, progress))
                .enumerate()
            {
                assert_eq!((flat.top, flat.bottom), (tilted.top, tilted.bottom));
                assert_eq!(flat.right_inset, 0);
                assert!((0..=last[i]).contains(&tilted.right_inset));
                last[i] = tilted.right_inset;
            }
        }
        let frame: Vec<_> = slats(PerspectiveBlinds, 165).collect();
        assert_eq!(frame[0].right_inset, 0);
        assert!(frame[8].right_inset > 0);
        assert!(frame[15].right_inset > frame[8].right_inset);
        let start = Instant::now();
        let mut clock = OverlayAnimator::default();
        clock.set_target(1., PerspectiveBlinds.close_duration(), start);
        let wake = start + Duration::from_millis(700);
        let before = clock.tick(wake).unwrap();
        clock.set_target(0., Duration::from_millis(500), wake);
        assert_eq!(clock.value_at(wake), before);
        assert!(clock.tick(wake + Duration::from_millis(80)).unwrap() < before);
    }

    #[test]
    fn blinds_close_from_top_to_bottom_with_overlapping_motion() {
        let bands: Vec<_> = blind_bands(2560, 165).collect();
        assert_eq!(bands.len(), 16);
        assert_eq!(bands[0], (0, 160));
        assert_eq!(bands[2], (320, 480));
        let thickness: Vec<_> = bands.iter().map(|(a, b)| b - a).collect();
        assert!(thickness.windows(2).all(|pair| pair[0] >= pair[1]));
        assert!(thickness[3] > thickness[8] && thickness[8] > thickness[15]);
        assert!(thickness[15] > 0);
    }

    #[test]
    fn blinds_grow_monotonically_and_cover_every_row_at_full_closure() {
        for height in [1, 15, 1080, 1441, 2560] {
            let mut previous = vec![false; height as usize];
            for progress in 0..=255 {
                let mut rows = vec![false; height as usize];
                for (top, bottom) in blind_bands(height, progress) {
                    let band = &mut rows[top as usize..bottom as usize];
                    assert!(!band.is_empty() && !band.contains(&true));
                    band.fill(true);
                }
                if progress == 0 {
                    assert!(!rows.contains(&true));
                }
                assert!(previous.iter().zip(&rows).all(|(&old, &new)| !old || new));
                previous = rows;
            }
            assert!(!previous.contains(&false));
        }
    }

    #[test]
    fn blinds_reverse_from_the_current_geometry_and_end_on_plain_frames() {
        use BlackoutStyle::{Blinds, Fade};
        assert_eq!(Fade.close_duration(), Duration::from_secs(5));
        assert_eq!(BlackoutStyle::Instant.close_duration(), Duration::ZERO);
        assert_eq!(
            OverlayFrame::new(BlackoutStyle::Instant, 128, 16),
            OverlayFrame::new(Fade, 128, 16)
        );
        assert_eq!(
            OverlayFrame::new(Blinds, 255, 16),
            OverlayFrame::new(Fade, 255, 16)
        );
        let mut animator = OverlayAnimator::default();
        let now = Instant::now();
        let halfway = now + Blinds.close_duration() / 2;
        animator.set_target(1., Blinds.close_duration(), now);
        let progress = opacity_alpha(animator.tick(halfway).unwrap());
        assert_eq!(
            OverlayFrame::new(Blinds, progress, 16),
            OverlayFrame {
                alpha: 255,
                blinds: Some(BlindFrame {
                    progress: 128,
                    count: 16,
                    style: BlackoutStyle::Blinds
                })
            }
        );
        let recovery = Duration::from_millis(500);
        animator.set_target(0., recovery, halfway);
        assert_eq!(opacity_alpha(animator.value_at(halfway)), progress);
        assert_eq!(
            opacity_alpha(animator.tick(halfway + recovery / 2).unwrap()),
            64
        );
        assert_eq!(animator.tick(halfway + recovery), Some(0.));
        assert_eq!(
            OverlayFrame::new(Blinds, 0, 16),
            OverlayFrame::new(Fade, 0, 16)
        );
        assert!(animator.next_deadline().is_none());
    }

    #[test]
    fn five_second_fade_advances_independently_of_cursor_sampling() {
        let start = Instant::now();
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::from_secs(5), start);
        let mut values = Vec::new();
        let mut now = start;
        while let Some(next) = animator.next_deadline() {
            assert!(next > now);
            now = next;
            if let Some(value) = animator.tick(now) {
                values.push(opacity_alpha(value));
            }
        }
        values.dedup();
        assert!(
            values.len() > 200,
            "only {} distinct alpha values",
            values.len()
        );
        assert_eq!(values.last(), Some(&255));
        assert_eq!(now.duration_since(start), Duration::from_secs(5));
        assert!(animator.tick(now + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn repeated_cursor_targets_do_not_restart_the_animation() {
        let start = Instant::now();
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::from_secs(5), start);
        for step in 1..=66 {
            let now = start + Duration::from_millis(step * 75);
            animator.set_target(1.0, Duration::from_secs(5), now);
            animator.tick(now);
        }
        assert_eq!(animator.tick(start + Duration::from_secs(5)), Some(1.0));
        assert!(animator.next_deadline().is_none());
    }

    #[test]
    fn a_late_idle_sample_keeps_the_original_thirty_to_thirty_five_second_window() {
        let activity = Instant::now();
        let threshold = activity + Duration::from_secs(30);
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::from_secs(5), threshold);
        let sampled = animator
            .tick(threshold + Duration::from_millis(75))
            .unwrap();
        assert!((sampled - 0.015).abs() < 1e-9);
        assert_eq!(animator.tick(activity + Duration::from_secs(35)), Some(1.0));
        assert!(animator.next_deadline().is_none());
    }

    #[test]
    fn reversing_both_directions_preserves_the_current_value() {
        let start = Instant::now();
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::from_secs(5), start);
        let half = start + Duration::from_millis(2500);
        assert_eq!(animator.tick(half), Some(0.5));
        animator.set_target(0.0, Duration::from_millis(500), half);
        assert_eq!(animator.value_at(half), 0.5);
        let reverse = half + Duration::from_millis(250);
        assert_eq!(animator.tick(reverse), Some(0.25));
        animator.set_target(1.0, Duration::from_secs(5), reverse);
        assert_eq!(animator.value_at(reverse), 0.25);
        assert!(animator.tick(reverse + Duration::from_millis(16)).unwrap() > 0.25);
    }

    #[test]
    fn completed_hidden_and_immediate_states_have_no_high_frequency_deadline() {
        let start = Instant::now();
        let mut animator = OverlayAnimator::default();
        assert!(animator.next_deadline().is_none());
        animator.set_target(1.0, Duration::ZERO, start);
        assert_eq!(animator.tick(start), Some(1.0));
        assert!(animator.next_deadline().is_none());
        animator.set_target(0.0, Duration::from_millis(500), start);
        assert_eq!(animator.tick(start + Duration::from_millis(500)), Some(0.0));
        assert!(animator.next_deadline().is_none());
        animator.set_target(1.0, Duration::from_secs(5), start);
        animator.reset();
        assert!(animator.next_deadline().is_none());
        assert!(animator.tick(start + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn delayed_ticks_skip_old_deadlines_instead_of_bursting() {
        let start = Instant::now();
        let mut animator = OverlayAnimator::default();
        animator.set_target(1.0, Duration::from_secs(5), start);
        let now = start + Duration::from_millis(777);
        assert!((animator.tick(now).unwrap() - 0.1554).abs() < 1e-9);
        assert_eq!(
            animator.next_deadline(),
            Some(start + Duration::from_millis(784))
        );
        assert!(animator.tick(now).is_none());
    }

    #[test]
    fn alpha_quantization_matches_the_native_adapter() {
        assert_eq!(opacity_alpha(0.0), 0);
        assert_eq!(opacity_alpha(0.0001), 1);
        assert_eq!(opacity_alpha(0.5), 128);
        assert_eq!(opacity_alpha(1.0), 255);
    }
}
