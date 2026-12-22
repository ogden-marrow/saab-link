//! The MCP server: keeps the Pico connected in the background and answers questions about the car.

use crate::car::{Car, diagnose, hex};
use crate::image::{Image, signing_key};
use crate::link::{Build, Link, adapter};
use crate::obd;
use anyhow::{Context, Result};
use futures::StreamExt;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use saab_core::request::Request;
use saab_core::wire::{Bus, Packet, Status};
use serde::Deserialize;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};

const INSTRUCTIONS: &str = "\
Listens to the body bus and, once wired, the engine bus of the owner's 2008 Saab 9-3 through a Raspberry Pi Pico in the OBD-II port. \
The only thing it can send is a read-only question to the engine computer (ask_engine), while parked. It cannot \
command anything in the car. \
Start with link_status. To learn what a control does, ask the person to operate it, then call what_changed. \
Named values come from documentation of 2003-2006 cars, so treat a meaning as unconfirmed until the car \
has been seen to match it. The owner can watch live at http://localhost:9440. The known fault: 'Theft protection failure', a driver door that sometimes does \
not lock from the fob, and an alarm that sometimes sounds on locking.";

#[derive(Default)]
pub struct State {
    pub car: Car,
    /// The engine bus: raw messages only, nothing is decoded yet.
    engine: Car,
    build: Option<Build>,
    pub status: Option<Status>,
    previous: Option<Status>,
    lost_packets: u32,
    problem: String,
}

enum Task {
    Install(Image),
    Ask(Request),
}

type Job = (Task, oneshot::Sender<Result<String>>);

