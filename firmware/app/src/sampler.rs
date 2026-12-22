//! Core 1 does nothing but read the two buses: ADC samples and engine bus bits in, CAN frames out.
//!
//! The ADC holds only four samples, 12 microseconds, so core 1 must never wait for core 0. It runs
//! from RAM, takes no locks, and is the only writer of every counter here except `WINDOW`.

use crate::engine::Bits;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use embassy_rp::Peri;
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_rp::pac;
use embassy_rp::peripherals::{ADC, CORE1};
use embassy_time::{Instant, Timer};
use heapless::spsc::{Consumer, Producer, Queue};
use saab_core::can::{BitDecoder, Receiver, Thinner, adc_to_bus_mv};
use saab_core::request::standing_still;
use saab_core::wire::{Bus, Stamped, Status};
use static_cell::{ConstStaticCell, StaticCell};

/// 48 MHz / 144 is 333 333 samples a second, exactly ten per bus bit.
const ADC_CYCLES: u16 = 144;

static GOOD: AtomicU32 = AtomicU32::new(0);
static ERRORS: AtomicU32 = AtomicU32::new(0);
static ENGINE_GOOD: AtomicU32 = AtomicU32::new(0);
static ENGINE_ERRORS: AtomicU32 = AtomicU32::new(0);
/// When the car last said it stands still, 0 if it has since moved. Core 0 clears it after a self-test.
static STILL_AT: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicU32 = AtomicU32::new(0);
static OVERRUNS: AtomicU32 = AtomicU32::new(0);
static LOWEST: AtomicU32 = AtomicU32::new(0);
static HIGHEST: AtomicU32 = AtomicU32::new(0);
/// Core 0 changes this to start a new lowest and highest.
static WINDOW: AtomicU32 = AtomicU32::new(0);

const QUEUE: usize = 512;

pub struct Frames(Consumer<'static, Stamped>);

impl Frames {
    pub async fn next(&mut self) -> Stamped {
        loop {
            if let Some(frame) = self.0.dequeue() {
                return frame;
            }
            Timer::after_millis(5).await;
        }
    }
}

pub fn status() -> Status {
    let status = Status {
        uptime_ms: Instant::now().as_millis() as u32,
        frames: GOOD.load(Relaxed),
        errors: ERRORS.load(Relaxed),
        dropped: DROPPED.load(Relaxed),
        overruns: OVERRUNS.load(Relaxed),
        bus_min_mv: adc_to_bus_mv(LOWEST.load(Relaxed) as u16),
        bus_max_mv: adc_to_bus_mv(HIGHEST.load(Relaxed) as u16),
        engine_frames: ENGINE_GOOD.load(Relaxed),
        engine_errors: ENGINE_ERRORS.load(Relaxed),
    };
    WINDOW.store(status.uptime_ms, Relaxed);
    status
}

/// Reads GP26. Takes the ADC so nothing else can.
pub fn start(core1: Peri<'static, CORE1>, _adc: Peri<'static, ADC>, engine: Bits) -> Frames {
    static FRAMES: StaticCell<Queue<Stamped, QUEUE>> = StaticCell::new();
    static STACK: StaticCell<Stack<4096>> = StaticCell::new();
    static THINNER: ConstStaticCell<Thinner> = ConstStaticCell::new(Thinner::new());

    pac::RESETS.reset().modify(|w| w.set_adc(true));
    pac::RESETS.reset().modify(|w| w.set_adc(false));
    while !pac::RESETS.reset_done().read().adc() {}
    // Analog input: no digital buffer, no pull resistors.
    pac::PADS_BANK0.gpio(26).modify(|w| {
        w.set_ie(false);
        w.set_pue(false);
        w.set_pde(false);
    });
    pac::ADC.cs().write(|w| w.set_en(true));
    while !pac::ADC.cs().read().ready() {}
    pac::ADC.div().write(|w| w.set_int(ADC_CYCLES - 1));
    pac::ADC.fcs().write(|w| w.set_en(true));

    let (tx, rx) = FRAMES.init(Queue::new()).split();
    let thinner = THINNER.take();
    spawn_core1(core1, STACK.init(Stack::new()), || run(tx, engine, thinner));
    Frames(rx)
}

/// Milliseconds since the start, without the 64-bit division that `Instant` needs: that runs from flash.
struct Clock {
    ms: u32,
    /// Low half of the microsecond timer when `ms` last went up.
    us: u32,
}

impl Clock {
    #[inline(always)]
    fn tick(&mut self) {
        if pac::TIMER.timerawl().read().wrapping_sub(self.us) >= 1000 {
            self.us = self.us.wrapping_add(1000);
            self.ms += 1;
        }
    }
}

/// In milliseconds since the start.
pub fn still_at() -> Option<u32> {
    Some(STILL_AT.load(Relaxed)).filter(|&ms| ms != 0)
}

pub fn forget_still() {
    STILL_AT.store(0, Relaxed);
}

#[inline(always)]
pub fn fell_behind() {
    add_one(&OVERRUNS);
}

#[inline(always)]
fn add_one(counter: &AtomicU32) {
    counter.store(counter.load(Relaxed).wrapping_add(1), Relaxed);
}

#[unsafe(link_section = ".data.run")]
#[inline(never)]
fn run(mut tx: Producer<'static, Stamped>, mut engine: Bits, thinner: &'static mut Thinner) -> ! {
    let mut rx = Receiver::new();
    let mut engine_rx = BitDecoder::new();
    let now = Instant::now();
    let mut clock = Clock { ms: now.as_millis() as u32, us: now.as_micros() as u32 };
    let (mut low, mut high, mut window) = (u16::MAX, 0, 0);
    pac::ADC.cs().modify(|w| w.set_start_many(true));
    loop {
        let fcs = pac::ADC.fcs().read();
        if fcs.empty() {
            // The ring can wait and the ADC cannot, so take only a few engine bits at a time.
            for _ in 0..4 {
                let Some(bit) = engine.next() else { break };
                match engine_rx.push(bit) {
                    None => {}
                    Some(Err(_)) => add_one(&ENGINE_ERRORS),
                    Some(Ok(frame)) => {
                        add_one(&ENGINE_GOOD);
                        let ms = clock.ms;
                        if thinner.pass(frame.id, ms) && tx.enqueue(Stamped { ms, bus: Bus::Engine, frame }).is_err() {
                            add_one(&DROPPED);
                        }
                    }
                }
            }
            continue;
        }
        if fcs.over() {
            pac::ADC.fcs().modify(|w| w.set_over(true)); // write one to clear
            fell_behind();
        }
        clock.tick();
        let sample = pac::ADC.fifo().read().val();
        let now = WINDOW.load(Relaxed);
        if window != now {
            (window, low, high) = (now, u16::MAX, 0);
        }
        if sample < low {
            low = sample;
            LOWEST.store(low as u32, Relaxed);
        }
        if sample > high {
            high = sample;
            HIGHEST.store(high as u32, Relaxed);
        }
        match rx.push(sample) {
            None => {}
            Some(Err(_)) => add_one(&ERRORS),
            Some(Ok(frame)) => {
                add_one(&GOOD);
                if let Some(still) = standing_still(&frame) {
                    STILL_AT.store(if still { clock.ms } else { 0 }, Relaxed);
                }
                let stamped = Stamped { ms: clock.ms, bus: Bus::Body, frame };
                if tx.enqueue(stamped).is_err() {
                    add_one(&DROPPED);
                }
            }
        }
    }
}
