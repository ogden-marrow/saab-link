use saab_core::can::Frame;
use saab_core::wire::*;

fn stamped(ms: u32, id: u32, data: &[u8]) -> Stamped {
    Stamped { ms, bus: Bus::Body, frame: Frame::new(id, false, data) }
}

#[test]
fn frames_round_trip() {
    let ext = Stamped { ms: u32::MAX, bus: Bus::Engine, frame: Frame::new(0x1ABC_DE42, true, &[9; 8]) };
    let frames = [stamped(5, 0x320, &[1, 0, 0, 0, 0, 0]), stamped(6, 0x100, &[]), ext];
    let mut b = Batch::new(42);
    frames.iter().for_each(|f| assert!(b.push(f)));
    assert_eq!(
        Packet::parse(b.bytes()),
        Some(Packet::Frames { seq: 42, frames: heapless::Vec::from_slice(&frames).unwrap() })
    );
}

#[test]
fn a_full_batch_refuses_more_and_still_parses() {
    let f = stamped(1, 0x7FF, &[0xFF; 8]);
    let mut b = Batch::new(0);
    let mut n = 0;
    while b.push(&f) {
        n += 1
    }
    assert!(n >= 5, "only {n} full frames fit");
    assert!(b.bytes().len() <= MAX_PACKET);
    let Some(Packet::Frames { frames, .. }) = Packet::parse(b.bytes()) else { panic!() };
    assert_eq!(frames.len(), n);
}

#[test]
fn a_batch_of_empty_frames_fits_the_parser() {
    let mut b = Batch::new(0);
    let mut n = 0;
    while b.push(&stamped(0, 0x100, &[])) {
        n += 1
    }
    let Some(Packet::Frames { frames, .. }) = Packet::parse(b.bytes()) else { panic!() };
    assert_eq!(frames.len(), n);
}

#[test]
fn status_round_trips() {
    let s = Status {
        uptime_ms: 1,
        frames: 2,
        errors: 3,
        dropped: 4,
        overruns: 5,
        bus_min_mv: 6,
        bus_max_mv: 13_800,
        engine_frames: 7,
        engine_errors: 8,
    };
    assert_eq!(Packet::parse(&s.to_bytes()), Some(Packet::Status(s)));
}

#[test]
fn garbage_is_rejected() {
    for bytes in [&[][..], &[9], &[1], &[1, 0, 1, 2], &[2, 0, 0], &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9]] {
        assert_eq!(Packet::parse(bytes), None, "{bytes:?}");
    }
}
