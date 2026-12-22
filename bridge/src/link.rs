//! The Bluetooth connection to the Pico.

use crate::obd::{Answer, REPLY_ID, Step};
use anyhow::{Context, Result, bail, ensure};
use btleplug::api::{Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use ed25519_dalek::SigningKey;
use futures::{Stream, StreamExt};
use saab_core::request::{Guard, Refusal, Request};
use saab_core::update::{CHUNK_UUID, COMMAND_UUID, Command, INFO_UUID, Info, chunk_at};
use saab_core::wire::{Bus, Packet, SERVICE_UUID, STREAM_UUID, Stamped};
use sha2::{Digest, Sha512};
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use uuid::Uuid;

/// Chunks sent between checks of how much has arrived.
const WINDOW: usize = 8;

pub struct Link {
    pico: Peripheral,
    info: Characteristic,
    command: Characteristic,
    chunk: Characteristic,
    stream: Characteristic,
}

/// `Info` without the borrow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub trial: bool,
    pub received: u32,
    pub version: String,
}

pub async fn adapter() -> Result<Adapter> {
    Manager::new().await?.adapters().await?.into_iter().next().context("this computer has no Bluetooth adapter")
}

/// BlueZ passes on the Pico's error code only as text.
fn refusal(e: &anyhow::Error) -> Option<Refusal> {
    let text = format!("{e:#}");
    let (_, code) = text.split_once("ATT error: 0x")?;
    Refusal::from_code(u8::from_str_radix(code.get(..2)?, 16).ok()?)
}

impl Link {
    pub async fn connect(adapter: &Adapter, patience: Duration) -> Result<Self> {
        let deadline = Instant::now() + patience;
        loop {
            match Self::try_connect(adapter, deadline).await {
                Ok(link) => return Ok(link),
                Err(e) if Instant::now() >= deadline => return Err(e),
                Err(e) => {
                    eprintln!("retrying: {e:#}");
                    sleep(Duration::from_millis(300)).await
                }
            }
        }
    }

    async fn try_connect(adapter: &Adapter, deadline: Instant) -> Result<Self> {
        let service = Uuid::parse_str(SERVICE_UUID)?;
        // No service filter: BlueZ 5.87 crashes when a filtered scan is followed by a connection.
        adapter.start_scan(ScanFilter::default()).await?;
        let found = async {
            loop {
                for p in adapter.peripherals().await? {
                    if let Some(props) = p.properties().await?
                        && props.services.contains(&service)
                        && (props.rssi.is_some() || p.is_connected().await?)
                    {
                        return anyhow::Ok(p);
                    }
                }
                ensure!(Instant::now() < deadline, "the Pico is not advertising. Is it powered and nearby?");
                sleep(Duration::from_millis(100)).await;
            }
        }
        .await;
        let pico = match found {
            Ok(pico) => pico,
            Err(e) => {
                adapter.stop_scan().await.ok();
                return Err(e);
            }
        };
        let link = Self::open(pico.clone()).await;
        adapter.stop_scan().await.ok();
        if link.is_err() {
            pico.disconnect().await.ok(); // or the next attempt finds this one still in progress
        }
        link
    }

    async fn open(pico: Peripheral) -> Result<Self> {
        timeout(Duration::from_secs(10), pico.connect()).await.context("connecting took too long")??;
        timeout(Duration::from_secs(10), pico.discover_services()).await.context("discovery took too long")??;
        let find = |uuid: &str| {
            let uuid = Uuid::parse_str(uuid)?;
            pico.characteristics().into_iter().find(|c| c.uuid == uuid).context("the Pico runs unexpected firmware")
        };
        let (info, command, chunk, stream) =
            (find(INFO_UUID)?, find(COMMAND_UUID)?, find(CHUNK_UUID)?, find(STREAM_UUID)?);
        Ok(Self { pico, info, command, chunk, stream })
    }

    pub async fn build(&self) -> Result<Build> {
        let bytes = timeout(Duration::from_secs(5), self.pico.read(&self.info))
            .await
            .context("the Pico stopped answering")??;
        let info = Info::parse(&bytes).context("unreadable reply")?;
        Ok(Build { trial: info.trial, received: info.received, version: info.version.into() })
    }

    pub async fn command(&self, command: Command) -> Result<()> {
        let bytes = command.to_bytes();
        let write = self.pico.write(&self.command, &bytes, WriteType::WithResponse);
        timeout(Duration::from_secs(10), write).await.context("the Pico stopped answering")??;
        Ok(())
    }

