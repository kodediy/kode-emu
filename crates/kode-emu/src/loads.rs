//! Where a firmware reads a register, for the few whose value esp-emu gives
//! wrong and lets nobody write: the read is found in the flash, and answered
//! as the firmware gets to it ([`crate::registers::Chip::break_at`]).
//!
//! Compilers read a register as `lui x, 0x50115` and `lw y, 0x144(x)`, a few
//! instructions apart: that is what is looked for. A read made in another way
//! gets what esp-emu says.

use std::io;

use crate::registers::Stopped;

/// How far from the `lui` its `lw` may be, in bytes.
const NEAR: usize = 64;
/// An image's header, and the ESP32-P4 in it.
const HEADER: usize = 24;
const P4: [u8; 2] = [18, 0];
/// Images start on a sector of the flash.
const SECTOR: usize = 0x1000;
/// Where code runs from: the flash, the RAM, and the LP one.
const CODE: [std::ops::Range<u32>; 2] = [0x4000_0000..0x5000_0000, 0x5010_8000..0x5011_0000];

/// An instruction that reads a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Load {
    pub at: u32,
    pub word: u32,
}

impl Load {
    /// What it reads, as (where to, from which register plus what).
    fn parts(self) -> Option<(u32, u32, u32)> {
        let w = self.word;
        if w & 0x707f == 0x2003 {
            return Some((w >> 7 & 31, w >> 15 & 31, w >> 20));
        }
        // c.lw
        let offset = (w >> 10 & 7) << 3 | (w >> 6 & 1) << 2 | (w >> 5 & 1) << 6;
        (w & 0xe003 == 0x4000).then_some(((w >> 2 & 7) + 8, (w >> 7 & 7) + 8, offset))
    }

    pub fn len(self) -> u32 {
        if self.word & 3 == 3 {
            4
        } else {
            2
        }
    }

    /// The register it reads into.
    pub fn into(self) -> u32 {
        self.parts().map_or(0, |p| p.0)
    }

    /// The core stands at it: @value is what it reads, if it is this read and
    /// of @register. In another image there may be something else here.
    pub fn answer(self, s: &mut Stopped, register: u32, value: u32) -> io::Result<()> {
        let Some((to, from, offset)) = self.parts() else { return Ok(()) };
        // Byte by byte: an instruction need not be on a word.
        for (i, byte) in self.word.to_le_bytes().into_iter().enumerate().take(self.len() as usize) {
            if s.bytes(self.at + i as u32, 1)? != [byte] {
                return Ok(());
            }
        }
        let signed = if self.len() == 4 { ((offset as i32) << 20) >> 20 } else { offset as i32 };
        if s.register(from)?.wrapping_add_signed(signed) != register {
            return Ok(());
        }
        s.set_registers(&[(to, value), (crate::registers::PC, self.at + self.len())])
    }
}

impl Load {
    /// Written over, it reads @value whatever there is; with none, as it was.
    /// In the emulated RAM alone: the flash keeps the firmware as it is.
    pub fn fix(self, s: &mut Stopped, value: Option<u32>) -> io::Result<()> {
        let old = self.word;
        let to = self.into();
        // li: addi to, zero, value; or c.li
        let new = |v: u32| if self.len() == 4 { v << 20 | to << 7 | 0x13 } else { 0x4001 | to << 7 | (v & 31) << 2 };
        let (from, into) = value.map_or((None, old), |v| (Some(old), new(v)));
        let mask = if self.len() == 4 { u32::MAX } else { 0xffff };
        let there = s.words(&[self.at])?[0];
        if from.is_some_and(|f| there & mask != f) || from.is_none() && ![new(8), old].contains(&(there & mask)) {
            return Ok(()); // another firmware's code
        }
        s.write(&[(self.at, there & !mask | into)])
    }
}

/// An instruction that may write a register: where it writes is known as the
/// core gets to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Store {
    pub at: u32,
    pub word: u32,
}

impl Store {
    /// What it writes, as (from where, to which register plus what).
    fn parts(self) -> Option<(u32, u32, u32)> {
        let w = self.word;
        if w & 0x707f == 0x2023 {
            return Some((w >> 20 & 31, w >> 15 & 31, w >> 25 << 5 | w >> 7 & 31));
        }
        // c.sw
        let offset = (w >> 10 & 7) << 3 | (w >> 6 & 1) << 2 | (w >> 5 & 1) << 6;
        (w & 0xe003 == 0xc000).then_some(((w >> 2 & 7) + 8, (w >> 7 & 7) + 8, offset))
    }

