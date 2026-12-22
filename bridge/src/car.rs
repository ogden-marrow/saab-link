//! What the bus traffic means, and what has changed.
//!
//! Message meanings come from <https://github.com/jbsanderson92/openLAN93ng>, which documents
//! 2003-2006 cars. This car is a 2008, so treat a meaning as a lead until it is seen to match.

use saab_core::wire::{Bus, Stamped, Status};
use serde::Deserialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;

/// About ten minutes of a busy bus.
const HISTORY: usize = 200_000;
const EVENTS: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub name: &'static str,
    pub value: String,
    /// Changes all the time while driving, so a change is not news.
    pub gauge: bool,
}

/// Everything known about a message. Empty when it is unknown or too short.
pub fn decode(id: u32, d: &[u8]) -> Vec<Reading> {
    let state = |name, value: &str| Reading { name, value: value.into(), gauge: false };
    let gauge = |name, value| Reading { name, value, gauge: true };
    let flag = |name, on: bool, yes, no| state(name, if on { yes } else { no });
    let fault = |name, on| flag(name, on, "FAULT", "ok");
    let be = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
    let lock = |bits: u8| ["unlocked", "locked", "state 2", "state 3"][bits as usize & 3];
    match (id, d.len()) {
        (0x060, 3..) => {
            let ignition = match (d[0], d[1]) {
                (0x00, 0x00) => "off".into(),
                (0x40, 0x00) => "key in".into(),
                (_, 0x20) => "accessory".into(),
                (_, 0x60 | 0xA0) => "on".into(),
                (_, 0xE0) => "cranking".into(),
                (a, b) => format!("unknown ({a:02X} {b:02X})"),
            };
            vec![state("ignition", &ignition), gauge("battery", format!("{:.1} V", d[2] as f32 / 10.0 + 3.0))]
        }
        (0x091, 2..) => vec![
            flag("brake pedal", d[1] & 0x80 != 0, "pressed", "released"),
            flag("cruise control", d[1] & 0x20 != 0, "on", "off"),
        ],
        (0x300, 2..) => vec![
            flag("headlights", d[1] & 0x10 != 0, "on", "off"),
            state("dimmer button", ["none", "up", "down", "both"][d[1] as usize & 3]),
        ],
        (0x370, 1..) => vec![
            flag("front fog lights", d[0] & 0x40 != 0, "on", "off"),
            flag("reverse gear", d[0] & 1 != 0, "engaged", "off"),
        ],
        (0x380, 2..) => vec![flag("rear fog lights", d[1] & 0x20 != 0, "on", "off")],
        (0x400, 1..) => vec![flag("air conditioning", d[0] & 0x08 != 0, "on", "off")],
        (0x460, 1..) => vec![flag("night panel", d[0] & 0x40 != 0, "on", "off")],
        (0x108, 7..) => vec![
            flag("engine", be(2) / 4 > 400, "running", "stopped"),
            gauge("engine speed", format!("{} rpm", be(2) / 4)),
            gauge("road speed", format!("{:.1} km/h", be(4) as f32 / 10.0)),
            // A throttle blip took this from 46 to 102, then 28 on the overrun, like absolute pressure in kPa.
            gauge("intake pressure", format!("{} kPa", d[6])),
        ],
        (0x170, 2..) => vec![gauge("coolant temperature", format!("{} °C", d[1] as i32 - 40))],
        (0x520, 6..) => vec![gauge("clock", format!("{:02}:{:02}:{:02}", d[3] & 31, d[4] & 63, d[5] & 63))],
        (0x320, 6..) => {
            vec![state("driver lock state", lock(d[0])), fault("driver door module", d[5] & 0x40 != 0)]
        }
        (0x330, 2..) => {
            vec![state("passenger lock state", lock(d[1] >> 4)), fault("passenger door module", d[0] & 0x02 != 0)]
        }
        (0x340, 3..) => {
            vec![state("rear left lock state", lock(d[0])), fault("rear left door module", d[2] & 0x20 != 0)]
        }
        (0x350, 3..) => {
            vec![state("rear right lock state", lock(d[0])), fault("rear right door module", d[2] & 0x20 != 0)]
        }
        (0x440, 3..) => {
            let text = if d[..3] == [0, 0, 0] { "none".into() } else { format!("active: {}", hex(&d[..3])) };
            vec![state("body fault alerts", &text)]
        }
        (0x445, 2..) => vec![gauge("outside temperature", format!("{:.1} °C", d[1] as f32 / 2.0 - 40.0))],
        (0x481, 1..) => vec![state("alarm or body sensor status", &hex(&d[..1]))],
        (0x490, 1..) => ["driver door", "passenger door", "rear left door", "rear right door", "trunk", "hood"]
            .iter()
            .enumerate()
            .map(|(bit, name)| flag(*name, d[0] >> bit & 1 != 0, "open", "closed"))
            .collect(),
        (0x570..=0x582, 1..) => match module_health_name(id) {
            Some(name) if d[0] >> 5 == 1 => vec![state(name, "ok")],
            Some(name) => vec![state(name, &format!("reports state {}", d[0] >> 5))],
            None => vec![],
        },
        _ => vec![],
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub topic: String,
    /// Seen on this car.
    pub heard: bool,
    /// What is still open about it on this car.
    #[serde(default)]
    pub note: String,
    /// Readings this car has been seen to match, and how. The rest come from 2003-2006 documentation.
    #[serde(default)]
    pub confirmed: BTreeMap<String, String>,
}

/// The message database, `ibus.toml`.
pub static DATABASE: LazyLock<BTreeMap<u32, Entry>> = LazyLock::new(|| {
    let entries: BTreeMap<String, Entry> = toml::from_str(include_str!("ibus.toml")).expect("ibus.toml is valid");
    entries.into_iter().map(|(id, e)| (u32::from_str_radix(&id, 16).expect("IDs are hex"), e)).collect()
});

pub fn confirmed(name: &str) -> bool {
    DATABASE.values().any(|e| e.confirmed.contains_key(name))
}

pub fn topic(id: u32) -> &'static str {
    DATABASE.get(&id).map_or("", |e| &e.topic)
}

