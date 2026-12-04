//! A whole bank image and the minimal write that turns one image into another.
use std::fmt;
use std::ops::Range;

use crate::bank::Bank;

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
    /// range, as `Ha.writeProfile` sends it: the offset and the bytes to write. `None` when
    /// nothing changed.
    pub fn write_plan(&self, new: &Image) -> Option<(u16, Vec<u8>)> {
        let range = self.diff_range(new)?;
        Some((
            // Images are at most 680 bytes, so the offset always fits.
            range.start as u16,
            new.bytes[range].to_vec(),
        ))
    }

    /// `self` with `bytes` written at `offset`, or `None` when the range leaves the image.
    pub fn patched(&self, offset: u16, bytes: &[u8]) -> Option<Image> {
        let start = usize::from(offset);
        let end = start.checked_add(bytes.len())?;
        if end > self.bytes.len() {
            return None;
        }
        let mut patched = self.bytes.clone();
        patched[start..end].copy_from_slice(bytes);
        Image::new(self.bank, patched).ok()
    }

    /// The image a refresh of `bytes` at `offset` produces.
    ///
    /// `current` is the cached image of `bank`, if any: it is patched in place. Without a
    /// cached image, only a refresh that covers the whole bank at offset 0 can produce one.
    /// `None` when the refreshed range leaves the image.
    pub fn refreshed(
        current: Option<&Image>,
        bank: Bank,
        offset: u16,
        bytes: &[u8],
    ) -> Option<Image> {
        match current {
            Some(image) => image.patched(offset, bytes),
            None if usize::from(offset) == 0 => Image::new(bank, bytes.to_vec()).ok(),
            None => None,
        }
    }

    /// `self` (the freshest image of the bank) with `target`'s bytes in `range` applied.
    ///
    /// This is how a finished save lands in the cache: the bytes the pad changed outside the
    /// user's edit range survive, and the bytes inside it are the ones that were written and
    /// verified. `None` when the range leaves the image.
    pub fn merged(&self, target: &Image, range: &Range<usize>) -> Option<Image> {
        assert_eq!(
            self.bank, target.bank,
            "merge of images from different banks"
        );
        if range.end > self.bytes.len() {
            return None;
        }
        let mut merged = self.bytes.clone();
        merged[range.clone()].copy_from_slice(&target.bytes[range.clone()]);
        Image::new(self.bank, merged).ok()
    }
}
