//! Drives both buses' inputs from inside the Pico, so the receive paths can be tested with no car.
//!
//! In the car this is harmless: GP26 reaches the body bus only through the 100k resistor, and the
//! engine test uses a spare pin.

use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use embassy_futures::join::join;
use embassy_rp::Peri;
use embassy_rp::dma;
use embassy_rp::gpio::Level;
use embassy_rp::mode::Async;
use embassy_rp::pac;
use embassy_rp::peripherals::{DMA_CH2, DMA_CH3, PIN_20, PIN_26, PIO1};
use embassy_rp::pio::program::pio_asm;
use embassy_rp::pio::{Common, Config, Direction, ShiftConfig, ShiftDirection, StateMachine};
use embassy_time::Timer;
use heapless::Vec;
use saab_core::can::{Frame, encode};
use saab_core::update::SelfTest;

static MODE: AtomicU8 = AtomicU8::new(SelfTest::Off as u8);
pub const ID: u32 = 0x7F0;

/// Spare pin the engine bus test drives. Leave it unconnected.
pub const ENGINE_PIN: u8 = 20;

pub fn mode() -> SelfTest {
    SelfTest::from_u8(MODE.load(Relaxed)).unwrap_or(SelfTest::Off)
}

pub fn set(mode: SelfTest) {
    MODE.store(mode as u8, Relaxed);
}

type Generator<const SM: usize> = StateMachine<'static, PIO1, SM>;

/// Sends frames holding a counter and its complement, back to back on both buses, or plays a car that is parked or moving.
#[embassy_executor::task]
pub async fn task(
    mut common: Common<'static, PIO1>,
    mut body: Generator<0>,
    mut engine: Generator<1>,
    pins: (Peri<'static, PIN_26>, Peri<'static, PIN_20>),
    dma: (Peri<'static, DMA_CH2>, Peri<'static, DMA_CH3>),
) {
    let mut body_dma = dma::Channel::new(dma.0, crate::Irqs);
    let mut engine_dma = dma::Channel::new(dma.1, crate::Irqs);
    let program = pio_asm!(".wrap_target", "out pins, 1", ".wrap");
    let program = common.load_program(&program.program);
    let (body_pin, engine_pin) = (common.make_pio_pin(pins.0), common.make_pio_pin(pins.1));
    let mut cfg = Config::default();
    cfg.use_program(&program, &[]);
    cfg.shift_out = ShiftConfig { auto_fill: true, threshold: 32, direction: ShiftDirection::Left };
    cfg.set_out_pins(&[&body_pin]);
    cfg.clock_divider_x256 = 3750 * 256; // 125 MHz / 3750 is 33 333 bits a second
    body.set_config(&cfg);
    body.set_pin_dirs(Direction::Out, &[&body_pin]);
    body.set_enable(true);
    cfg.set_out_pins(&[&engine_pin]);
    cfg.clock_divider_x256 = 250 * 256; // 500 000 bits a second
    engine.set_config(&cfg);
    engine.set_pins(Level::High, &[&engine_pin]);
    engine.set_pin_dirs(Direction::Out, &[&engine_pin]);
    engine.set_enable(true);
    connect(false);

    loop {
        let playing = mode();
        if playing == SelfTest::Off {
            Timer::after_millis(50).await;
            continue;
        }
        connect(true);
        crate::engine::listen_to(Some(ENGINE_PIN));
        // On the engine transceiver's output, dominant is low.
        let speed = |low| Frame::new(0x108, false, &[3, 0, 0, 0, 0, low, 0]);
        match playing {
            SelfTest::Traffic => {
                let body = generate(&mut body, &mut body_dma, 0, playing, counting);
                join(body, generate(&mut engine, &mut engine_dma, !0, playing, counting)).await;
            }
            SelfTest::Moving => generate(&mut body, &mut body_dma, 0, playing, |_| speed(1)).await,
            _ => generate(&mut body, &mut body_dma, 0, playing, |_| speed(0)).await,
        }
        Timer::after_millis(20).await; // let the last frames leave the FIFOs
        crate::sampler::forget_still(); // it was only pretending
        crate::engine::listen_to(None);
        connect(false);
    }
}

async fn generate<const SM: usize>(
    sm: &mut Generator<SM>,
    dma: &mut dma::Channel<'static, Async>,
    invert: u32,
    playing: SelfTest,
    frame: impl Fn(u32) -> Frame,
) {
    let mut counter = 0u32;
    while mode() == playing {
        let mut words = words(&frame(counter));
        words.iter_mut().for_each(|w| *w ^= invert);
        sm.tx().dma_push(dma, &words, false).await;
        counter = counter.wrapping_add(1);
    }
}

fn counting(counter: u32) -> Frame {
    let mut data = [0; 8];
    data[..4].copy_from_slice(&counter.to_be_bytes());
    data[4..].copy_from_slice(&(!counter).to_be_bytes());
    Frame::new(ID, false, &data)
}

/// A frame and its gap as pin levels, high for dominant, padded to whole words with idle bus.
fn words(frame: &Frame) -> Vec<u32, 8> {
    let mut bits = encode(frame);
    let _ = bits.extend_from_slice(&[true; 3]);
    bits.chunks(32).map(|c| (0..32).fold(0, |w, i| w << 1 | (c.get(i) == Some(&false)) as u32)).collect()
}

/// Hand the pin to the generator, or leave it purely an input.
fn connect(on: bool) {
    const PIO1_FUNCTION: u8 = 7;
    const NO_FUNCTION: u8 = 31;
    pac::IO_BANK0.gpio(26).ctrl().write(|w| w.set_funcsel(if on { PIO1_FUNCTION } else { NO_FUNCTION }));
    pac::PADS_BANK0.gpio(26).modify(|w| {
        w.set_ie(false);
        w.set_pue(false);
        w.set_pde(false);
    });
}
