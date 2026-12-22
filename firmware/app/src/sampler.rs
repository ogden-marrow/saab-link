//! Core 1 does nothing but read the bus: ADC samples in, CAN frames out.
//!
//! The ADC holds only four samples, 12 microseconds, so core 1 must never wait for core 0. It runs
//! from RAM, takes no locks, and is the only writer of every counter here except `WINDOW`.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use embassy_rp::Peri;
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_rp::pac;
use embassy_rp::peripherals::{ADC, CORE1};
use embassy_time::{Instant, Timer};
use heapless::spsc::{Consumer, Producer, Queue};
use saab_core::can::{Receiver, adc_to_bus_mv};
use saab_core::wire::{Bus, Stamped, Status};
use static_cell::StaticCell;

/// 48 MHz / 144 is 333 333 samples a second, exactly ten per bus bit.
const ADC_CYCLES: u16 = 144;

static GOOD: AtomicU32 = AtomicU32::new(0);
static ERRORS: AtomicU32 = AtomicU32::new(0);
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
    };
    WINDOW.store(status.uptime_ms, Relaxed);
    status
}

/// Reads GP26. Takes the ADC so nothing else can.
pub fn start(core1: Peri<'static, CORE1>, _adc: Peri<'static, ADC>) -> Frames {
    static FRAMES: StaticCell<Queue<Stamped, QUEUE>> = StaticCell::new();
    static STACK: StaticCell<Stack<4096>> = StaticCell::new();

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
    spawn_core1(core1, STACK.init(Stack::new()), || run(tx));
    Frames(rx)
}

fn add_one(counter: &AtomicU32) {
    counter.store(counter.load(Relaxed).wrapping_add(1), Relaxed);
}

#[unsafe(link_section = ".data.run")]
#[inline(never)]
fn run(mut tx: Producer<'static, Stamped>) -> ! {
    let mut rx = Receiver::new();
    let (mut low, mut high, mut window) = (u16::MAX, 0, 0);
    pac::ADC.cs().modify(|w| w.set_start_many(true));
    loop {
        let fcs = pac::ADC.fcs().read();
        if fcs.empty() {
            continue;
        }
        if fcs.over() {
            pac::ADC.fcs().modify(|w| w.set_over(true)); // write one to clear
            add_one(&OVERRUNS);
        }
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
                let stamped = Stamped { ms: Instant::now().as_millis() as u32, bus: Bus::Body, frame };
                if tx.enqueue(stamped).is_err() {
                    add_one(&DROPPED);
                }
            }
        }
    }
}
