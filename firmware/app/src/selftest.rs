//! Drives the bus input pin from inside the Pico, so the receive path can be tested with no car.
//!
//! In the car this is harmless: the pin reaches the bus only through the 100k resistor.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use embassy_rp::Peri;
use embassy_rp::dma;
use embassy_rp::pac;
use embassy_rp::peripherals::{DMA_CH2, PIN_26, PIO1};
use embassy_rp::pio::program::pio_asm;
use embassy_rp::pio::{Config, Pio, ShiftConfig, ShiftDirection};
use embassy_time::Timer;
use heapless::Vec;
use saab_core::can::{Frame, encode};

pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub const ID: u32 = 0x7F0;

/// Sends frames holding a counter and its complement, back to back, while `ENABLED`.
#[embassy_executor::task]
pub async fn task(pio: Peri<'static, PIO1>, pin: Peri<'static, PIN_26>, dma_ch: Peri<'static, DMA_CH2>) {
    let Pio { mut common, mut sm0, .. } = Pio::new(pio, crate::Irqs);
    let mut dma = dma::Channel::new(dma_ch, crate::Irqs);
    let program = pio_asm!(".wrap_target", "out pins, 1", ".wrap");
    let pin = common.make_pio_pin(pin);
    let mut cfg = Config::default();
    cfg.use_program(&common.load_program(&program.program), &[]);
    cfg.set_out_pins(&[&pin]);
    cfg.shift_out = ShiftConfig { auto_fill: true, threshold: 32, direction: ShiftDirection::Left };
    cfg.clock_divider_x256 = 3750 * 256; // 125 MHz / 3750 is 33 333 bits a second
    sm0.set_config(&cfg);
    sm0.set_pin_dirs(embassy_rp::pio::Direction::Out, &[&pin]);
    sm0.set_enable(true);
    connect(false);

    let mut counter = 0u32;
    loop {
        if !ENABLED.load(Relaxed) {
            Timer::after_millis(50).await;
            continue;
        }
        connect(true);
        while ENABLED.load(Relaxed) {
            let mut data = [0; 8];
            data[..4].copy_from_slice(&counter.to_be_bytes());
            data[4..].copy_from_slice(&(!counter).to_be_bytes());
            sm0.tx().dma_push(&mut dma, &words(&Frame::new(ID, false, &data)), false).await;
            counter = counter.wrapping_add(1);
        }
        Timer::after_millis(20).await; // let the last frame leave the FIFO
        connect(false);
    }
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
