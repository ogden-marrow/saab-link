//! Listens to both of the Saab's buses and streams them over Bluetooth, in the same format as the Pico.
//!
//! This build cannot transmit to the car: neither CAN controller is connected to its transmit pin.
#![no_std]
#![no_main]

mod buses;

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, Timer, with_deadline};
use esp_backtrace as _;
use esp_hal::gpio::{AnyPin, Level, Output, OutputConfig};
use esp_hal::timer::timg::{MwdtStage, MwdtStageAction, TimerGroup};
use esp_radio::ble::controller::BleConnector;
use heapless::Vec;
use saab_core::update::Info;
use saab_core::wire::{Batch, MAX_PACKET, NAME};
use trouble_host::prelude::*;

esp_bootloader_esp_idf::esp_app_desc!();

const VERSION: &str = concat!("board ", env!("CARGO_PKG_VERSION"));
/// How long a frame may wait for others to share its packet.
const BATCH_WAIT: Duration = Duration::from_millis(40);

static CONNECTED: AtomicBool = AtomicBool::new(false);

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
}

/// Restarts the board if the firmware hangs. Fast blink: waiting for a connection. On: connected.
#[embassy_executor::task]
async fn supervisor(mut led: Output<'static>, timer: esp_hal::peripherals::TIMG1<'static>) {
    let mut watchdog = TimerGroup::new(timer).wdt;
    watchdog.set_timeout(MwdtStage::Stage0, esp_hal::time::Duration::from_secs(8));
    watchdog.set_stage_action(MwdtStage::Stage0, MwdtStageAction::ResetSystem);
    watchdog.enable();
    loop {
        watchdog.feed();
        if CONNECTED.load(Relaxed) {
            led.set_high()
        } else {
            led.toggle()
        }
        Timer::after_millis(250).await;
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    let p = esp_hal::init(esp_hal::Config::default());
    esp_alloc::heap_allocator!(size: 72 * 1024);
    esp_rtos::start(TimerGroup::new(p.TIMG0).timer0);

    let low = |pin: AnyPin<'static>| Output::new(pin, Level::Low, OutputConfig::default());
    let _remote_start = [low(p.GPIO10.into()), low(p.GPIO11.into())];
    spawner.spawn(supervisor(low(p.GPIO4.into()), p.TIMG1).unwrap());
    buses::start(
        spawner,
        buses::BodyPins { tx: p.GPIO23, rx: p.GPIO3, mode0: p.GPIO22, mode1: p.GPIO21 },
        buses::EnginePins { tx: p.GPIO20, rx: p.GPIO19, enable: p.GPIO18, silent: p.GPIO2 },
        p.TWAI0,
        p.TWAI1,
        low(p.GPIO5.into()),
    );

    let bluetooth = BleConnector::new(p.BT, Default::default()).expect("Bluetooth starts");
    serve(ExternalController::<_, 10>::new(bluetooth)).await;
}

async fn serve<C: Controller>(controller: C) {
    let mut address = [0; 6];
    address.copy_from_slice(esp_hal::efuse::base_mac_address().as_bytes());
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
                    buses::next().await;
                }
            };
            let Either::First(conn) = select(advertise(&mut peripheral, &server), discard).await;
            let Ok(conn) = conn else { continue };
            CONNECTED.store(true, Relaxed);
            select(requests(&server, &conn), stream(&server, &conn)).await;
            CONNECTED.store(false, Relaxed);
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
async fn stream(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>) {
    let mut seq = 0u8;
    let mut next_status = Instant::now();
    let mut held = None;
    loop {
        if Instant::now() >= next_status {
            next_status = Instant::now() + Duration::from_secs(1);
            if server.link.stream.notify_raw(conn, &buses::status().to_bytes(), false).await.is_err() {
                return;
            }
        }
        let first = match held.take() {
            Some(frame) => frame,
            None => match with_deadline(next_status, buses::next()).await {
                Ok(frame) => frame,
                Err(_) => continue,
            },
        };
        let mut batch = Batch::new(seq);
        seq = seq.wrapping_add(1);
        batch.push(&first);
        let deadline = Instant::now() + BATCH_WAIT;
        while let Ok(frame) = with_deadline(deadline, buses::next()).await {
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
async fn requests(server: &Server<'_>, conn: &GattConnection<'_, '_, DefaultPacketPool>) {
    loop {
        let event = match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => return,
            GattConnectionEvent::Gatt { event } => event,
            _ => continue,
        };
        if matches!(&event, GattEvent::Read(read) if read.handle() == server.link.info.handle) {
            server.set(&server.link.info, &Info { trial: false, received: 0, version: VERSION }.to_bytes()).ok();
        }
        if let Ok(reply) = event.accept() {
            reply.send().await;
        }
    }
}
