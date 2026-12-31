//! The chip driven as a driver would, register by register, with the time
//! that each thing takes.

use super::air::{crc_a, Frame, Tech};
use super::chip::{Clock, Probe, I2C_ADDR};
use super::crypto1::{successor, Crypto1};
use super::*;

const UID7: [u8; 7] = [0x04, 0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6];

/// The chip on its bus, and the clock.
struct Bus {
    chip: St25r3916,
    ns: u64,
    /// What each look at the interrupts found.
    seen: [u8; 4],
}

impl Bus {
    /// Its field on, set to read ISO 14443-A, every timer long.
    fn reader(tags: Vec<Tag>) -> Bus {
        let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
        b.chip.set_tags(tags);
        b.write(0x02, &[0x80]);
        b.wait(1_000);
        b.write(0x02, &[0xC0]);
        b.command(0xC8);
        b.wait(9_000);
        // No response after 20 ms (64/fc a step).
        b.write(0x10, &[0x10, 0x8C]);
        b.irqs();
        b
    }

    fn access(&mut self, transfers: &[&[u8]]) -> Vec<u8> {
        self.chip.advance(self.ns);
        self.chip.select(true);
        let out = transfers.iter().map(|t| self.chip.transfer(t)).last().unwrap();
        self.chip.select(false);
        out
    }

    fn write(&mut self, addr: u8, v: &[u8]) {
        self.access(&[&[addr], v]);
    }

    fn read(&mut self, addr: u8, n: usize) -> Vec<u8> {
        self.access(&[&[0x40 | addr], &vec![0; n]])
    }

    fn command(&mut self, c: u8) {
        self.access(&[&[c]]);
    }

    fn irqs(&mut self) -> [u8; 4] {
        self.seen = self.read(0x1A, 4).try_into().unwrap();
        self.seen
    }

    fn wait(&mut self, us: u64) {
        self.ns += us * 1000;
        self.chip.advance(self.ns);
    }

    /// Until the IRQ line rises by itself; microseconds.
    fn until_irq(&mut self) -> u64 {
        let at = self.chip.next_irq(1_000_000_000).expect("nothing will happen");
        assert!(at >= self.ns, "in the past");
        self.chip.advance(at - 100);
        assert!(!self.chip.irq_line(), "before it was said");
        let took = (at - self.ns) / 1000;
        self.ns = at;
        self.chip.advance(at);
        assert!(self.chip.irq_line(), "not when it was said");
        took
    }

    fn fifo(&mut self) -> Vec<u8> {
        let s = self.read(0x1E, 2);
        let n = usize::from(s[0]) | usize::from(s[1] >> 6) << 8;
        self.access(&[&[0x9F], &vec![0; n]])
    }

    /// @bits of @frame out, and what came back within 25 ms.
    fn send_bits(&mut self, frame: &[u8], bits: usize, crc: bool) -> Vec<u8> {
        self.command(0xDB);
        self.write(0x22, &(bits as u16).to_be_bytes());
        self.access(&[&[0x80], frame]);
        self.irqs();
        self.command(if crc { 0xC4 } else { 0xC5 });
        self.wait(25_000);
        self.irqs();
        self.fifo()
    }

    fn send(&mut self, frame: &[u8], crc: bool) -> Vec<u8> {
        self.send_bits(frame, frame.len() * 8, crc)
    }

    /// The same, for an answer with its CRC, which goes away.
    fn ask(&mut self, frame: &[u8]) -> Vec<u8> {
        let mut r = self.send(frame, true);
        assert_eq!(self.seen[2], 0, "no error in the answer to {frame:02X?}");
        r.truncate(r.len().saturating_sub(2));
        r
    }

    /// WUPA to SELECT: the UID and the SAK.
    fn select(&mut self) -> (Vec<u8>, u8) {
        self.command(0xDB);
        self.command(0xC7);
        self.wait(1_000);
        assert_eq!(self.fifo().len(), 2, "ATQA");
        let mut uid = vec![];
        for level in [0x93, 0x95, 0x97] {
            let cl = self.send(&[level, 0x20], false);
            let sak = self.ask(&[&[level, 0x70], &cl[..]].concat())[0];
            uid.extend(&cl[usize::from(sak & 4 != 0)..4]);
            if sak & 4 == 0 {
                return (uid, sak);
            }
        }
        panic!("a fourth level")
    }
}

fn tag(kind: &str, uid: &[u8], says: &str) -> Tag {
    Tag::of(kind, uid.to_vec(), Some(says)).unwrap()
}

#[test]
fn it_starts_as_its_data_sheet_says_and_its_oscillator_takes_its_time() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    b.command(0xC1);
    assert_eq!(b.read(0x3F, 1), [0x31]);
    assert_eq!(b.read(0x31, 1), [0], "no oscillator before en");
    b.write(0x02, &[0x80]);
    assert_eq!(b.irqs(), [0; 4]);
    assert!((600..900).contains(&b.until_irq()));
    assert_eq!(b.irqs(), [0x80, 0, 0, 0], "OSC");
    assert_eq!(b.irqs(), [0; 4], "read to clear");
    assert_eq!(b.read(0x31, 1), [0x10]);
    b.command(0xDF);
    b.until_irq();
    assert_eq!((b.read(0x25, 1), b.irqs()[1]), (vec![0x8C], 0x80), "3.3 V, and DCT");
    b.write(0x3F, &[0]);
    assert_eq!(b.read(0x3F, 1), [0x31], "it cannot be written");
}

#[test]
fn space_b_the_test_registers_and_the_pt_memory_are_not_space_a_s() {
    let mut b = Bus::reader(vec![]);
    b.access(&[&[0xFB], &[0x05, 0x55]]);
    assert_eq!(b.access(&[&[0xFC], &[0x41, 0]])[1], 0x40, "as the power leaves it");
    b.access(&[&[0xFC], &[0x02, 0x40]]);
    b.command(0xC1);
    assert_eq!(b.access(&[&[0xFC], &[0x42, 0]])[1], 0x40);
    b.access(&[&[0xFB], &[0x05, 0x55]]);
    assert_eq!(b.access(&[&[0xFB], &[0x45, 0]])[1], 0x55);
    assert_eq!((b.read(0x05, 1), b.read(0x01, 1)), (vec![0], vec![0]));
    assert!(b.chip.take_odd().is_empty(), "ST's own driver writes there");
    b.access(&[&[0xA0], &[1, 2, 3]]);
    b.access(&[&[0xA8], &[0x12, 0xFC]]);
    let pt = b.access(&[&[0xBF], &[0; 49]]);
    assert_eq!((&pt[1..4], &pt[16..18]), (&[1, 2, 3][..], &[0x12, 0xFC][..]), "after one byte that is nothing");
}