fn module_health_name(id: u32) -> Option<&'static str> {
    Some(match id {
        0x570 => "steering column module health",
        0x571 => "body control module health",
        0x573 => "driver door module health",
        0x574 => "driver seat module health",
        0x575 => "climate control health",
        0x576 => "instrument cluster health",
        0x577 => "parking assist health",
        0x578 => "passenger door module health",
        0x57A => "rear electrical center health",
        0x57B => "rear left door module health",
        0x57C => "rear right door module health",
        0x57D => "airbag module health",
        0x57F => "sunroof module health",
        0x580 => "tire pressure module health",
        0x582 => "underhood electrical center health",
        _ => return None,
    })
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug)]
pub struct Message {
    pub count: u32,
    pub first_ms: u32,
    pub last_ms: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub ms: u32,
    pub name: &'static str,
    pub from: String,
    pub to: String,
}

/// A message that did something in the period asked about that it was not already doing before.
#[derive(Clone, Debug)]
pub struct Change {
    pub id: u32,
    pub first_ms: u32,
    /// The newly active bits of each byte.
    pub bits: Vec<u8>,
    pub before: Option<Vec<u8>>,
    /// Each new value and when it appeared, up to 20.
    pub values: Vec<(u32, Vec<u8>)>,
}

#[derive(Default)]
pub struct Car {
    history: VecDeque<Stamped>,
    messages: BTreeMap<u32, Message>,
    events: VecDeque<Event>,
}

impl Car {
    pub fn observe(&mut self, s: Stamped) {
        if self.now_ms() > s.ms {
            *self = Self::default(); // the Pico restarted, so its clock did too
        }
        let (id, data) = (s.frame.id, s.frame.data.as_slice());
        match self.messages.get_mut(&id) {
            None => {
                let first = Message { count: 1, first_ms: s.ms, last_ms: s.ms, data: data.to_vec() };
                self.messages.insert(id, first);
            }
            Some(m) => {
                if m.data != data {
                    // The message map covers the body bus only.
                    for (old, new) in
                        decode(id, &m.data).into_iter().zip(decode(id, data)).filter(|_| s.bus == Bus::Body)
                    {
                        if !new.gauge && old.value != new.value {
                            push(
                                &mut self.events,
                                EVENTS,
                                Event { ms: s.ms, name: new.name, from: old.value, to: new.value },
                            );
                        }
                    }
                    m.data = data.to_vec();
                }
                m.count += 1;
                m.last_ms = s.ms;
            }
        }
        push(&mut self.history, HISTORY, s);
    }