#[derive(Clone)]
struct Server {
    state: Arc<Mutex<State>>,
    jobs: mpsc::Sender<Job>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Window {
    /// How far back to look. Cover the action and a little more.
    seconds: u32,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Firmware {
    /// Path to the compiled firmware: firmware/target/thumbv6m-none-eabi/release/saab-app
    elf: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Question {
    /// "codes", "pending codes", or a live value such as "ignition timing" or "lambda". Anything else lists them all.
    what: String,
}

#[tool_router(router = tool_router)]
impl Server {
    /// Hand a task to the connection and wait for its result.
    async fn run(&self, task: Task) -> Result<String> {
        let (done, result) = oneshot::channel();
        self.jobs.send((task, done)).await?;
        result.await?
    }

    #[tool(
        description = "Whether the Pico is connected over Bluetooth and hearing the car, with a plain diagnosis of wiring problems."
    )]
    async fn link_status(&self) -> String {
        let s = self.state.lock().unwrap();
        let (Some(build), Some(now)) = (&s.build, &s.status) else {
            return format!("Not connected to the Pico. {}", s.problem);
        };
        let before = s.previous.clone().unwrap_or_default();
        format!(
            "Connected. {}\nBus voltage {:.1} to {:.1} V. Since the Pico started {} s ago: {} messages, {} corrupted, \
             {} dropped, {} decoder overruns; {} Bluetooth packets lost. Engine bus: {} messages, {} corrupted. Firmware {}.",
            diagnose(&before, now),
            now.bus_min_mv as f32 / 1000.0,
            now.bus_max_mv as f32 / 1000.0,
            now.uptime_ms / 1000,
            now.frames,
            now.errors,
            now.dropped,
            now.overruns,
            s.lost_packets,
            now.engine_frames,
            now.engine_errors,
            build.version,
        )
    }

    #[tool(
        description = "Current state of the car as far as it is understood: ignition, battery, doors, locks, module faults and health."
    )]
    async fn vehicle_state(&self) -> String {
        let s = self.state.lock().unwrap();
        let readings = s.car.readings();
        if readings.is_empty() {
            return "Nothing recognised yet. Check link_status.".into();
        }
        readings.iter().fold(String::new(), |mut out, r| {
            let _ = writeln!(out, "{}: {}", r.name, r.value);
            out
        })
    }

    #[tool(
        description = "What happened on the bus in the last few seconds, ignoring anything already changing before that. Shows named changes and every raw message whose bits newly moved. Use after someone operates a control."
    )]
    async fn what_changed(&self, Parameters(Window { seconds }): Parameters<Window>) -> String {
        let s = self.state.lock().unwrap();
        let window = seconds.saturating_mul(1000);
        let now = s.status.as_ref().map_or(0, |s| s.uptime_ms).max(s.car.now_ms());
        let start = now.saturating_sub(window);
        let ago = |ms: u32| now.saturating_sub(ms) as f32 / 1000.0;
        let mut out = String::from("Named changes:\n");
        for e in s.car.events().filter(|e| e.ms >= start) {
            let _ = writeln!(out, "  {:.2} s ago  {}: {} -> {}", ago(e.ms), e.name, e.from, e.to);
        }
        out += "Raw messages (new bits are the ones that were not already moving):\n";
        for (bus, c) in [("body", &s.car), ("engine", &s.engine)]
            .into_iter()
            .flat_map(|(bus, car)| car.changes(now, window).into_iter().map(move |c| (bus, c)))
        {
            let before = c.before.as_deref().map_or("never seen".into(), hex);
            let _ = writeln!(out, "  {bus} {:03X} new bits {} | was {before}", c.id, hex(&c.bits));
            for (ms, data) in &c.values {
                let _ = writeln!(out, "      {:.2} s ago  {}", ago(*ms), hex(data));
            }
        }
        out
    }

    #[tool(
        description = "Every message ID heard on each bus, with its latest data, count and average interval. Engine bus messages are passed on at most 20 times a second each."
    )]
    async fn messages(&self) -> String {
        let s = self.state.lock().unwrap();
        let mut out = String::from("bus     ID   interval  count  data\n");
        for (bus, car) in [("body", &s.car), ("engine", &s.engine)] {
            for (id, m) in car.messages() {
                let interval = (m.last_ms - m.first_ms) / (m.count - 1).max(1);
                let _ = writeln!(out, "{bus:<6}  {id:03X}  {interval:>5} ms  {:>5}  {}", m.count, hex(&m.data));
            }
        }
        out
    }

    #[tool(
        description = "Install new firmware on the Pico over Bluetooth. Takes about a minute. The image is signed, and the Pico restores the old build by itself if the new one does not come back."
    )]
    async fn update_firmware(&self, Parameters(Firmware { elf }): Parameters<Firmware>) -> String {
        let install = async {
            let image = Image::from_elf(&std::fs::read(&elf).with_context(|| elf.clone())?)?;
            self.run(Task::Install(image)).await
        };
        install.await.unwrap_or_else(|e: anyhow::Error| format!("Update failed: {e:#}"))
    }

    #[tool(
        description = "Ask the engine computer for a live value or its trouble codes. Sends one standard read-only OBD2 request on the engine bus. The Pico refuses unless the car stands still."
    )]
    async fn ask_engine(&self, Parameters(Question { what }): Parameters<Question>) -> String {
        if self.state.lock().unwrap().build.is_none() {
            return "Not connected to the Pico. Check link_status.".into();
        }
        let ask = async { self.run(Task::Ask(obd::parse(&what)?)).await };
        ask.await.unwrap_or_else(|e| format!("{e:#}"))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("saab-link", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

pub async fn run() -> Result<()> {
    let state = Arc::new(Mutex::new(State::default()));
    let (jobs, mut pending) = mpsc::channel(1);
    let shared = state.clone();
    tokio::spawn(async move {
        loop {
            let ended = session(&shared, &mut pending).await;
            {
                let mut s = shared.lock().unwrap();
                (s.build, s.status, s.previous) = (None, None, None);
                s.problem = ended.map_or_else(|e| format!("Last problem: {e:#}."), |()| "Reconnecting.".into());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    tokio::spawn(crate::dashboard::serve(state.clone()));
    let server = Server { state, jobs, tool_router: Server::tool_router() };
    server.serve(rmcp::transport::stdio()).await?.waiting().await?;
    Ok(())
}

/// Files what arrives over one connection.
struct Recorder<'a> {
    state: &'a Mutex<State>,
    log: std::io::BufWriter<std::fs::File>,
    next_seq: Option<u8>,
}

impl Recorder<'_> {
    fn take(&mut self, packet: Packet) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        match packet {
            Packet::Status(status) => {
                s.previous = s.status.replace(status);
                self.log.flush()?;
            }
            Packet::Frames { seq, frames } => {
                s.lost_packets += self.next_seq.map_or(0, |n| seq.wrapping_sub(n) as u32);
                self.next_seq = Some(seq.wrapping_add(1));
                let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
                for f in frames {
                    let data = hex(&f.frame.data).replace(' ', "");
                    let bus = if f.bus == Bus::Body { "ibus" } else { "engine" };
                    writeln!(self.log, "({now:.3}) {bus} {:03X}#{data}", f.frame.id)?;
                    if f.bus == Bus::Body { s.car.observe(f) } else { s.engine.observe(f) }
                }
            }
        }
        Ok(())
    }
}

/// One connection to the Pico, from connecting until it fails or an update replaces it.
async fn session(state: &Mutex<State>, jobs: &mut mpsc::Receiver<Job>) -> Result<()> {
    let adapter = adapter().await?;
    let link = Link::connect(&adapter, Duration::from_secs(30)).await?;
    let mut packets = Box::pin(link.packets().await?);
    let build = link.build().await?;
    state.lock().unwrap().build = Some(build);
    let mut recorder = Recorder { state, log: open_log()?, next_seq: None };
    loop {
        tokio::select! {
            Some((task, done)) = jobs.recv() => match task {
                Task::Install(image) => {
                    let result = async {
                        let (_, build) = link.update(&adapter, &image.bytes, &signing_key()?, |_| {}).await?;
                        anyhow::Ok(format!("Now running {}.", build.version))
                    }.await;
                    done.send(result).ok();
                    return Ok(());
                }
                Task::Ask(request) => {
                    let answer = link.question(&mut packets, request, |p| recorder.take(p)).await;
                    done.send(answer.and_then(|a| obd::explain(request, &a))).ok();
                }
            },
            // The Pico reports every second, so silence means the connection is gone.
            packet = tokio::time::timeout(Duration::from_secs(8), packets.next()) => {
                recorder.take(packet.context("the Pico went quiet")?.context("the Pico disconnected")?)?;
            }
        }
    }
}

/// Everything heard is kept in candump format, so a fault can be studied later.
fn open_log() -> Result<std::io::BufWriter<std::fs::File>> {
    let dir = PathBuf::from(std::env::var("HOME")?).join(".local/share/saab-link");
    std::fs::create_dir_all(&dir)?;
    let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    Ok(std::io::BufWriter::new(std::fs::File::create(dir.join(format!("{start}.log")))?))
}
