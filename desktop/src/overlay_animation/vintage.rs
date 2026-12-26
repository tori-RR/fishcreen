//! Brushed, warm grey slats. Geometry and cutouts stay at monitor resolution.
//! Only the slowly varying horizontal lighting is sampled at reduced resolution.
use super::BlindFrame;

const SAMPLES: usize = 320;

#[derive(Default)]
pub(crate) struct Finish {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

fn palette(progress: f64, brightness: u32, target_brightness: u32) -> [u32; 256] {
    // Keep the original late dimming curve within the chosen texture range.
    let t = ((progress - 0.32) / 0.68).clamp(0., 1.);
    let remaining = (1. - 0.18 * progress) * (1. - t * t * (3. - 2. * t));
    let target = f64::from(target_brightness) / 100.;
    let light = target + (f64::from(brightness) / 100. - target) * remaining;
    std::array::from_fn(|i| {
        let v = i as f64 * light;
        let r = v.round() as u32;
        let g = (v * 0.917).round() as u32;
        let b = (v * (0.78 + 0.06 * i as f64 / 255.)).round() as u32;
        (r << 16) | (g << 8) | b
    })
}

impl Finish {
    pub fn render(&mut self, frame: BlindFrame, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        let stride = self.stride();
        self.pixels.resize(stride * height as usize, 0);
        self.pixels.fill(0);
        let colors = palette(frame.progress(), frame.brightness, frame.target_brightness);
        let sunlight: [i32; SAMPLES] = std::array::from_fn(|x| {
            let u = x as f64 / stride as f64;
            (22. * u - 44. * (u - 0.56).powi(2)) as i32
        });
        let slats: Vec<_> = frame.slats(width, height).collect();
        // Paint the far blade first. Its upper edge remains visible behind
        // the angled corner of the overlapping blade directly above it.
        for (index, slat) in slats.iter().enumerate().rev() {
            let span = slat.bottom - slat.top;
            let edge = (span as f64 * 0.055).round().clamp(1., 9.);
            let seam = if index == 0 {
                0
            } else {
                slats[index - 1].bottom - slat.top
            };
            for y in slat.top..slat.bottom.min(height) {
                let row = y - slat.top;
                let v = (row as f64 + 0.5) / span as f64;
                let lip = (slat.bottom - y - 1) as f64;
                let shadow = (row - seam) as f64 / span as f64;
                // Rounded upper shoulder, narrow turned-under lip and the
                // occlusion shadow immediately below the preceding blade.
                let mut value = 193. - 88. * v + 20. * (v * std::f64::consts::PI).sin();
                value += 35. * (-32. * v).exp();
                if span >= 4 && lip < edge {
                    // Underside of the rolled edge, with a darker contact line.
                    value = 40. + 34. * lip / edge;
                } else if span >= 8 {
                    value += 14. * (-1.2 * (lip - edge)).exp();
                }
                if index > 0 && shadow >= 0. {
                    value -= 110. * (-22. * shadow).exp();
                }
                // Grain follows material coordinates, not the animation clock.
                let mut seed = (index as u32 * 1024 + (v * 512.) as u32).wrapping_mul(2654435761);
                let tone = value as i32 + (seed >> 29) as i32 - 4;
                // Let the native polygon clip the free edge. Rounding it a
                // second time here leaves black specks on shallow diagonals.
                let inset = if slats.get(index + 1).is_some_and(|next| next.top <= y) {
                    (slat.right_inset as f64 * v * stride as f64 / width as f64) as usize
                } else {
                    0
                };
                let start = y as usize * stride;
                let line = &mut self.pixels[start..start + stride - inset];
                for (pixel, light) in line.iter_mut().zip(&sunlight) {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let grain = (seed >> 30) as i32 - 2;
                    *pixel = colors[(tone + light + grain).clamp(0, 255) as usize];
                }
            }
        }
    }

    pub fn stride(&self) -> usize {
        SAMPLES.min(self.width as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::BlackoutStyle, overlay_animation::OverlayFrame};

    fn frame(progress: u8) -> BlindFrame {
        OverlayFrame::new(BlackoutStyle::VintageBlinds, progress, 10)
            .blinds
            .unwrap()
    }

    #[test]
    fn brightness_scales_the_finish_without_changing_the_selected_edge() {
        use crate::config::Profile;
        let mut finish = Finish::default();
        for perspective in [0, 20, 40] {
            let mut light = 0;
            for level in [0, 25, 50, 100] {
                let profile = Profile {
                    blackout_style: BlackoutStyle::Blinds,
                    slat_brightness: level,
                    slat_perspective: perspective,
                    ..Profile::daily()
                };
                let f = OverlayFrame::from_profile(&profile, 0.45).blinds.unwrap();
                assert_eq!(
                    f.slats(800, 900).any(|s| s.right_inset > 0),
                    perspective > 0
                );
                assert_eq!(f.vintage(), level != 0);
                finish.render(f, 800, 900);
                let red = finish.pixels[6 * finish.stride() + 100] >> 16;
                if level == 0 {
                    assert_eq!(red, 0);
                } else {
                    assert!(red > light);
                }
                light = red;
                assert_eq!(OverlayFrame::from_profile(&profile, 1.).blinds, None);
            }
        }
    }

    #[test]
    fn leaves_overlap_cast_a_shadow_and_reverse_exactly() {
        let mut finish = Finish::default();
        let f = frame(155);
        let blades: Vec<_> = f.slats(640, 1000).collect();
        let seam = blades[0].bottom;
        assert!(seam > blades[1].top);
        assert!(blades[8].bottom < blades[9].top && blades[8].right_inset > 0);
        finish.render(f, 640, 1000);
        let at = |y: i32| finish.pixels[y as usize * finish.stride() + 100];
        let warm = at(8);
        assert!(warm >> 16 > (warm >> 8 & 255) && (warm >> 8 & 255) > (warm & 255));
        assert!(warm > at(96) && at(96) > at(seam - 1));
        assert!(at(seam - 3) < at(seam - 7) && at(seam - 1) < at(seam - 3));
        assert!(at(seam) < at(seam + 12));
        assert_eq!(at(blades[8].bottom), 0);
        let original = finish.pixels.clone();
        finish.render(frame(194), 640, 1000);
        finish.render(f, 640, 1000);
        assert_eq!(finish.pixels, original);
    }

    #[test]
    fn texture_dimming_stops_at_the_target_and_allows_a_constant_level() {
        let mut previous = palette(0., 80, 20);
        assert_eq!(previous, palette(0., 80, 0));
        let target = palette(0., 20, 0);
        for step in 1..=255 {
            let progress = f64::from(step) / 255.;
            let current = palette(progress, 80, 20);
            assert!(current.iter().zip(previous).all(|(&new, old)| new <= old));
            assert_eq!(palette(progress, 20, 20), target);
            previous = current;
        }
        assert_eq!(previous, target);
    }

    #[test]
    fn global_light_falls_to_black_and_tiny_surfaces_clip_the_last_blade() {
        let mut previous = palette(0., 100, 0);
        for step in 1..=255 {
            let current = palette(step as f64 / 255., 100, 0);
            assert!(previous.iter().zip(current).all(|(&a, b)| a >= b));
            previous = current;
        }
        assert_eq!(previous, [0; 256]);
        let mut finish = Finish::default();
        for (w, h) in [(1, 1), (13, 19), (481, 721)] {
            finish.render(frame(254), w, h);
            assert!(finish.pixels.iter().all(|&x| x == 0));
        }
    }
}
