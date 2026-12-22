//! Receives the 500 kbit/s engine bus on GP22, from the CRX pin of a 3.3 V CAN transceiver.
//!
//! PIO finds the bits and DMA puts them in a ring, so core 1 may read them late. Nothing here can
//! send: the transceiver's CTX pin is not connected to the Pico.

use crate::sampler;
use embassy_rp::Peri;
use embassy_rp::gpio::Pull;
use embassy_rp::pac;
use embassy_rp::peripherals::{DMA_CH4, PIN_22, PIO1};
use embassy_rp::pio::program::pio_asm;
use embassy_rp::pio::{Common, Config, Direction, ShiftConfig, ShiftDirection, StateMachine};
use static_cell::ConstStaticCell;

const PIN: u8 = 22;
const SM: usize = 2;
const DMA: usize = 4;
/// 32 768 bits, 65 ms of bus.
const WORDS: usize = 1024;

#[repr(align(4096))]
struct Ring([u32; WORDS]);

/// Bus bits in the order they arrived. `true` is recessive.
pub struct Bits {
    ring: *const u32,
    at: usize,
    word: u32,
    left: u8,
}

// SAFETY: the ring is static and only DMA writes to it.
unsafe impl Send for Bits {}

impl Bits {
    #[inline(always)]
    pub fn next(&mut self) -> Option<bool> {
        if self.left == 0 {
            let written = (pac::DMA.ch(DMA).write_addr().read() as usize - self.ring as usize) / 4 % WORDS;
            if written == self.at {
                if !pac::DMA.ch(DMA).ctrl_trig().read().busy() {
                    pac::DMA.ch(DMA).al1_trans_count_trig().write_value(u32::MAX); // runs out after 76 hours
                }
                return None;
            }
            if (written + WORDS - self.at) % WORDS > WORDS * 7 / 8 {
                self.at = written; // about to be overwritten: skip ahead and say so
                sampler::fell_behind();
                return None;
            }
            // SAFETY: `at` is inside the ring, and DMA has moved past it.
            self.word = unsafe { self.ring.add(self.at).read_volatile() };
            self.at = (self.at + 1) % WORDS;
            self.left = 32;
        }
        self.left -= 1;
        Some(self.word >> self.left & 1 == 1)
    }
}

pub fn start(
    common: &mut Common<'static, PIO1>,
    sm: &mut StateMachine<'static, PIO1, SM>,
    pin: Peri<'static, PIN_22>,
    _dma: Peri<'static, DMA_CH4>,
) -> Bits {
    static RING: ConstStaticCell<Ring> = ConstStaticCell::new(Ring([0; WORDS]));

    // 16 cycles a bit. Every falling edge restarts the bit, which is then read about 11 cycles in.
    let program = pio_asm!(
        ".wrap_target",
        "sample:",
        "    in pins, 1",
        "    jmp pin high",
        "    jmp sample [13]",
        "high:",
        "    set x, 5 [1]",
        "watch:",
        "    jmp pin still",
        "    jmp sample [8]",
        "still:",
        "    jmp x-- watch",
        ".wrap",
    );
    let mut pin = common.make_pio_pin(pin);
    pin.set_pull(Pull::Up); // reads as an idle bus with nothing connected
    let mut cfg = Config::default();
    cfg.use_program(&common.load_program(&program.program), &[]);
    cfg.set_in_pins(&[&pin]);
    cfg.set_jmp_pin(&pin);
    cfg.shift_in = ShiftConfig { auto_fill: true, threshold: 32, direction: ShiftDirection::Left };
    cfg.clock_divider_x256 = 4000; // 125 MHz / 15.625 is 16 x 500 kbit/s
    sm.set_config(&cfg);
    sm.set_pin_dirs(Direction::In, &[&pin]);

    let ring = RING.take().0.as_ptr();
    let ch = pac::DMA.ch(DMA);
    ch.read_addr().write_value(pac::PIO1.rxf(SM).as_ptr() as u32);
    ch.write_addr().write_value(ring as u32);
    ch.trans_count().write(|w| *w = u32::MAX);
    ch.ctrl_trig().write(|w| {
        w.set_treq_sel(sm.rx().dreq());
        w.set_data_size(pac::dma::vals::DataSize::SizeWord);
        w.set_incr_write(true);
        w.set_ring_sel(true); // wrap the write address
        w.set_ring_size(12);
        w.set_chain_to(DMA as u8); // itself: no chaining
        w.set_en(true);
    });
    sm.set_enable(true);
    Bits { ring, at: 0, word: 0, left: 0 }
}

/// Listen to the self-test's pin instead of the car, or go back.
pub fn listen_to(test_pin: Option<u8>) {
    let pin = test_pin.unwrap_or(PIN);
    pac::PIO1.sm(SM).pinctrl().modify(|w| w.set_in_base(pin));
    pac::PIO1.sm(SM).execctrl().modify(|w| w.set_jmp_pin(pin));
}
