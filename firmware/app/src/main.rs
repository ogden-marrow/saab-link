//! Listens to the Saab's body and engine buses and streams them over Bluetooth. See ../../docs/SETUP.md.
#![no_std]
#![no_main]

mod engine;
mod ram;
mod sampler;
mod selftest;
mod updates;

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use cyw43::{Cyw43439, aligned_bytes};
use cyw43_pio::PioSpi;
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, DMA_CH2, DMA_CH3, PIO0, PIO1};
use embassy_rp::watchdog::Watchdog;
use embassy_rp::{bind_interrupts, dma, pio};
use embassy_time::{Duration, Instant, Timer, with_deadline};
use engine::Sender;
use heapless::Vec;
use saab_core::update::{Command, Info, SelfTest};
use saab_core::wire::{Batch, MAX_PACKET, NAME};
use sampler::Frames;
use static_cell::StaticCell;
use trouble_host::prelude::*;
use updates::Updates;

const VERSION: &str = env!("SAAB_VERSION");
/// How long a new build has to be confirmed before the old one comes back.
const TRIAL: Duration = Duration::from_secs(120);
/// How long a frame may wait for others to share its packet.
const BATCH_WAIT: Duration = Duration::from_millis(40);

/// Survives a restart but not a power cut, so it shows whether the last run ended on purpose.
const RUNNING: embassy_rp::pac::common::Reg<u32, embassy_rp::pac::common::RW> = embassy_rp::pac::WATCHDOG.scratch0();
const RUNNING_MAGIC: u32 = 0x5AAB_0001;

static CONNECTED: AtomicBool = AtomicBool::new(false);
static ON_TRIAL: AtomicBool = AtomicBool::new(false);

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
    PIO1_IRQ_0 => pio::InterruptHandler<PIO1>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>, dma::InterruptHandler<DMA_CH2>, dma::InterruptHandler<DMA_CH3>;
});

#[gatt_server]
struct Server {
    link: Link,
}

#[gatt_service(uuid = "5aab0001-9440-4c1a-8b1e-2008930d1a60")]
struct Link {
    #[characteristic(uuid = "5aab0002-9440-4c1a-8b1e-2008930d1a60", notify)]
    stream: Vec<u8, MAX_PACKET>,
    #[characteristic(uuid = "5aab0003-9440-4c1a-8b1e-2008930d1a60", read)]
    info: Vec<u8, 64>,
    #[characteristic(uuid = "5aab0004-9440-4c1a-8b1e-2008930d1a60", write)]
    command: Vec<u8, 65>,
    #[characteristic(uuid = "5aab0005-9440-4c1a-8b1e-2008930d1a60", write_without_response)]
    chunk: Vec<u8, MAX_PACKET>,
}

type Radio = cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>, Cyw43439>;

#[embassy_executor::task]
async fn radio_task(runner: Radio) -> ! {
    runner.run().await
}

/// Restarts the Pico if the firmware hangs, and ends a trial nobody confirmed.
#[embassy_executor::task]
async fn supervisor(mut watchdog: Watchdog<'static>) {
    let mut last_seen = Instant::now();
    loop {
        watchdog.feed(Duration::from_secs(8));
        if ON_TRIAL.load(Relaxed) && Instant::now() > Instant::MIN + TRIAL {
            restart();
        }
        if CONNECTED.load(Relaxed) {
            last_seen = Instant::now();
        } else if cfg!(feature = "dev") && last_seen.elapsed() > Duration::from_secs(300) {
            usb_boot();
        }
        Timer::after_secs(1).await;
    }
}

