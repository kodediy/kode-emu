//! The LP core's processor: RV32IMAC, machine mode alone, as the ESP32-P4's
//! technical reference manual has it. One hart, no caches, so each instruction
//! is done whole before the next.

/// What the processor reads and writes. An address that nobody has is None.
pub trait Bus {
    /// @bytes (1, 2 or 4) at @at, the low byte first.
    fn read(&mut self, at: u32, bytes: u32) -> Option<u32>;
    fn write(&mut self, at: u32, bytes: u32, value: u32) -> Option<()>;

    /// The instruction at @at: its half when it is a compressed one.
    fn fetch(&mut self, at: u32) -> Option<u32> {
        let low = self.read(at, 2)?;
        Some(if low & 3 == 3 { self.read(at.wrapping_add(2), 2)? << 16 | low } else { low })
    }
}

/// What it does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Runs,
    /// Until an interrupt that is enabled comes (`wfi`).
    Waits,
}

pub const MSTATUS_MIE: u32 = 1 << 3;
const MSTATUS_MPIE: u32 = 1 << 7;
/// Machine mode, which it was in and goes back to.
const MSTATUS_MPP: u32 = 3 << 11;

const FETCH_FAULT: u32 = 1;
const ILLEGAL: u32 = 2;
const BREAKPOINT: u32 = 3;
const LOAD_FAULT: u32 = 5;
const STORE_FAULT: u32 = 7;
const ECALL: u32 = 11;

#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub x: [u32; 32],
    pub pc: u32,
    /// Cycles since its reset, for `mcycle`.
    pub cycles: u64,
    pub mstatus: u32,
    pub mie: u32,
    pub mtvec: u32,
    pub mepc: u32,
    pub mcause: u32,
    pub mtval: u32,
    mscratch: u32,
    /// The address `lr.w` holds.
    held: Option<u32>,
    /// The CSRs that do nothing here (memory protection), kept as written.
    others: std::collections::BTreeMap<u32, u32>,
    retired: u64,
}

/// An exception: its cause and what `mtval` says.
type Fault = (u32, u32);

impl Cpu {
    /// From its reset, at @pc.
    pub fn at(pc: u32) -> Cpu {
        Cpu { pc, mstatus: MSTATUS_MPP, ..Cpu::default() }
    }

    /// Whether one of @pending interrupts would be taken, or end a `wfi`.
    pub fn wakes(&self, pending: u32) -> bool {
        self.mie & pending != 0
    }

    /// One instruction, or the interrupt in @pending that goes before it.
    pub fn step(&mut self, bus: &mut impl Bus, pending: u32) -> Next {
        let ready = self.mie & pending;
        if ready != 0 && self.mstatus & MSTATUS_MIE != 0 {
            let which = ready.trailing_zeros();
            self.trap(1 << 31 | which, 0);
            // Each interrupt has its own entry of the table.
            self.pc = (self.mtvec & !0xff).wrapping_add(4 * which);
            return Next::Runs;
        }
        self.cycles += 1;
        self.retired += 1;
        match self.run(bus) {
            Ok(next) => next,
            Err((cause, value)) => {
                self.trap(cause, value);
                self.pc = self.mtvec & !0xff;
                Next::Runs
            }
        }
    }

    fn trap(&mut self, cause: u32, value: u32) {
        (self.mepc, self.mcause, self.mtval) = (self.pc, cause, value);
        let was = if self.mstatus & MSTATUS_MIE != 0 { MSTATUS_MPIE } else { 0 };
        self.mstatus = self.mstatus & !(MSTATUS_MIE | MSTATUS_MPIE) | was | MSTATUS_MPP;
        self.held = None;
        self.cycles += 4;
    }

