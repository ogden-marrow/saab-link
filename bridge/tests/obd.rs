use saab_core::request::Request;
use saab_link::obd::*;

fn done(step: Step) -> Vec<u8> {
    let Step::Done(bytes) = step else { panic!("not finished") };
    bytes
}

#[test]
fn reads_live_values() {
    let read = |what: &str, frame: &[u8]| {
        let request = parse(what).unwrap();
        explain(request, &done(Answer::default().push(frame).unwrap())).unwrap()
    };
    assert_eq!(read("engine speed", &[4, 0x41, 0x0C, 0x0D, 0x48, 0, 0, 0]), "engine speed: 850.00 rpm");
    assert_eq!(
        read("Ignition timing", &[3, 0x41, 0x0E, 0x94, 0, 0, 0, 0]),
        "ignition timing: 10.00 ° before top dead centre"
    );
    assert_eq!(read("lambda", &[6, 0x41, 0x34, 0x80, 0, 0x80, 0, 0]), "lambda: 1.00");
    assert_eq!(
        read("supported 01-20", &[6, 0x41, 0, 0x18, 0x10, 0, 1, 0]),
        "engine load, coolant temperature, engine speed, 20"
    );
}

#[test]
fn reads_trouble_codes() {
    let read = |answer: &[u8]| explain(Request::Codes, answer).unwrap();
    assert_eq!(read(&[0x43, 0]), "no trouble codes");
    assert_eq!(read(&[0x43, 2, 0x01, 0x33, 0xC1, 0x00]), "P0133, U0100");
}

#[test]
fn joins_a_long_answer() {
    let mut a = Answer::default();
    assert!(matches!(a.push(&[0x10, 8, 0x43, 3, 0x01, 0x33, 0x02, 0x34]).unwrap(), Step::Continue));
    assert_eq!(
        done(a.push(&[0x21, 0x03, 0x00, 0, 0, 0, 0, 0]).unwrap()),
        [0x43, 3, 0x01, 0x33, 0x02, 0x34, 0x03, 0x00]
    );
}

#[test]
fn notices_a_lost_part() {
    let mut a = Answer::default();
    a.push(&[0x10, 20, 0x43, 9, 0, 0, 0, 0]).unwrap();
    assert!(a.push(&[0x22, 0, 0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn reports_refusals_and_nonsense() {
    assert!(matches!(Answer::default().push(&[3, 0x7F, 0x01, 0x78, 0, 0, 0, 0]).unwrap(), Step::Wait));
    assert!(explain(Request::Codes, &[0x7F, 3, 0x22]).is_err());
    assert!(explain(Request::Live(0x0C), &[0x41, 0x0C, 1]).is_err());
    assert!(explain(Request::Live(0x0C), &[0x41, 0x0D, 1]).is_err());
    assert!(parse("unlock doors").is_err());
}
