//! The two car buses, listen-only.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use embassy_executor::Spawner;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::Instant;
use esp_hal::Async;
use esp_hal::gpio::{AnyPin, Level, NoPin, Output, OutputConfig};
use esp_hal::peripherals::*;
use esp_hal::twai::{BaudRate, Id, TimingConfig, TwaiConfiguration, TwaiMode, TwaiRx};
use saab_core::can::Frame;
use saab_core::wire::{Bus, Stamped, Status};

/// 33.333 kbps, sampled 85% into the bit. esp-hal counts the prescaler from 80 MHz: 80 MHz / 120 / (1 + 16 + 3).
const BODY_RATE: BaudRate = BaudRate::Custom(TimingConfig {
    baud_rate_prescaler: 120,
    sync_jump_width: 3,
    tseg_1: 16,
    tseg_2: 3,
    triple_sample: false,
});

static FRAMES: Channel<CriticalSectionRawMutex, Stamped, 256> = Channel::new();
static GOOD: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicU32 = AtomicU32::new(0);
/// Running totals for each bus.
static ERRORS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static OVERRUNS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub struct BodyPins {
    pub tx: GPIO23<'static>,
    pub rx: GPIO3<'static>,
    pub mode0: GPIO22<'static>,
    pub mode1: GPIO21<'static>,
}

pub struct EnginePins {
    pub tx: GPIO20<'static>,
    pub rx: GPIO19<'static>,
    pub enable: GPIO18<'static>,
    pub silent: GPIO2<'static>,
}

pub fn start(
    spawner: Spawner,
    body: BodyPins,
    engine: EnginePins,
    twai0: TWAI0<'static>,
    twai1: TWAI1<'static>,
    led: Output<'static>,
) {
    // High is "send nothing" on both chips, so the transmit pins are set before the chips wake up.
    for pin in [
        body.tx.into(),
        engine.tx.into(),
        engine.silent.into(),
        engine.enable.into(),
        body.mode1.into(),
        body.mode0.into(),
    ] {
        let pin: AnyPin<'static> = pin;
        Output::new(pin, Level::High, OutputConfig::default());
    }

    let listen = TwaiMode::ListenOnly;
    let body = TwaiConfiguration::new(twai0, body.rx, NoPin, BODY_RATE, listen).into_async().start().split().0;
    let engine =
        TwaiConfiguration::new(twai1, engine.rx, NoPin, BaudRate::B500K, listen).into_async().start().split().0;
    spawner.spawn(receive(Bus::Body, body, Some(led)).unwrap());
    spawner.spawn(receive(Bus::Engine, engine, None).unwrap());
}

#[embassy_executor::task(pool_size = 2)]
async fn receive(bus: Bus, mut rx: TwaiRx<'static, Async>, mut led: Option<Output<'static>>) {
    loop {
        let received = rx.receive_async().await;
        let counts = rx.error_counts();
        ERRORS[bus as usize].store(counts.bit + counts.form + counts.stuff + counts.other, Relaxed);
        OVERRUNS[bus as usize].store(counts.overrun + counts.queue_full, Relaxed);
        let Ok(frame) = received else { continue };
        if frame.is_remote_request() {
            continue;
        }
        let (id, extended) = match frame.identifier() {
            Id::Standard(id) => (id.as_raw() as u32, false),
            Id::Extended(id) => (id.as_raw(), true),
        };
        GOOD.fetch_add(1, Relaxed);
        if let Some(led) = &mut led {
            led.toggle();
        }
        let ms = Instant::now().as_millis() as u32;
        if FRAMES.try_send(Stamped { ms, bus, frame: Frame::new(id, extended, frame.data()) }).is_err() {
            DROPPED.fetch_add(1, Relaxed);
        }
    }
}

pub async fn next() -> Stamped {
    FRAMES.receive().await
}

/// The board cannot measure the bus voltage, so that stays zero.
pub fn status() -> Status {
    let sum = |totals: &[AtomicU32; 2]| totals.iter().map(|n| n.load(Relaxed)).sum();
    Status {
        uptime_ms: Instant::now().as_millis() as u32,
        frames: GOOD.load(Relaxed),
        errors: sum(&ERRORS),
        dropped: DROPPED.load(Relaxed),
        overruns: sum(&OVERRUNS),
        ..Status::default()
    }
}