#[test]
fn the_irq_line_is_high_only_for_an_interrupt_that_is_not_masked() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    b.write(0x16, &[0xFF; 4]);
    b.write(0x02, &[0x80]);
    b.wait(1_000);
    assert!(!b.chip.irq_line(), "OSC pending, but masked");
    b.write(0x16, &[0x7F]);
    assert!(b.chip.irq_line());
    b.irqs();
    assert!(!b.chip.irq_line());
}

#[test]
fn a_question_with_no_answer_takes_the_time_its_timer_says() {
    let mut b = Bus::reader(vec![]);
    // 10 * 64/fc: some 47 us; and the general timer from the end of what is sent.
    b.write(0x10, &[0, 10]);
    b.command(0xC6);
    assert!((80..90).contains(&b.until_irq()), "a REQA is nine bits' time");
    assert_eq!(b.irqs(), [0x08, 0, 0, 0], "TXE");
    assert_eq!(b.until_irq(), 47);
    assert_eq!(b.irqs(), [0, 0x40, 0, 0], "NRE");
    b.write(0x13, &[0x06, 0x9F]);
    b.command(0xE0);
    assert_eq!(b.read(0x24, 1)[0] & 0x0F, 0x05, "it runs, and so does the mask of the receiver");
    assert_eq!(b.until_irq(), 1_000);
    assert_eq!(b.irqs(), [0, 0x20, 0, 0], "GPE");
}

#[test]
fn a_seven_byte_uid_is_read_through_two_cascade_levels() {
    let mut b = Bus::reader(vec![Tag::new(UID7.to_vec(), None).unwrap()]);
    b.command(0xC6);
    b.until_irq();
    b.irqs();
    assert_eq!(b.until_irq(), 86, "its answer begins 1172/fc after");
    assert_eq!(b.irqs()[0], 0x20, "RXS");
    b.wait(1_000);
    assert_eq!((b.irqs()[0], b.fifo()), (0x10, vec![0x44, 0x00]), "RXE, and the ATQA");
    let cl1 = b.send(&[0x93, 0x20], false);
    assert_eq!(cl1, [0x88, 0x04, 0xA1, 0xB2, 0x88 ^ 0x04 ^ 0xA1 ^ 0xB2]);
    b.command(0xC7);
    b.wait(1_000);
    assert!(b.fifo().is_empty(), "called in the middle of it, it starts over and says nothing");
    // HLTA, then only WUPA wakes it.
    assert_eq!(b.select(), (UID7.to_vec(), 0));
    assert!(b.send(&[0x50, 0x00], true).is_empty());
    b.command(0xC6);
    b.wait(21_000);
    assert_eq!(b.irqs()[1] & 0x40, 0x40, "a halted tag ignores REQA");
    assert_eq!(b.select(), (UID7.to_vec(), 0));
}

#[test]
fn two_tags_at_once_collide_and_each_is_picked_by_its_bits() {
    let (one, two) = ([0x11, 0x22, 0x33, 0x44], [0x11, 0x2A, 0x33, 0x44]);
    let mut b = Bus::reader(vec![tag("ntag213", &one, "one"), tag("classic1k", &two, "two")]);
    b.write(0x05, &[0x01]); // antcl
    b.write(0x0A, &[0x80]); // no CRC in these answers
    b.command(0xC7);
    b.wait(1_000);
    b.fifo();
    let cl = b.send(&[0x93, 0x20], false);
    assert_eq!((b.seen[0] & 0x14, cl[0]), (0x14, 0x11), "COL and RXE");
    assert_eq!(b.read(0x20, 1)[0], 3 << 4 | 3 << 1, "in the frame's fourth byte, its bit 3");
    // The bits known, and a one: 0x2A's.
    let rest = b.send_bits(&[0x93, 0x34, 0x11, 0x0A], 28, false);
    assert_eq!(b.seen[0] & 0x04, 0, "alone now");
    assert_eq!(rest.len(), 4);
    assert_eq!((rest[0] & 0xF0, rest[1], rest[2]), (0x20, 0x33, 0x44), "the rest, in its place");
    let bcc = two.iter().fold(0, |a, b| a ^ b);
    let sak = b.send(&[&[0x93, 0x70], &two[..], &[bcc]].concat(), true);
    assert_eq!(sak, [0x08, crc_a(&[8]) as u8, (crc_a(&[8]) >> 8) as u8]);
}

