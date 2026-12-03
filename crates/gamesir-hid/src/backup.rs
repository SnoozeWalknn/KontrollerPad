//! Pre-write backup storage for Cyclone 2 bank images.
//!
//! Backups live under `$XDG_DATA_HOME/kontrollerpad/backups/<device>/<unix-ts>/bank-<id>.bin`
//! (falling back to `$HOME/.local/share` when `XDG_DATA_HOME` is unset or empty).
//! Files are written to a sibling temporary file, fsynced, and atomically renamed into place
//! before any op-3 write is sent to the controller.
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use gamesir_proto::bank::Bank;
use gamesir_proto::image::Image;

use crate::discover::PadInfo;

/// Directory holding pre-write bank backups for a single connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupDir {
    dir: PathBuf,
}

impl BackupDir {
    /// Creates a `BackupDir` rooted at an explicit path (useful for tests or custom locations).
    pub fn at(dir: PathBuf) -> BackupDir {
        BackupDir { dir }
    }

    /// Returns the default per-connection backup directory for `info`:
    /// `$XDG_DATA_HOME/kontrollerpad/backups/<uniq or pid hex>/<unix-ts>/`.
    pub fn default_for(info: &PadInfo) -> BackupDir {
        let xdg = std::env::var_os("XDG_DATA_HOME");
        let home = std::env::var_os("HOME");
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::default_for_with(info, xdg.as_deref(), home.as_deref(), ts)
    }

    fn default_for_with(
        info: &PadInfo,
        xdg_data_home: Option<&OsStr>,
        home: Option<&OsStr>,
        unix_ts: u64,
    ) -> BackupDir {
        let data_home = match xdg_data_home {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => match home {
                Some(h) if !h.is_empty() => PathBuf::from(h).join(".local").join("share"),
                _ => std::env::temp_dir(),
            },
        };
        let device = sanitize_device_segment(&info.uniq, info.pid);
        BackupDir {
            dir: data_home
                .join("kontrollerpad")
                .join("backups")
                .join(device)
                .join(unix_ts.to_string()),
        }
    }

    /// Root directory where `bank-<id>.bin` files are written.
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Path of the backup file for `bank` inside this directory.
    pub fn file_for(&self, bank: Bank) -> PathBuf {
        self.dir.join(format!("bank-{}.bin", bank.id()))
    }

    /// Writes `image` atomically and fsyncs it if no backup file for `image.bank()` exists yet.
    /// Existing backups are never overwritten so the original pre-connection image is preserved.
    pub fn write_if_missing(&self, image: &Image) -> io::Result<PathBuf> {
        let target = self.file_for(image.bank());
        if target.exists() {
            return Ok(target);
        }
        fs::create_dir_all(&self.dir)?;
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.dir.join(format!(
            ".bank-{}.bin.{}.{seq}.tmp",
            image.bank().id(),
            std::process::id()
        ));
        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp)?;
            file.write_all(image.bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Ok(dir_fd) = File::open(&self.dir) {
            let _ = dir_fd.sync_all();
        }
        Ok(target)
    }
}

/// Parses `bank-<id>.bin` from a backup file's filename.
pub fn bank_from_backup_path(path: &Path) -> Option<Bank> {
    let name = path.file_name()?.to_str()?;
    let id: u8 = name
        .strip_prefix("bank-")?
        .strip_suffix(".bin")?
        .parse()
        .ok()?;
    Bank::from_id(id)
}

/// Reads and validates a backup file against `bank.image_len()`.
pub(crate) fn load_backup_image(path: &Path, bank: Bank) -> Result<Image, String> {
    let bytes = fs::read(path).map_err(|e| format!("reading backup {}: {e}", path.display()))?;
    Image::new(bank, bytes).map_err(|e| format!("invalid backup {}: {e}", path.display()))
}

/// Sanitizes `HID_UNIQ` into a single path-safe component, falling back to 4-digit hex `pid`.
fn sanitize_device_segment(uniq: &str, pid: u16) -> String {
    let mut out = String::with_capacity(uniq.len());
    let mut prev_underscore = false;
    for ch in uniq.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | ':') {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    let cleaned = out.trim_matches('_');
    if cleaned.is_empty() || !cleaned.bytes().any(|b| b.is_ascii_alphanumeric()) {
        format!("{pid:04x}")
    } else {
        cleaned.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamesir_proto::bank::Slot;
    use tempfile::TempDir;

    fn info(uniq: &str, pid: u16) -> PadInfo {
        PadInfo {
            devnode: PathBuf::from("/dev/hidraw0"),
            pid,
            name: "GameSir-Cyclone 2".into(),
            uniq: uniq.into(),
        }
    }

    #[test]
    fn xdg_data_home_and_home_fallback() {
        let p = info("AA:BB", 0x100B);
        let d1 =
            BackupDir::default_for_with(&p, Some(OsStr::new("/xdg")), Some(OsStr::new("/h")), 42);
        assert_eq!(d1.path(), Path::new("/xdg/kontrollerpad/backups/AA:BB/42"));

        let d2 = BackupDir::default_for_with(&p, Some(OsStr::new("")), Some(OsStr::new("/h")), 42);
        assert_eq!(
            d2.path(),
            Path::new("/h/.local/share/kontrollerpad/backups/AA:BB/42")
        );

        let d3 = BackupDir::default_for_with(&p, None, Some(OsStr::new("/h")), 99);
        assert_eq!(
            d3.path(),
            Path::new("/h/.local/share/kontrollerpad/backups/AA:BB/99")
        );
    }

    #[test]
    fn sanitize_prevents_traversal_and_falls_back_to_pid() {
        assert_eq!(sanitize_device_segment("", 0x0575), "0575");
        assert_eq!(sanitize_device_segment("..", 0x101D), "101d");
        assert_eq!(sanitize_device_segment("../..", 0x1053), "1053");
        assert_eq!(sanitize_device_segment(":::", 0x102A), "102a");
        assert_eq!(
            sanitize_device_segment("../../etc/passwd", 0x100B),
            "etc_passwd"
        );
        assert_eq!(
            sanitize_device_segment("01:23:45-ab", 0x100B),
            "01:23:45-ab"
        );
    }

    #[test]
    fn atomic_write_preserves_existing_and_leaves_no_tmp() {
        let tmp = TempDir::new().unwrap();
        let dir = BackupDir::at(tmp.path().join("nested"));
        let bank = Bank::Profile(Slot::new(1).unwrap());
        let img1 = Image::new(bank, vec![0x11; bank.image_len()]).unwrap();
        let img2 = Image::new(bank, vec![0x22; bank.image_len()]).unwrap();

        let p1 = dir.write_if_missing(&img1).unwrap();
        assert_eq!(fs::read(&p1).unwrap(), img1.bytes());

        let p2 = dir.write_if_missing(&img2).unwrap();
        assert_eq!(p1, p2);
        assert_eq!(fs::read(&p2).unwrap(), img1.bytes());

        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(entries, vec!["bank-1.bin"]);
    }
}
