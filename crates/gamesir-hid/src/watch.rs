//! Hot-plug polling over hidraw discovery.
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::discover::{PadInfo, discover};

/// A Cyclone 2 configuration interface appearing or disappearing between polls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    Added(PadInfo),
    Removed(PathBuf),
}

/// Polls sysfs discovery and reports added/removed configuration interfaces.
pub struct Watcher {
    known: BTreeMap<PathBuf, PadInfo>,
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

    /// The controllers seen by the last [`Watcher::poll`], by devnode.
    pub fn present(&self) -> impl Iterator<Item = &PadInfo> {
        self.known.values()
    }

    /// Rescans discovery and emits `Removed` then `Added` events for any changes.
    pub fn poll(&mut self) -> Vec<WatchEvent> {
        let found = (self.discover)();
        let mut current = BTreeMap::new();
        for pad in &found {
            current.insert(pad.devnode.clone(), pad.clone());
        }

        let mut events = Vec::new();
        for (path, old) in &self.known {
            if current.get(path) != Some(old) {
                events.push(WatchEvent::Removed(path.clone()));
            }
        }
        for pad in found {
            if self.known.get(&pad.devnode) != Some(&pad) {
                events.push(WatchEvent::Added(pad));
            }
        }

        self.known = current;
        events
    }
}
