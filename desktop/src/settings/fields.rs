use crate::config::{
    Profile, MAX_BLACKOUT_FADE_MS, MAX_BLACKOUT_LEAVE_DELAY_MS, MAX_CLOSE_MS, MAX_SLATS,
    MIN_CLOSE_MS, MIN_SLATS,
};

/// Slider ticks use integers, including for tenths of a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Leave,
    Fade,
    FadeFrames,
    Exponent,
    Restore,
    RestoreFrames,
    Idle,
    BlackoutLeaveDelay,
    Uncover,
    BlackoutFade,
    SlatCount,
    SlatClose,
    SlatBrightness,
    SlatTargetBrightness,
}

pub(super) struct Spec {
    pub field: Field,
    pub id: &'static str,
    pub label: &'static str,
    pub min: u32,
    pub max: u32,
    pub unit: &'static str,
}

use Field::*;
pub(super) const FIELDS: [Spec; 14] = [
    Spec {
        field: Leave,
        id: "leave",
        label: "鼠标离开后变暗",
        min: 5,
        max: 100,
        unit: "秒",
    },
    Spec {
        field: Fade,
        id: "fade",
        label: "亮度变暗时间",
        min: 0,
        max: 30,
        unit: "秒",
    },
    Spec {
        field: FadeFrames,
        id: "fade-frames",
        label: "亮度变暗帧数",
        min: 5,
        max: 60,
        unit: "帧",
    },
    Spec {
        field: Exponent,
        id: "exponent",
        label: "曲线指数",
        min: 10,
        max: 40,
        unit: "",
    },
    Spec {
        field: Restore,
        id: "restore-time",
        label: "亮度恢复时间",
        min: 0,
        max: 10,
        unit: "秒",
    },
    Spec {
        field: RestoreFrames,
        id: "restore-frames",
        label: "亮度恢复帧数",
        min: 1,
        max: 30,
        unit: "帧",
    },
    Spec {
        field: Idle,
        id: "idle",
        label: "黑屏等待时间",
        min: 1,
        max: 300,
        unit: "秒",
    },
    Spec {
        field: BlackoutLeaveDelay,
        id: "blackout-leave-delay",
        label: "失焦延迟时间",
        min: 0,
        max: MAX_BLACKOUT_LEAVE_DELAY_MS / 100,
        unit: "秒",
    },
    Spec {
        field: Uncover,
        id: "uncover",
        label: "恢复时间",
        min: 1,
        max: 50,
        unit: "秒",
    },
    Spec {
        field: BlackoutFade,
        id: "blackout-fade",
        label: "黑屏渐变时间",
        min: 0,
        max: MAX_BLACKOUT_FADE_MS / 100,
        unit: "秒",
    },
    Spec {
        field: SlatCount,
        id: "slat-count",
        label: "叶片数量",
        min: MIN_SLATS,
        max: MAX_SLATS,
        unit: "片",
    },
    Spec {
        field: SlatClose,
        id: "slat-close",
        label: "闭合时间",
        min: MIN_CLOSE_MS / 100,
        max: MAX_CLOSE_MS / 100,
        unit: "秒",
    },
    Spec {
        field: SlatBrightness,
        id: "slat-brightness",
        label: "初始亮度",
        min: 0,
        max: 100,
        unit: "%",
    },
    Spec {
        field: SlatTargetBrightness,
        id: "slat-target-brightness",
        label: "目标亮度",
        min: 0,
        max: 100,
        unit: "%",
    },
];

