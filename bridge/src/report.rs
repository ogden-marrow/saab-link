//! Turns recordings into one self-contained page, `report.html` with the data written into it.

use crate::car::{Car, DATABASE, decode, hex};
use anyhow::{Context, Result, ensure};
use saab_core::can::Frame;
use saab_core::wire::{Bus, Stamped};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// A message that changes more often than this is shown once a second.
const MAX_CHANGES: usize = 1500;

#[derive(Default)]
struct Message {
    count: u32,
    first: u32,
    last: u32,
    values: BTreeSet<Vec<u8>>,
    changes: Vec<(u32, Vec<u8>)>,
}

#[derive(Default)]
struct Track {
    id: u32,
    gauge: bool,
    /// Each new value and when it appeared.
    changes: Vec<(u32, String)>,
}

/// `log` is one or more recordings in candump format, oldest first.
pub fn page(log: &str) -> Result<String> {
    let mut car = Car::default();
    let mut messages: BTreeMap<u32, Message> = BTreeMap::new();
    let mut tracks: BTreeMap<&str, Track> = BTreeMap::new();
    let (mut start, mut ms, mut total) = (None, 0, 0);
    for line in log.lines() {
        let (time, bus, id, data) = parse(line).with_context(|| format!("not a recorded message: {line}"))?;
        if bus != "ibus" {
            continue; // the message map covers the body bus only
        }
        let start = *start.get_or_insert(time);
        ensure!(time >= start + ms as f64 / 1000.0 - 1.0, "recordings are out of order at {line}");
        ms = ms.max(((time - start) * 1000.0) as u32);
        total += 1;
        let m = messages.entry(id).or_insert_with(|| Message { first: ms, ..Default::default() });
        (m.count, m.last) = (m.count + 1, ms);
        if m.changes.last().is_none_or(|(_, last)| *last != data) {
            for r in decode(id, &data) {
                let t = tracks.entry(r.name).or_insert_with(|| Track { id, gauge: r.gauge, changes: vec![] });
                if t.changes.last().is_none_or(|(_, last)| *last != r.value) {
                    t.changes.push((ms, r.value));
                }
            }
            m.values.insert(data.clone());
            m.changes.push((ms, data.clone()));
        }
        car.observe(Stamped { ms, bus: Bus::Body, frame: Frame::new(id, false, &data) });
    }
    let start = start.context("no messages in the recordings")?;

    let how = |id: u32, name: &str| DATABASE.get(&id).and_then(|e| e.confirmed.get(name));
    let data = json!({
        "start": start,
        "length": ms,
        "total": total,
        "readings": tracks.iter().map(|(name, t)| json!({
            "name": name, "id": format!("{:03X}", t.id), "gauge": t.gauge, "how": how(t.id, name), "changes": t.changes,
        })).collect::<Vec<_>>(),
        "events": car.events().map(|e| json!([e.ms, e.name, e.from, e.to])).collect::<Vec<_>>(),
        "messages": messages.iter().map(|(id, m)| message(*id, m)).collect::<Vec<_>>(),
        "silent": DATABASE.iter().filter(|(id, e)| !e.heard && !messages.contains_key(id))
            .map(|(id, e)| json!([format!("{id:03X}"), e.topic])).collect::<Vec<_>>(),
    });
    // "</" would end the script the data sits in.
    Ok(include_str!("report.html").replace("/*DATA*/", &data.to_string().replace("</", "<\\/")))
}

fn message(id: u32, m: &Message) -> Value {
    let mut shown = m.changes.clone();
    if shown.len() > MAX_CHANGES {
        shown.dedup_by_key(|(ms, _)| *ms / 1000);
    }
    let entry = DATABASE.get(&id);
    json!({
        "id": format!("{id:03X}"),
        "topic": entry.map_or("", |e| &e.topic),
        "note": entry.map_or("", |e| &e.note),
        "confirmed": entry.is_some_and(|e| !e.confirmed.is_empty()),
        "count": m.count,
        "first": m.first,
        "last": m.last,
        "values": m.values.len(),
        "changed": m.changes.len() - 1,
        "shown": shown.iter().map(|(ms, d)| json!([ms, hex(d)])).collect::<Vec<_>>(),
        // Which bits were ever both 0 and 1, from every message and not only the ones shown.
        "bits": moved(&m.values),
    })
}

fn moved(values: &BTreeSet<Vec<u8>>) -> Vec<u8> {
    let longest = values.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest)
        .map(|i| {
            let (ones, zeros) =
                values.iter().filter_map(|v| v.get(i)).fold((0, 0), |(ones, zeros), b| (ones | b, zeros | !b));
            ones & zeros
        })
        .collect()
}

/// `(1797897763.878) ibus 320#10000000002000`
fn parse(line: &str) -> Option<(f64, &str, u32, Vec<u8>)> {
    let mut words = line.split(' ');
    let time = words.next()?.strip_prefix('(')?.strip_suffix(')')?.parse().ok()?;
    let bus = words.next()?;
    let (id, data) = words.next()?.split_once('#')?;
    let data = data
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    (data.len() <= 8).then_some((time, bus, u32::from_str_radix(id, 16).ok()?, data))
}
