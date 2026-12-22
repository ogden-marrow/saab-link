use saab_core::can::Frame;
use saab_core::request::*;

#[test]
fn only_read_requests_to_the_engine_computer_exist() {
    for kind in 0..=255 {
        for value in 0..=255 {
            let Some(r) = Request::parse([kind, value]) else { continue };
            assert_eq!(r.to_bytes(), [kind, value]);
            let f = r.frame();
            assert_eq!(f.id, 0x7E0);
            assert!(matches!(f.data[..2], [2, 1] | [1, 3] | [1, 7] | [0x30, 0]), "{f:?}");
        }
    }
}

#[test]
fn sends_only_while_the_car_says_it_stands_still() {
    let mut g = Guard::new();
    assert_eq!(g.check(5000, None), Err(Refusal::NotParked));
    assert_eq!(g.check(5000, Some(3999)), Err(Refusal::NotParked));
    assert_eq!(g.check(5000, Some(4000)), Ok(()));
}

#[test]
fn spaces_requests_out() {
    let mut g = Guard::new();
    assert_eq!(g.check(1000, Some(1000)), Ok(()));
    assert_eq!(g.check(1099, Some(1000)), Err(Refusal::TooSoon));
    assert_eq!(g.check(1100, Some(1000)), Ok(()));
}

#[test]
fn reads_standing_still_from_the_speed_message() {
    let says = |id, data: &[u8]| standing_still(&Frame::new(id, false, data));
    assert_eq!(says(0x108, &[3, 0, 0x0A, 0xDC, 0, 0, 0x2E]), Some(true));
    assert_eq!(says(0x108, &[3, 0, 0x0A, 0xDC, 0, 1, 0x2E]), Some(false));
    assert_eq!(says(0x108, &[3, 0]), Some(false));
    assert_eq!(says(0x109, &[0; 8]), None);
}

#[test]
fn refusals_survive_bluetooth() {
    for r in [Refusal::Locked, Refusal::NotParked, Refusal::TooSoon, Refusal::Busy, Refusal::NoEcho] {
        assert_eq!(Refusal::from_code(r as u8), Some(r));
    }
    assert_eq!(Refusal::from_code(0x13), None);
}
