//! What a firmware's ELF says of a chip with a RISC-V core: where its functions
//! are, who calls one, and which instructions read or write a register. It is
//! what a breakpoint needs to stand in for a register that esp-emu does not have.

use std::collections::HashMap;

/// One stretch of code and where the chip runs it.
struct Code {
    at: u32,
    bytes: Vec<u8>,
}

pub struct Firmware {
    /// Every function's name, start and length.
    functions: Vec<(String, u32, u32)>,
    symbols: HashMap<String, u32>,
    code: Vec<Code>,
}

/// An instruction that reads a register into `reg`, or writes it from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub at: u32,
    pub len: u32,
    pub reg: u8,
    pub address: u32,
    pub write: bool,
}

/// What an instruction does, as far as anybody asks here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// `rd` is this number, by itself.
    Set { rd: u8, to: u32 },
    /// `rd` is what `rs` had, and this more.
    Add { rd: u8, rs: u8, more: i32 },
    /// A 32-bit word, between `reg` and `more` past what `rs` has.
    Word { reg: u8, rs: u8, more: i32, write: bool },
    /// A jump to so far from here, which leaves the way back in `rd`.
    Jump { rd: u8, by: i32 },
    /// A jump to `more` past what `rs` has.
    JumpTo { rd: u8, rs: u8, more: i32 },
    /// A look at one of the core's own registers, which it leaves as it was.
    Look { rd: u8, csr: u32 },
    /// Something else, which may leave anything in `rd` (0: in none).
    Other { rd: u8 },
}

/// The bits of @v from @hi down to @lo, put at @to.
fn bits(v: u32, hi: u32, lo: u32, to: u32) -> u32 {
    ((v >> lo) & ((1 << (hi - lo + 1)) - 1)) << to
}

/// @v as a signed number of so many bits.
fn signed(v: u32, width: u32) -> i32 {
    ((v << (32 - width)) as i32) >> (32 - width)
}

/// The instruction at the start of @b, @at there, and its length.
fn decode(b: &[u8], at: u32) -> Option<(Does, u32)> {
    let half = u16::from_le_bytes([*b.first()?, *b.get(1)?]) as u32;
    if half & 3 != 3 {
        return Some((short(half), 2));
    }
    let w = half | (u16::from_le_bytes([*b.get(2)?, *b.get(3)?]) as u32) << 16;
    let (rd, rs) = (bits(w, 11, 7, 0) as u8, bits(w, 19, 15, 0) as u8);
    let kind = bits(w, 14, 12, 0);
    let does = match w & 0x7F {
        0x37 => Does::Set { rd, to: w & 0xFFFF_F000 },
        0x17 => Does::Set { rd, to: at.wrapping_add(w & 0xFFFF_F000) },
        0x13 if kind == 0 => Does::Add { rd, rs, more: signed(w >> 20, 12) },
        0x03 if kind == 2 => Does::Word { reg: rd, rs, more: signed(w >> 20, 12), write: false },
        0x23 if kind == 2 => {
            let more = bits(w, 31, 25, 5) | bits(w, 11, 7, 0);
            Does::Word { reg: bits(w, 24, 20, 0) as u8, rs, more: signed(more, 12), write: true }
        }
        0x6F => {
            let by = bits(w, 31, 31, 20) | bits(w, 19, 12, 12) | bits(w, 20, 20, 11) | bits(w, 30, 21, 1);
            Does::Jump { rd, by: signed(by, 21) }
        }
        0x67 => Does::JumpTo { rd, rs, more: signed(w >> 20, 12) },
        // `csrr`: setting none of its bits.
        0x73 if kind == 2 && rs == 0 => Does::Look { rd, csr: w >> 20 },
        // Stores and branches leave nothing in a register.
        0x23 | 0x27 | 0x63 => Does::Other { rd: 0 },
        _ => Does::Other { rd },
    };
    Some((does, 4))
}