    fn run(&mut self, bus: &mut impl Bus) -> Result<Next, Fault> {
        let there = bus.fetch(self.pc).ok_or((FETCH_FAULT, self.pc))?;
        let (word, len) = if there & 3 == 3 { (there, 4) } else { (expand(there).ok_or((ILLEGAL, there))?, 2) };
        let illegal = Err((ILLEGAL, there));
        let (rd, rs1, rs2) = (word >> 7 & 31, word >> 15 & 31, word >> 20 & 31);
        let (funct3, funct7) = (word >> 12 & 7, word >> 25);
        let (a, b) = (self.x[rs1 as usize], self.x[rs2 as usize]);
        let imm_i = (word as i32 >> 20) as u32;
        let mut next = self.pc.wrapping_add(len);
        let mut wrote = None;
        match word & 0x7f {
            0x37 => wrote = Some(word & 0xffff_f000),
            0x17 => wrote = Some(self.pc.wrapping_add(word & 0xffff_f000)),
            0x6f => {
                let to = (word as i32 >> 31 << 20) as u32
                    | word & 0xff000
                    | (word >> 20 & 1) << 11
                    | (word >> 21 & 0x3ff) << 1;
                (wrote, next) = (Some(next), self.pc.wrapping_add(to));
                self.cycles += 1;
            }
            0x67 if funct3 == 0 => {
                (wrote, next) = (Some(next), a.wrapping_add(imm_i) & !1);
                self.cycles += 1;
            }
            0x63 => {
                let taken = match funct3 {
                    0 => a == b,
                    1 => a != b,
                    4 => (a as i32) < b as i32,
                    5 => a as i32 >= b as i32,
                    6 => a < b,
                    7 => a >= b,
                    _ => return illegal,
                };
                if taken {
                    let to = (word as i32 >> 31 << 12) as u32
                        | (word >> 7 & 1) << 11
                        | (word >> 25 & 0x3f) << 5
                        | (word >> 8 & 15) << 1;
                    next = self.pc.wrapping_add(to);
                    self.cycles += 1;
                }
            }
            0x03 => {
                let at = a.wrapping_add(imm_i);
                let mut read = |bytes| bus.read(at, bytes).ok_or((LOAD_FAULT, at));
                wrote = Some(match funct3 {
                    0 => read(1)? as i8 as u32,
                    1 => read(2)? as i16 as u32,
                    2 => read(4)?,
                    4 => read(1)?,
                    5 => read(2)?,
                    _ => return illegal,
                });
                self.cycles += 1;
            }
            0x23 if funct3 < 3 => {
                let at = a.wrapping_add((word as i32 >> 25 << 5) as u32 | rd);
                bus.write(at, 1 << funct3, b).ok_or((STORE_FAULT, at))?;
                self.cycles += 1;
            }
            0x13 => {
                let shift = imm_i & 31;
                wrote = Some(match (funct3, imm_i >> 5 & 0x7f) {
                    (0, _) => a.wrapping_add(imm_i),
                    (1, 0) => a << shift,
                    (2, _) => ((a as i32) < imm_i as i32) as u32,
                    (3, _) => (a < imm_i) as u32,
                    (4, _) => a ^ imm_i,
                    (5, 0) => a >> shift,
                    (5, 0x20) => (a as i32 >> shift) as u32,
                    (6, _) => a | imm_i,
                    (7, _) => a & imm_i,
                    _ => return illegal,
                });
            }
            0x33 => {
                wrote = Some(match (funct7, funct3) {
                    (0, 0) => a.wrapping_add(b),
                    (0x20, 0) => a.wrapping_sub(b),
                    (0, 1) => a << (b & 31),
                    (0, 2) => ((a as i32) < b as i32) as u32,
                    (0, 3) => (a < b) as u32,
                    (0, 4) => a ^ b,
                    (0, 5) => a >> (b & 31),
                    (0x20, 5) => (a as i32 >> (b & 31)) as u32,
                    (0, 6) => a | b,
                    (0, 7) => a & b,
                    (1, _) => {
                        self.cycles += if funct3 < 4 { 1 } else { 32 };
                        multiply(funct3, a, b)
                    }
                    _ => return illegal,
                })
            }
            // One hart, in order: there is nothing to wait for.
            0x0f => {}
            0x2f if funct3 == 2 => {
                wrote = Some(self.atomic(bus, word >> 27, a, b)?);
                self.cycles += 2;
            }
            0x73 if funct3 == 0 => match word {
                0x0000_0073 => return Err((ECALL, 0)),
                0x0010_0073 => return Err((BREAKPOINT, self.pc)),
                0x3020_0073 => {
                    let was = if self.mstatus & MSTATUS_MPIE != 0 { MSTATUS_MIE } else { 0 };
                    self.mstatus = self.mstatus & !MSTATUS_MIE | was | MSTATUS_MPIE;
                    next = self.mepc;
                }
                0x1050_0073 => {
                    self.pc = next;
                    return Ok(Next::Waits);
                }
                _ => return illegal,
            },
            0x73 if funct3 != 4 => {
                let csr = word >> 20;
                let old = self.csr(csr);
                let by = if funct3 & 4 != 0 { rs1 } else { a };
                match funct3 & 3 {
                    1 => self.set_csr(csr, by),
                    // With no bits to change it only reads.
                    2 if rs1 != 0 => self.set_csr(csr, old | by),
                    3 if rs1 != 0 => self.set_csr(csr, old & !by),
                    _ => {}
                }
                wrote = Some(old);
            }
            _ => return illegal,
        }
        if let (Some(value), 1..) = (wrote, rd) {
            self.x[rd as usize] = value;
        }
        self.pc = next;
        Ok(Next::Runs)
    }