    /// The core stands at it: the address it is about to write, and what.
    /// None when there is something else here, as in another image.
    pub fn writes(self, s: &mut Stopped) -> io::Result<Option<(u32, u32)>> {
        let Some((value, to, offset)) = self.parts() else { return Ok(None) };
        let len = if self.word & 3 == 3 { 4 } else { 2 };
        for (i, byte) in self.word.to_le_bytes().into_iter().enumerate().take(len) {
            if s.bytes(self.at + i as u32, 1)? != [byte] {
                return Ok(None);
            }
        }
        let signed = if len == 4 { ((offset as i32) << 20) >> 20 } else { offset as i32 };
        let value = if value == 0 { 0 } else { s.register(value)? };
        Ok(Some((s.register(to)?.wrapping_add_signed(signed), value)))
    }
}

/// An instruction that leaves the address of some registers in one of the core's
/// own, for others to reach them by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Address {
    pub at: u32,
    pub word: u32,
}

impl Address {
    /// The core stands at it: it gets @instead.
    pub fn is(self, s: &mut Stopped, instead: u32) -> io::Result<()> {
        if !(Special { at: self.at, word: self.word }).is_there(s)? {
            return Ok(());
        }
        s.set_registers(&[(self.word >> 7 & 31, instead), (crate::registers::PC, self.at + 4)])
    }
}

/// An instruction that reads or writes one of the core's own registers (a CSR).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Special {
    pub at: u32,
    pub word: u32,
}

impl Special {
    /// The register it is about.
    pub fn of(self) -> u32 {
        self.word >> 20
    }

    /// Where it leaves what there was: 0, nowhere.
    pub fn to(self) -> u32 {
        self.word >> 7 & 31
    }

    /// The core stands at it: is it, and not another image's code?
    pub fn is_there(self, s: &mut Stopped) -> io::Result<bool> {
        let mut is = [0; 4];
        for (i, byte) in is.iter_mut().enumerate() {
            *byte = s.bytes(self.at + i as u32, 1)?[0];
        }
        Ok(is == self.word.to_le_bytes())
    }

    /// What it writes with, if it writes.
    pub fn gives(self, s: &mut Stopped) -> io::Result<Option<u32>> {
        let from = self.word >> 15 & 31;
        // Setting or clearing nothing is reading.
        Ok(match (self.word >> 12 & 7, from) {
            (2 | 3 | 6 | 7, 0) => None,
            (5.., n) => Some(n),
            (_, 0) => Some(0),
            (_, n) => Some(s.register(n)?),
        })
    }

    /// What it makes of @old with @by.
    pub fn makes(self, old: u32, by: u32) -> u32 {
        match self.word >> 12 & 3 {
            1 => by,
            2 => old | by,
            _ => old & !by,
        }
    }
}

/// An image in the flash.
pub struct Image<'a> {
    /// Where it starts to run.
    pub entry: u32,
    /// What runs, and where.
    code: Vec<(u32, &'a [u8])>,
    /// Each `lui` of a page of registers: it, the code it is in, and where there.
    luis: Vec<(u32, usize, usize)>,
    /// Each instruction on one of the core's own registers, and where it is.
    specials: Vec<Special>,
}

/// Where the chip's registers are, by the highest byte of their addresses.
const REGISTERS: u32 = 0x50;

/// The P4's images in @flash: the bootloader, kodeOS, the apps.
pub fn images(flash: &[u8]) -> Vec<Image<'_>> {
    (0..flash.len()).step_by(SECTOR).filter_map(|at| image(&flash[at..])).collect()
}

fn image(flash: &[u8]) -> Option<Image<'_>> {
    let word = |at: usize| Some(u32::from_le_bytes(flash.get(at..at + 4)?.try_into().ok()?));
    let (head, segments) = (flash.get(..HEADER)?, *flash.get(1)?);
    if head[0] != 0xE9 || !(1..=16).contains(&segments) || head[12..14] != P4 {
        return None;
    }
    let (mut at, mut code) = (HEADER, vec![]);
    for _ in 0..segments {
        let (to, len) = (word(at)?, word(at + 4)? as usize);
        let bytes = flash.get(at + 8..at.checked_add(8)?.checked_add(len)?)?;
        if CODE.iter().any(|c| c.contains(&to)) {
            code.push((to, bytes));
        }
        at += 8 + len;
    }
    // Looked through once, for whatever is asked of it: it is some millions of instructions.
    let (mut luis, mut specials) = (vec![], vec![]);
    for (n, (to, code)) in code.iter().enumerate() {
        for (i, w) in code.windows(4).enumerate().step_by(2) {
            let word = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            match word & 0x7f {
                0x37 if word >> 24 == REGISTERS => luis.push((word, n, i)),
                0x73 if word >> 12 & 3 != 0 => specials.push(Special { at: to + i as u32, word }),
                _ => {}
            }
        }
    }
    Some(Image { entry: word(4)?, code, luis, specials })
}

