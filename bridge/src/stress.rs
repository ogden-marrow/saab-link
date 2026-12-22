//! Section 2 of docs/TESTPLAN.md: everything that can be proven on the Pico without a car.

use crate::image::{Image, sign, signing_key};
use crate::link::Link;
use anyhow::{Result, ensure};
use btleplug::platform::Adapter;
use futures::StreamExt;
use saab_core::request::{Guard, Refusal, Request, SPEED_CONFIRMED};
use saab_core::update::{Command, SelfTest};
use saab_core::wire::{Bus, Packet, Status};
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout_at};

const PATIENCE: Duration = Duration::from_secs(30);

/// Full-rate bus traffic for `seconds`. Every frame carries a counter, so losses cannot hide.
pub async fn traffic(link: &Link, seconds: u64) -> Result<String> {
    let mut packets = Box::pin(link.packets().await?);
    link.command(Command::SelfTest(SelfTest::Traffic)).await?;
    let end = Instant::now() + Duration::from_secs(seconds);
    let (mut frames, mut missing, mut wrong, mut lost_packets) = (0u32, 0u32, 0u32, 0u32);
    let (mut next_count, mut next_seq): (Option<u32>, Option<u8>) = (None, None);
    let (mut first, mut last): (Option<Status>, Option<Status>) = (None, None);
    while let Ok(Some(packet)) = timeout_at(end, packets.next()).await {
        match packet {
            Packet::Status(s) => {
                first.get_or_insert(s.clone());
                last = Some(s);
            }
            Packet::Frames { seq, frames: batch } => {
                lost_packets += next_seq.map_or(0, |n| seq.wrapping_sub(n) as u32);
                next_seq = Some(seq.wrapping_add(1));
                for s in batch {
                    let word = |i: usize| s.frame.data.get(i..i + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()));
                    match (word(0), word(4)) {
                        (Some(n), Some(check)) if n == !check && s.bus == Bus::Engine => {} // thinned out on purpose
                        (Some(n), Some(check)) if n == !check => {
                            missing += next_count.map_or(0, |want| n.wrapping_sub(want));
                            next_count = Some(n.wrapping_add(1));
                            frames += 1;
                        }
                        _ => wrong += 1,
                    }
                }
            }
        }
    }
    link.command(Command::SelfTest(SelfTest::Off)).await?;
    let (first, last) = (first.unwrap_or_default(), last.unwrap_or_default());
    let engine = (last.engine_frames - first.engine_frames, last.engine_errors - first.engine_errors);
    let report = format!(
        "{frames} frames in {seconds} s ({} per second): {missing} missing, {wrong} wrong, {lost_packets} packets lost, \
         {} corrupted on the bus, {} dropped, {} decoder overruns, bus {} to {} mV; engine bus {} good, {} corrupted",
        frames as u64 / seconds,
        last.errors - first.errors,
        last.dropped - first.dropped,
        last.overruns - first.overruns,
        last.bus_min_mv,
        last.bus_max_mv,
        engine.0,
        engine.1,
    );
    ensure!(frames as u64 > 200 * seconds, "too slow: {report}");
    ensure!(engine.0 as u64 > 3000 * seconds && engine.1 == 0, "engine bus: {report}");
    ensure!(missing + wrong + lost_packets + last.errors - first.errors == 0, "{report}");
    Ok(report)
}