    fn atomic(&mut self, bus: &mut impl Bus, what: u32, at: u32, b: u32) -> Result<u32, Fault> {
        if what == 3 {
            // sc.w: 0 when it was stored.
            let holds = self.held.take() == Some(at);
            if holds {
                bus.write(at, 4, b).ok_or((STORE_FAULT, at))?;
            }
            return Ok(!holds as u32);
        }
        let old = bus.read(at, 4).ok_or((if what == 2 { LOAD_FAULT } else { STORE_FAULT }, at))?;
        let new = match what {
            2 => {
                self.held = Some(at);
                return Ok(old);
            }
            0 => old.wrapping_add(b),
            1 => b,
            4 => old ^ b,
            8 => old | b,
            12 => old & b,
            16 => (old as i32).min(b as i32) as u32,
            20 => (old as i32).max(b as i32) as u32,
            24 => old.min(b),
            28 => old.max(b),
            _ => return Err((ILLEGAL, 0)),
        };
        bus.write(at, 4, new).ok_or((STORE_FAULT, at))?;
        Ok(old)
    }

    fn csr(&self, which: u32) -> u32 {
        match which {
            0x300 => self.mstatus,
            // RV32 with A, C, I and M.
            0x301 => 1 << 30 | 1 << 12 | 1 << 8 | 1 << 2 | 1,
            0x304 => self.mie,
            0x305 => self.mtvec,
            0x340 => self.mscratch,
            0x341 => self.mepc,
            0x342 => self.mcause,
            0x343 => self.mtval,
            0xb00 | 0xc00 => self.cycles as u32,
            0xb80 | 0xc80 => (self.cycles >> 32) as u32,
            0xb02 | 0xc02 => self.retired as u32,
            0xb82 | 0xc82 => (self.retired >> 32) as u32,
            _ => self.others.get(&which).copied().unwrap_or(0),
        }
    }

    fn set_csr(&mut self, which: u32, value: u32) {
        match which {
            0x300 => self.mstatus = value & (MSTATUS_MIE | MSTATUS_MPIE) | MSTATUS_MPP,
            0x304 => self.mie = value,
            // Always a table, one entry for each interrupt.
            0x305 => self.mtvec = value & !0xff | 1,
            0x340 => self.mscratch = value,
            0x341 => self.mepc = value & !1,
            0x342 => self.mcause = value,
            0x343 => self.mtval = value,
            0xb00 => self.cycles = self.cycles & !0xffff_ffff | value as u64,
            0xb80 => self.cycles = (value as u64) << 32 | self.cycles & 0xffff_ffff,
            _ => drop(self.others.insert(which, value)),
        }
    }
}

fn multiply(funct3: u32, a: u32, b: u32) -> u32 {
    let (sa, sb) = (a as i32, b as i32);
    match funct3 {
        0 => a.wrapping_mul(b),
        1 => ((sa as i64 * sb as i64) >> 32) as u32,
        2 => ((sa as i64 * b as i64) >> 32) as u32,
        3 => ((a as u64 * b as u64) >> 32) as u32,
        // By zero there is no exception: all ones, and what was divided.
        4 if b == 0 => u32::MAX,
        4 => sa.wrapping_div(sb) as u32,
        5 => a.checked_div(b).unwrap_or(u32::MAX),
        6 if b == 0 => a,
        6 => sa.wrapping_rem(sb) as u32,
        _ => a.checked_rem(b).unwrap_or(a),
    }
}