/// Fast blink: waiting for the laptop. On: connected.
#[embassy_executor::task]
async fn led(mut control: cyw43::Control<'static>) {
    let mut on = false;
    loop {
        on = CONNECTED.load(Relaxed) || !on;
        control.gpio_set(0, on).await;
        Timer::after_millis(250).await;
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    let updates = Updates::new(p.FLASH);
    ON_TRIAL.store(updates.trial, Relaxed);
    let watchdog = Watchdog::new(p.WATCHDOG);
    if cfg!(feature = "dev") && !updates.trial && RUNNING.read() == RUNNING_MAGIC {
        usb_boot(); // the last run ended without going through `restart`: it hung or faulted
    }
    RUNNING.write_value(RUNNING_MAGIC);
    spawner.spawn(supervisor(watchdog).unwrap());

    let mut buses = pio::Pio::new(p.PIO1, Irqs);
    let sender = engine::Sender::new(&mut buses.common, buses.sm3, p.PIN_21);
    let bits = engine::start(&mut buses.common, &mut buses.sm2, p.PIN_22, p.DMA_CH4);
    let frames = sampler::start(p.CORE1, p.ADC, bits);
    let (pins, dma) = ((p.PIN_26, p.PIN_20), (p.DMA_CH2, p.DMA_CH3));
    spawner.spawn(selftest::task(buses.common, buses.sm0, buses.sm1, pins, dma).unwrap());

    let mut pio = pio::Pio::new(p.PIO0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        cyw43_pio::DEFAULT_CLOCK_DIVIDER,
        pio.irq0,
        Output::new(p.PIN_25, Level::High),
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
        dma::Channel::new(p.DMA_CH1, Irqs),
    );
    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let (_wifi, bluetooth, mut control, runner) = cyw43::new_with_bluetooth(
        STATE.init(cyw43::State::new()),
        Output::new(p.PIN_23, Level::Low),
        spi,
        aligned_bytes!("../cyw43/43439A0.bin"),
        aligned_bytes!("../cyw43/43439A0_btfw.bin"),
        cyw43::nvram_bytes!("../cyw43/nvram_rp2040.txt"),
    )
    .await;
    spawner.spawn(radio_task(runner).unwrap());
    control.init(aligned_bytes!("../cyw43/43439A0_clm.bin"), cyw43::Config::default()).await;
    spawner.spawn(led(control).unwrap());

    serve(ExternalController::<_, 10>::new(bluetooth), updates, frames, sender).await;
}

async fn serve<C: Controller>(controller: C, mut updates: Updates, mut frames: Frames, mut sender: Sender) {
    let mut address: [u8; 6] = updates.chip_id()[2..].try_into().unwrap();
    address[5] |= 0xC0; // marks a static random address
    let mut resources: HostResources<DefaultPacketPool, 1, 2> = HostResources::new();
    let stack = trouble_host::new(controller, &mut resources).set_random_address(Address::random(address)).build();
    let mut runner = stack.runner();
    let mut peripheral = stack.peripheral();
    let server = Server::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: NAME,
        appearance: &appearance::UNKNOWN,
    }))
    .unwrap();

    let host = async { runner.run().await.map_err(|_| ()).expect("Bluetooth stack stopped") };
    let sessions = async {
        loop {
            // Frames heard with nobody connected are not worth keeping.
            let discard = async {
                loop {
                    frames.next().await;
                }
            };
            let Either::First(conn) = select(advertise(&mut peripheral, &server), discard).await;
            let Ok(conn) = conn else { continue };
            CONNECTED.store(true, Relaxed);
            select(requests(&server, &conn, &mut updates, &mut sender), stream(&server, &conn, &mut frames)).await;
            CONNECTED.store(false, Relaxed);
            selftest::set(SelfTest::Off);
        }
    };
    join(host, sessions).await;
}

async fn advertise<'v, 's, C: Controller>(
    peripheral: &mut Peripheral<'v, C, DefaultPacketPool>,
    server: &'s Server<'v>,
) -> Result<GattConnection<'v, 's, DefaultPacketPool>, BleHostError<C::Error>> {
    let mut adv = [0; 31];
    let service = 0x5aab0001_9440_4c1a_8b1e_2008930d1a60u128.to_le_bytes();
    let adv_len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteServiceUuids128(&[service]),
        ],
        &mut adv,
    )?;
    let mut scan = [0; 31];
    let scan_len = AdStructure::encode_slice(&[AdStructure::CompleteLocalName(NAME.as_bytes())], &mut scan)?;
    let advertiser = peripheral
        .advertise(
            &Default::default(),
            Advertisement::ConnectableScannableUndirected { adv_data: &adv[..adv_len], scan_data: &scan[..scan_len] },
        )
        .await?;
    Ok(advertiser.accept().await?.with_attribute_server(server)?)
}

