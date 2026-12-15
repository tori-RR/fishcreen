use crate::native::{BrightnessHandle, Monitor};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

enum Probe {
    Queued,
    Checking(Receiver<bool>),
    Available,
    Unavailable,
    WriteRejected,
}

#[derive(Clone, Copy)]
pub(super) enum Failure {
    Read,
    Write,
}

impl Probe {
    fn start(id: String) -> Self {
        let (tx, rx) = mpsc::channel();
        // Some monitors report no capability bits but can read brightness.
        // Never write a test value or block the cursor / overlay event loop.
        let _ = thread::Builder::new()
            .name("fishcreen-ddc-probe".into())
            .spawn(move || {
                let available = BrightnessHandle::open(&id)
                    .and_then(|handle| handle.read())
                    .is_ok();
                let _ = tx.send(available);
            });
        Self::Checking(rx)
    }

    fn status(&self) -> Option<bool> {
        match self {
            Self::Queued | Self::Checking(_) => None,
            Self::Available => Some(true),
            Self::Unavailable | Self::WriteRejected => Some(false),
        }
    }
}

#[derive(Default)]
pub(super) struct Probes(HashMap<String, Probe>);

impl Probes {
    pub fn refresh(
        &mut self,
        monitors: &mut [Monitor],
        requested: bool,
        busy: impl Fn(&str) -> bool,
    ) {
        // Dropping the receiver on disconnect also invalidates stale results.
        self.0
            .retain(|id, _| monitors.iter().any(|m| m.stable_id == *id));
        for monitor in monitors {
            let id = &monitor.stable_id;
            if requested && !matches!(self.0.get(id), Some(Probe::Checking(_))) {
                self.0.insert(id.clone(), Probe::Queued);
            }
            // An inventory refresh can only finish a previously requested probe.
            if matches!(self.0.get(id), Some(Probe::Queued)) && !busy(id) {
                self.0.insert(id.clone(), Probe::start(id.clone()));
            }
            monitor.ddc_brightness = self.status(id);
        }
    }

    pub fn status(&self, id: &str) -> Option<bool> {
        self.0.get(id).and_then(Probe::status)
    }

    pub fn failed(&mut self, id: &str, failure: Failure) {
        if let Some(probe) = self.0.get_mut(id) {
            *probe = match failure {
                Failure::Read => Probe::Unavailable,
                // A successful read cannot clear a rejected write. Retry only on explicit refresh.
                Failure::Write => Probe::WriteRejected,
            };
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for probe in self.0.values_mut() {
            let Probe::Checking(rx) = probe else { continue };
            *probe = match rx.try_recv() {
                Ok(true) => Probe::Available,
                Ok(false) | Err(TryRecvError::Disconnected) => Probe::Unavailable,
                Err(TryRecvError::Empty) => continue,
            };
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_never_initiates_a_probe_or_retries_failed_devices() {
        let mut probes = Probes::default();
        let mut monitors = [Monitor {
            stable_id: "a".into(),
            name: "test".into(),
            gdi_name: String::new(),
            primary: false,
            bounds: crate::native::Rect {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            ddc_brightness: None,
        }];
        probes.refresh(&mut monitors, false, |_| false);
        assert!(probes.0.is_empty());
        for state in [Probe::Unavailable, Probe::WriteRejected, Probe::Available] {
            let cached = state.status();
            probes.0.insert("a".into(), state);
            probes.refresh(&mut monitors, false, |_| false);
            assert_eq!(monitors[0].ddc_brightness, cached);
            probes.refresh(&mut monitors, true, |_| true);
            assert!(matches!(probes.0["a"], Probe::Queued));
        }
    }

    #[test]
    fn results_are_independent_and_disconnected_receivers_cannot_update_new_monitors() {
        let mut probes = Probes::default();
        let (a, rx_a) = mpsc::channel();
        let (b, rx_b) = mpsc::channel();
        let (old, stale) = mpsc::channel();
        probes.0.insert("a".into(), Probe::Checking(rx_a));
        probes.0.insert("b".into(), Probe::Checking(rx_b));
        probes.0.insert("old".into(), Probe::Checking(stale));
        assert!(!probes.poll());
        a.send(true).unwrap();
        b.send(false).unwrap();
        assert!(probes.poll());
        assert_eq!(probes.status("a"), Some(true));
        assert_eq!(probes.status("b"), Some(false));
        probes.failed("a", Failure::Write);
        assert_eq!(probes.status("a"), Some(false));
        probes.refresh(&mut [], false, |_| false);
        assert!(old.send(true).is_err());
        assert_eq!(probes.status("a"), None);
    }
}
