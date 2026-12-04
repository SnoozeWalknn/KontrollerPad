//! Hot-plug polling over hidraw discovery.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::discover::{PadInfo, discover};

/// A Cyclone 2 configuration interface appearing or disappearing between polls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    Added(PadInfo),
    Removed(PathBuf),
}

/// Polls sysfs discovery and reports added/removed configuration interfaces.
pub struct Watcher {
    known: BTreeMap<(u32, PathBuf), PadInfo>,
    discover: Box<dyn FnMut() -> Vec<PadInfo> + Send>,
}

impl Default for Watcher {
    fn default() -> Watcher {
        Watcher::new()
    }
}

impl Watcher {
    /// Creates a watcher polling `/sys/class/hidraw` via [`discover`].
    pub fn new() -> Watcher {
        Watcher::with_discover(discover)
    }

    /// Creates a watcher using a custom discovery function (for deterministic tests).
    pub fn with_discover<F>(f: F) -> Watcher
    where
        F: FnMut() -> Vec<PadInfo> + Send + 'static,
    {
        Watcher {
            known: BTreeMap::new(),
            discover: Box::new(f),
        }
    }

    /// The controllers seen by the last poll, in numeric hidraw order.
    pub fn present(&self) -> impl Iterator<Item = &PadInfo> {
        self.known.values()
    }

    /// Rescans discovery and emits `Removed` then `Added` events for any changes.
    pub fn poll(&mut self) -> Vec<WatchEvent> {
        let current: BTreeMap<_, _> = (self.discover)()
            .into_iter()
            .map(|pad| ((node_number(&pad.devnode), pad.devnode.clone()), pad))
            .collect();

        let mut events = Vec::new();
        for (key, old) in &self.known {
            if current.get(key) != Some(old) {
                events.push(WatchEvent::Removed(old.devnode.clone()));
            }
        }
        for (key, pad) in &current {
            if self.known.get(key) != Some(pad) {
                events.push(WatchEvent::Added(pad.clone()));
            }
        }

        self.known = current;
        events
    }
}

fn node_number(path: &Path) -> u32 {
    path.file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("hidraw"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_prefers_hidraw2_over_hidraw10() {
        let mut watcher = Watcher::with_discover(|| {
            ["/dev/hidraw10", "/dev/hidraw2"]
                .into_iter()
                .map(|path| PadInfo {
                    devnode: path.into(),
                    pid: 0x100B,
                    name: "Cyclone 2".into(),
                    uniq: "test".into(),
                })
                .collect()
        });
        watcher.poll();
        let paths: Vec<_> = watcher.present().map(|pad| pad.devnode.as_path()).collect();
        assert_eq!(
            paths,
            [Path::new("/dev/hidraw2"), Path::new("/dev/hidraw10")]
        );
    }
}
