//! Questions for the engine computer, in standard OBD2 (SAE J1979), and what its answers mean.

use crate::car::hex;
use anyhow::{Result, bail, ensure};
use saab_core::request::Request;

/// Where the engine computer answers.
pub const REPLY_ID: u32 = 0x7E8;

/// PID, name, unit, and the value as `(a * 256 + b) * scale + offset`, or from `a` alone.
type Live = (u8, &'static str, &'static str, bool, f32, f32);
#[rustfmt::skip]
const LIVE: &[Live] = &[
    (0x04, "engine load",                 "%",      false, 100.0 / 255.0, 0.0),
    (0x05, "coolant temperature",         "°C",     false, 1.0,           -40.0),
    (0x06, "short term fuel trim",        "%",      false, 100.0 / 128.0, -100.0),
    (0x07, "long term fuel trim",         "%",      false, 100.0 / 128.0, -100.0),
    (0x0B, "intake pressure",             "kPa",    false, 1.0,           0.0),
    (0x0C, "engine speed",                "rpm",    true,  0.25,          0.0),
    (0x0D, "road speed",                  "km/h",   false, 1.0,           0.0),
    (0x0E, "ignition timing",             "° before top dead centre", false, 0.5, -64.0),
    (0x0F, "intake air temperature",      "°C",     false, 1.0,           -40.0),
    (0x10, "air flow",                    "g/s",    true,  0.01,          0.0),
    (0x11, "throttle",                    "%",      false, 100.0 / 255.0, 0.0),
    (0x1F, "time since start",            "s",      true,  1.0,           0.0),
    (0x2F, "fuel level",                  "%",      false, 100.0 / 255.0, 0.0),
    (0x33, "outside air pressure",        "kPa",    false, 1.0,           0.0),
    (0x34, "lambda",                      "",       true,  1.0 / 32768.0, 0.0),
    (0x3C, "catalyst temperature",        "°C",     true,  0.1,           -40.0),
    (0x42, "engine computer voltage",     "V",      true,  0.001,         0.0),
    (0x44, "requested lambda",            "",       true,  1.0 / 32768.0, 0.0),
    (0x49, "accelerator pedal",           "%",      false, 100.0 / 255.0, 0.0),
    (0x5C, "oil temperature",             "°C",     false, 1.0,           -40.0),
];

/// Which values the car has: one PID for each block of 32.
const SUPPORTED: [(u8, &str); 3] = [(0x00, "supported 01-20"), (0x20, "supported 21-40"), (0x40, "supported 41-60")];

pub fn parse(what: &str) -> Result<Request> {
    let what = what.trim().to_lowercase();
    let live = LIVE.iter().map(|l| (l.0, l.1)).chain(SUPPORTED);
    Ok(match what.as_str() {
        "codes" => Request::Codes,
        "pending codes" => Request::PendingCodes,
        name => match live.clone().find(|(_, n)| *n == name) {
            Some((pid, _)) => Request::Live(pid),
            None => bail!(
                "unknown question {what:?}. Known: codes, pending codes, {}",
                live.map(|(_, n)| n).collect::<Vec<_>>().join(", ")
            ),
        },
    })
}

/// The meaning of a complete answer.
pub fn explain(request: Request, answer: &[u8]) -> Result<String> {
    if let [0x7F, _, reason, ..] = answer {
        bail!("the engine computer declined (reason {reason:02X})");
    }
    match (request, answer) {
        (Request::Live(pid), [0x41, p, value @ ..]) if *p == pid => {
            if SUPPORTED.iter().any(|(s, _)| *s == pid) {
                ensure!(value.len() >= 4, "short answer: {}", hex(answer));
                let has = |n: u8| value[n as usize / 8] >> (7 - n % 8) & 1 == 1;
                let names = (0..32).filter(|n| has(*n)).map(|n| {
                    let pid = pid + n + 1;
                    LIVE.iter().find(|l| l.0 == pid).map_or(format!("{pid:02X}"), |l| l.1.into())
                });
                return Ok(names.collect::<Vec<_>>().join(", "));
            }
            let Some((_, name, unit, wide, scale, offset)) = LIVE.iter().find(|l| l.0 == pid) else {
                return Ok(hex(value));
            };
            ensure!(value.len() > *wide as usize, "short answer: {}", hex(answer));
            let raw = if *wide { value[0] as f32 * 256.0 + value[1] as f32 } else { value[0] as f32 };
            Ok(format!("{name}: {:.2} {unit}", raw * scale + offset).trim_end().into())
        }
        (Request::Codes, [0x43, count, codes @ ..]) | (Request::PendingCodes, [0x47, count, codes @ ..]) => {
            let codes: Vec<_> = codes.as_chunks().0.iter().take(*count as usize).map(|c| trouble_code(*c)).collect();
            Ok(if codes.is_empty() { "no trouble codes".into() } else { codes.join(", ") })
        }
        _ => bail!("unexpected answer: {}", hex(answer)),
    }
}

fn trouble_code([a, b]: [u8; 2]) -> String {
    format!("{}{:X}{:X}{b:02X}", ['P', 'C', 'B', 'U'][a as usize >> 6], a >> 4 & 3, a & 15)
}

pub enum Step {
    Wait,
    /// Send `Request::Continue`, or the rest will not come.
    Continue,
    Done(Vec<u8>),
}

/// Joins the frames of one answer (ISO 15765-2).
#[derive(Default)]
pub struct Answer {
    length: usize,
    bytes: Vec<u8>,
    next: u8,
}

impl Answer {
    pub fn push(&mut self, frame: &[u8]) -> Result<Step> {
        match *frame {
            [n @ 1..=7, ref rest @ ..] if rest.len() >= n as usize => {
                // "Wait, still working on it" is not the answer.
                Ok(if matches!(rest, [0x7F, _, 0x78, ..]) { Step::Wait } else { Step::Done(rest[..n as usize].into()) })
            }
            [a @ 0x10..=0x1F, b, ref rest @ ..] => {
                *self = Self { length: (a as usize & 15) << 8 | b as usize, bytes: rest.into(), next: 1 };
                Ok(Step::Continue)
            }
            [a @ 0x20..=0x2F, ref rest @ ..] if self.length > 0 => {
                ensure!(a & 15 == self.next, "part of the answer was lost");
                self.next = (self.next + 1) & 15;
                self.bytes.extend(rest);
                Ok(if self.bytes.len() >= self.length {
                    self.bytes.truncate(self.length);
                    Step::Done(std::mem::take(&mut self.bytes))
                } else {
                    Step::Wait
                })
            }
            _ => Ok(Step::Wait),
        }
    }
}
