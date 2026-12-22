//! The Bluetooth packet format. Each notification is one packet: a kind byte, then its contents.

use crate::can::Frame;
use heapless::Vec;

/// Fits one notification in the 255-byte packet pool the firmware uses.
pub const MAX_PACKET: usize = 240;
pub const NAME: &str = "Saab Link";
pub const SERVICE_UUID: &str = "5aab0001-9440-4c1a-8b1e-2008930d1a60";
pub const STREAM_UUID: &str = "5aab0002-9440-4c1a-8b1e-2008930d1a60";

const FRAMES: u8 = 1;
const STATUS: u8 = 2;
const EXTENDED: u32 = 1 << 31;
const ENGINE: u32 = 1 << 30;
const RECORD_HEADER: usize = 9;
const MAX_FRAMES: usize = (MAX_PACKET - 2) / RECORD_HEADER;

/// The car has two buses, and the same ID means different things on each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Body,
    Engine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamped {
    /// Milliseconds since the device started.
    pub ms: u32,
    pub bus: Bus,
    pub frame: Frame,
}

/// Counters are totals since the Pico started; voltages cover the time since the last status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub uptime_ms: u32,
    /// Good frames on the body bus.
    pub frames: u32,
    /// Frames that arrived corrupted.
    pub errors: u32,
    /// Good frames thrown away because Bluetooth could not keep up.
    pub dropped: u32,
    /// Times the decoder fell behind either bus.
    pub overruns: u32,
    pub bus_min_mv: u32,
    pub bus_max_mv: u32,
    /// Every good engine bus frame, including those not passed on.
    pub engine_frames: u32,
    pub engine_errors: u32,
}

impl Status {
    pub fn to_bytes(&self) -> [u8; 37] {
        let mut out = [STATUS; 37];
        let fields = [
            self.uptime_ms,
            self.frames,
            self.errors,
            self.dropped,
            self.overruns,
            self.bus_min_mv,
            self.bus_max_mv,
            self.engine_frames,
            self.engine_errors,
        ];
        for (chunk, value) in out[1..].as_chunks_mut().0.iter_mut().zip(fields) {
            *chunk = value.to_le_bytes();
        }
        out
    }
}

/// Collects frames into one packet.
pub struct Batch(Vec<u8, MAX_PACKET>);

impl Batch {
    pub fn new(seq: u8) -> Self {
        Self(Vec::from_slice(&[FRAMES, seq]).unwrap())
    }

    /// Returns false, changing nothing, when the packet is full.
    pub fn push(&mut self, s: &Stamped) -> bool {
        if self.0.len() + RECORD_HEADER + s.frame.data.len() > MAX_PACKET {
            return false;
        }
        let id =
            s.frame.id | if s.frame.extended { EXTENDED } else { 0 } | if s.bus == Bus::Engine { ENGINE } else { 0 };
        let _ = self.0.extend_from_slice(&s.ms.to_le_bytes());
        let _ = self.0.extend_from_slice(&id.to_le_bytes());
        let _ = self.0.push(s.frame.data.len() as u8);
        let _ = self.0.extend_from_slice(&s.frame.data);
        true
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant, reason = "no allocator here, and packets are short-lived")]
pub enum Packet {
    /// `seq` goes up by one per packet, so a gap means lost notifications.
    Frames {
        seq: u8,
        frames: Vec<Stamped, MAX_FRAMES>,
    },
    Status(Status),
}

impl Packet {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (&kind, mut rest) = bytes.split_first()?;
        match kind {
            FRAMES => {
                let seq = *rest.split_off_first()?;
                let mut frames = Vec::new();
                while !rest.is_empty() {
                    let ms = word(&mut rest)?;
                    let id = word(&mut rest)?;
                    let len = *rest.split_off_first()? as usize;
                    let data = Vec::from_slice(rest.split_off(..len)?).ok()?;
                    let bus = if id & ENGINE != 0 { Bus::Engine } else { Bus::Body };
                    let frame = Frame { id: id & !(EXTENDED | ENGINE), extended: id & EXTENDED != 0, data };
                    frames.push(Stamped { ms, bus, frame }).ok()?;
                }
                Some(Self::Frames { seq, frames })
            }
            STATUS if rest.len() == 36 => Some(Self::Status(Status {
                uptime_ms: word(&mut rest)?,
                frames: word(&mut rest)?,
                errors: word(&mut rest)?,
                dropped: word(&mut rest)?,
                overruns: word(&mut rest)?,
                bus_min_mv: word(&mut rest)?,
                bus_max_mv: word(&mut rest)?,
                engine_frames: word(&mut rest)?,
                engine_errors: word(&mut rest)?,
            })),
            _ => None,
        }
    }
}

fn word(rest: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(rest.split_off(..4)?.try_into().ok()?))
}
