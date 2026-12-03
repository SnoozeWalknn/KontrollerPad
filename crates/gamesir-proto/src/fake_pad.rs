//! A scripted Cyclone 2 for tests and demo mode (cargo feature `fake-pad`).
//!
//! It answers reads (op 4 → 5) and refreshes (op 16 → 17) from its images, applies writes
//! (op 3) and switches (op 7) and acks them with op 6, reports firmware "1.0.2.7" with
//! dongle "0.3.1.0", and the active profile (initially 1). Other commands get no reply.
use std::collections::VecDeque;

use crate::bank::Bank;
use crate::consts::{REPORT_LEN, REPORT_REPLY};
use crate::report::OutReport;

pub struct FakePad {
    images: Vec<(Bank, Vec<u8>)>,
    unsolicited: VecDeque<[u8; REPORT_LEN]>,
    current: u8,
}

fn reply(prefix: &[u8]) -> [u8; REPORT_LEN] {
    let mut r = [0; REPORT_LEN];
    r[..prefix.len()].copy_from_slice(prefix);
    r
}

impl FakePad {
    /// Panics if an image length differs from its bank's.
    pub fn new(images: [(Bank, Vec<u8>); 6]) -> FakePad {
        for (bank, image) in &images {
            assert_eq!(image.len(), bank.image_len(), "{bank:?} image length");
        }
        FakePad {
            images: images.into(),
            unsolicited: VecDeque::new(),
            current: 1,
        }
    }

    /// Replies to `out`, preceded by every report queued with [`FakePad::push_unsolicited`].
    /// Panics on a bank it has no image for or a range past the image.
    pub fn respond(&mut self, out: &OutReport) -> Vec<[u8; REPORT_LEN]> {
        let mut replies: Vec<_> = self.unsolicited.drain(..).collect();
        let b = out.as_bytes();
        let (op, id) = (b[1], b[2]);
        let offset = u16::from_be_bytes([b[3], b[4]]) as usize;
        let len = b[5] as usize;
        let ack = reply(&[REPORT_REPLY, 6, 0]);
        match op {
            3 => {
                self.image_mut(id)[offset..offset + len].copy_from_slice(&b[6..6 + len]);
                replies.push(ack);
            }
            4 | 16 => {
                let mut r = reply(&b[..6]);
                r[0] = REPORT_REPLY;
                r[1] = op + 1;
                r[6..6 + len].copy_from_slice(&self.image_mut(id)[offset..offset + len]);
                replies.push(r);
            }
            7 => {
                self.current = id;
                replies.push(ack);
            }
            9 => {
                let mut r = reply(&[REPORT_REPLY, 10]);
                r[4..8].copy_from_slice(b"1027");
                r[12..16].copy_from_slice(b"0310");
                replies.push(r);
            }
            11 => replies.push(reply(&[REPORT_REPLY, 12, self.current])),
            _ => {}
        }
        replies
    }

    /// Queues `r` to arrive ahead of the next reply.
    pub fn push_unsolicited(&mut self, r: [u8; REPORT_LEN]) {
        self.unsolicited.push_back(r);
    }

    pub fn image(&self, bank: Bank) -> &[u8] {
        let (_, image) = self
            .images
            .iter()
            .find(|(b, _)| *b == bank)
            .unwrap_or_else(|| panic!("FakePad has no {bank:?} image"));
        image
    }

    fn image_mut(&mut self, id: u8) -> &mut [u8] {
        let (_, image) = self
            .images
            .iter_mut()
            .find(|(b, _)| b.id() == id)
            .unwrap_or_else(|| panic!("FakePad has no bank {id} image"));
        image
    }
}
