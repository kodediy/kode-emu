use super::*;

const ID: [u8; 5] = [0x12, 0x34, 0x56, 0x78, 0x9A];

/// The front end reading what is in front, its carrier just on.
fn reading(front: Front, khz: f64) -> Rfid {
    let mut r = Rfid::default();
    r.pull(0, false, &[]);
    r.put(0, front);
    let ns = (1.0e6 / khz) as u64;
    r.carrier(1_000_000, ns, ns / 2);
    r.edge = u64::MAX / 2; // and it goes on
    r
}

/// The voltage at the converter each period, for so many of them.
fn volts(r: &mut Rfid, from: u64, periods: usize) -> Vec<u32> {
    let c = r.at(from);
    (0..periods).map(|_| c.step().1).collect()
}

/// As a decoder does: over or under the middle, in runs.
fn decoded(mv: &[u32]) -> Option<Said> {
    let middle = (mv.iter().min()? + mv.iter().max()?) / 2;
    let runs: Vec<u32> = mv.chunk_by(|a, b| (*a > middle) == (*b > middle)).map(|r| r.len() as u32).collect();
    code::read(&runs)
}

#[test]
fn at_rest_and_with_nothing_in_front_the_converter_reads_the_amplifier_s_middle() {
    let mut r = Rfid::default();
    assert_eq!(r.tick(0).len(), 1, "once");
    assert!(r.tick(1_000_000).is_empty());
    let mut r = reading(Front::Nothing, 125.0);
    let mv = volts(&mut r, 1_000_000, 400_000);
    assert_eq!(mv[100], 1244, "the carrier's coming is a step the coupling lets through");
    assert_eq!(*mv.last().unwrap(), 622);
}

#[test]
fn each_card_is_in_the_voltage_once_the_front_end_has_settled() {
    for (front, khz, said) in [
        (Front::em4100(ID), 125.0, Said::Em4100(ID)),
        (Front::fdx_b(724, 98_100_123_456), 134.2, Said::FdxB { country: 724, animal: 98_100_123_456 }),
        (Front::fdx_b(724, 98_100_123_456), 125.0, Said::FdxB { country: 724, animal: 98_100_123_456 }),
        (Front::hid(code::hid_26(118, 1603)), 125.0, Said::Hid(code::hid_26(118, 1603))),
    ] {
        let mut r = reading(front, khz);
        let mv = volts(&mut r, 300_000_000, 15_000);
        assert_eq!(decoded(&mv), Some(said), "at {khz} kHz");
    }
}

#[test]
fn with_the_transistor_on_no_card_gets_through() {
    let mut r = reading(Front::em4100(ID), 125.0);
    r.pull(2_000_000, true, &[]);
    let mv = volts(&mut r, 800_000_000, 10_000);
    assert!(mv.is_sorted(), "it only settles");
}

#[test]
fn any_load_goes_through_and_not_only_a_card_s() {
    let mut r = reading(Front::Load(vec![700, 1300, 400, 600]), 125.0);
    let mv = volts(&mut r, 300_000_000, 2_000);
    let runs: Vec<usize> = mv.chunk_by(|a, b| (*a > 622) == (*b > 622)).map(<[u32]>::len).collect();
    assert!(runs.len() >= 18, "{runs:?}");
    // 700 us are 87 periods, more or less what the slopes take.
    assert!(runs[1..5].iter().any(|n| n.abs_diff(87) < 8), "{runs:?}");
}

