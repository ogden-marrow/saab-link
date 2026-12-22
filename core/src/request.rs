//! What may be sent to the car, and when. The firmware enforces this, so the laptop cannot get around it.

use crate::can::Frame;

/// Real sending stays off until this is true. The rule below trusts the body bus's speed message, and in
/// every recording so far the car was parked, so nothing proves yet that the speed is where we think.
pub const SPEED_CONFIRMED: bool = false;

/// The complete list. Each only reads, and is standard OBD2 (SAE J1979) for the engine computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Mode 01: one live value.
    Live(u8),
    /// Mode 03: stored trouble codes.
    Codes,
    /// Mode 07: trouble codes not yet confirmed.
    PendingCodes,
    /// Flow control: send the rest of a long reply.
    Continue,
}

impl Request {
    pub fn frame(self) -> Frame {
        let data = match self {
            Self::Live(pid) => [2, 0x01, pid, 0, 0, 0, 0, 0],
            Self::Codes => [1, 0x03, 0, 0, 0, 0, 0, 0],
            Self::PendingCodes => [1, 0x07, 0, 0, 0, 0, 0, 0],
            Self::Continue => [0x30, 0, 0, 0, 0, 0, 0, 0],
        };
        Frame::new(0x7E0, false, &data)
    }

    pub fn to_bytes(self) -> [u8; 2] {
        match self {
            Self::Live(pid) => [1, pid],
            Self::Codes => [2, 0],
            Self::PendingCodes => [3, 0],
            Self::Continue => [4, 0],
        }
    }

    pub fn parse(bytes: [u8; 2]) -> Option<Self> {
        Some(match bytes {
            [1, pid] => Self::Live(pid),
            [2, 0] => Self::Codes,
            [3, 0] => Self::PendingCodes,
            [4, 0] => Self::Continue,
            _ => return None,
        })
    }
}

/// Why nothing was sent. The numbers are the Bluetooth error codes left to applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    Locked = 0x80,
    NotParked = 0x81,
    TooSoon = 0x82,
    Busy = 0x83,
    NoEcho = 0x84,
}

impl Refusal {
    pub fn from_code(code: u8) -> Option<Self> {
        [Self::Locked, Self::NotParked, Self::TooSoon, Self::Busy, Self::NoEcho].into_iter().find(|r| *r as u8 == code)
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::Locked => "sending is locked until a recorded drive proves the car's speed message is read correctly",
            Self::NotParked => "the car is moving, or its speed has not been heard in the last second",
            Self::TooSoon => "requests must be a tenth of a second apart",
            Self::Busy => "the engine bus was never free",
            Self::NoEcho => "the message did not appear on the engine bus: check the transceiver's wiring",
        }
    }
}

/// Whether a body bus message says the car stands still. `None`: it says nothing about speed.
#[inline(always)]
pub fn standing_still(frame: &Frame) -> Option<bool> {
    (frame.id == 0x108 && !frame.extended).then(|| frame.data.get(4..6).is_some_and(|speed| speed == [0, 0]))
}

#[derive(Default)]
pub struct Guard {
    last_sent: Option<u32>,
}

impl Guard {
    pub const APART_MS: u32 = 100;
    pub const STALE_MS: u32 = 1000;

    pub const fn new() -> Self {
        Self { last_sent: None }
    }

    /// `still_at`: when the car last said it stands still, `None` if it has moved or gone quiet since.
    pub fn check(&mut self, now: u32, still_at: Option<u32>) -> Result<(), Refusal> {
        if still_at.is_none_or(|at| now.wrapping_sub(at) > Self::STALE_MS) {
            return Err(Refusal::NotParked);
        }
        if self.last_sent.is_some_and(|at| now.wrapping_sub(at) < Self::APART_MS) {
            return Err(Refusal::TooSoon);
        }
        self.last_sent = Some(now);
        Ok(())
    }
}
