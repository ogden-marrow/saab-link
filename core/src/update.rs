//! Replacing the Pico's firmware over Bluetooth.
//!
//! The laptop sends `Begin`, then chunks at increasing offsets. It may send several without waiting,
//! then read `Info::received` and carry on from there, so lost chunks and dropped connections only
//! cost a resend. `Commit` carries an Ed25519 signature over the image's SHA-512. The new build runs
//! on trial until the laptop sends `Confirm`; without that, the bootloader restores the old one.

use crate::request::Request;
use heapless::Vec;

/// Flash erase unit. Chunks never cross one, so a chunk completes at most one sector.
pub const SECTOR: usize = 4096;
/// The application partition in the firmware's `memory.x`.
pub const MAX_IMAGE: u32 = 512 * 1024;
/// A chunk packet is a 4-byte little-endian offset, then this much data at most.
pub const MAX_CHUNK: usize = 236;

pub const INFO_UUID: &str = "5aab0003-9440-4c1a-8b1e-2008930d1a60";
pub const COMMAND_UUID: &str = "5aab0004-9440-4c1a-8b1e-2008930d1a60";
pub const CHUNK_UUID: &str = "5aab0005-9440-4c1a-8b1e-2008930d1a60";

/// The chunk to send at `offset`.
pub fn chunk_at(image: &[u8], offset: usize) -> &[u8] {
    let sector_end = (offset / SECTOR + 1) * SECTOR;
    &image[offset..image.len().min(sector_end).min(offset + MAX_CHUNK)]
}

/// Collects chunks into flash sectors.
pub struct Assembler {
    len: u32,
    tag: [u8; 8],
    received: u32,
    sector: [u8; SECTOR],
}

impl Default for Assembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembler {
    pub const fn new() -> Self {
        Self { len: 0, tag: [0; 8], received: 0, sector: [0; SECTOR] }
    }

    /// Start an image, or resume it if `tag` and `len` match the one in progress.
    pub fn begin(&mut self, len: u32, tag: [u8; 8]) -> bool {
        if len == 0 || len > MAX_IMAGE {
            return false;
        }
        if (len, tag) != (self.len, self.tag) {
            (self.len, self.tag, self.received) = (len, tag, 0);
        }
        true
    }

    /// Returns a sector and its offset once full, or the shorter tail once the image is complete.
    /// Anything but the next expected chunk is ignored.
    pub fn chunk(&mut self, offset: u32, data: &[u8]) -> Option<(u32, &[u8])> {
        let start = offset as usize % SECTOR;
        let end = start + data.len();
        if offset != self.received || end > SECTOR || offset + data.len() as u32 > self.len {
            return None;
        }
        self.sector[start..end].copy_from_slice(data);
        self.received += data.len() as u32;
        (end == SECTOR || self.complete()).then(|| (offset - start as u32, &self.sector[..end]))
    }

    pub fn received(&self) -> u32 {
        self.received
    }

    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn complete(&self) -> bool {
        self.len > 0 && self.received == self.len
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SelfTest {
    Off,
    /// Both buses full, to test receiving.
    Traffic,
    /// To test sending: the body bus says the car stands still, and the Pico hears what it sends.
    Parked,
    /// As `Parked`, but the car is moving.
    Moving,
    /// As `Parked`, but the Pico does not hear itself. Needs nothing connected to GP22.
    Deaf,
}

impl SelfTest {
    pub fn from_u8(value: u8) -> Option<Self> {
        [Self::Off, Self::Traffic, Self::Parked, Self::Moving, Self::Deaf].into_iter().find(|m| *m as u8 == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Begin {
        len: u32,
        tag: [u8; 8],
    },
    Commit {
        signature: [u8; 64],
    },
    Confirm,
    /// Generate bus traffic inside the Pico, to test it without a car.
    SelfTest(SelfTest),
    /// Ask the engine computer something, if `request::Guard` allows it.
    Ask(Request),
    /// Restart as a USB drive. Development builds only.
    UsbBoot,
}

impl Command {
    pub fn to_bytes(&self) -> Vec<u8, 65> {
        let mut out = Vec::new();
        let (kind, a, b): (u8, &[u8], &[u8]) = match self {
            Self::Begin { len, tag } => (1, &len.to_le_bytes(), tag),
            Self::Commit { signature } => (2, signature, &[]),
            Self::Confirm => (3, &[], &[]),
            Self::SelfTest(mode) => (4, &[*mode as u8], &[]),
            Self::UsbBoot => (5, &[], &[]),
            Self::Ask(request) => (6, &request.to_bytes(), &[]),
        };
        let _ = out.push(kind);
        let _ = out.extend_from_slice(a);
        let _ = out.extend_from_slice(b);
        out
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (&kind, rest) = bytes.split_first()?;
        Some(match (kind, rest.len()) {
            (1, 12) => {
                Self::Begin { len: u32::from_le_bytes(rest[..4].try_into().ok()?), tag: rest[4..].try_into().ok()? }
            }
            (2, 64) => Self::Commit { signature: rest.try_into().ok()? },
            (3, 0) => Self::Confirm,
            (4, 1) => Self::SelfTest(SelfTest::from_u8(rest[0])?),
            (5, 0) => Self::UsbBoot,
            (6, 2) => Self::Ask(Request::parse(rest.try_into().ok()?)?),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info<'a> {
    /// Running a new build that will be rolled back unless confirmed.
    pub trial: bool,
    /// Bytes of the update in progress that have arrived.
    pub received: u32,
    pub version: &'a str,
}

impl<'a> Info<'a> {
    pub fn to_bytes(&self) -> Vec<u8, 64> {
        let mut out = Vec::new();
        let _ = out.push(self.trial as u8);
        let _ = out.extend_from_slice(&self.received.to_le_bytes());
        let _ = out.extend_from_slice(self.version.as_bytes());
        out
    }

    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let (&trial, rest) = bytes.split_first()?;
        let (received, version) = rest.split_at_checked(4)?;
        Some(Self {
            trial: trial != 0,
            received: u32::from_le_bytes(received.try_into().ok()?),
            version: core::str::from_utf8(version).ok()?,
        })
    }
}
