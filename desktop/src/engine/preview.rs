use super::{
    native, Duration, Instant, Monitor, Overlay, OverlayAnimator, OverlayFrame, Profile, Receiver,
};

const HOLD: Duration = Duration::from_millis(600);

pub struct PreviewRequest {
    pub targets: Vec<String>,
    pub profile: Profile,
    pub policy: native::WindowPolicy,
    // The settings task owns the only receiver. Dropping it cancels playback.
    pub errors: async_channel::Sender<String>,
}

struct Screen {
    monitor: Monitor,
    overlay: Overlay,
    events: Receiver<native::SystemEvent>,
}

pub(super) struct Preview {
    screens: Vec<Screen>,
    request: PreviewRequest,
    animation: OverlayAnimator,
    recover_at: Option<Instant>,
}

impl Preview {
    // Draft targets can differ from the applied ones. Temporary overlays don't
    // need a DDC worker, a recovery slot, or a change to the saved settings.
    pub fn start(request: PreviewRequest, monitors: &[Monitor]) -> Result<Self, String> {
        let mut screens = Vec::new();
        for monitor in monitors.iter().filter(|m| {
            request
                .targets
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&m.stable_id))
        }) {
            let mut overlay = Overlay::new()?;
            let events = overlay.take_system_events().ok_or("无法接收预览窗口事件")?;
            screens.push(Screen {
                monitor: monitor.clone(),
                overlay,
                events,
            });
        }
        if screens.is_empty() {
            return Err("没有已连接的生效屏幕，请检查屏幕选择".into());
        }
        let mut animation = OverlayAnimator::default();
        let now = Instant::now();
        let close = request.profile.close_duration();
        animation.set_target(1., close, now);
        Ok(Self {
            screens,
            request,
            animation,
            recover_at: Some(now + close + HOLD),
        })
    }

    pub fn covers(&self, id: &str) -> bool {
        self.screens
            .iter()
            .any(|screen| id.eq_ignore_ascii_case(&screen.monitor.stable_id))
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.animation.next_deadline().or(self.recover_at)
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        if self.request.errors.is_closed() {
            return false;
        }
        for screen in &self.screens {
            match screen.events.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Ok(native::SystemEvent::OverlayInvalidated) => {
                    let _ = self.request.errors.try_send("预览窗口更新失败".into());
                    return false;
                }
                // Stop on suspend, session end or a change in display topology.
                _ => return false,
            }
        }
        if let Some(at) = self.recover_at.filter(|at| now >= *at) {
            let duration =
                Duration::from_millis(self.request.profile.blackout_recovery_milliseconds.into());
            self.animation.set_target(0., duration, at);
            self.recover_at = None;
        }
        let Some(opacity) = self.animation.tick(now) else {
            return true;
        };
        if opacity <= 0. {
            return false;
        }
        let frame = OverlayFrame::from_profile(&self.request.profile, opacity);
        for screen in &self.screens {
            if let Err(error) = screen.overlay.cover(
                screen.monitor.bounds.clone(),
                frame,
                self.request.policy.clone(),
            ) {
                let _ = self.request.errors.try_send(error);
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BlackoutStyle;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN};

    fn monitor(id: &str, offset: i32) -> Monitor {
        let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 4000 + offset;
        Monitor {
            stable_id: id.to_owned(),
            name: id.to_owned(),
            gdi_name: String::new(),
            bounds: native::Rect {
                left,
                top: 0,
                right: left + 400,
                bottom: 300,
            },
            primary: false,
            ddc_brightness: None,
        }
    }

    fn request(style: BlackoutStyle) -> (PreviewRequest, async_channel::Receiver<String>) {
        let (errors, rx) = async_channel::bounded(1);
        (
            PreviewRequest {
                targets: vec!["A".into(), "b".into(), "offline".into()],
                profile: Profile {
                    blackout_style: style,
                    slat_close_milliseconds: 5800,
                    slat_perspective: true,
                    slat_brightness: 78,
                    blackout_recovery_milliseconds: 1200,
                    ..Profile::daily()
                },
                policy: native::WindowPolicy::default(),
                errors,
            },
            rx,
        )
    }

    #[test]
    fn previews_selected_connected_monitors_once_and_recovers_on_schedule() {
        let monitors = [monitor("a", 0), monitor("b", 500), monitor("c", 1000)];
        for style in [
            BlackoutStyle::Fade,
            BlackoutStyle::Instant,
            BlackoutStyle::Blinds,
        ] {
            let (req, rx) = request(style);
            let close = req.profile.close_duration();
            let mut preview = Preview::start(req, &monitors).unwrap();
            assert_eq!(preview.screens.len(), 2);
            assert!(preview.covers("A") && preview.covers("B") && !preview.covers("c"));
            let open = preview.recover_at.unwrap();
            let closed = open - HOLD;
            assert!(preview.advance(closed - close / 2));
            assert!(preview.advance(closed));
            assert_eq!(preview.deadline(), Some(open));
            assert!(preview.advance(open));
            assert!(preview.advance(open + Duration::from_millis(600)));
            assert!(!preview.advance(open + Duration::from_millis(1200)));
            drop(preview);
            assert!(rx.is_closed() && rx.is_empty());
        }
    }

    #[test]
    fn preview_handles_missing_targets_and_cancels_during_the_hold() {
        let (req, _rx) = request(BlackoutStyle::Instant);
        assert!(Preview::start(req, &[monitor("c", 0)]).is_err());
        let (req, rx) = request(BlackoutStyle::Instant);
        let mut preview = Preview::start(req, &[monitor("a", 0)]).unwrap();
        let at = preview.deadline().unwrap();
        assert!(preview.advance(at));
        drop(rx);
        assert!(!preview.advance(at + Duration::from_millis(1)));
    }
}