#[test]
fn an_ntag_is_read_written_locked_and_kept_behind_a_password() {
    let mut b = Bus::reader(vec![tag("ntag213", &UID7, "hola")]);
    b.select();
    let four = b.ask(&[0x30, 3]);
    assert_eq!(&four[..10], &[0xE1, 0x10, 0x12, 0x00, 0x03, 11, 0xD1, 0x01, 7, b'T']);
    assert_eq!(b.ask(&[0x60]), [0, 4, 4, 2, 1, 0, 0x0F, 3], "an NTAG213");
    assert_eq!(b.ask(&[0x3A, 4, 6]).len(), 12);
    // It says yes with four bits, which are no whole byte: the CRC's error too.
    let m = [3, 9, 0xD1, 1, 5, b'T', 2, b'e', b'n', b'k', b'd', 0xFE];
    for (i, p) in m.chunks(4).enumerate() {
        assert_eq!(b.send(&[&[0xA2, 4 + i as u8], p].concat(), true), [0x0A]);
        assert_eq!((b.seen[2], b.read(0x1F, 1)[0] & 0x0E), (0x80, 4 << 1));
    }
    assert_eq!(b.chip.tags()[0].says().as_deref(), Some("kd"));
    // Its number and its counter in its text, from page 5, the third byte.
    b.send(&[0xA2, 42, 0x10, 0, 0, 0], true);
    b.send(&[0xA2, 41, 0xE0, 0, 5, 0xFF], true);
    assert_eq!(b.ask(&[0x3A, 5, 10])[1..23], *b"T04A1B2C3D4E5F6x000001");
    b.send(&[0xA2, 41, 0, 0, 0, 0xFF], true);
    // Page 10 behind a password, to be read too.
    b.send(&[0xA2, 43, 1, 2, 3, 4], true);
    b.send(&[0xA2, 42, 0x80, 0, 0, 0], true);
    b.send(&[0xA2, 41, 4, 0, 0, 10], true);
    assert_eq!(b.send(&[0x30, 10], true), [0x04], "no");
    b.select();
    assert_eq!(b.ask(&[0x1B, 1, 2, 3, 4]), [0, 0], "PACK");
    assert_eq!(b.ask(&[0x30, 10]).len(), 16);
    // Static lock of page 4, for good.
    b.send(&[0xA2, 2, 0, 0, 0x10, 0], true);
    assert_eq!(b.send(&[0xA2, 4, 0, 0, 0, 0], true), [0x00]);
}

#[test]
fn a_long_frame_fills_the_fifo_and_the_water_level_says_so() {
    let mut b = Bus::reader(vec![tag("ntag216", &UID7, &"k".repeat(700))]);
    b.select();
    b.write(0x22, &24u16.to_be_bytes());
    b.command(0xDB);
    b.access(&[&[0x80], &[0x3A, 4, 200]]);
    b.irqs();
    b.command(0xC4);
    let mut all = vec![];
    for _ in 0..20 {
        b.until_irq();
        let i = b.irqs();
        if i[0] & 0x40 != 0 {
            all.extend(b.access(&[&[0x9F], &[0; 256]]));
        }
        if i[0] & 0x10 != 0 {
            break;
        }
    }
    all.extend(b.fifo());
    assert_eq!(all.len(), 197 * 4 + 2);
    assert!(Tech::A.checked(&all).is_some());
    // Nobody empties it: it overflows, and says so.
    b.command(0xDB);
    b.access(&[&[0x80], &[0x3A, 4, 200]]);
    b.command(0xC4);
    b.wait(100_000);
    assert_eq!(b.read(0x1E, 2), [0x00, 0x90], "512, and lost");
}

#[test]
fn a_raw_frame_has_its_parity_in_the_fifo_both_ways() {
    let mut b = Bus::reader(vec![tag("classic1k", &[1, 2, 3, 4], "")]);
    b.select();
    b.write(0x05, &[0xC0]);
    b.write(0x0A, &[0x80]);
    let bits = tag::to_air(&Frame::crc(Tech::A, &[0x60, 4]));
    let bytes: Vec<u8> =
        bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, x)| v | u8::from(*x) << i)).collect();
    let nonce = b.send_bits(&bytes, bits.len(), false);
    assert_eq!(
        (nonce.len(), b.seen[2], b.read(0x1F, 1)[0] & 0x0E),
        (5, 0, 4 << 1),
        "36 bits: four bytes and their parity"
    );
}

#[test]
fn set_default_puts_every_register_as_the_data_sheet_has_it() {
    let mut b = Bus::reader(vec![]);
    b.write(0x00, &[0xFF; 2]);
    b.write(0x0B, &[0xFF; 5]);
    b.command(0xC1);
    assert_eq!(b.read(0x00, 4), [0, 0, 0xC8, 0x08], "all but the operation control");
    assert_eq!(b.read(0x0B, 5), [0, 0x2D, 0xD8, 0, 0x0C]);
    assert_eq!(b.read(0x26, 6), [0x80, 0x80, 0x70, 0x60, 0x33, 0x22]);
    let in_b = |b: &mut Bus, at: u8, n: usize| b.access(&[&[0xFB], &[0x40 | at], &vec![0; n]]);
    assert_eq!(in_b(&mut b, 0x0B, 2), [0x0C, 0x93]);
    assert_eq!((in_b(&mut b, 0x15, 1), in_b(&mut b, 0x28, 2)), (vec![0x33], vec![0x10, 0x7C]));
}

#[test]
fn without_its_clock_it_takes_no_mode_but_measures() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    b.write(0x03, &[0x18]);
    assert_eq!(b.read(0x03, 1), [0x08]);
    b.command(0xC4);
    b.command(0xD3);
    b.wait(100);
    assert_eq!(b.irqs(), [0, 0x80, 0, 0], "DCT, and nothing was sent");
    assert_ne!(b.read(0x25, 1), [0]);
}

/// A reader of MIFARE Classic, over the air.
struct Keyed(Tag, Crypto1);

impl Keyed {
    fn open(mut t: Tag, uid: [u8; 4], key: [u8; 6], what: [u8; 2]) -> Result<Keyed, Box<Tag>> {
        for d in [&[0x93, 0x20][..], &[0x93, 0x70]] {
            if d[1] == 0x20 {
                t.hear(&Frame::short(7, 0x52)).unwrap();
            } else {
                let bcc = uid.iter().fold(0, |a, b| a ^ b);
                t.hear(&Frame::crc(Tech::A, &[d, &uid, &[bcc]].concat())).unwrap();
            }
        }
        let nonce: [u8; 4] = t.hear(&Frame::crc(Tech::A, &what)).unwrap().frame.bytes.try_into().unwrap();
        let mut c = Crypto1::new(key);
        for i in 0..4 {
            c.byte(uid[i] ^ nonce[i]);
        }
        let mut f = Frame::new(Tech::A, vec![]);
        for b in [9, 8, 7, 6] {
            f.bytes.push(b ^ c.byte(b));
            f.parity.push(air::odd(b) ^ c.peek());
        }
        for b in successor(nonce, 64) {
            f.bytes.push(b ^ c.byte(0));
            f.parity.push(air::odd(b) ^ c.peek());
        }
        match t.hear(&f) {
            Some(a) if a.frame.bytes.len() == 4 => {
                assert_eq!(c.over(&a.frame.bytes).0, successor(nonce, 96));
                Ok(Keyed(t, c))
            }
            _ => Err(Box::new(t)),
        }
    }