/// Requests to the engine computer, sent and heard inside the Pico, and every reason to refuse one.
pub async fn sending(link: &Link) -> Result<String> {
    let mut packets = Box::pin(link.packets().await?);
    let settle = Duration::from_millis(400);
    let refused = async |want: Refusal| {
        let said = link.ask(Request::Live(0x0C)).await.err().map(|e| e.to_string()).unwrap_or_default();
        ensure!(said.contains(want.reason()), "expected {want:?}, got {said:?}");
        anyhow::Ok(())
    };

    link.command(Command::SelfTest(SelfTest::Parked)).await?;
    sleep(settle).await;
    let requests: Vec<_> = (0..50)
        .map(|pid| Request::Live(pid * 5))
        .chain([Request::Codes, Request::PendingCodes, Request::Continue])
        .collect();
    for request in &requests {
        link.ask(*request).await?;
        sleep(Duration::from_millis(Guard::APART_MS as u64)).await;
    }
    let mut heard = vec![];
    let end = Instant::now() + settle;
    while let Ok(Some(packet)) = timeout_at(end, packets.next()).await {
        if let Packet::Frames { frames, .. } = packet {
            heard.extend(frames.into_iter().filter(|f| f.bus == Bus::Engine).map(|f| f.frame));
        }
    }
    let sent: Vec<_> = requests.iter().map(|r| r.frame()).collect();
    ensure!(heard == sent, "sent {} requests but heard {}: {heard:?}", sent.len(), heard.len());

    link.command(Command::SelfTest(SelfTest::Moving)).await?;
    sleep(settle).await;
    refused(Refusal::NotParked).await?;
    link.command(Command::SelfTest(SelfTest::Deaf)).await?;
    sleep(settle).await;
    refused(Refusal::NoEcho).await?;
    link.command(Command::SelfTest(SelfTest::Off)).await?;
    sleep(settle).await;
    refused(if SPEED_CONFIRMED { Refusal::NotParked } else { Refusal::Locked }).await?;
    Ok(format!("{} requests sent and heard intact; refused when moving, unheard and not in a test", sent.len()))
}

pub async fn reconnects(adapter: &Adapter, mut link: Link, times: u32) -> Result<(Link, String)> {
    let start = Instant::now();
    for _ in 0..times {
        link.disconnect().await;
        link = Link::connect(adapter, PATIENCE).await?;
        link.build().await?;
    }
    Ok((link, format!("{times} reconnects, {:.1} s each", start.elapsed().as_secs_f32() / times as f32)))
}

/// An image with a signature that is not ours must be refused and change nothing.
pub async fn forged_update(link: &Link) -> Result<String> {
    let before = link.build().await?;
    let image = vec![0xA5; 9000];
    link.send(&image, image.len(), |_| {}).await?;
    let mut signature = sign(&signing_key()?, &image);
    signature[10] ^= 1;
    ensure!(link.command(Command::Commit { signature }).await.is_err(), "the Pico ACCEPTED a forged update");
    let after = link.build().await?;
    ensure!(after.version == before.version && !after.trial, "the forged update changed something");
    Ok("rejected, still running the same build".into())
}

/// Drop the connection half way, resume, install, and check the new build is kept.
pub async fn interrupted_update(adapter: &Adapter, link: Link, image: &Image) -> Result<(Link, String)> {
    let half = image.bytes.len() / 2;
    let start = Instant::now();
    link.send(&image.bytes, half, |_| {}).await?;
    link.disconnect().await;
    sleep(Duration::from_secs(1)).await;
    let link = Link::connect(adapter, PATIENCE).await?;
    let resumed = link.build().await?.received as usize;
    ensure!(resumed >= half, "the transfer restarted from {resumed} instead of {half}");
    let (link, build) = link.update(adapter, &image.bytes, &signing_key()?, |_| {}).await?;
    Ok((
        link,
        format!("resumed at {resumed} bytes, now running {} after {} s", build.version, start.elapsed().as_secs()),
    ))
}

/// Install a build and never confirm it: the old one must come back by itself.
pub async fn rollback(adapter: &Adapter, link: Link, image: &Image) -> Result<(Link, String)> {
    let old = link.build().await?.version;
    link.send(&image.bytes, image.bytes.len(), |_| {}).await?;
    link.command(Command::Commit { signature: sign(&signing_key()?, &image.bytes) }).await?;
    link.disconnect().await;
    let link = Link::connect(adapter, Duration::from_secs(90)).await?;
    let trial = link.build().await?;
    ensure!(trial.trial && trial.version != old, "the new build is not on trial: {trial:?}");
    while link.is_connected().await {
        sleep(Duration::from_secs(2)).await;
    }
    let link = Link::connect(adapter, Duration::from_secs(90)).await?;
    let now = link.build().await?;
    ensure!(!now.trial && now.version == old, "expected {old}, found {now:?}");
    Ok((link, format!("{} was never confirmed, so {old} came back", trial.version)))
}