/// A compressed one.
fn short(h: u32) -> Does {
    let (rd, low) = (bits(h, 11, 7, 0) as u8, 8 + bits(h, 4, 2, 0) as u8);
    let (rs2, high) = (bits(h, 6, 2, 0) as u8, 8 + bits(h, 9, 7, 0) as u8);
    let six = signed(bits(h, 12, 12, 5) | bits(h, 6, 2, 0), 6);
    let word = bits(h, 12, 10, 3) | bits(h, 6, 6, 2) | bits(h, 5, 5, 6);
    match (h & 3, h >> 13) {
        (0, 0) => Does::Other { rd: low },
        (0, 2) => Does::Word { reg: low, rs: high, more: word as i32, write: false },
        (0, 6) => Does::Word { reg: low, rs: high, more: word as i32, write: true },
        (0, _) => Does::Other { rd: low },
        (1, 0) => Does::Add { rd, rs: rd, more: six },
        (1, 1) | (1, 5) => {
            let by = bits(h, 12, 12, 11) | bits(h, 11, 11, 4) | bits(h, 10, 9, 8) | bits(h, 8, 8, 10);
            let by = by | bits(h, 7, 7, 6) | bits(h, 6, 6, 7) | bits(h, 5, 3, 1) | bits(h, 2, 2, 5);
            Does::Jump { rd: (h >> 13 == 1) as u8, by: signed(by, 12) }
        }
        (1, 2) => Does::Set { rd, to: six as u32 },
        (1, 3) if rd != 2 => Does::Set { rd, to: (six << 12) as u32 },
        (1, 3) => Does::Other { rd },
        (1, 4) => Does::Other { rd: high },
        (1, _) => Does::Other { rd: 0 },
        (2, 4) if rs2 == 0 => Does::JumpTo { rd: (h >> 12 & 1) as u8, rs: rd, more: 0 },
        (2, 4) if h >> 12 & 1 == 0 => Does::Add { rd, rs: rs2, more: 0 },
        (2, 6) | (2, 7) | (2, 5) => Does::Other { rd: 0 },
        _ => Does::Other { rd },
    }
}