    fn ask(&mut self, d: &[u8]) -> Vec<u8> {
        let mut f = Frame::crc(Tech::A, d);
        for (b, p) in f.bytes.iter_mut().zip(&mut f.parity) {
            *b ^= self.1.byte(0);
            *p ^= self.1.peek();
        }
        match self.0.hear(&f) {
            Some(a) if a.frame.last == 4 => {
                vec![(0..4).fold(0, |v, i| v | u8::from((a.frame.bytes[0] >> i & 1 == 1) ^ self.1.bit(false)) << i)]
            }
            Some(a) => self.1.over(&a.frame.bytes).0,
            None => vec![],
        }
    }
}

#[test]
fn a_classic_opens_with_its_key_and_is_written_and_counts() {
    let uid = [1, 2, 3, 4];
    let ndef = [0xD3, 0xF7, 0xD3, 0xF7, 0xD3, 0xF7];
    let t = tag("classic1k", &uid, "hola");
    let t = Keyed::open(t, uid, [0xFF; 6], [0x60, 4]).err().expect("another key");
    let mut k = Keyed::open(*t, uid, ndef, [0x60, 4]).expect("its key");
    assert_eq!(&k.ask(&[0x30, 4])[..4], &[3, 11, 0xD1, 1]);
    let mut value = [0u8; 16];
    value[..12].copy_from_slice(&[5, 0, 0, 0, 0xFA, 0xFF, 0xFF, 0xFF, 5, 0, 0, 0]);
    value[12..].copy_from_slice(&[5, 0xFA, 5, 0xFA]);
    assert_eq!((k.ask(&[0xA0, 5]), k.ask(&value)), (vec![0xA], vec![0xA]));
    assert_eq!((k.ask(&[0xC1, 5]), k.ask(&[3, 0, 0, 0]), k.ask(&[0xB0, 5])), (vec![0xA], vec![], vec![0xA]));
    assert_eq!(k.ask(&[0x30, 5])[..5], [8, 0, 0, 0, 0xF7]);
    assert_eq!(k.ask(&[0x30, 8]), [0x4], "another sector is another key");
}

#[test]
fn a_type_4_over_a_and_b_goes_by_blocks() {
    let mut b = Bus::reader(vec![tag("type4a", &UID7, "hola")]);
    assert_eq!(b.select().1, 0x20);
    assert_eq!(b.ask(&[0xE0, 0x80])[0], 5, "the ATS");
    let aid = [2, 0x00, 0xA4, 0x04, 0x00, 0x07, 0xD2, 0x76, 0x00, 0x00, 0x85, 0x01, 0x01, 0x00];
    assert_eq!(b.ask(&aid), [2, 0x90, 0]);
    assert_eq!(b.ask(&[3, 0, 0xA4, 0, 0x0C, 2, 0xE1, 4]), [3, 0x90, 0]);
    assert_eq!(b.ask(&[2, 0, 0xB0, 0, 0, 4]), [2, 0, 11, 0xD1, 1, 0x90, 0]);
    assert_eq!(b.ask(&[0xB3]), [0xA2], "it is there");
    assert_eq!(b.ask(&[0xB2]), [2, 0, 11, 0xD1, 1, 0x90, 0], "once more");
    assert_eq!(b.ask(&[0xC2]), [0xC2]);

    let mut b = Bus::reader(vec![tag("type4b", &[9, 8, 7, 6], "hola")]);
    b.write(0x03, &[0x10]);
    assert!(b.send(&[5, 0, 0], true).is_empty(), "it does not take the field going away");
    b.write(0x03, &[0x14]);
    let atqb = b.ask(&[5, 0, 0]);
    assert_eq!((atqb.len(), &atqb[..5]), (12, &[0x50, 9, 8, 7, 6][..]));
    assert_eq!(b.ask(&[0x1D, 9, 8, 7, 6, 0, 8, 1, 0]), [0]);
    assert_eq!(b.ask(&aid), [2, 0x90, 0]);
}

#[test]
fn a_felica_is_polled_read_and_written() {
    let id = [2, 0xFE, 1, 2, 3, 4, 5, 6];
    let mut b = Bus::reader(vec![tag("felica", &id, "hola")]);
    b.write(0x03, &[0x1C, 0x11]);
    assert_eq!(b.ask(&[0, 0xFF, 0xFF, 1, 0])[2..10], id);
    let read = [&[6], &id[..], &[1, 0x0B, 0, 1, 0x80, 1]].concat();
    assert_eq!(b.ask(&read)[10..15], [0, 0, 1, 0xD1, 1]);
    let write = [&[8], &id[..], &[1, 0x09, 0, 1, 0x80, 2], &[7; 16]].concat();
    assert_eq!(b.ask(&write)[10..], [0, 0]);
    b.write(0x04, &[0x22]);
    assert!(b.send(&[0, 0xFF, 0xFF, 1, 0], true).len() > 2, "at 424 kbit/s too");
}

/// ISO 15693 in pulses, one of four, as drivers code it.
fn pulses(d: &[u8]) -> Vec<u8> {
    let mut s = vec![0x21];
    for b in Tech::V.with_crc(d) {
        s.extend((0..4).map(|i| [0x02, 0x08, 0x20, 0x80][usize::from(b >> (2 * i) & 3)]));
    }
    s.push(0x04);
    s
}

fn manchester(s: &[u8]) -> Vec<u8> {
    assert_eq!(s[0] & 0x1F, 0x17, "its start");
    let bit = |i: usize| s.get(i / 8).map_or(0, |b| b >> (i % 8) & 1);
    let mut out = vec![];
    let mut i = 5;
    loop {
        let eight: Vec<u8> = (0..8).map(|k| bit(i + 2 * k) | bit(i + 2 * k + 1) << 1).collect();
        if eight.contains(&3) {
            return Tech::V.checked(&out).expect("its CRC").to_vec();
        }
        out.push(eight.iter().enumerate().fold(0, |v, (k, m)| v | (m >> 1) << k));
        i += 16;
    }
}

