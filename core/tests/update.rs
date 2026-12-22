use saab_core::request::Request;
use saab_core::update::*;

/// Stands in for the Pico: feeds chunks in and collects what would be written to flash.
#[derive(Default)]
struct Pico {
    rx: Assembler,
    flash: Vec<u8>,
}

impl Pico {
    fn chunk(&mut self, offset: usize, data: &[u8]) {
        if let Some((at, sector)) = self.rx.chunk(offset as u32, data) {
            assert_eq!(at as usize, self.flash.len());
            self.flash.extend_from_slice(sector);
        }
    }
}

fn image(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 256) as u8).collect()
}

const TAG: [u8; 8] = *b"build001";

#[test]
fn whole_image_arrives_in_order() {
    for len in [1, 235, 4095, 4096, 4097, 8192, 50_001] {
        let (img, mut pico) = (image(len), Pico::default());
        assert!(pico.rx.begin(len as u32, TAG));
        while !pico.rx.complete() {
            let at = pico.rx.received() as usize;
            pico.chunk(at, chunk_at(&img, at));
        }
        assert_eq!(pico.rx.received(), len as u32);
        assert!(pico.rx.complete());
        assert_eq!(pico.flash, img, "len {len}");
    }
}

#[test]
fn lost_and_repeated_chunks_are_ignored_until_the_right_one_comes() {
    let (img, mut pico) = (image(10_000), Pico::default());
    pico.rx.begin(10_000, TAG);
    pico.chunk(0, &img[..200]);
    pico.chunk(400, &img[400..600]); // 200..400 was lost
    pico.chunk(0, &img[..200]); // repeat
    assert_eq!(pico.rx.received(), 200);
    while !pico.rx.complete() {
        let at = pico.rx.received() as usize;
        pico.chunk(at, chunk_at(&img, at));
    }
    assert_eq!(pico.flash, img);
}

#[test]
fn beginning_the_same_image_again_resumes_and_a_new_one_restarts() {
    let mut pico = Pico::default();
    pico.rx.begin(10_000, TAG);
    pico.chunk(0, &[1; 200]);
    pico.rx.begin(10_000, TAG);
    assert_eq!(pico.rx.received(), 200);
    pico.rx.begin(10_000, *b"build002");
    assert_eq!(pico.rx.received(), 0);
}

#[test]
fn oversized_or_empty_images_are_refused() {
    let mut rx = Assembler::default();
    assert!(!rx.begin(0, TAG));
    assert!(!rx.begin(MAX_IMAGE + 1, TAG));
    assert!(rx.begin(MAX_IMAGE, TAG));
}

#[test]
fn nothing_is_accepted_past_the_end_or_before_the_start() {
    let mut rx = Assembler::default();
    assert!(rx.chunk(0, &[1, 2, 3]).is_none());
    assert!(!rx.complete());
    rx.begin(4, TAG);
    assert!(rx.chunk(0, &[0; 5]).is_none());
    assert_eq!(rx.received(), 0);
}

#[test]
fn a_chunk_across_a_sector_boundary_is_refused() {
    let mut pico = Pico::default();
    pico.rx.begin(10_000, TAG);
    for at in (0..4000).step_by(200) {
        pico.chunk(at, &[0; 200]);
    }
    pico.chunk(4000, &[0; 97]);
    assert_eq!(pico.rx.received(), 4000);
}

#[test]
fn commands_round_trip() {
    for c in [
        Command::Begin { len: 123_456, tag: TAG },
        Command::Commit { signature: [7; 64] },
        Command::Confirm,
        Command::SelfTest(SelfTest::Off),
        Command::SelfTest(SelfTest::Deaf),
        Command::Ask(Request::Live(0x0C)),
        Command::Ask(Request::Codes),
        Command::UsbBoot,
    ] {
        assert_eq!(Command::parse(&c.to_bytes()), Some(c));
    }
    for bad in [&[][..], &[0], &[1, 2, 3], &[2; 10], &[99], &[4], &[4, 7], &[6, 9, 0], &[6, 2, 1]] {
        assert_eq!(Command::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn info_round_trips() {
    let i = Info { trial: true, received: 4096, version: "0.1.0+abc1234" };
    assert_eq!(Info::parse(&i.to_bytes()), Some(i));
    assert_eq!(Info::parse(&[0, 1]), None);
}
