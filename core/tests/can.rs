use saab_core::can::*;

/// Render bits as ADC samples: dominant (false) is a high bus voltage.
fn samples(bits: &[bool], high_mv: u32, per_bit: usize) -> Vec<u16> {
    bits.iter().flat_map(|&b| std::iter::repeat_n(bus_mv_to_adc(if b { 0 } else { high_mv }), per_bit)).collect()
}

fn run(rx: &mut Receiver, samples: &[u16]) -> Vec<Result<Frame, FrameError>> {
    samples.iter().filter_map(|&s| rx.push(s)).collect()
}

fn idle() -> Vec<bool> {
    vec![true; 12]
}

fn on_wire(f: &Frame) -> Vec<bool> {
    let mut bits = idle();
    bits.extend(encode(f));
    bits.extend(idle());
    bits
}

#[test]
fn encodes_a_known_frame() {
    // Hand-checked: ID 0x000, no data. SOF + 11 ID + RTR/IDE/r0 + 4 DLC = 19 zeros and CRC 0,
    // so 34 dominant bits with a recessive stuff bit after every fifth.
    let bits = encode(&Frame::new(0, false, &[]));
    assert_eq!(&bits[..12], &[false, false, false, false, false, true, false, false, false, false, false, true]);
    assert_eq!(bits.len(), 34 + 6 + 10); // stuffed body, then CRC delimiter, ACK, ACK delimiter, 7 EOF
}

#[test]
fn round_trips_door_frame() {
    let f = Frame::new(0x320, false, &[1, 0, 0, 0, 0, 0]);
    assert_eq!(run(&mut Receiver::new(), &samples(&on_wire(&f), 4000, 10)), [Ok(f)]);
}

#[test]
fn round_trips_every_length_and_awkward_payloads() {
    for len in 0..=8 {
        for fill in [0x00, 0xFF, 0x55, 0xF8, 0x1F] {
            for id in [0x000, 0x060, 0x490, 0x7FF] {
                let f = Frame::new(id, false, &vec![fill; len]);
                assert_eq!(run(&mut Receiver::new(), &samples(&on_wire(&f), 4000, 10)), [Ok(f.clone())], "{f:?}");
            }
        }
    }
}

#[test]
fn round_trips_extended_id() {
    let f = Frame::new(0x1ABC_DE42, true, &[1, 2, 3]);
    assert_eq!(run(&mut Receiver::new(), &samples(&on_wire(&f), 4000, 10)), [Ok(f)]);
}

#[test]
fn decodes_wake_up_frames_sent_at_battery_voltage() {
    let f = Frame::new(0x100, false, &[]);
    assert_eq!(run(&mut Receiver::new(), &samples(&on_wire(&f), 13_800, 10)), [Ok(f)]);
}

#[test]
fn decodes_back_to_back_frames() {
    let (a, b) = (Frame::new(0x320, false, &[1; 6]), Frame::new(0x490, false, &[2, 0]));
    let mut bits = idle();
    bits.extend(encode(&a));
    bits.extend([true; 3]); // minimum gap allowed between frames
    bits.extend(encode(&b));
    bits.extend(idle());
    assert_eq!(run(&mut Receiver::new(), &samples(&bits, 4000, 10)), [Ok(a), Ok(b)]);
}

#[test]
fn tolerates_clock_drift() {
    let f = Frame::new(0x108, false, &[0x01, 0x03, 0x52, 0x03, 0xE8, 0x00]);
    for step in [0.985, 1.015] {
        let bits = on_wire(&f);
        let s = samples(&bits, 4000, 10);
        let skewed: Vec<u16> =
            (0..).map(|i| (i as f64 * step) as usize).take_while(|&i| i < s.len()).map(|i| s[i]).collect();
        assert_eq!(run(&mut Receiver::new(), &skewed), [Ok(f.clone())], "clock x{step}");
    }
}

#[test]
fn ignores_noise_below_the_threshold() {
    let noisy: Vec<u16> = (0..5000).map(|i| bus_mv_to_adc([0, 700, 1500, 1900][i % 4])).collect();
    assert_eq!(run(&mut Receiver::new(), &noisy), []);
}

#[test]
fn reports_a_corrupted_frame_then_recovers() {
    let f = Frame::new(0x320, false, &[0x55; 6]);
    let mut bad = encode(&f);
    bad[30] = !bad[30];
    let mut bits = idle();
    bits.extend(bad);
    bits.extend(on_wire(&f));
    let got = run(&mut Receiver::new(), &samples(&bits, 4000, 10));
    assert!(got[0].is_err(), "{got:?}");
    assert_eq!(got.last(), Some(&Ok(f)));
}

#[test]
fn joining_mid_frame_never_invents_a_frame() {
    let f = Frame::new(0x320, false, &[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]);
    let bits = encode(&f);
    for cut in 1..bits.len() - 11 {
        let mut b = bits[cut..].to_vec();
        b.extend(on_wire(&f));
        assert_eq!(run(&mut Receiver::new(), &samples(&b, 4000, 10)), [Ok(f.clone())], "cut at {cut}");
    }
}

#[test]
fn a_bus_stuck_high_yields_nothing() {
    assert_eq!(run(&mut Receiver::new(), &vec![bus_mv_to_adc(12_000); 10_000]), []);
}

#[test]
fn voltage_conversion_matches_the_100k_20k_divider() {
    // 6:1 divider into a 3.3 V, 12-bit ADC.
    assert_eq!(bus_mv_to_adc(0), 0);
    assert_eq!(adc_to_bus_mv(4095), 19_800);
    assert!(adc_to_bus_mv(bus_mv_to_adc(4000)).abs_diff(4000) < 10);
    assert_eq!(bus_mv_to_adc(40_000), 4095);
}

#[test]
fn thins_each_message_separately() {
    let mut t = Thinner::new();
    let passed = |t: &mut Thinner, id| (1000..2000).step_by(10).filter(|&ms| t.pass(id, ms)).count();
    assert_eq!(passed(&mut t, 0x110), 20);
    assert_eq!(passed(&mut t, 0x120), 20);
}

#[test]
fn passes_every_diagnostic_reply() {
    let mut t = Thinner::new();
    assert!((0..5).all(|_| t.pass(0x7E8, 1000)));
}

#[test]
fn transmitted_words_decode_once_acknowledged() {
    for fill in [0x00, 0x0C, 0xFF, 0x55] {
        let f = Frame::new(0x7E0, false, &[fill; 8]);
        let words = transmit_words(&f);
        assert_eq!(words.last().unwrap() & 1, 1, "must leave the bus recessive");
        let sent = words.iter().flat_map(|w| (0..32).rev().map(move |i| w >> i & 1 == 1));
        let mut rx = BitDecoder::new();
        let bits = idle().into_iter().chain(sent).chain([false]).chain(idle());
        assert_eq!(bits.filter_map(|b| rx.push(b)).collect::<Vec<_>>(), [Ok(f)]);
    }
}