#[test]
fn an_iso_15693_tag_answers_in_the_stream_mode() {
    let id = [0xE0, 0x04, 1, 2, 3, 4, 5, 6];
    let mut b = Bus::reader(vec![tag("iso15693", &id, "hola")]);
    b.write(0x03, &[0x70]);
    b.write(0x09, &[0x38]); // 424 kHz, eight pulses a bit
    let found = b.send(&pulses(&[0x26, 1, 0]), false);
    assert_eq!(manchester(&found), [0, 0, 6, 5, 4, 3, 2, 1, 4, 0xE0]);
    let read = b.send(&pulses(&[0x02, 0x20, 1]), false);
    assert_eq!(manchester(&read), [0, 3, 11, 0xD1, 1]);
    let wrote = b.send(&pulses(&[0x02, 0x21, 27, 1, 2, 3, 4]), false);
    assert_eq!(manchester(&wrote), [0]);
    // Sixteen slots: it is in the one of its lowest digit, the seventh.
    assert!(b.send(&pulses(&[0x06, 1, 0]), false).is_empty());
    let turns = (1..16).filter(|_| !b.send(&[0x04], false).is_empty()).count();
    assert_eq!(turns, 1);
}

#[test]
fn a_topaz_answers_in_its_own_mode() {
    let mut b = Bus::reader(vec![tag("topaz", &[1, 2, 3, 4], "hola")]);
    b.command(0xC6);
    b.wait(1_000);
    assert_eq!(b.fifo(), [0x00, 0x0C]);
    b.write(0x03, &[0x20]);
    assert_eq!(b.ask(&[0x78, 0, 0, 0, 0, 0, 0]), [0x11, 0x48, 1, 2, 3, 4]);
    assert_eq!(b.ask(&[0x53, 0x50, 0xAB, 1, 2, 3, 4]), [0x50, 0xAB]);
    assert_eq!(b.ask(&[0x01, 0x50, 0, 1, 2, 3, 4]), [0x50, 0xAB]);
}

#[test]
fn asleep_it_wakes_when_something_comes_near() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    // Every 100 ms, by amplitude; against its own average, from 8 steps on.
    b.write(0x33, &[0x81]);
    b.write(0x32, &[0x04]);
    b.write(0x02, &[0x04]);
    b.wait(1_000_000);
    let alone = b.read(0x36, 1)[0];
    assert_eq!((b.irqs(), b.read(0x35, 1)), ([0; 4], vec![alone]), "it only measures");
    b.chip.set_tag(Tag::new(UID7.to_vec(), None));
    assert!(b.until_irq() <= 100_000);
    assert_eq!(b.irqs(), [0, 0, 0x04, 0], "WAM");
}

/// The Kode Dot set as a card, as ST's driver does it, that answers a Type 2's reads.
fn card(phone: bool) -> Bus {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    b.write(0x02, &[0x83]);
    b.wait(1_000);
    b.write(0x0A, &[0x10]); // a double size number
    b.access(&[&[0xA0], &[&UID7[..], &[0, 0, 0, 0x44, 0x00, 0x04, 0x00, 0x00]].concat()]);
    b.write(0x08, &[0x5C]); // answers ISO 14443-A by itself, not the others
    b.write(0x03, &[0xC8]);
    b.write(0x02, &[0xC3]);
    b.irqs();
    b.chip.set_phone(phone);
    b
}

#[test]
fn as_a_card_it_is_found_and_the_app_answers_for_it() {
    let mut b = card(true);
    let mut t = Tag::new(UID7.to_vec(), Some("I am a Kode Dot")).unwrap();
    // The app's own Type 2: only what comes once it was chosen.
    t.hear(&Frame::short(7, 0x26));
    let cl = |a: [u8; 4]| [a[0], a[1], a[2], a[3], a[0] ^ a[1] ^ a[2] ^ a[3]];
    t.hear(&Frame::crc(Tech::A, &[&[0x93, 0x70], &cl([0x88, 4, 0xA1, 0xB2])[..]].concat()));
    t.hear(&Frame::crc(Tech::A, &[&[0x95, 0x70], &cl([0xC3, 0xD4, 0xE5, 0xF6])[..]].concat()));
    let mut seen = [0; 4];
    for _ in 0..200 {
        if b.chip.next_irq(200_000_000).is_none() {
            break;
        }
        b.until_irq();
        let i = b.irqs();
        (0..4).for_each(|k| seen[k] |= i[k]);
        if i[1] & 0x10 != 0 {
            b.command(0xCD);
        }
        if i[3] & 0x01 != 0 {
            assert_eq!(b.read(0x21, 1), [5], "active");
            b.write(0x08, &[0x5D]);
        }
        if i[0] & 0x10 != 0 {
            let asked = b.fifo();
            if let Some(a) = t.hear(&Frame::new(Tech::A, asked)) {
                b.command(0xDB);
                let n = a.frame.bytes.len() - 2;
                b.write(0x22, &(n as u16 * 8).to_be_bytes());
                b.access(&[&[0x80], &a.frame.bytes[..n]]);
                b.command(0xC4);
            }
        }
    }
    assert_eq!(seen[1] & 0x11, 0x11, "EON and NFCT");
    assert_eq!(seen[3], 0x11, "RXE_PTA, and WU_A");
    let r = b.chip.take_readings();
    assert_eq!(r, [Reading { uid: UID7.to_vec(), sak: Some(0), says: Some("I am a Kode Dot".into()) }]);
    b.chip.set_phone(false);
    assert_eq!(b.irqs()[1] & 0x08, 0x08, "EOF");
}

#[test]
fn as_a_card_with_no_app_behind_its_number_is_read() {
    let mut b = card(true);
    b.wait(300_000);
    let r = b.chip.take_readings();
    assert_eq!((r[0].uid.clone(), r[0].says.clone()), (UID7.to_vec(), None));
    assert!(card(false).chip.next_irq(1_000_000_000).is_none(), "nobody there");
}

