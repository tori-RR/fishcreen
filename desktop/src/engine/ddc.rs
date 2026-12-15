use crate::native::{BrightnessHandle, Monitor};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

enum Probe {
    Checking(Receiver<bool>),
    Available,
    Unavailable(Instant),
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
            Self::Checking(_) => None,
            Self::Available => Some(true),
            Self::Unavailable(_) | Self::WriteRejected => Some(false),
        }
    }
}

#[derive(Default)]
pub(super) struct Probes(HashMap<String, Probe>);

impl Probes {
    pub fn refresh(
        &mut self,
        monitors: &mut [Monitor],
        enabled: bool,
        settings_opened: bool,
        busy: impl Fn(&str) -> bool,
    ) {
        // Dropping the receiver on disconnect also invalidates stale results.
        self.0
            .retain(|id, _| monitors.iter().any(|m| m.stable_id == *id));
        for monitor in monitors {
            let id = &monitor.stable_id;
            let check = match self.0.get(id) {
                None => enabled || settings_opened,
                Some(Probe::Available) => settings_opened,
                Some(Probe::Unavailable(since)) => {
                    settings_opened || (enabled && since.elapsed() >= Duration::from_secs(300))
                }
                _ => false,
            };
            if check && !busy(id) {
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
                Failure::Read => Probe::Unavailable(Instant::now()),
                // A successful read cannot clear a rejected write. Reconnect to retry.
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
                Ok(false) | Err(TryRecvError::Disconnected) => Probe::Unavailable(Instant::now()),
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
        probes.refresh(&mut [], true, false, |_| false);
        assert!(old.send(true).is_err());
        assert_eq!(probes.status("a"), None);
    }
}
