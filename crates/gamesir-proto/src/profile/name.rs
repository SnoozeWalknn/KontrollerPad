//! `ProfileName`: the first 32 bytes, UTF-8, zero-padded (prettified 10694-10697, 10766-10777).
use std::ops::Range;

pub(super) static RANGE: Range<usize> = 0..32;

/// What `on.trim` strips from both ends (prettified 9694).
const TRIMMED: [char; 23] = [
    ' ', '\n', '\r', '\t', '\u{c}', '\u{b}', '\u{a0}', '\0', '\u{2000}', '\u{2001}', '\u{2002}',
    '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}',
    '\u{200b}', '\u{2028}', '\u{2029}', '\u{3000}',
];

/// As `on.utf8BytesToStr` then `on.trim`: invalid UTF-8 becomes U+FFFD per maximal subpart (as
/// Node's decoder does), then the padding and surrounding whitespace go.
pub(super) fn decode(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .trim_matches(|c| TRIMMED.contains(&c))
        .to_owned()
}

/// The UTF-8 bytes, zero-padded. A name over 32 bytes is cut at the last character boundary that
/// fits; the official app keeps 31 bytes and shifts the rest of the image instead.
pub(super) fn encode(name: &str, out: &mut [u8]) {
    let end = name.floor_char_boundary(out.len());
    out[..end].copy_from_slice(&name.as_bytes()[..end]);
    out[end..].fill(0);
}
