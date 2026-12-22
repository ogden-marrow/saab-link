//! Turns raw bus voltage samples into CAN frames.
//!
//! The car's body bus is single-wire CAN: 0 V is recessive (1), about 4 V is dominant (0), and
//! wake-up frames go to battery voltage. We only ever listen, so there is no ACK or error flag.

use heapless::Vec;

/// Bus bit rate is 33 333 bit/s and the ADC runs ten times faster.
pub const SAMPLES_PER_BIT: u8 = 10;
/// Where in the bit to read it. Late, because the bus's edges are deliberately slow.
const SAMPLE_POINT: u8 = 6;

/// Bus voltage that reads as full scale: 3.3 V times the 100k/20k divider's 6.
const FULL_SCALE_MV: u32 = 19_800;
const ADC_MAX: u32 = 4095;

/// Hysteresis around the 2.1 V receiver threshold of single-wire CAN transceivers.
const DOMINANT_ABOVE: u16 = bus_mv_to_adc(2300);
const RECESSIVE_BELOW: u16 = bus_mv_to_adc(1900);

/// Recessive bits that mark the end of a frame: ACK delimiter, end of frame and intermission.
const IDLE_BITS: u8 = 11;

pub const fn bus_mv_to_adc(mv: u32) -> u16 {
    let adc = mv * ADC_MAX / FULL_SCALE_MV;
    if adc > ADC_MAX { ADC_MAX as u16 } else { adc as u16 }
}

pub const fn adc_to_bus_mv(adc: u16) -> u32 {
    adc as u32 * FULL_SCALE_MV / ADC_MAX
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub id: u32,
    pub extended: bool,
    pub data: Vec<u8, 8>,
}

impl Frame {
    /// Panics if `data` is longer than 8 bytes.
    pub fn new(id: u32, extended: bool, data: &[u8]) -> Self {
        Self { id, extended, data: Vec::from_slice(data).expect("CAN data is at most 8 bytes") }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Six equal bits in a row inside a frame.
    Stuffing,
    Crc,
}

/// Feed it every ADC sample; it returns a frame when one completes.
pub struct Receiver {
    dominant: bool,
    phase: u8,
    bits: BitDecoder,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    pub const fn new() -> Self {
        Self { dominant: false, phase: 0, bits: BitDecoder::new() }
    }

    #[inline(always)]
    pub fn push(&mut self, adc: u16) -> Option<Result<Frame, FrameError>> {
        let was_dominant = self.dominant;
        self.dominant = if was_dominant { adc > RECESSIVE_BELOW } else { adc >= DOMINANT_ABOVE };
        self.phase = if self.dominant && !was_dominant || self.phase == SAMPLES_PER_BIT - 1 {
            0 // a bit starts here: resynchronise on every recessive-to-dominant edge
        } else {
            self.phase + 1
        };
        if self.phase == SAMPLE_POINT { self.bits.push(!self.dominant) } else { None }
    }
}

/// Removes stuff bits and assembles frames from bus bits (`true` is recessive).
///
/// Sticks to 32-bit arithmetic: the Pico has a few hundred cycles per sample to spend here.
pub struct BitDecoder {
    in_frame: bool,
    last: bool,
    run: u8,
    /// Unstuffed bits so far.
    len: u8,
    crc: u16,
    /// The most recent bits.
    recent: u32,
    id: u32,
    extended: bool,
    remote: bool,
    /// Bits before the data, then data and CRC, once each is known.
    header: u8,
    end: u8,
    data: [u8; 8],
}

impl Default for BitDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl BitDecoder {
    pub const fn new() -> Self {
        Self {
            in_frame: false,
            last: false,
            run: 0,
            len: 0,
            crc: 0,
            recent: 0,
            id: 0,
            extended: false,
            remote: false,
            header: 19,
            end: u8::MAX,
            data: [0; 8],
        }
    }

    #[inline(always)]
    pub fn push(&mut self, bit: bool) -> Option<Result<Frame, FrameError>> {
        let run_before = self.run;
        let same = bit == self.last;
        self.run = if same { self.run.saturating_add(1) } else { 1 };
        self.last = bit;

        if !self.in_frame {
            if !bit && !same && run_before >= IDLE_BITS {
                *self = Self { in_frame: true, run: 1, ..Self::new() };
                self.accept(false);
            }
            return None;
        }
        if run_before == 5 {
            if same {
                self.in_frame = false;
                return Some(Err(FrameError::Stuffing));
            }
            return None; // stuff bit
        }
        self.accept(bit);
        if self.len < self.end {
            return None;
        }
        self.in_frame = false;
        // Running the CRC over the message and its own CRC leaves zero.
        Some(if self.crc == 0 {
            let bytes = (self.end - self.header - 15) / 8;
            Ok(Frame::new(self.id, self.extended, &self.data[..bytes as usize]))
        } else {
            Err(FrameError::Crc)
        })
    }