#[test]
fn a_tag_s_number_has_the_size_of_its_kind() {
    assert!(Tag::new(vec![1, 2, 3], None).is_none());
    assert!(Tag::of("felica", vec![1; 7], None).unwrap_err().contains("8 bytes"));
    assert!(Tag::of("emv", vec![1; 7], None).unwrap_err().contains("ntag213"));
    assert!(Tag::of("ntag213", vec![1; 7], Some(&"k".repeat(200))).unwrap_err().contains("more than"));
}

/// NFCIP-1's active mode as ST's driver sets it: its field goes 100 us after
/// what it says, and the other's may take 600 us.
fn active(target: bool, f0: bool) -> Bus {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    b.write(0x02, &[0x83]);
    b.wait(1_000);
    b.write(0x02, &[0xC3]);
    b.write(0x03, &[if target { 0xBE } else { 0x06 }]);
    b.write(0x05, &[if f0 { 0x20 } else { 0 }]);
    b.write(0x10, &[0x40, 0, 0x60, 0, 170, 128]);
    b.access(&[&[0xFB], &[0x15, 0]]);
    b.irqs();
    b
}

/// What it says, once its field is on; and what the other answers.
fn turn(b: &mut Bus, says: &[u8]) -> Vec<u8> {
    b.command(0xDB);
    b.write(0x22, &(says.len() as u16 * 8).to_be_bytes());
    b.access(&[&[0x80], says]);
    b.command(0xC4);
    let mut seen = [0; 4];
    while seen[0] & 0x10 == 0 {
        b.until_irq();
        let i = b.irqs();
        (0..4).for_each(|k| seen[k] |= i[k]);
        assert_eq!((i[1] & 0x40, i[2] & 0xF0, i[3] & 0x80), (0, 0, 0), "in time, and with no error");
    }
    assert_eq!((seen[0] & 0x38, seen[1] & 0x30), (0x38, 0x30), "TXE, GPE, EON, RXS and RXE");
    let got = b.fifo();
    while b.irqs()[1] & 0x02 == 0 {
        b.until_irq();
    }
    assert_ne!(b.read(0x02, 1)[0] & 0x08, 0, "its own field comes back by itself");
    got[..got.len() - 2].to_vec()
}

#[test]
fn in_the_active_mode_two_devices_take_turns_with_their_fields() {
    for (rate, mode) in [(0x00, 0x02), (0x11, 0x06), (0x22, 0x06)] {
        let mut b = active(false, true);
        b.write(0x03, &[mode]);
        b.write(0x04, &[rate]);
        b.chip.set_peer("hi", false, 0);
        b.command(0xC8);
        b.wait(1_000);
        assert_eq!((b.irqs()[1] & 0x02, b.irqs()[3]), (0x02, 0), "CAT");
        let atr = turn(&mut b, &[&[0xD4, 0x00], &[7u8; 10][..], &[0, 0, 0, 0x30]].concat());
        assert_eq!((atr[0], &atr[1..3], atr.len()), (18, &[0xD5, 0x01][..], 18));
        let said = turn(&mut b, b"\xD4\x06\x00hello");
        assert_eq!(said, b"\x06\xD5\x07\x00hi");
        assert_eq!(turn(&mut b, &[0xD4, 0x0A]), [3, 0xD5, 0x0B]);
        let r = b.chip.take_readings();
        assert_eq!((r[0].uid.clone(), r[0].says.as_deref()), (vec![7; 10], Some("hello")));
    }
    // Nobody there: PPON2 says so.
    let mut b = active(false, true);
    b.write(0x03, &[0x02]);
    b.command(0xC8);
    b.wait(1_000);
    b.write(0x22, &[0, 8]);
    b.access(&[&[0x80], &[1]]);
    b.irqs();
    b.command(0xC4);
    b.until_irq();
    b.irqs();
    assert_eq!((b.until_irq(), b.irqs()[1]), (100, 0x20), "GPE");
    assert_eq!(b.read(0x02, 1)[0] & 0x08, 0, "its field has gone");
    assert_eq!((b.until_irq(), b.irqs()[3]), (604, 0x80), "PPON2");
}

#[test]
fn another_device_calls_it_and_wakes_it_from_power_down() {
    for rate in 0..3u8 {
        let mut b = active(true, false);
        b.write(0x12, &[0x68]); // the mask in steps of 512/fc
        b.write(0x03, &[0xE9]); // it finds out the rate, and answers after any frame
        b.write(0x0F, &[2]);
        b.write(0x02, &[0x03]);
        assert_eq!(b.read(0x31, 1)[0] & 0x10, 0, "its oscillator is off");
        b.chip.set_peer("hello", true, rate);
        b.until_irq();
        assert_eq!(b.irqs()[1], 0x10, "EON");
        b.write(0x02, &[0xC3]);
        let mut texts = vec![];
        for n in 0..3 {
            let mut seen = [0; 4];
            while seen[0] & 0x10 == 0 {
                b.until_irq();
                let i = b.irqs();
                (0..4).for_each(|k| seen[k] |= i[k]);
            }
            if n == 0 {
                assert_eq!((seen[1] & 1, b.read(0x24, 1)[0] >> 4), (1, rate), "NFCT");
                // Late, with the other's field gone: its own is on its way.
                b.wait(100);
                b.write(0x03, &[if rate == 0 { 0xB9 } else { 0xBD }]);
                b.write(0x04, &[rate * 0x11]);
            }
            let got = b.fifo();
            let got = &got[usize::from(n == 0 && rate == 0)..got.len() - 2];
            b.write(0x05, &[0x20]);
            let says: &[u8] = match got[2] {
                0x00 => b"\xD5\x01\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\0\0\0\x09\x30",
                0x06 => {
                    texts.push(got[4..].to_vec());
                    b"\xD5\x07\x00hi"
                }
                _ => b"\xD5\x0B",
            };
            while b.irqs()[1] & 0x02 == 0 {
                b.until_irq();
            }
            b.command(0xDB);
            b.write(0x22, &(says.len() as u16 * 8).to_be_bytes());
            b.access(&[&[0x80], says]);
            b.command(0xC4);
        }
        b.wait(10_000);
        assert_eq!(texts, [b"hello"]);
        let r = b.chip.take_readings();
        assert_eq!((r[0].uid.clone(), r[0].says.as_deref()), (vec![9; 10], Some("hi")), "at rate {rate}");
    }
}

