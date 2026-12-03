use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gamesir_hid::{HidError, HidrawTransport, Transport, other_holders};
use gamesir_proto::report::OutReport;

#[test]
fn permission_denied_mentions_udev_rule() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidraw0");
    fs::write(&path, []).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

    let err = HidrawTransport::open(&path).err().expect("open must fail");
    assert!(
        matches!(&err, HidError::PermissionDenied(p) if p == &path),
        "{err:?}"
    );
    let msg = err.to_string();
    assert!(msg.contains("70-gamesir.rules"), "{msg}");
    assert!(msg.contains("udevadm trigger"), "{msg}");
    assert!(msg.contains(&path.display().to_string()), "{msg}");
}

#[test]
fn open_missing_node_is_gone() {
    let err = HidrawTransport::open(Path::new("/nonexistent/hidraw0"))
        .err()
        .unwrap();
    assert!(matches!(err, HidError::Gone), "{err:?}");
}

#[test]
fn write_sends_full_64_byte_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidraw0");
    fs::write(&path, []).unwrap();

    let mut t = HidrawTransport::open(&path).unwrap();
    t.write(&OutReport::from_prefix(&[0x0F, 5, 1])).unwrap();
    drop(t);

    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 64);
    assert_eq!(&bytes[..3], &[0x0F, 5, 1]);
    assert!(bytes[3..].iter().all(|&b| b == 0));
}

#[test]
fn read_returns_available_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidraw0");
    let mut reply = [0u8; 64];
    reply[0] = 0x10;
    reply[1] = 7;
    fs::write(&path, reply).unwrap();

    let mut t = HidrawTransport::open(&path).unwrap();
    let mut buf = [0u8; 64];
    assert_eq!(
        t.read(&mut buf, Duration::from_millis(100)).unwrap(),
        Some(64)
    );
    assert_eq!(buf, reply);
}

#[test]
fn read_times_out_with_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fifo");
    let status = Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(status.success());

    let mut t = HidrawTransport::open(&path).unwrap();
    let mut buf = [0u8; 64];
    let start = Instant::now();
    assert_eq!(t.read(&mut buf, Duration::from_millis(50)).unwrap(), None);
    assert!(start.elapsed() >= Duration::from_millis(50));
}

#[test]
fn other_holders_lists_processes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidraw0");
    fs::write(&path, []).unwrap();
    // The calling process also holds it; it must not be listed.
    let _own = fs::File::open(&path).unwrap();

    // `sleep` holds the file as its stdin from exec onward; no shell in between.
    let mut child = Command::new("sleep")
        .arg("5")
        .stdin(Stdio::from(fs::File::open(&path).unwrap()))
        .spawn()
        .unwrap();
    let child_pid = child.id();
    let expected = (child_pid, "sleep".to_string());

    // Between fork and exec the child already holds the fd under the parent's
    // comm, so wait for exactly the asserted entry.
    let deadline = Instant::now() + Duration::from_secs(3);
    let holders = loop {
        let h = other_holders(&path);
        if h.contains(&expected) || Instant::now() > deadline {
            break h;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(holders.contains(&expected), "{holders:?}");
    assert!(
        holders.iter().all(|(pid, _)| *pid != std::process::id()),
        "{holders:?}"
    );
}