    #[inline(always)]
    fn accept(&mut self, bit: bool) {
        self.recent = self.recent << 1 | bit as u32;
        self.len += 1;
        self.crc = crc15(self.crc, bit);
        // SOF, 11 ID, RTR, IDE, r0, DLC; or SOF, 11 ID, SRR, IDE, 18 ID, RTR, r1, r0, DLC.
        match self.len {
            13 => (self.id, self.remote) = (self.recent >> 1 & 0x7FF, bit),
            14 if bit => (self.extended, self.header) = (true, 39),
            33 if self.extended => (self.id, self.remote) = (self.id << 18 | self.recent >> 1 & 0x3_FFFF, bit),
            n if n == self.header => {
                let bytes = if self.remote { 0 } else { (self.recent as u8 & 0xF).min(8) };
                self.end = self.header + bytes * 8 + 15;
            }
            n if n > self.header && n <= self.end - 15 && (n - self.header).is_multiple_of(8) => {
                self.data[((n - self.header) / 8 - 1) as usize] = self.recent as u8;
            }
            _ => {}
        }
    }
}

/// Lets each message through at most every `EVERY_MS`: the engine bus carries more than Bluetooth can.
pub struct Thinner([u32; 2048]);

impl Thinner {
    pub const EVERY_MS: u32 = 50;

    #[allow(clippy::new_without_default, reason = "too big for the stack, so only for statics")]
    pub const fn new() -> Self {
        Self([0; 2048])
    }

    #[inline(always)]
    pub fn pass(&mut self, id: u32, ms: u32) -> bool {
        if id >> 4 == 0x7E {
            return true; // replies to our requests: a long one is several frames in a row
        }
        let due = &mut self.0[(id & 0x7FF) as usize];
        let pass = ms >= *due;
        if pass {
            *due = ms + Self::EVERY_MS;
        }
        pass
    }
}

#[inline(always)]
const fn crc15(crc: u16, bit: bool) -> u16 {
    let shifted = crc << 1 & 0x7FFF;
    if (crc >> 14 & 1 == 1) != bit { shifted ^ 0x4599 } else { shifted }
}

/// A frame to transmit, first bit highest and `true` recessive, ending with the CRC delimiter: what
/// follows belongs to the other modules. Recessive padding comes first.
pub fn transmit_words(frame: &Frame) -> Vec<u32, 5> {
    let bits = encode(frame);
    let bits = &bits[..bits.len() - 9];
    let pad = bits.len().next_multiple_of(32) - bits.len();
    let mut words = Vec::new();
    for i in 0..(pad + bits.len()) / 32 {
        let bit = |n: usize| n < pad || bits[n - pad];
        let _ = words.push((0..32).fold(0, |w, n| w << 1 | bit(i * 32 + n) as u32));
    }
    words
}

/// The bits an acknowledged frame puts on the bus, for tests and the bench self-test.
pub fn encode(frame: &Frame) -> Vec<bool, 160> {
    let mut out = Vec::new();
    let (mut crc, mut last, mut run) = (0, true, 0);
    let mut put = |value: u32, count: u32, crc: &mut u16| {
        for i in (0..count).rev() {
            let bit = value >> i & 1 == 1;
            *crc = crc15(*crc, bit);
            run = if bit == last { run + 1 } else { 1 };
            last = bit;
            let _ = out.push(bit);
            if run == 5 {
                last = !bit;
                run = 1;
                let _ = out.push(last);
            }
        }
    };
    let dlc = frame.data.len() as u32;
    if frame.extended {
        put(frame.id >> 18, 12, &mut crc); // SOF is the leading zero
        put(0b11, 2, &mut crc); // SRR, IDE
        put(frame.id & 0x3_FFFF, 18, &mut crc);
        put(dlc, 7, &mut crc);
    } else {
        put(frame.id, 12, &mut crc);
        put(dlc, 7, &mut crc);
    }
    for &byte in &frame.data {
        put(byte as u32, 8, &mut crc);
    }
    let sum = crc as u32;
    put(sum, 15, &mut crc);
    // CRC delimiter, ACK from the other modules, ACK delimiter, end of frame.
    let _ = out.extend_from_slice(&[true, false, true, true, true, true, true, true, true, true]);
    out
}