/// The transparent mode, driven by MOSI from now on; what MISO does within 25 ms.
fn through(b: &mut Bus, f: &Frame) -> Vec<(u64, bool)> {
    b.command(0xDC);
    b.wait(100);
    for (fc, high) in wave::sent(f).edges() {
        b.chip.mosi(b.ns + fc * 25_000 / 339, high);
    }
    b.wait(25_000);
    b.chip.take_miso()
}

#[test]
fn in_the_transparent_mode_mosi_is_the_field_and_miso_what_a_card_loads() {
    let mut b = Bus::reader(vec![tag("ntag213", &UID7, "hola")]);
    let asks = Frame::short(7, 0x26);
    let start = b.ns + 100_000;
    let edges = through(&mut b, &asks);
    // ATQA 44 00: a one of start, 16 bits and two of parity, four cycles each.
    assert_eq!(edges.len(), 19 * 4 * 2);
    let after = (edges[0].0 - start) * 339 / 25_000 - asks.time();
    assert!((1171..=1173).contains(&after), "{after}");
    assert_eq!((edges[1].0 - edges[0].0) / 100, 5, "half a cycle of 848 kHz");
    // The next access ends it.
    assert_eq!(b.read(0x3F, 1), [0x31]);
    b.chip.mosi(b.ns + 1_000, true);
    b.wait(25_000);
    assert!(b.chip.take_miso().is_empty());

    let id = [0xE0, 0x04, 1, 2, 3, 4, 5, 6];
    for (kind, mode, frame) in [
        ("iso15693", 0x70, Frame::crc(Tech::V, &[0x26, 1, 0])),
        ("type4b", 0x14, Frame::crc(Tech::B, &[5, 0, 0])),
        ("felica", 0x1C, Frame::crc(Tech::F, &[6, 0, 0xFF, 0xFF, 1, 0]).at(1)),
    ] {
        let uid = if kind == "type4b" { &id[..4] } else { &id[..] };
        let mut b = Bus::reader(vec![tag(kind, uid, "hola")]);
        b.write(0x03, &[mode]);
        assert!(through(&mut b, &frame).len() > 100, "{kind}");
    }
}

#[test]
fn as_a_card_in_the_transparent_mode_the_app_does_it_all() {
    let mut b = card(false);
    b.write(0x08, &[0x5D]);
    b.command(0xDC);
    b.chip.set_phone(true);
    b.wait(5_200);
    let field = b.chip.take_miso();
    assert_eq!(field.len() / 2, 6, "the pauses of a WUPA");
    let atqa = Frame::new(Tech::A, vec![0x44, 0]);
    let at = field[0].0 + (Frame::short(7, 0x52).time() + 1172) * 25_000 / 339;
    for (fc, high) in wave::cycles(&wave::answered(&atqa).0).edges() {
        b.chip.mosi(at + fc * 25_000 / 339, high);
    }
    b.wait(1_000);
    let next = b.chip.take_miso();
    assert!(next.len() > 10, "it was heard: the anticollision comes");
}

#[test]
fn the_stream_modes_take_any_card_s_signal() {
    // A type B card, its phase told every four pulses.
    let mut b = Bus::reader(vec![tag("type4b", &[9, 8, 7, 6], "hola")]);
    b.write(0x03, &[0x7C]);
    b.write(0x09, &[0x10]);
    let mut bits = vec![];
    for (from, len) in wave::sent(&Frame::crc(Tech::B, &[5, 0, 0])).highs() {
        bits.resize(from as usize / 128, false);
        bits.resize((from + len) as usize / 128, true);
    }
    let bytes: Vec<u8> =
        bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, x)| v | u8::from(*x) << i)).collect();
    let got = b.send(&bytes, false);
    let bit = |i: usize| got[i / 8] >> (i % 8) & 1 == 1;
    let sof = (0..got.len() * 8).position(|i| !bit(i)).expect("the shift");
    let end = (sof..got.len() * 8).position(bit).expect("its ones") + sof;
    assert_eq!(end - sof, 20, "ten bits of start, two halves each");
    let byte = |n: usize| (0..8).fold(0, |v, k| v | u8::from(bit(end + 4 + 20 * n + 2 * (k + 1))) << k);
    assert_eq!((0..5).map(byte).collect::<Vec<_>>(), [0x50, 9, 8, 7, 6]);
    // A REQA, at 32/fc a bit.
    let mut b = Bus::reader(vec![tag("ntag213", &UID7, "")]);
    b.write(0x03, &[0x78]);
    b.write(0x09, &[0x12]);
    let mut bits = [false; 36];
    wave::sent(&Frame::short(7, 0x26)).highs().iter().for_each(|h| bits[h.0 as usize / 32] = true);
    let bytes: Vec<u8> =
        bits.chunks(8).map(|e| e.iter().enumerate().fold(0, |v, (i, x)| v | u8::from(*x) << i)).collect();
    assert!(!b.send(&bytes, false).is_empty());
}

#[test]
fn what_it_measures_goes_by_how_it_drives_the_antenna() {
    let mut b = Bus::reader(vec![]);
    let measure = |b: &mut Bus, c: u8| {
        b.command(c);
        b.wait(6_000);
        b.irqs();
        b.read(0x25, 1)[0]
    };
    // As kode-sdk sets it: 3.3 V, the regulators adjusted, the antenna tuned.
    b.write(0x01, &[0xA0]);
    b.write(0x26, &[0xC5, 0xE3]);
    measure(&mut b, 0xD6);
    assert_eq!(b.access(&[&[0xFB], &[0x6C, 0]])[1], 11 << 4, "3.0 V");
    assert_eq!((measure(&mut b, 0xD3), measure(&mut b, 0xD9)), (140, 128));
    let supply = |b: &mut Bus, which: u8| {
        b.write(0x2C, &[which]);
        measure(b, 0xDF)
    };
    assert_eq!([0, 1, 3].map(|w| supply(&mut b, w)), [140, 128, 128]);
    // Lower: with more resistance, one driver, less supply, out of tune.
    for (reg, v) in [(0x28, 0x7B), (0x00, 0x80), (0x2C, 0x80 | 5 << 3), (0x26, 0x10)] {
        let was = b.read(reg, 1);
        b.write(reg, &[v]);
        assert!(measure(&mut b, 0xD3) < 120, "{reg:02X}");
        b.write(reg, &was);
    }
    // 12 % of modulation, measured as the data sheet says to.
    b.write(0x03, &[0x14]);
    b.write(0x28, &[0x40]);
    let high = f32::from(measure(&mut b, 0xD3));
    b.command(0xD2);
    let low = f32::from(measure(&mut b, 0xD3));
    assert!((11.0..13.0).contains(&((high - low) / (high + low) * 100.0)));
}

