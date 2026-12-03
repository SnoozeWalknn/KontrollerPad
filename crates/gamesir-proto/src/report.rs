//! Fixed-size output report.
use crate::consts::REPORT_LEN;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OutReport([u8; REPORT_LEN]);

impl OutReport {
    /// Copies `prefix` and zero-pads to 64 bytes. Panics if `prefix` is longer than 64.
    pub fn from_prefix(prefix: &[u8]) -> OutReport {
        let mut b = [0; REPORT_LEN];
        b[..prefix.len()].copy_from_slice(prefix);
        OutReport(b)
    }

    pub fn as_bytes(&self) -> &[u8; REPORT_LEN] {
        &self.0
    }
}

impl std::fmt::Debug for OutReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let end = self.0.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        write!(f, "OutReport({:?})", &self.0[..end])
    }
}