/// Notifies frames in batches, and the counters once a second.
async fn stream(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>, frames: &mut Frames) {
    let mut seq = 0u8;
    let mut next_status = Instant::now();
    let mut held = None;
    loop {
        if Instant::now() >= next_status {
            next_status = Instant::now() + Duration::from_secs(1);
            if server.link.stream.notify_raw(conn, &sampler::status().to_bytes(), false).await.is_err() {
                return;
            }
        }
        let first = match held.take() {
            Some(frame) => frame,
            None => match with_deadline(next_status, frames.next()).await {
                Ok(frame) => frame,
                Err(_) => continue,
            },
        };
        let mut batch = Batch::new(seq);
        seq = seq.wrapping_add(1);
        batch.push(&first);
        let deadline = Instant::now() + BATCH_WAIT;
        while let Ok(frame) = with_deadline(deadline, frames.next()).await {
            if !batch.push(&frame) {
                held = Some(frame);
                break;
            }
        }
        if server.link.stream.notify_raw(conn, batch.bytes(), false).await.is_err() {
            return;
        }
    }
}

/// Answers the laptop until it disconnects.
async fn requests(
    server: &Server<'_>,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    updates: &mut Updates,
    sender: &mut Sender,
) {
    loop {
        let event = match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => return,
            GattConnectionEvent::Gatt { event } => event,
            _ => continue,
        };
        let mut after: Option<fn() -> !> = None;
        let reply = match event {
            GattEvent::Read(event) if event.handle() == server.link.info.handle => {
                let info = Info { trial: updates.trial, received: updates.received(), version: VERSION };
                // `accept_unprocessed` sends an empty value in trouble-host 0.8.
                server.set(&server.link.info, &info.to_bytes()).ok();
                event.accept()
            }
            GattEvent::Write(event) if event.handle() == server.link.chunk.handle => {
                event.with_data(|_, data| {
                    if let Some((offset, data)) = data.split_first_chunk() {
                        updates.chunk(u32::from_le_bytes(*offset), data);
                    }
                });
                event.accept_unprocessed()
            }
            GattEvent::Write(event) if event.handle() == server.link.command.handle => {
                let mut refusal = AttErrorCode::VALUE_NOT_ALLOWED;
                let ok = match event.with_data(|_, data| Command::parse(data)) {
                    Some(Command::Begin { len, tag }) => updates.begin(len, tag),
                    Some(Command::Commit { signature }) => {
                        let ok = updates.commit(&signature);
                        after = ok.then_some(restart);
                        ok
                    }
                    Some(Command::Confirm) => {
                        let ok = updates.confirm();
                        ON_TRIAL.store(updates.trial, Relaxed);
                        ok
                    }
                    Some(Command::SelfTest(mode)) => {
                        selftest::set(mode);
                        // Requests wait here, so none can rely on a speed the test made up.
                        Timer::after_millis(100).await;
                        true
                    }
                    Some(Command::Ask(request)) => match sender.ask(request).await {
                        Ok(()) => true,
                        Err(reason) => {
                            refusal = AttErrorCode::new(reason as u8);
                            false
                        }
                    },
                    Some(Command::UsbBoot) if cfg!(feature = "dev") => {
                        after = Some(usb_boot);
                        true
                    }
                    _ => false,
                };
                if ok { event.accept_unprocessed() } else { event.reject(refusal) }
            }
            other => other.accept(),
        };
        if let Ok(reply) = reply {
            reply.send().await;
        }
        if let Some(leave) = after {
            Timer::after_millis(300).await; // let the reply out first
            leave();
        }
    }
}

fn restart() -> ! {
    RUNNING.write_value(0);
    cortex_m::peripheral::SCB::sys_reset()
}

/// Restart as a USB drive, ready for a new image.
fn usb_boot() -> ! {
    RUNNING.write_value(0);
    embassy_rp::rom_data::reset_to_usb_boot(0, 0);
    loop {
        cortex_m::asm::nop();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    if cfg!(feature = "dev") && !ON_TRIAL.load(Relaxed) { usb_boot() } else { restart() }
}