    /// When the last message arrived, on the Pico's clock.
    pub fn now_ms(&self) -> u32 {
        self.history.back().map_or(0, |s| s.ms)
    }

    pub fn messages(&self) -> impl Iterator<Item = (u32, &Message)> {
        self.messages.iter().map(|(&id, m)| (id, m))
    }

    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.events.iter()
    }

    pub fn readings(&self) -> Vec<Reading> {
        self.messages().flat_map(|(id, m)| decode(id, &m.data)).collect()
    }

    /// What happened in the last `window_ms`, leaving out bits that were already changing in the
    /// same length of time before it. Earliest first.
    /// `now` is on the Pico's clock, because a sleeping bus sends nothing to tell the time by.
    pub fn changes(&self, now: u32, window_ms: u32) -> Vec<Change> {
        let start = now.saturating_sub(window_ms);
        let baseline = start.saturating_sub(window_ms);
        #[derive(Default)]
        struct Track {
            last: Option<Vec<u8>>,
            busy: Vec<u8>,
            change: Option<Change>,
        }
        let mut tracks: BTreeMap<u32, Track> = BTreeMap::new();
        for s in &self.history {
            let (t, data) = (tracks.entry(s.frame.id).or_default(), s.frame.data.as_slice());
            if t.last.as_deref() == Some(data) {
                continue;
            }
            t.busy.resize(t.busy.len().max(data.len()), 0);
            let flipped = |i: usize| t.last.as_ref().and_then(|l| l.get(i)).map_or(0xFF, |old| old ^ data[i]);
            if s.ms < start {
                if s.ms >= baseline && t.last.is_some() {
                    (0..data.len()).for_each(|i| t.busy[i] |= flipped(i));
                }
            } else {
                let bits: Vec<u8> = (0..data.len()).map(|i| flipped(i) & !t.busy[i]).collect();
                if t.last.is_none() || bits.iter().any(|&b| b != 0) {
                    let c = t.change.get_or_insert_with(|| Change {
                        id: s.frame.id,
                        first_ms: s.ms,
                        bits: vec![0; data.len()],
                        before: t.last.clone(),
                        values: vec![],
                    });
                    c.bits.resize(c.bits.len().max(bits.len()), 0);
                    c.bits.iter_mut().zip(&bits).for_each(|(all, b)| *all |= b);
                    if c.values.len() < 20 {
                        c.values.push((s.ms, data.to_vec()));
                    }
                }
            }
            t.last = Some(data.to_vec());
        }
        let mut out: Vec<_> = tracks.into_values().filter_map(|t| t.change).collect();
        out.sort_by_key(|c| c.first_ms);
        out
    }
}

fn push<T>(queue: &mut VecDeque<T>, limit: usize, item: T) {
    if queue.len() == limit {
        queue.pop_front();
    }
    queue.push_back(item);
}

/// A plain-language reading of the link, from two status reports a second or more apart.
pub fn diagnose(before: &Status, now: &Status) -> String {
    let (frames, errors) = (now.frames.wrapping_sub(before.frames), now.errors.wrapping_sub(before.errors));
    let mut text = if frames > 0 && frames >= errors {
        format!("Receiving the car: {frames} messages, {errors} corrupted since the previous report.")
    } else if frames + errors > 0 {
        format!(
            "Signal present but mostly corrupted ({errors} of {}). Check the ground wire and resistors.",
            frames + errors
        )
    } else if now.bus_min_mv > 9000 {
        "Steady battery voltage and no data. The bus wire is probably in OBD pin 16 instead of pin 1.".into()
    } else if now.bus_min_mv > 1000 {
        "The Pico's input is floating: the two 10k resistors to ground are not connected.".into()
    } else if now.bus_max_mv > 2300 {
        "The bus is active but nothing decodes. It may not be the body bus: check it is OBD pin 1.".into()
    } else if now.bus_max_mv > 500 {
        "Something is there but too weak to read. Check for swapped resistors or a loose ground.".into()
    } else {
        "The bus is at 0 V: the car is asleep, or the wire is not in OBD pin 1. Try switching the ignition on.".into()
    };
    if now.overruns > before.overruns {
        text += " The Pico's decoder fell behind, so some messages may be missing.";
    }
    if now.dropped > before.dropped {
        text += " Bluetooth could not keep up, so some messages were dropped.";
    }
    text
}
