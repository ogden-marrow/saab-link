//! Writes incoming firmware to the spare partition and hands it to the bootloader.

use core::cell::RefCell;
use ed25519_dalek::{Signature, VerifyingKey};
use embassy_boot_rp::{AlignedBuffer, BlockingFirmwareUpdater, FirmwareUpdaterConfig, State};
use embassy_rp::Peri;
use embassy_rp::flash::Flash;
use embassy_rp::mode::Blocking;
use embassy_rp::pac;
use embassy_rp::peripherals::FLASH;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use saab_core::update::Assembler;
use sha2::{Digest, Sha512};

/// Only images signed by the laptop's private key are installed.
const PUBLIC_KEY: &[u8; 32] = include_bytes!("../../update.pub");

type PicoFlash = Flash<'static, Blocking, { 2 * 1024 * 1024 }>;

pub struct Updates {
    flash: Mutex<NoopRawMutex, RefCell<PicoFlash>>,
    assembler: Assembler,
    pub trial: bool,
}

impl Updates {
    pub fn new(flash: Peri<'static, FLASH>) -> Self {
        let flash = Mutex::new(RefCell::new(Flash::new_blocking(flash)));
        let mut this = Self { flash, assembler: Assembler::new(), trial: false };
        this.trial = this.updater(|u| u.get_state()).is_ok_and(|s| s == State::Swap);
        this
    }

    /// Unique per chip, for the Bluetooth address.
    pub fn chip_id(&self) -> [u8; 8] {
        let mut id = [0; 8];
        self.flash.lock(|f| f.borrow_mut().blocking_unique_id(&mut id)).ok();
        id
    }

    pub fn begin(&mut self, len: u32, tag: [u8; 8]) -> bool {
        !self.trial && self.assembler.begin(len, tag)
    }

    pub fn received(&self) -> u32 {
        self.assembler.received()
    }

    pub fn chunk(&mut self, offset: u32, data: &[u8]) {
        let Self { flash, assembler, .. } = self;
        if let Some((at, sector)) = assembler.chunk(offset, data)
            && with_updater(flash, |u| u.write_firmware(at as usize, sector)).is_err()
        {
            *assembler = Assembler::new();
        }
    }

    /// Verify the image and mark it to run at the next restart.
    pub fn commit(&mut self, signature: &[u8; 64]) -> bool {
        let len = self.assembler.len();
        let ok = self.assembler.complete() && self.updater(|u| signed(u, len, signature) && u.mark_updated().is_ok());
        if !ok {
            self.assembler = Assembler::new();
        }
        ok
    }

    /// Keep the build that is running on trial.
    pub fn confirm(&mut self) -> bool {
        let ok = self.updater(|u| u.mark_booted()).is_ok();
        self.trial &= !ok;
        ok
    }

    fn updater<R>(&mut self, f: impl FnOnce(&mut Updater<'_>) -> R) -> R {
        with_updater(&self.flash, f)
    }
}

/// Check the signature over the SHA-512 of what is actually in flash.
fn signed(updater: &mut Updater<'_>, len: u32, signature: &[u8; 64]) -> bool {
    let mut hash = Sha512::new();
    let mut buf = [0; 256];
    for at in (0..len).step_by(buf.len()) {
        // Nothing else runs until this is done, which for a large image takes longer than the watchdog allows.
        pac::WATCHDOG.load().write(|w| w.set_load(0xFF_FFFF));
        if updater.read_dfu(at, &mut buf).is_err() {
            return false;
        }
        hash.update(&buf[..buf.len().min((len - at) as usize)]);
    }
    VerifyingKey::from_bytes(PUBLIC_KEY)
        .is_ok_and(|key| key.verify_strict(&hash.finalize(), &Signature::from_bytes(signature)).is_ok())
}

type Partition<'a> = embassy_embedded_hal::flash::partition::BlockingPartition<'a, NoopRawMutex, PicoFlash>;
type Updater<'a> = BlockingFirmwareUpdater<'a, Partition<'a>, Partition<'a>>;

/// A fresh updater each time: it remembers the last sector it erased, which a restarted transfer
/// must erase again.
fn with_updater<R>(flash: &Mutex<NoopRawMutex, RefCell<PicoFlash>>, f: impl FnOnce(&mut Updater<'_>) -> R) -> R {
    let mut aligned = AlignedBuffer([0; 1]);
    f(&mut BlockingFirmwareUpdater::new(FirmwareUpdaterConfig::from_linkerfile_blocking(flash, flash), &mut aligned.0))
}