/// The 32-bit instruction that a compressed one stands for.
fn expand(c: u32) -> Option<u32> {
    let bits = |from: u32, len: u32, to: u32| (c >> from & ((1 << len) - 1)) << to;
    let sign = |from: u32| (c >> 12 & 1).wrapping_neg() << from;
    let (rd, rs2) = (c >> 7 & 31, c >> 2 & 31);
    // The short registers are x8 to x15.
    let (near, far) = ((c >> 2 & 7) + 8, (c >> 7 & 7) + 8);
    let i = |op: u32, rd: u32, f3: u32, rs1: u32, imm: u32| imm << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op;
    let r =
        |f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32| f7 << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | rd << 7 | 0x33;
    let s = |rs2: u32, rs1: u32, imm: u32| (imm >> 5) << 25 | rs2 << 20 | rs1 << 15 | 2 << 12 | (imm & 31) << 7 | 0x23;
    let imm6 = sign(5) | bits(2, 5, 0);
    let jump = |rd: u32| {
        let to = sign(11)
            | bits(11, 1, 4)
            | bits(9, 2, 8)
            | bits(8, 1, 10)
            | bits(7, 1, 6)
            | bits(6, 1, 7)
            | bits(3, 3, 1)
            | bits(2, 1, 5);
        (to >> 20 & 1) << 31 | (to >> 1 & 0x3ff) << 21 | (to >> 11 & 1) << 20 | to & 0xff000 | rd << 7 | 0x6f
    };
    let branch = |f3: u32| {
        let to = sign(8) | bits(10, 2, 3) | bits(5, 2, 6) | bits(3, 2, 1) | bits(2, 1, 5);
        (to >> 12 & 1) << 31
            | (to >> 5 & 0x3f) << 25
            | far << 15
            | f3 << 12
            | (to >> 1 & 15) << 8
            | (to >> 11 & 1) << 7
            | 0x63
    };
    let word_at = bits(10, 3, 3) | bits(6, 1, 2) | bits(5, 1, 6);
    Some(match (c & 3, c >> 13) {
        (0, 0) => {
            let imm = bits(11, 2, 4) | bits(7, 4, 6) | bits(6, 1, 2) | bits(5, 1, 3);
            if imm == 0 {
                return None;
            }
            i(0x13, near, 0, 2, imm)
        }
        (0, 2) => i(0x03, near, 2, far, word_at),
        (0, 6) => s(near, far, word_at),
        (1, 0) => i(0x13, rd, 0, rd, imm6 & 0xfff),
        (1, 1) => jump(1),
        (1, 2) => i(0x13, rd, 0, 0, imm6 & 0xfff),
        (1, 3) if rd == 2 => {
            let imm = sign(9) | bits(6, 1, 4) | bits(5, 1, 6) | bits(3, 2, 7) | bits(2, 1, 5);
            i(0x13, 2, 0, 2, imm & 0xfff)
        }
        (1, 3) => (sign(17) | bits(2, 5, 12)) & 0xffff_f000 | rd << 7 | 0x37,
        (1, 4) => match (c >> 10 & 3, c >> 12 & 1, c >> 5 & 3) {
            (0, 0, _) => i(0x13, far, 5, far, rs2),
            (1, 0, _) => i(0x13, far, 5, far, 0x400 | rs2),
            (2, ..) => i(0x13, far, 7, far, imm6 & 0xfff),
            (3, 0, 0) => r(0x20, near, far, 0, far),
            (3, 0, 1) => r(0, near, far, 4, far),
            (3, 0, 2) => r(0, near, far, 6, far),
            (3, 0, 3) => r(0, near, far, 7, far),
            _ => return None,
        },
        (1, 5) => jump(0),
        (1, 6) => branch(0),
        (1, 7) => branch(1),
        (2, 0) if c >> 12 & 1 == 0 => i(0x13, rd, 1, rd, rs2),
        (2, 2) if rd != 0 => i(0x03, rd, 2, 2, bits(12, 1, 5) | bits(4, 3, 2) | bits(2, 2, 6)),
        (2, 4) => match (c >> 12 & 1, rd, rs2) {
            (0, 0, 0) => return None,
            (0, _, 0) => i(0x67, 0, 0, rd, 0),
            (0, ..) => r(0, rs2, 0, 0, rd),
            (1, 0, 0) => 0x0010_0073,
            (_, _, 0) => i(0x67, 1, 0, rd, 0),
            _ => r(0, rs2, rd, 0, rd),
        },
        (2, 6) => s(rs2, 2, bits(9, 4, 2) | bits(7, 2, 6)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ram(Vec<u8>);

    impl Bus for Ram {
        fn read(&mut self, at: u32, bytes: u32) -> Option<u32> {
            let all = self.0.get(at as usize..(at + bytes) as usize)?;
            Some(all.iter().rev().fold(0, |v, b| v << 8 | *b as u32))
        }

        fn write(&mut self, at: u32, bytes: u32, value: u32) -> Option<()> {
            let all = self.0.get_mut(at as usize..(at + bytes) as usize)?;
            all.copy_from_slice(&value.to_le_bytes()[..bytes as usize]);
            Some(())
        }
    }

    fn ram(words: &[u32]) -> Ram {
        let mut all: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        all.resize(0x1000, 0);
        Ram(all)
    }

    #[test]
    fn compressed_instructions_are_the_long_ones() {
        // As riscv32-esp-elf-as writes each pair.
        for (short, long) in [
            (0x1141u32, 0xff01_0113u32), // addi sp,sp,-16
            (0xc606, 0x0011_2623),       // sw ra,12(sp)
            (0x40b2, 0x00c1_2083),       // lw ra,12(sp)
            (0x8082, 0x0000_8067),       // ret
            (0x4501, 0x0000_0513),       // li a0,0
            (0x57fd, 0xfff0_0793),       // li a5,-1
            (0x4398, 0x0007_a703),       // lw a4,0(a5)
            (0xc3d8, 0x00e7_a223),       // sw a4,4(a5)
            (0x8f99, 0x40e7_87b3),       // sub a5,a5,a4
            (0x8b85, 0x0017_f793),       // andi a5,a5,1
            (0x87aa, 0x00a0_07b3),       // mv a5,a0
            (0x953e, 0x00f5_0533),       // add a0,a0,a5
            (0x679d, 0x0000_77b7),       // lui a5,0x7
            (0x0068, 0x00c1_0513),       // addi a0,sp,12
            (0x070a, 0x0027_1713),       // slli a4,a4,2
            (0x8319, 0x0067_5713),       // srli a4,a4,6
            (0x8709, 0x4027_5713),       // srai a4,a4,2
            (0xa001, 0x0000_006f),       // j .
            (0xbffd, 0xfffff06f),        // j .-2
            (0xdffd, 0xfe078fe3),        // beqz a5,.-2
        ] {
            assert_eq!(expand(short).map(|w| format!("{w:08x}")), Some(format!("{long:08x}")), "{short:04x}");
        }
        assert_eq!(expand(0), None);
    }

    #[test]
    fn it_divides_as_the_manual_says() {
        assert_eq!(multiply(4, -7i32 as u32, 2), -3i32 as u32);
        assert_eq!(multiply(6, -7i32 as u32, 2), -1i32 as u32);
        assert_eq!(
            (multiply(4, 5, 0), multiply(5, 5, 0), multiply(6, 5, 0), multiply(7, 5, 0)),
            (u32::MAX, u32::MAX, 5, 5)
        );
        assert_eq!(multiply(4, 0x8000_0000, u32::MAX), 0x8000_0000);
        assert_eq!(multiply(1, u32::MAX, u32::MAX), 0);
        assert_eq!(multiply(3, u32::MAX, u32::MAX), u32::MAX - 1);
    }

    #[test]
    fn an_interrupt_goes_to_its_entry_and_comes_back() {
        // At 0: wfi, then j to itself. The entry of interrupt 27 is an mret.
        let mut words = vec![0x1050_0073, 0x0000_006f];
        words.resize(0x100 / 4 + 32, 0x0000_006f);
        words[0x100 / 4 + 27] = 0x3020_0073;
        let mut bus = ram(&words);
        let mut cpu = Cpu::at(0);
        (cpu.mtvec, cpu.mie, cpu.mstatus) = (0x101, 1 << 27, MSTATUS_MIE);
        assert_eq!(cpu.step(&mut bus, 0), Next::Waits);
        assert!(!cpu.wakes(1 << 3) && cpu.wakes(1 << 27));
        cpu.step(&mut bus, 1 << 27);
        assert_eq!((cpu.pc, cpu.mcause, cpu.mepc), (0x100 + 27 * 4, 1 << 31 | 27, 4));
        assert_eq!(cpu.mstatus & MSTATUS_MIE, 0);
        cpu.step(&mut bus, 1 << 27); // not another one inside it
        assert_eq!((cpu.pc, cpu.mstatus & MSTATUS_MIE), (4, MSTATUS_MIE));
    }

    #[test]
    fn what_is_not_there_is_an_exception() {
        // lw a0,0(a1), where there is nothing.
        let mut cpu = Cpu::at(0);
        (cpu.mtvec, cpu.x[11]) = (0x200, 0x8000);
        cpu.step(&mut ram(&[0x0005_a503]), 0);
        assert_eq!((cpu.pc, cpu.mcause, cpu.mtval), (0x200, LOAD_FAULT, 0x8000));
    }
}