#[test]
fn with_its_driver_off_a_card_has_no_field_and_with_lf_en_it_is_not_heard() {
    let mut b = Bus::reader(vec![tag("ntag213", &UID7, "")]);
    for (reg, v) in [(0x28, 0x7F), (0x0D, 0xDA)] {
        let was = b.read(reg, 1);
        b.write(reg, &[v]);
        b.command(0xC7);
        b.wait(1_000);
        assert!(b.fifo().is_empty(), "{reg:02X}");
        b.write(reg, &was);
    }
    // It heard the last one, and goes back to where it was.
    b.command(0xC7);
    b.wait(1_000);
    b.select();
    assert_eq!((b.read(0x2D, 1), b.read(0x31, 1)[0] & 0x80), (vec![0x99], 0));
    b.write(0x02, &[0xE8]);
    b.write(0x0B, &[0x80]);
    b.ask(&[0x30, 0]);
    assert_eq!((b.read(0x2D, 1), b.read(0x31, 1)[0] & 0x80), (vec![0x09], 0x80), "the PM one alone");
}

#[test]
fn stop_all_activities_stops_them_and_the_wake_up_timer_runs_by_command_too() {
    let mut b = Bus::reader(vec![]);
    b.write(0x13, &[1, 0]);
    b.command(0xE0);
    b.command(0xE4);
    b.command(0xC8);
    b.command(0xD3);
    b.wait(30);
    assert!(b.chip.irq_line());
    b.command(0xC2);
    assert_eq!((b.irqs(), b.read(0x24, 1)[0] & 0xF), ([0; 4], 0));
    b.write(0x32, &[0x88]);
    b.command(0xE1);
    assert_eq!((b.until_irq(), b.irqs()[2]), (9_999, 0x08), "WT, once");
    assert!(b.chip.next_irq(1_000_000_000).is_none());
}

#[test]
fn what_is_short_and_broken_is_noise_when_it_is_told_so() {
    // An NTAG's no, four bits, has no CRC.
    let mut b = Bus::reader(vec![tag("ntag213", &UID7, "")]);
    b.select();
    b.access(&[&[0xFB], &[0x05, 0x84]]);
    b.write(0x12, &[0x02]);
    assert!(b.send(&[0x30, 0xF0], true).is_empty());
    assert_eq!((b.seen[0] & 0x12, b.seen[2]), (0x02, 0), "it starts again, and says no more");
}

#[test]
fn the_pins_that_nobody_uses_here_do_what_they_are_told() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    assert_eq!(b.chip.mcu_clk(), Clock::Hz(32_000));
    b.write(0x01, &[0xA0]);
    assert_eq!(b.chip.aat_mv(), [0, 0]);
    b.write(0x02, &[0xC0]);
    b.wait(1_000);
    assert_eq!(b.chip.mcu_clk(), Clock::Hz(3_390_000));
    b.write(0x00, &[0x04]);
    assert_eq!(b.chip.mcu_clk(), Clock::Hz(13_560_000));
    b.write(0x2C, &[0x80 | 11 << 3]);
    b.write(0x26, &[0, 0xFF]);
    assert_eq!(b.chip.aat_mv(), [132, 2_735], "0.044 and 0.912 of 3.0 V");
    b.access(&[&[0xFC], &[0x01, 0x07]]);
    b.write(0x3B, &[0xC0]);
    let Probe::Millivolts(a) = b.chip.tad()[0] else { panic!("the amplitude") };
    b.command(0xD3);
    b.wait(100);
    assert_eq!(a, u32::from(b.read(0x25, 1)[0]) * 2_000 / 256);
    b.write(0x02, &[0]);
    assert_eq!((b.chip.aat_mv(), b.chip.tad()), ([1_900; 2], [Probe::Open; 2]));

    // A transistor outside loads the reader's field, with the pin low.
    let mut b = card(true);
    b.access(&[&[0xFB], &[0x28, 0x70]]);
    b.wait(6_000);
    let (_, edges) = b.chip.ext_lm().expect("an answer went");
    assert!(edges.len() > 100 && !edges[0].1);
}

#[test]
fn the_same_chip_goes_by_i2c() {
    let mut b = Bus { chip: St25r3916::default(), ns: 0, seen: [0; 4] };
    let c = &mut b.chip;
    assert_eq!(c.i2c(0x51, &[0x7F], 1), None);
    assert_eq!(c.i2c(I2C_ADDR, &[0x7F], 1), Some(vec![0x31]));
    c.i2c(I2C_ADDR, &[0x00, 0x07, 0x80], 0);
    assert_eq!(c.i2c(I2C_ADDR, &[], 3), Some(vec![0xFF, 0x80, 0]), "with no mode, from the second register");
    c.i2c(I2C_ADDR, &[0xFB, 0x05, 0x55], 0);
    assert_eq!(c.i2c(I2C_ADDR, &[0xFB, 0x45], 1), Some(vec![0x55]));
    c.i2c(I2C_ADDR, &[0x02, 0xC8], 0);
    c.advance(2_000_000);
    c.i2c(I2C_ADDR, &[0xDC], 0);
    assert_eq!(c.i2c(I2C_ADDR, &[0x7F], 1), None, "its lines are the antenna's");
    c.i2c_bss(false);
    assert_eq!(c.i2c(I2C_ADDR, &[0x7F], 1), Some(vec![0x31]));
}