    /// Put one request on the engine bus. The Pico decides whether that is allowed.
    pub async fn ask(&self, request: Request) -> Result<()> {
        self.command(Command::Ask(request)).await.map_err(|e| match refusal(&e) {
            Some(r) => anyhow::anyhow!("not sent: {}", r.reason()),
            None => e,
        })
    }

    /// Send a request and wait for the whole answer. Every packet that arrives meanwhile goes to `seen`.
    pub async fn question(
        &self,
        packets: &mut (impl Stream<Item = Packet> + Unpin),
        request: Request,
        mut seen: impl FnMut(Packet) -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.ask(request).await?;
        let mut answer = Answer::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let packet = timeout_at(deadline, packets.next()).await.context("the engine computer did not answer")?;
            let packet = packet.context("the Pico disconnected")?;
            let mut replies = vec![];
            if let Packet::Frames { frames, .. } = &packet {
                let reply = |f: &&Stamped| f.bus == Bus::Engine && f.frame.id == REPLY_ID;
                replies.extend(frames.iter().filter(reply).map(|f| f.frame.data.clone()));
            }
            seen(packet)?;
            for reply in replies {
                match answer.push(&reply)? {
                    Step::Wait => {}
                    Step::Continue => {
                        sleep(Duration::from_millis(Guard::APART_MS as u64)).await;
                        self.ask(Request::Continue).await?;
                    }
                    Step::Done(bytes) => return Ok(bytes),
                }
            }
        }
    }

    pub async fn packets(&self) -> Result<impl Stream<Item = Packet> + Send + use<>> {
        let uuid = self.stream.uuid;
        let notifications = self.pico.notifications().await?;
        self.pico.subscribe(&self.stream).await?;
        Ok(notifications.filter_map(move |n| async move { (n.uuid == uuid).then(|| Packet::parse(&n.value))? }))
    }

    pub async fn is_connected(&self) -> bool {
        self.pico.is_connected().await.unwrap_or(false)
    }

    pub async fn disconnect(&self) {
        self.pico.disconnect().await.ok();
    }

    /// Send the image, carrying on from whatever the Pico already has. `stop_at` leaves it unfinished.
    pub async fn send(&self, image: &[u8], stop_at: usize, mut progress: impl FnMut(usize)) -> Result<()> {
        let digest = Sha512::digest(image);
        let tag = digest[..8].try_into()?;
        self.command(Command::Begin { len: image.len() as u32, tag }).await.context("the Pico refused the update")?;
        let mut stalls = 0;
        let mut at = self.build().await?.received as usize;
        while at < stop_at.min(image.len()) {
            progress(at);
            let mut next = at;
            for _ in 0..WINDOW {
                if next == image.len() {
                    break;
                }
                let chunk = chunk_at(image, next);
                let packet = [&(next as u32).to_le_bytes(), chunk].concat();
                self.pico.write(&self.chunk, &packet, WriteType::WithoutResponse).await?;
                next += chunk.len();
            }
            let received = self.build().await?.received as usize;
            stalls = if received > at { 0 } else { stalls + 1 };
            ensure!(stalls < 20, "the Pico stopped accepting data at {at} of {} bytes", image.len());
            at = received;
        }
        progress(at);
        Ok(())
    }

    /// Install new firmware and keep it only if it comes back and answers. Consumes the link: the
    /// Pico restarts, so the caller gets a new one.
    pub async fn update(
        self,
        adapter: &Adapter,
        image: &[u8],
        key: &SigningKey,
        progress: impl FnMut(usize),
    ) -> Result<(Self, Build)> {
        let old = self.build().await?;
        self.send(image, image.len(), progress).await?;
        self.command(Command::Commit { signature: crate::image::sign(key, image) })
            .await
            .context("the Pico rejected the image")?;
        self.disconnect().await;
        // The bootloader swaps both partitions sector by sector before the new build starts.
        let link = Self::connect(adapter, Duration::from_secs(90)).await.context("the Pico did not come back")?;
        let new = link.build().await?;
        if !new.trial {
            bail!("the new build failed to start and the Pico restored {}", old.version);
        }
        link.command(Command::Confirm).await?;
        let new = link.build().await?;
        ensure!(!new.trial, "the Pico did not keep the new build");
        Ok((link, new))
    }
}