impl Image<'_> {
    /// Each instruction that reads @register.
    pub fn loads(&self, register: u32) -> Vec<Load> {
        let mut found = vec![];
        self.near(register, |base, _, at, word| {
            let load = Load { at, word };
            let reads = |(_, from, offset): (u32, u32, u32)| from == base && offset == register & 0xfff;
            if load.parts().is_some_and(reads) && !found.contains(&load) {
                found.push(load);
            }
        });
        found
    }

    /// Each instruction that may write @register. The compiler often moves the
    /// address to another one before it writes, so any that goes with it is.
    pub fn stores(&self, register: u32) -> Vec<Store> {
        const SP: u32 = 2;
        let mut found = vec![];
        self.near(register, |_, _, at, word| {
            let store = Store { at, word };
            let writes = |(_, to, offset): (u32, u32, u32)| to != SP && offset == register & 0xfff;
            if store.parts().is_some_and(writes) && !found.contains(&store) {
                found.push(store);
            }
        });
        found
    }

    /// Each instruction that leaves @register's address somewhere.
    pub fn addresses(&self, register: u32) -> Vec<Address> {
        let mut found = vec![];
        self.near(register, |base, _, at, word| {
            let address = Address { at, word };
            let leaves = word & 0x707f == 0x13 && word >> 15 & 31 == base && word >> 20 == register & 0xfff;
            if leaves && !found.contains(&address) {
                found.push(address);
            }
        });
        found
    }

    /// Each `lui` that is the start of the page of registers at @page, and not
    /// of what is before it: where it is, and itself.
    pub fn pages(&self, page: u32) -> Vec<(u32, u32)> {
        // What first uses it says whether it goes on or back from there.
        let mut found: Vec<(u32, Option<bool>)> = vec![];
        self.near(page, |base, lui, at, word| {
            if found.last().is_none_or(|f| f.0 != lui) {
                found.push((lui, None));
            }
            let uses = [0x03, 0x13, 0x23].contains(&(word & 0x7f)) && word >> 15 & 31 == base && at > lui;
            if let Some((_, before)) = found.last_mut().filter(|f| uses && f.1.is_none()) {
                *before = Some(word >> 31 != 0);
            }
        });
        let its = |at: u32| self.luis.iter().find(|l| self.code[l.1].0 + l.2 as u32 == at).map(|l| (at, l.0));
        found.into_iter().filter(|f| f.1 != Some(true)).filter_map(|f| its(f.0)).collect()
    }

    /// Each instruction that has to do with one of @registers, the core's own.
    pub fn specials(&self, registers: &[u32]) -> Vec<Special> {
        self.specials.iter().filter(|s| registers.contains(&s.of())).copied().collect()
    }

    /// What comes after each `lui` of @register's page: the register it is in,
    /// where that `lui` is, where this is, and the instruction.
    fn near(&self, register: u32, mut what: impl FnMut(u32, u32, u32, u32)) {
        let upper = register.wrapping_add(0x800) & 0xffff_f000;
        for &(lui, n, i) in self.luis.iter().filter(|l| l.0 & 0xffff_f000 == upper) {
            let (to, code) = self.code[n];
            let word = |at: usize| {
                let half = |at: usize| code.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32);
                let low = half(at)?;
                Some(if low & 3 == 3 { half(at + 2)? << 16 | low } else { low })
            };
            for at in (i + 4..i + 4 + NEAR).step_by(2) {
                let Some(word) = word(at) else { break };
                what(lui >> 7 & 31, to + i as u32, to + at as u32, word);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An app with @code at @to.
    pub fn app(to: u32, code: &[u8]) -> Vec<u8> {
        let mut out = vec![0; HEADER];
        (out[0], out[1], out[12]) = (0xE9, 1, 18);
        out[4..8].copy_from_slice(&0x4ff2_0004u32.to_le_bytes());
        out.extend(to.to_le_bytes());
        out.extend((code.len() as u32).to_le_bytes());
        out.extend(code);
        out
    }

    #[test]
    fn a_register_s_reads_are_found_in_every_image_of_the_flash() {
        // lui a5,0x50115 ; nop ; lw a4,324(a5) ; lw a4,320(a5)
        let long: Vec<u8> =
            [0x5011_57b7u32, 0x0000_0013, 0x1447_a703, 0x1407_a703].iter().flat_map(|w| w.to_le_bytes()).collect();
        // lui a4,0x500d2 ; c.lw a5,8(a4)
        let short = [0x37, 0x27, 0x0d, 0x50, 0x1c, 0x47];
        let mut flash = vec![0xff; 0x4000];
        let (one, two) = (app(0x4000_0020, &long), app(0x4ff2_0000, &short));
        flash[0x1000..0x1000 + one.len()].copy_from_slice(&one);
        flash[0x3000..0x3000 + two.len()].copy_from_slice(&two);
        let images = images(&flash);
        assert_eq!(images.len(), 2);
        assert_eq!(images[1].entry, 0x4ff2_0004);
        let cause = images[0].loads(0x5011_5144);
        assert_eq!((cause.len(), cause[0].at, cause[0].len(), cause[0].into()), (1, 0x4000_0028, 4, 14));
        assert!(images[1].loads(0x5011_5144).is_empty());
        let sof = images[1].loads(0x500d_2008);
        assert_eq!((sof.len(), sof[0].at, sof[0].len(), sof[0].into()), (1, 0x4ff2_0004, 2, 15));
    }

    #[test]
    fn a_register_s_writes_are_found_whatever_holds_its_address() {
        // lui a4,0x50115 ; mv a5,a4 ; sw a4,412(a5) ; sw a4,412(sp)
        let code = [0x37, 0x57, 0x11, 0x50, 0xba, 0x87, 0x23, 0xae, 0xe7, 0x18, 0x23, 0x2e, 0xe1, 0x18];
        let flash = app(0x4000_0020, &code);
        let stores = images(&flash)[0].stores(0x5011_519c);
        assert_eq!((stores.len(), stores[0].at), (1, 0x4000_0026));
        assert_eq!(stores[0].parts(), Some((14, 15, 412)));
    }

    #[test]
    fn where_a_register_s_address_is_kept_is_found() {
        // lui a4,0x500e1 ; addi a5,a4,-256 ; addi a5,a4,-252
        let code: Vec<u8> = [0x500e_1737u32, 0xf007_0793, 0xf047_0793].iter().flat_map(|w| w.to_le_bytes()).collect();
        let flash = app(0x4000_0020, &code);
        let all = images(&flash)[0].addresses(0x500e_0f00);
        assert_eq!(all, [Address { at: 0x4000_0024, word: 0xf007_0793 }]);
    }

    #[test]
    fn a_page_of_registers_is_not_the_end_of_the_one_before() {
        // lui a5,0x500a3 ; mv a5,a5 ; addi a5,a5,-2048 ; and: lui a4,0x500a3 ; nop ; addi a4,a4,-2048
        let (is, not) = ([0x500a_37b7u32, 0x0007_8793, 0x8007_8793], [0x500a_3737u32, 0x0000_0013, 0x8007_0713]);
        for (words, found) in [(is, vec![(0x4000_0020, is[0])]), (not, vec![])] {
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let flash = app(0x4000_0020, &code);
            assert_eq!(images(&flash)[0].pages(0x500a_3000), found);
        }
    }

    #[test]
    fn the_core_s_own_registers_are_found_where_they_are_used() {
        // csrr a5,0x804 ; csrs 0x805,a4 ; csrrci a3,0x803,5 ; csrr a5,0x342
        let words = [0x8040_27f3u32, 0x8057_2073, 0x8032_f6f3, 0x3420_27f3];
        let code: Vec<u8> = [0x01, 0x00].into_iter().chain(words.iter().flat_map(|w| w.to_le_bytes())).collect();
        let flash = app(0x4000_0020, &code);
        let all = images(&flash)[0].specials(&[0x803, 0x804, 0x805]);
        let is: Vec<_> = all.iter().map(|x| (x.at, x.of(), x.to())).collect();
        assert_eq!(is, [(0x4000_0022, 0x804, 15), (0x4000_0026, 0x805, 0), (0x4000_002a, 0x803, 13)]);
        assert_eq!((all[1].makes(1, 6), all[2].makes(7, 5)), (7, 2));
    }
}
