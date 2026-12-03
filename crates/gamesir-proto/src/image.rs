//! A whole bank image and the minimal write that turns one image into another.
use std::fmt;
use std::ops::Range;

use crate::bank::Bank;
use crate::session::Request;

/// The bytes of one bank, always exactly `bank.image_len()` long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    bank: Bank,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageError {
    WrongLength {
        bank: Bank,
        expected: usize,
        actual: usize,
    },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::WrongLength {
                bank,
                expected,
                actual,
            } => write!(
                f,
                "bank {} image is {actual} bytes, expected {expected}",
                bank.id()
            ),
        }
    }
}

impl std::error::Error for ImageError {}

impl Image {
    pub fn new(bank: Bank, bytes: Vec<u8>) -> Result<Image, ImageError> {
        let expected = bank.image_len();
        if bytes.len() != expected {
            return Err(ImageError::WrongLength {
                bank,
                expected,
                actual: bytes.len(),
            });
        }
        Ok(Image { bank, bytes })
    }

    pub fn bank(&self) -> Bank {
        self.bank
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The span from the first to the last differing byte (official `on.bytesDiff`, end made
    /// exclusive); `None` when the images are equal. Panics if the images belong to different banks.
    pub fn diff_range(&self, other: &Image) -> Option<Range<usize>> {
        assert_eq!(self.bank, other.bank, "diff of images from different banks");
        let differs = |(a, b): (&u8, &u8)| a != b;
        let pairs = || self.bytes.iter().zip(&other.bytes);
        let start = pairs().position(differs)?;
        let end = pairs().rposition(differs)? + 1;
        Some(start..end)
    }

    /// The single write that turns `self` (what the pad holds) into `new`, covering only the diff
    /// range, as `Ha.writeProfile` sends it; `None` when nothing changed.
    pub fn write_plan(&self, new: &Image) -> Option<Request> {
        let range = self.diff_range(new)?;
        Some(Request::Write {
            bank: new.bank,
            // Images are at most 680 bytes, so the offset always fits.
            offset: range.start as u16,
            data: new.bytes[range].to_vec(),
        })
    }
}