impl Spec {
    pub fn enabled(&self, p: &Profile, hardware_dimming: bool, blackout: bool) -> bool {
        match self.field {
            Idle | Uncover => blackout,
            BlackoutFade => blackout && !p.blackout_style.has_slats(),
            BlackoutLeaveDelay => blackout && p.blackout_on_leave,
            SlatCount | SlatClose | SlatBrightness | SlatTargetBrightness => {
                blackout && p.blackout_style.has_slats()
            }
            _ if !hardware_dimming => false,
            Fade => p.brightness_fade_enabled,
            FadeFrames | Exponent => {
                p.brightness_fade_enabled && p.brightness_fade_duration_milliseconds > 0
            }
            RestoreFrames => p.brightness_recovery_milliseconds > 0,
            _ => true,
        }
    }
    fn tenths(&self) -> bool {
        !matches!(
            self.field,
            Idle | FadeFrames | RestoreFrames | SlatCount | SlatBrightness | SlatTargetBrightness
        )
    }
    pub fn parse(&self, text: &str) -> Result<u32, String> {
        let number = text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("请为「{}」输入有效数字", self.label))?;
        let scaled = if self.tenths() { number * 10.0 } else { number };
        Ok(scaled.clamp(self.min as f64, self.max as f64).round() as u32)
    }
    pub fn display(&self, p: &Profile) -> String {
        let value = self.ticks(p);
        if self.tenths() {
            format!("{}.{}", value / 10, value % 10)
        } else {
            value.to_string()
        }
    }
    pub fn ticks(&self, p: &Profile) -> u32 {
        match self.field {
            Leave => (p.leave_delay_milliseconds + 50) / 100,
            Fade => (p.brightness_fade_duration_milliseconds + 50) / 100,
            FadeFrames => p.brightness_fade_frames,
            Exponent => (p.brightness_fade_exponent * 10.0).round() as u32,
            Restore => (p.brightness_recovery_milliseconds + 50) / 100,
            RestoreFrames => p.brightness_recovery_frames,
            Idle => (p.idle_blackout_milliseconds + 500) / 1000,
            BlackoutLeaveDelay => (p.blackout_leave_delay_milliseconds + 50) / 100,
            Uncover => (p.blackout_recovery_milliseconds + 50) / 100,
            BlackoutFade => (p.blackout_fade_milliseconds + 50) / 100,
            SlatCount => p.slat_count,
            SlatClose => (p.slat_close_milliseconds + 50) / 100,
            SlatBrightness => p.slat_brightness,
            SlatTargetBrightness => p.slat_target_brightness,
        }
    }
    pub fn write(&self, p: &mut Profile, value: u32) {
        let value = value.clamp(self.min, self.max);
        match self.field {
            Leave => p.leave_delay_milliseconds = value * 100,
            Fade => p.brightness_fade_duration_milliseconds = value * 100,
            FadeFrames => p.brightness_fade_frames = value,
            Exponent => p.brightness_fade_exponent = value as f64 / 10.0,
            Restore => p.brightness_recovery_milliseconds = value * 100,
            RestoreFrames => p.brightness_recovery_frames = value,
            Idle => p.idle_blackout_milliseconds = value * 1000,
            BlackoutLeaveDelay => p.blackout_leave_delay_milliseconds = value * 100,
            Uncover => p.blackout_recovery_milliseconds = value * 100,
            BlackoutFade => p.set_blackout_fade(value * 100),
            SlatCount => p.slat_count = value,
            SlatClose => p.slat_close_milliseconds = value * 100,
            SlatBrightness => {
                p.slat_brightness = value;
                p.slat_target_brightness = p.slat_target_brightness.min(value);
            }
            SlatTargetBrightness => {
                p.slat_target_brightness = value;
                p.slat_brightness = p.slat_brightness.max(value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_slider_step_round_trips_and_rejects_invalid_numbers() {
        let mut p = Profile::daily();
        for s in &FIELDS {
            for text in ["", " ", "NaN", "-inf", "1e9999", "a"] {
                assert!(s.parse(text).is_err());
            }
            assert_eq!(s.parse("-1").unwrap(), s.min);
            assert_eq!(s.parse("999").unwrap(), s.max);
            for value in s.min..=s.max {
                s.write(&mut p, value);
                p.normalize();
                assert_eq!(s.parse(&s.display(&p)), Ok(value));
            }
        }
        assert_eq!(FIELDS[0].parse("1.55"), Ok(16));
        assert_eq!(FIELDS[2].parse("5.5"), Ok(6));
    }
}
