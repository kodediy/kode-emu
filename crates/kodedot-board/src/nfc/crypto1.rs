//! Crypto1, the cipher of MIFARE Classic, as published in "Dismantling MIFARE
//! Classic" (Garcia and others, 2008): a 48-bit register, its feedback, and a
//! filter over twenty of its bits. Bits go lowest first in each byte.

/// The cipher's register: bit 0 is the next to leave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crypto1(u64);

const TAPS: [u8; 18] = [0, 5, 9, 10, 12, 14, 15, 17, 19, 24, 25, 27, 29, 35, 39, 41, 42, 43];

fn fa(y: [bool; 4]) -> bool {
    ((y[0] | y[1]) ^ (y[0] & y[3])) ^ (y[2] & ((y[0] ^ y[1]) | y[3]))
}

fn fb(y: [bool; 4]) -> bool {
    ((y[0] & y[1]) | y[2]) ^ ((y[0] ^ y[1]) & (y[2] | y[3]))
}

fn fc(y: [bool; 5]) -> bool {
    (y[0] | ((y[1] | y[4]) & (y[3] ^ y[4]))) ^ ((y[0] ^ (y[1] & y[3])) & ((y[2] ^ y[3]) | (y[1] & y[4])))
}

impl Crypto1 {
    pub fn new(key: [u8; 6]) -> Crypto1 {
        Crypto1(key.iter().enumerate().fold(0, |s, (i, b)| s | u64::from(*b) << (8 * i)))
    }

    /// The keystream's bit now, with nothing moved.
    pub fn peek(&self) -> bool {
        let four = |at: u8| [0, 2, 4, 6].map(|i| self.0 >> (at + i) & 1 == 1);
        fc([fa(four(9)), fb(four(17)), fb(four(25)), fa(four(33)), fb(four(41))])
    }

    /// The keystream's bit now; and the register moves on, taking @input in.
    pub fn bit(&mut self, input: bool) -> bool {
        let out = self.peek();
        let fed = TAPS.iter().fold(input, |x, t| x ^ (self.0 >> t & 1 == 1));
        self.0 = self.0 >> 1 | u64::from(fed) << 47;
        out
    }

    /// Eight of them, with @input's bits going in.
    pub fn byte(&mut self, input: u8) -> u8 {
        (0..8).fold(0, |v, i| v | u8::from(self.bit(input >> i & 1 == 1)) << i)
    }

    /// Eight of them while enciphered bits go in, each deciphered first.
    pub fn byte_of_cipher(&mut self, cipher: u8) -> u8 {
        (0..8).fold(0, |v, i| {
            let plain = (cipher >> i & 1 == 1) ^ self.peek();
            self.bit(plain);
            v | u8::from(plain) << i
        })
    }

    /// @bytes enciphered, or deciphered, each with its parity bit: the
    /// parity's is the keystream's next, which the next data bit uses again.
    pub fn over(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<bool>) {
        bytes.iter().map(|b| (b ^ self.byte(0), self.peek())).unzip()
    }
}

/// The tag's nonce @n clocks later: a 16-bit register, 32 bits of its output.
pub fn successor(nonce: [u8; 4], n: u32) -> [u8; 4] {
    let mut x = u32::from_le_bytes(nonce);
    for _ in 0..n {
        x = x >> 1 | ((x >> 16 ^ x >> 18 ^ x >> 19 ^ x >> 21) & 1) << 31;
    }
    x.to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gives_the_keystream_that_others_do() {
        // The same as the Crypto1 of kode-sdk, which opens real cards with it.
        let mut c = Crypto1::new([0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5]);
        let (uid, nt) = ([0x11, 0x22, 0x33, 0x44], [0x01, 0x20, 0x01, 0x45]);
        let into = [0, 1, 2, 3].map(|i| uid[i] ^ nt[i]);
        assert_eq!(into.map(|b| c.byte(b)), [0x70, 0x75, 0xC8, 0x75]);
        let plain = [0xCA, 0xFE, 0xBA, 0xBE].map(|b| b ^ c.byte_of_cipher(b));
        assert_eq!(plain, [0x37, 0x5A, 0x09, 0x19]);
        assert_eq!([0; 4].map(|b| c.byte(b)), [0xB8, 0xE1, 0xA8, 0xB7]);
        assert!(c.peek());
        assert_eq!(successor(nt, 64), [0x63, 0xE5, 0xBC, 0xA7]);
        assert_eq!(successor(nt, 96), [0x99, 0x37, 0x30, 0xBD]);
    }
}
