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
    word: u32,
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
        s.set_register(to, value)?;
        s.set_register(crate::registers::PC, self.at + self.len())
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

/// An image in the flash.
pub struct Image<'a> {
    /// Where it starts to run.
    pub entry: u32,
    /// What runs, and where.
    code: Vec<(u32, &'a [u8])>,
}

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
    Some(Image { entry: word(4)?, code })
}

impl Image<'_> {
    /// Each instruction that reads @register.
    pub fn loads(&self, register: u32) -> Vec<Load> {
        let mut found = vec![];
        let upper = register.wrapping_add(0x800) & 0xffff_f000;
        for (to, code) in &self.code {
            for i in (0..code.len().saturating_sub(3)).step_by(2) {
                let word = |at: usize| {
                    let half = |at: usize| code.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32);
                    let low = half(at)?;
                    Some(if low & 3 == 3 { half(at + 2)? << 16 | low } else { low })
                };
                let Some(lui) = word(i).filter(|w| w & 0xffff_f07f == upper | 0x37) else { continue };
                let base = lui >> 7 & 31;
                for at in (i + 4..i + 4 + NEAR).step_by(2) {
                    let Some(load) = word(at).map(|word| Load { at: to + at as u32, word }) else { break };
                    let reads = |(_, from, offset): (u32, u32, u32)| {
                        from == base && offset & 0xfff == register.wrapping_sub(upper) & 0xfff
                    };
                    if load.parts().is_some_and(reads) && !found.contains(&load) {
                        found.push(load);
                    }
                }
            }
        }
        found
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
}
