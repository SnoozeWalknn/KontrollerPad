use std::fs;
use std::path::{Path, PathBuf};

use gamesir_hid::{discover_in, has_config_collection};

const DESC_0575: &[u8] = include_bytes!("fixtures/desc_0575.bin");

fn fake_node(root: &Path, name: &str, hid_id: &str, hid_name: &str, uniq: &str, desc: &[u8]) {
    let dev = root.join(name).join("device");
    fs::create_dir_all(&dev).unwrap();
    fs::write(
        dev.join("uevent"),
        format!(
            "DRIVER=hid-generic\nHID_ID={hid_id}\nHID_NAME={hid_name}\nHID_PHYS=usb-0000:14:00.0-1.1/input0\nHID_UNIQ={uniq}\nMODALIAS=hid:b0003g0001v00003537p00000575\n"
        ),
    )
    .unwrap();
    fs::write(dev.join("report_descriptor"), desc).unwrap();
}

#[test]
fn live_descriptor_has_config_collection() {
    assert!(has_config_collection(DESC_0575));
}

#[test]
fn vendor_page_ff00_alone_is_not_config_collection() {
    assert!(!has_config_collection(&[0x06, 0x00, 0xFF]));
}

#[test]
fn output_0f_outside_fff0_collection_is_rejected() {
    // Usage page 0xFF00 application collection with output report 0x0F.
    let desc = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x0F, 0x09, 0x22, 0x75, 0x08, 0x95, 0x3F,
        0x91, 0x02, 0xC0,
    ];
    assert!(!has_config_collection(&desc));
}

#[test]
fn fff0_collection_without_output_0f_is_rejected() {
    // The live descriptor minus its `85 0f ... 91 02` output report.
    let mut desc = DESC_0575.to_vec();
    let at = desc.windows(2).position(|w| w == [0x85, 0x0F]).unwrap();
    desc.truncate(at);
    desc.push(0xC0);
    assert!(!has_config_collection(&desc));
}

#[test]
fn truncated_descriptor_does_not_panic() {
    assert!(!has_config_collection(&DESC_0575[..DESC_0575.len() - 20]));
    assert!(!has_config_collection(&[0x26, 0xFF]));
}

#[test]
fn discover_finds_only_the_config_interface() {
    let root = tempfile::tempdir().unwrap();
    let name = "Guangzhou Chicken Run Network Technology Co., Ltd. GameSir-Cyclone 2";
    fake_node(
        root.path(),
        "hidraw11",
        "0003:00003537:00000575",
        name,
        "",
        DESC_0575,
    );
    // Same VID and PID, but only the consumer-control collection.
    fake_node(
        root.path(),
        "hidraw10",
        "0003:00003537:00000575",
        name,
        "",
        &DESC_0575[..29],
    );
    // Another vendor carrying an identical descriptor.
    fake_node(
        root.path(),
        "hidraw3",
        "0003:0000046D:0000C52B",
        "Logitech",
        "",
        DESC_0575,
    );
    // Stray entry without a device directory.
    fs::create_dir_all(root.path().join("hidraw99")).unwrap();

    let pads = discover_in(root.path());
    assert_eq!(pads.len(), 1, "{pads:?}");
    let pad = &pads[0];
    assert_eq!(pad.devnode, PathBuf::from("/dev/hidraw11"));
    assert_eq!(pad.pid, 0x0575);
    assert_eq!(pad.name, name);
    assert_eq!(pad.uniq, "");
}

#[test]
fn discover_reports_uniq_and_orders_numerically() {
    let root = tempfile::tempdir().unwrap();
    fake_node(
        root.path(),
        "hidraw12",
        "0003:00003537:0000101D",
        "C2 wired",
        "aa:bb",
        DESC_0575,
    );
    fake_node(
        root.path(),
        "hidraw2",
        "0003:00003537:00000575",
        "C2 dongle",
        "",
        DESC_0575,
    );

    let pads = discover_in(root.path());
    let nodes: Vec<_> = pads.iter().map(|p| p.devnode.clone()).collect();
    assert_eq!(
        nodes,
        [
            PathBuf::from("/dev/hidraw2"),
            PathBuf::from("/dev/hidraw12")
        ]
    );
    assert_eq!(pads[1].pid, 0x101D);
    assert_eq!(pads[1].uniq, "aa:bb");
}

#[test]
fn discover_skips_unknown_gamesir_pid() {
    let root = tempfile::tempdir().unwrap();
    fake_node(
        root.path(),
        "hidraw5",
        "0003:00003537:00009999",
        "Other GameSir",
        "",
        DESC_0575,
    );
    assert!(discover_in(root.path()).is_empty());
}

#[test]
fn discover_in_missing_root_is_empty() {
    assert!(discover_in(Path::new("/nonexistent/kontrollerpad/hidraw")).is_empty());
}
