use saab_core::can::Frame;
use saab_core::wire::{Bus, Stamped, Status};
use saab_link::car::*;

fn f(ms: u32, id: u32, data: &[u8]) -> Stamped {
    Stamped { ms, bus: Bus::Body, frame: Frame::new(id, false, data) }
}

fn value(id: u32, data: &[u8], name: &str) -> String {
    decode(id, data).into_iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no {name}")).value
}

#[test]
fn decodes_ignition_and_battery() {
    // Recorded from the car: key on, cranking, then charging.
    assert_eq!(value(0x060, &[0x00, 0xA0, 0x5A], "ignition"), "on");
    assert_eq!(value(0x060, &[0x00, 0xE0, 0x47], "ignition"), "cranking");
    assert_eq!(value(0x060, &[0x00, 0x60, 0x7B], "ignition"), "on");
    assert_eq!(value(0x060, &[0x00, 0x00, 0x7B], "ignition"), "off");
    assert_eq!(value(0x060, &[0x00, 0xA0, 0x5A], "battery"), "12.0 V");
    assert_eq!(value(0x060, &[0x00, 0xE0, 0x47], "battery"), "10.1 V");
    assert_eq!(value(0x060, &[0x00, 0xA0, 0x6D], "battery"), "13.9 V");
}

#[test]
fn decodes_each_opening() {
    for (bit, name) in
        ["driver door", "passenger door", "rear left door", "rear right door", "trunk", "hood"].iter().enumerate()
    {
        assert_eq!(value(0x490, &[1 << bit, 0], name), "open");
        assert_eq!(value(0x490, &[0, 0], name), "closed");
    }
}

#[test]
fn decodes_locks_and_door_faults() {
    assert_eq!(value(0x320, &[1, 0, 0, 0, 0, 0], "driver lock state"), "locked");
    assert_eq!(value(0x330, &[1, 0x10], "passenger lock state"), "locked");
    assert_eq!(value(0x091, &[0x60, 0x80, 0, 0], "brake pedal"), "pressed");
    assert_eq!(value(0x320, &[1, 0, 0, 0, 0, 0x40], "driver door module"), "FAULT");
    assert_eq!(value(0x330, &[0x02, 0x10], "passenger door module"), "FAULT");
    assert_eq!(value(0x350, &[1, 0, 0], "rear right door module"), "ok");
}

#[test]
fn decodes_engine_data_and_temperature() {
    // Recorded from the car: cranking, then a cold idle.
    let cranking = [0x01, 0x00, 0x02, 0xA6, 0x00, 0x00, 0x53];
    let idle = [0x03, 0x00, 0x16, 0xA8, 0x00, 0x00, 0x2E];
    assert_eq!(value(0x108, &cranking, "engine"), "stopped");
    assert_eq!(value(0x108, &cranking, "engine speed"), "169 rpm");
    assert_eq!(value(0x108, &idle, "engine"), "running");
    assert_eq!(value(0x108, &[0x01, 0, 0x29, 0xF8, 0, 0, 0x30], "engine"), "running", "revving clears bit 1");
    assert_eq!(value(0x108, &idle, "engine speed"), "1450 rpm");
    assert_eq!(value(0x108, &idle, "road speed"), "0.0 km/h");
    assert_eq!(value(0x108, &idle, "intake pressure"), "46 kPa");
    assert_eq!(value(0x170, &[0x04, 0x53, 0x15], "coolant temperature"), "43 °C");
    assert_eq!(value(0x520, &[0x07, 0x05, 0x07, 0x13, 0x01, 0x3A], "clock"), "19:01:58");
    assert_eq!(value(0x445, &[0, 0x64, 0, 0], "outside temperature"), "10.0 °C");
}

#[test]
fn decodes_module_health() {
    assert_eq!(value(0x573, &[0x20], "driver door module health"), "ok");
    assert_eq!(value(0x573, &[0x40], "driver door module health"), "reports state 2");
}

#[test]
fn short_or_unknown_messages_decode_to_nothing_rather_than_panic() {
    for id in 0..0x800 {
        for len in 0..=8 {
            decode(id, &vec![0xFF; len]);
        }
    }
    assert!(decode(0x490, &[]).is_empty());
    assert!(decode(0x7AA, &[1, 2, 3]).is_empty());
}

#[test]
fn state_changes_become_events_but_fast_gauges_do_not() {
    let mut car = Car::default();
    car.observe(f(0, 0x490, &[0, 0]));
    car.observe(f(500, 0x490, &[0, 0]));
    car.observe(f(1000, 0x490, &[1, 0]));
    car.observe(f(1100, 0x108, &[3, 0, 0x16, 0xA8, 0, 0, 0]));
    car.observe(f(1200, 0x108, &[3, 0, 0x16, 0x20, 0, 0, 0]));
    let events: Vec<_> = car.events().map(|e| (e.ms, e.name, e.from.as_str(), e.to.as_str())).collect();
    assert_eq!(events, [(1000, "driver door", "closed", "open")]);
}