/// kode-sdk's writer: the carrier's timer held for each gap.
#[test]
fn a_blank_card_is_written_by_the_gaps_in_the_carrier() {
    let mut r = reading(Front::Blank(Box::new(T5577::new(&[]))), 125.0);
    let mut t = 5_000_000;
    let gap = |r: &mut Rfid, t: &mut u64, us: u64| {
        r.edge = *t;
        r.stop();
        r.tick(*t);
        *t += us * 1000;
        r.carrier(*t, 8000, 4000);
        r.edge = u64::MAX / 2;
        r.tick(*t);
    };
    let words: Vec<u32> =
        code::em4100(ID).chunks(32).map(|w| w.iter().fold(0, |v, b| v << 1 | u32::from(*b))).collect();
    for (block, data) in [(0u32, 0x0014_8040), (1, words[0]), (2, words[1])] {
        t += 1_000_000;
        gap(&mut r, &mut t, 240);
        let mut bits = vec![true, false, false];
        bits.extend(code::bits_of([data]));
        bits.extend((0..3).rev().map(|i| block >> i & 1 == 1));
        for b in bits {
            t += if b { 448_000 } else { 192_000 };
            gap(&mut r, &mut t, 144);
        }
        t += 6_600_000;
    }
    // Out of the block it was written, to all of them.
    gap(&mut r, &mut t, 240);
    for us in [448_000, 192_000] {
        t += us;
        gap(&mut r, &mut t, 144);
    }
    for _ in 0..100 {
        t += 1_000_000;
        r.tick(t);
    }
    let card = r.take_written().expect("written, and left alone");
    assert_eq!(card.pages[0][..3], [0x0014_8040, words[0], words[1]]);
    let mv = volts(&mut r, t + 400_000_000, 10_000);
    assert_eq!(decoded(&mv), Some(Said::Em4100(ID)));
}

#[test]
fn a_reader_in_front_squares_its_field_and_reads_the_dot_s_pulls() {
    let mut r = Rfid::default();
    r.pull(0, false, &[]);
    r.put(0, Front::Reader(125.0));
    assert!(r.tick(0).len() >= 3, "edges, some ms ahead");
    let mut e = Emitter::new(code::em4100(ID), 64, Modulation::Manchester);
    let load: Vec<bool> = (0..20_000).map(|_| e.step()).collect();
    let widths: Vec<u32> = load.chunk_by(|a, b| a == b).map(|r| r.len() as u32 * 8000).collect();
    r.pull(1_000_000, load[0], &widths);
    assert_eq!(r.take_said(), vec![Said::Em4100(ID)]);
}

#[test]
fn a_reader_reads_what_the_chip_plays_by_itself() {
    let mut e = Emitter::new(code::em4100(ID), 64, Modulation::Manchester);
    // Once round, a bit for each period of the field.
    let bits: Vec<bool> = (0..64 * 64).map(|_| e.step()).collect();
    for bit_ns in [None, Some(8000.0)] {
        let mut r = Rfid::default();
        r.put(0, Front::Reader(125.0));
        r.play(1_000_000, Some(Played { bits: bits.clone(), bit_ns, looped: true }));
        (1..200).for_each(|ms| drop(r.tick(ms * 1_000_000)));
        assert_eq!(r.take_said(), vec![Said::Em4100(ID)]);
        // The program's own pin waits, and has it back.
        r.pull(200_000_000, false, &[]);
        r.play(201_000_000, None);
        assert!(!r.known.back().unwrap().1.pull);
        // Once is once.
        r.put(201_000_000, Front::Reader(125.0));
        r.play(202_000_000, Some(Played { bits: bits.clone(), bit_ns, looped: false }));
        (203..500).for_each(|ms| drop(r.tick(ms * 1_000_000)));
        assert_eq!(r.take_said(), vec![]);
    }
}

#[test]
fn a_pin_that_moves_takes_back_what_was_queued_after_it() {
    let mut r = reading(Front::em4100(ID), 125.0);
    for ms in 1..40 {
        r.tick(ms * 1_000_000);
    }
    assert!(r.known.back().unwrap().0 > 55_000_000);
    r.edge = 39_500_000;
    r.stop();
    assert_eq!(r.known.back().unwrap().0 / 100_000, 395);
    assert!(!r.tick(39_500_000).is_empty());
}

#[test]
fn the_carrier_is_its_edges_whatever_makes_them() {
    let mut r = Rfid::default();
    r.put(0, Front::Nothing);
    let mut widths = vec![4000; 99];
    widths.push(148_000);
    widths.extend([3687, 3750, 3750].repeat(20));
    r.bridge(1_000_000, true, &widths);
    let back = r.known.back().unwrap();
    assert_eq!(back.0, 1_000_000 + 99 * 4000 + 148_000, "on again after the gap, at another pace");
    assert!(back.1.carrier.unwrap().0.abs_diff(7458) < 10);
    r.tick(1_800_000);
    assert!(r.known.back().unwrap().1.carrier.is_some());
    r.tick(5_000_000);
    assert_eq!(r.known.back().unwrap().1.carrier, None, "no more edges");
}