impl Firmware {
    pub fn read(elf: &[u8]) -> Option<Firmware> {
        let word = |at: usize| Some(u32::from_le_bytes(elf.get(at..at + 4)?.try_into().ok()?));
        let half = |at: usize| Some(u16::from_le_bytes(elf.get(at..at + 2)?.try_into().ok()?) as usize);
        // A 32-bit, little-endian ELF for RISC-V.
        if elf.get(..6)? != b"\x7fELF\x01\x01" || half(18)? != 243 {
            return None;
        }
        let (from, size, many) = (word(32)? as usize, half(46)?, half(48)?);
        let part = |n: usize, field: usize| word(from + n * size + field * 4);
        let held = |n: usize| {
            let (at, len) = (part(n, 4)? as usize, part(n, 5)? as usize);
            elf.get(at..at.checked_add(len)?)
        };
        let (mut functions, mut symbols, mut code) = (vec![], HashMap::new(), vec![]);
        for n in 0..many {
            match (part(n, 1)?, part(n, 2)?) {
                // Bytes that are run (SHF_EXECINSTR).
                (1, flags) if flags & 4 != 0 => code.push(Code { at: part(n, 3)?, bytes: held(n)?.to_vec() }),
                (2, _) => {
                    let names = held(part(n, 6)? as usize)?;
                    for s in held(n)?.as_chunks::<16>().0 {
                        let of = |i: usize| u32::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3]]);
                        let name = names.get(of(0) as usize..)?;
                        let name = name.split(|b| *b == 0).next()?;
                        if name.is_empty() {
                            continue;
                        }
                        let name = String::from_utf8_lossy(name).into_owned();
                        if s[12] & 15 == 2 {
                            functions.push((name.clone(), of(4), of(8)));
                        }
                        symbols.insert(name, of(4));
                    }
                }
                _ => {}
            }
        }
        functions.sort_by_key(|f| f.1);
        Some(Firmware { functions, symbols, code })
    }

    /// Where @name is, a function or a variable.
    pub fn at(&self, name: &str) -> Option<u32> {
        self.symbols.get(name).copied()
    }

    /// Each instruction of every function: whose, where, what and how long,
    /// with what is known to be in the registers before it.
    fn walk(&self, mut see: impl FnMut(&str, u32, Does, u32, &[Option<u32>; 32])) {
        for (name, start, len) in &self.functions {
            let Some(code) = self.code.iter().find(|c| *start >= c.at && *start < c.at + c.bytes.len() as u32) else {
                continue;
            };
            let bytes = &code.bytes[(start - code.at) as usize..];
            let bytes = &bytes[..bytes.len().min(*len as usize)];
            let mut has = [None; 32];
            let mut i = 0;
            while let Some((does, len)) = decode(&bytes[i..], start + i as u32) {
                see(name, start + i as u32, does, len, &has);
                let (rd, now) = match does {
                    Does::Set { rd, to } => (rd, Some(to)),
                    Does::Add { rd, rs, more } => (rd, has[rs as usize].map(|v: u32| v.wrapping_add_signed(more))),
                    Does::Word { write: true, .. } => (0, None),
                    Does::Word { reg, .. } => (reg, None),
                    Does::Jump { rd, .. } | Does::JumpTo { rd, .. } | Does::Look { rd, .. } | Does::Other { rd } => {
                        (rd, None)
                    }
                };
                has[rd as usize] = now;
                i += len as usize;
            }
        }
    }

    /// Every instruction that calls the function @at, or jumps to it as its
    /// last thing, but those in the functions that @not says.
    pub fn callers(&self, at: u32, not: impl Fn(&str) -> bool) -> Vec<u32> {
        let mut sites = vec![];
        self.walk(|name, here, does, _, has| {
            let to = match does {
                Does::Jump { by, .. } => Some(here.wrapping_add_signed(by)),
                Does::JumpTo { rs, more, .. } => has[rs as usize].map(|v| v.wrapping_add_signed(more)),
                _ => None,
            };
            if to == Some(at) && !not(name) {
                sites.push(here);
            }
        });
        sites.sort_unstable();
        sites.dedup();
        sites
    }

    /// Every instruction that reads or writes one of those registers whole.
    pub fn accesses(&self, addresses: &[u32]) -> Vec<Access> {
        let mut found = vec![];
        self.walk(|_, at, does, len, has| {
            if let Does::Word { reg, rs, more, write } = does {
                let to = has[rs as usize].map(|v| v.wrapping_add_signed(more));
                if let Some(address) = to.filter(|a| addresses.contains(a)) {
                    found.push(Access { at, len, reg, address, write });
                }
            }
        });
        found.sort_unstable_by_key(|a| a.at);
        found.dedup();
        found
    }

    /// Every instruction that reads the core's own register @csr, and into
    /// which it does.
    pub fn looks(&self, csr: u32) -> Vec<(u32, u8)> {
        let mut found = vec![];
        self.walk(|_, at, does, _, _| match does {
            Does::Look { rd, csr: of } if of == csr => found.push((at, rd)),
            _ => {}
        });
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(b: &[u8], at: u32) -> (Does, u32) {
        decode(b, at).unwrap()
    }

    /// As objdump reads these of ESP-IDF 6.1.1's own code.
    #[test]
    fn instructions_are_read_as_the_disassembler_does() {
        let w = |v: u32| v.to_le_bytes();
        let h = |v: u16| v.to_le_bytes();
        assert_eq!(one(&w(0x600b_17b7), 0), (Does::Set { rd: 15, to: 0x600b_1000 }, 4));
        assert_eq!(one(&w(0xc007_8793), 0), (Does::Add { rd: 15, rs: 15, more: -1024 }, 4));
        assert_eq!(one(&w(0x1447_a503), 0), (Does::Word { reg: 10, rs: 15, more: 324, write: false }, 4));
        assert_eq!(one(&h(0x4b98), 0), (Does::Word { reg: 14, rs: 15, more: 16, write: false }, 2));
        assert_eq!(one(&h(0xcb98), 0), (Does::Word { reg: 14, rs: 15, more: 16, write: true }, 2));
        assert_eq!(one(&w(0x1fb0_50ef), 0x4080_11d0), (Does::Jump { rd: 1, by: 0x59fa }, 4));
        assert_eq!(one(&w(0xd440_80e7), 0), (Does::JumpTo { rd: 1, rs: 1, more: -700 }, 4));
        assert_eq!(one(&h(0xbfe1), 0x4001_d61c), (Does::Jump { rd: 0, by: -40 }, 2));
        assert_eq!(one(&h(0x8082), 0), (Does::JumpTo { rd: 0, rs: 1, more: 0 }, 2));
        assert_eq!(one(&h(0x4395), 0), (Does::Set { rd: 7, to: 5 }, 2));
        assert_eq!(one(&h(0x842a), 0), (Does::Add { rd: 8, rs: 10, more: 0 }, 2));
        assert_eq!(one(&w(0x8040_2573), 0), (Does::Look { rd: 10, csr: 0x804 }, 4));
        assert_eq!(one(&h(0x1141), 0), (Does::Add { rd: 2, rs: 2, more: -16 }, 2));
    }

    #[test]
    fn who_reads_a_register_and_who_calls_a_function() {
        // f: lui a5,0x600b0; lw a0,324(a5); jal g; g: ret
        let mut bytes = vec![];
        for w in [0x600b_07b7u32, 0x1447_a503, 0x0040_00ef] {
            bytes.extend(w.to_le_bytes());
        }
        bytes.extend(0x8082u16.to_le_bytes());
        let functions = vec![("f".into(), 0x4080_0000, 12), ("g".into(), 0x4080_000c, 2)];
        let fw = Firmware { functions, symbols: HashMap::new(), code: vec![Code { at: 0x4080_0000, bytes }] };
        let read = Access { at: 0x4080_0004, len: 4, reg: 10, address: 0x600b_0144, write: false };
        assert_eq!(fw.accesses(&[0x600b_0144]), [read]);
        assert_eq!(fw.accesses(&[0x600b_0410]).len(), 0);
        assert_eq!(fw.callers(0x4080_000c, |_| false), [0x4080_0008]);
        assert_eq!(fw.callers(0x4080_000c, |f| f == "f").len(), 0);
    }
}