#[test]
fn what_changed_ignores_bits_that_were_already_busy() {
    let mut car = Car::default();
    for i in 0..40u32 {
        car.observe(f(i * 500, 0x520, &[0, 0, 0, 0, 0, i as u8 & 0x3F])); // the clock
        car.observe(f(i * 500, 0x7A0, &[if i < 20 { 0 } else { 0x04 }, 9])); // unknown, changes at 10 s
    }
    let changes = car.changes(car.now_ms(), 10_000);
    let ids: Vec<_> = changes.iter().map(|c| c.id).collect();
    assert!(ids.contains(&0x7A0), "{changes:?}");
    let c = changes.iter().find(|c| c.id == 0x7A0).unwrap();
    assert_eq!((c.first_ms, c.bits.as_slice()), (10_000, &[0x04, 0][..]));
}

#[test]
fn a_message_never_seen_before_counts_as_a_change() {
    let mut car = Car::default();
    car.observe(f(0, 0x060, &[0, 0, 0x7B]));
    car.observe(f(20_000, 0x7B0, &[1]));
    assert_eq!(car.changes(car.now_ms(), 5_000)[0].id, 0x7B0);
}

#[test]
fn nothing_has_changed_lately_on_a_bus_that_went_to_sleep() {
    let mut car = Car::default();
    car.observe(f(1000, 0x490, &[0, 0]));
    car.observe(f(2000, 0x490, &[1, 0]));
    assert!(car.changes(60_000, 5_000).is_empty());
}

#[test]
fn restarting_the_pico_starts_a_fresh_history() {
    let mut car = Car::default();
    car.observe(f(90_000, 0x490, &[1, 0]));
    car.observe(f(100, 0x490, &[0, 0]));
    assert_eq!(car.events().count(), 0);
    assert_eq!(car.messages().next().unwrap().1.count, 1);
}

#[test]
fn diagnosis_explains_common_wiring_mistakes() {
    let s =
        |frames, errors, min, max| Status { frames, errors, bus_min_mv: min, bus_max_mv: max, ..Default::default() };
    let say = |now: Status| diagnose(&Status::default(), &now);
    assert!(say(s(100, 0, 0, 4100)).contains("Receiving"));
    assert!(say(s(0, 0, 0, 40)).contains("asleep"));
    assert!(say(s(0, 0, 11_900, 12_200)).contains("pin 16"));
    assert!(say(s(0, 0, 4430, 4660)).contains("not connected"));
    assert!(say(s(0, 50, 0, 4100)).contains("corrupted"));
    assert!(say(s(0, 0, 0, 1500)).contains("weak"));
    assert!(say(Status { overruns: 9, ..s(100, 0, 0, 4100) }).contains("fell behind"));
}

#[test]
fn everything_marked_confirmed_in_the_database_is_a_reading_the_decoder_produces() {
    for (&id, entry) in DATABASE.iter() {
        let names: Vec<_> = decode(id, &[0; 8]).iter().map(|r| r.name).collect();
        for name in entry.confirmed.keys() {
            assert!(entry.heard && names.contains(&name.as_str()), "{id:03X} {name}");
        }
    }
    assert_eq!(topic(0x490), "doors, trunk, hood");
}

#[test]
fn decodes_the_controls_worked_in_the_first_sequence() {
    for (id, off, on, name) in [
        (0x300, &[0x00, 0x20, 0x00][..], &[0x00, 0x10, 0x00][..], "headlights"),
        (0x370, &[0x00, 0x80, 0, 0], &[0x40, 0x80, 0, 0], "front fog lights"),
        (0x370, &[0x00, 0x80, 0, 0], &[0x01, 0x80, 0, 0], "reverse gear"),
        (0x380, &[0x20, 0x00, 0, 0, 0, 1], &[0x20, 0x20, 0, 0, 0, 1], "rear fog lights"),
        (0x400, &[0x10, 0, 0x76], &[0x08, 0, 0x76], "air conditioning"),
        (0x460, &[0, 0, 0, 0, 0x1A], &[0x40, 0, 0, 0, 0x1A], "night panel"),
        (0x091, &[0x60, 0, 0, 0], &[0x60, 0x20, 0, 0], "cruise control"),
    ] {
        assert_ne!(value(id, on, name), "off", "{name}");
        assert_eq!(value(id, off, name), "off", "{name}");
    }
    assert_eq!(value(0x300, &[0, 0x0A, 0], "dimmer button"), "down");
    assert_eq!(value(0x300, &[0, 0x09, 0], "dimmer button"), "up");
}
