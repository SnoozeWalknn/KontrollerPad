use std::fs;
use std::path::{Path, PathBuf};

use gamesir_proto::consts::{PIDS, REPORT_OUT, VID};

/// Usage page of the configuration application collection.
const CONFIG_USAGE_PAGE: u32 = 0xFFF0;

/// A Cyclone 2 configuration interface found under sysfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadInfo {
    pub devnode: PathBuf,
    pub pid: u16,
    pub name: String,
    pub uniq: String,
}

/// Lists Cyclone 2 configuration interfaces under `/sys/class/hidraw`.
pub fn discover() -> Vec<PadInfo> {
    discover_in(Path::new("/sys/class/hidraw"))
}

/// Lists Cyclone 2 configuration interfaces under a hidraw class directory,
/// ordered by hidraw number. Entries that cannot be read are skipped.
pub fn discover_in(sys_root: &Path) -> Vec<PadInfo> {
    let Ok(entries) = fs::read_dir(sys_root) else {
        return Vec::new();
    };
    let mut pads: Vec<(u32, PadInfo)> = entries
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            let index: u32 = name.strip_prefix("hidraw")?.parse().ok()?;
            let device = sys_root.join(&name).join("device");
            let pad = probe(&device, PathBuf::from("/dev").join(&name))?;
            Some((index, pad))
        })
        .collect();
    pads.sort_by_key(|(index, _)| *index);
    pads.into_iter().map(|(_, pad)| pad).collect()
}

fn probe(device: &Path, devnode: PathBuf) -> Option<PadInfo> {
    let uevent = fs::read_to_string(device.join("uevent")).ok()?;
    let mut ids = None;
    let mut name = String::new();
    let mut uniq = String::new();
    for line in uevent.lines() {
        if let Some(v) = line.strip_prefix("HID_ID=") {
            ids = parse_hid_id(v);
        } else if let Some(v) = line.strip_prefix("HID_NAME=") {
            name = v.to_owned();
        } else if let Some(v) = line.strip_prefix("HID_UNIQ=") {
            uniq = v.to_owned();
        }
    }
    let (vid, pid) = ids?;
    if vid != VID || !PIDS.contains(&pid) {
        return None;
    }
    let desc = fs::read(device.join("report_descriptor")).ok()?;
    has_config_collection(&desc).then_some(PadInfo {
        devnode,
        pid,
        name,
        uniq,
    })
}

/// Parses `BUS:VENDOR:PRODUCT` (hex, e.g. `0003:00003537:00000575`).
fn parse_hid_id(v: &str) -> Option<(u16, u16)> {
    let mut parts = v.split(':');
    let _bus = parts.next()?;
    let vid = u32::from_str_radix(parts.next()?, 16).ok()?;
    let pid = u32::from_str_radix(parts.next()?, 16).ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((u16::try_from(vid).ok()?, u16::try_from(pid).ok()?))
}

/// True when the report descriptor declares output report `0x0F` inside a
/// top-level collection opened under usage page `0xFFF0`.
///
/// Walks short items, tracking the global usage page and report id (with
/// push/pop) and the page in effect when each top-level collection opened.
/// Malformed or truncated descriptors yield `false`.
pub fn has_config_collection(desc: &[u8]) -> bool {
    #[derive(Clone, Copy, Default)]
    struct Globals {
        usage_page: u32,
        report_id: u32,
    }
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut depth = 0usize;
    let mut top_page = 0u32;

    let mut i = 0;
    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xFE {
            // Long item: FE, data size, long tag, data.
            let Some(&size) = desc.get(i + 1) else {
                return false;
            };
            i += 3 + size as usize;
            continue;
        }
        let size = match prefix & 0x03 {
            3 => 4,
            n => n as usize,
        };
        let Some(data) = desc.get(i + 1..i + 1 + size) else {
            return false;
        };
        let value = data
            .iter()
            .rev()
            .fold(0u32, |acc, &b| (acc << 8) | b as u32);
        i += 1 + size;

        match prefix & 0xFC {
            // Main: Collection / End Collection / Output.
            0xA0 => {
                if depth == 0 {
                    top_page = g.usage_page;
                }
                depth += 1;
            }
            0xC0 => depth = depth.saturating_sub(1),
            0x90 => {
                if depth > 0 && top_page == CONFIG_USAGE_PAGE && g.report_id == REPORT_OUT as u32 {
                    return true;
                }
            }
            // Global: Usage Page / Report ID / Push / Pop.
            0x04 => g.usage_page = value,
            0x84 => g.report_id = value,
            0xA4 => stack.push(g),
            0xB4 => {
                let Some(saved) = stack.pop() else {
                    return false;
                };
                g = saved;
            }
            _ => {}
        }
    }
    false
}
