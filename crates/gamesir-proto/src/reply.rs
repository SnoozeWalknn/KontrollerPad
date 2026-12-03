//! Reply (report 0x10) classification, ported from the official `ga`.
use crate::consts::{CHUNK, LIGHT_LEN, PROFILE_LEN};

/// One variant per official `fa` name, plus `Download`/`DownloadAck`, which `ga` references.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplyKind {
    EnterProfileConfig,
    ExitProfileConfig,
    WriteProfile,
    ReadProfile,
    ReadProfileAck,
    Ack,
    AckWithBusy,
    SwitchProfile,
    WriteProfileToEEPRom,
    ReadFirmwareVersion,
    ReadFirmwareVersionAck,
    ReadRGB,
    ReadRGBAck,
    WriteEEPRom,
    WriteEEPRomAck,
    ReadEEPRom,
    ReadEEPRomAck,
    ReadKeyStatus,
    ReadKeyStatusAck,
    RequestToUpgrade,
    ReadCurrentProfile,
    ReadCurrentProfileAck,
    ActiveSwitchProfile,
    ReadProfileComplete,
    ReadAudioAck,
    ProfileChanged,
    RefreshProfile,
    RefreshProfileAck,
    /// Never produced by `classify`; the C2 path does not emit it.
    CalibrationResponse,
    HeartBeat,
    Download,
    DownloadAck,
    Unknown,
}

impl ReplyKind {
    /// The official `fa` string (`Unknown` is `"Unknow"` there).
    pub fn js_name(self) -> &'static str {
        use ReplyKind::*;
        match self {
            EnterProfileConfig => "EnterProfileConfig",
            ExitProfileConfig => "ExitProfileConfig",
            WriteProfile => "WriteProfile",
            ReadProfile => "ReadProfile",
            ReadProfileAck => "ReadProfileAck",
            Ack => "Ack",
            AckWithBusy => "AckWithBusy",
            SwitchProfile => "SwitchProfile",
            WriteProfileToEEPRom => "WriteProfileToEEPRom",
            ReadFirmwareVersion => "ReadFirmwareVersion",
            ReadFirmwareVersionAck => "ReadFirmwareVersionAck",
            ReadRGB => "ReadRGB",
            ReadRGBAck => "ReadRGBAck",
            WriteEEPRom => "WriteEEPRom",
            WriteEEPRomAck => "WriteEEPRomAck",
            ReadEEPRom => "ReadEEPRom",
            ReadEEPRomAck => "ReadEEPRomAck",
            ReadKeyStatus => "ReadKeyStatus",
            ReadKeyStatusAck => "ReadKeyStatusAck",
            RequestToUpgrade => "RequestToUpgrade",
            ReadCurrentProfile => "ReadCurrentProfile",
            ReadCurrentProfileAck => "ReadCurrentProfileAck",
            ActiveSwitchProfile => "ActiveSwitchProfile",
            ReadProfileComplete => "ReadProfileComplete",
            ReadAudioAck => "ReadAudioAck",
            ProfileChanged => "ProfileChanged",
            RefreshProfile => "RefreshProfile",
            RefreshProfileAck => "RefreshProfileAck",
            CalibrationResponse => "CalibrationResponse",
            HeartBeat => "HeartBeat",
            Download => "Download",
            DownloadAck => "DownloadAck",
            Unknown => "Unknow",
        }
    }
}

fn byte(r: &[u8], i: usize) -> u8 {
    r.get(i).copied().unwrap_or(0)
}

/// Classifies a reply; `report[0]` is the report id, `report[1]` the op.
/// Missing bytes read as 0.
pub fn classify(report: &[u8]) -> ReplyKind {
    use ReplyKind::*;
    let kind = match byte(report, 1) {
        1 => EnterProfileConfig,
        2 => ExitProfileConfig,
        3 => WriteProfile,
        4 => ReadProfile,
        5 => ReadProfileAck,
        6 => Ack,
        7 => SwitchProfile,
        8 => WriteProfileToEEPRom,
        9 => ReadFirmwareVersion,
        10 => ReadFirmwareVersionAck,
        11 => ReadCurrentProfile,
        12 => ReadCurrentProfileAck,
        13 => ReadRGB,
        14 => ReadRGBAck,
        15 => ProfileChanged,
        16 => RefreshProfile,
        17 => RefreshProfileAck,
        18 => WriteEEPRom,
        19 => WriteEEPRomAck,
        20 => ReadEEPRom,
        21 => ReadEEPRomAck,
        240 => Download,
        241 => DownloadAck,
        242 => HeartBeat,
        243 => ReadKeyStatus,
        244 => ReadKeyStatusAck,
        252 => RequestToUpgrade,
        _ => Unknown,
    };
    match kind {
        ReadProfileAck if [byte(report, 6), byte(report, 7), byte(report, 8)] == [0, 40, 5] => {
            ReadAudioAck
        }
        ReadProfileAck => {
            let end = 256 * byte(report, 3) as usize
                + byte(report, 4) as usize
                + byte(report, 5) as usize;
            let full = if byte(report, 2) == 32 {
                LIGHT_LEN
            } else {
                PROFILE_LEN
            };
            if end == full {
                ReadProfileComplete
            } else {
                ReadProfileAck
            }
        }
        Ack if byte(report, 2) == 1 => AckWithBusy,
        k => k,
    }
}

/// Payload of a read reply (op 5) or refresh ack (op 17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataFrame<'a> {
    pub bank: u8,
    pub offset: u16,
    pub data: &'a [u8],
}

/// Returns `None` for other ops, short reports, or a length past the report or chunk size.
pub fn data_frame(report: &[u8]) -> Option<DataFrame<'_>> {
    let [_, op, bank, hi, lo, len, rest @ ..] = report else {
        return None;
    };
    if !matches!(op, 5 | 17) || *len as usize > CHUNK {
        return None;
    }
    Some(DataFrame {
        bank: *bank,
        offset: u16::from_be_bytes([*hi, *lo]),
        data: rest.get(..*len as usize)?,
    })
}
