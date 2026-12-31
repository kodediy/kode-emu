//! A chip's registers, read and written while it runs, for what esp-emu keeps in them and
//! tells nobody: over its `--gdb`, as a debugger does. The chip stands still
//! for the moment it takes, and its emulated time with it.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_millis(500);
/// How the answer to a debugger's break begins.
const ASKED: &str = "T02";

pub struct Registers {
    stream: TcpStream,
    heard: Vec<u8>,
    /// When it last went on.
    went: Instant,
}

impl Registers {
    /// To a chip whose esp-emu serves GDB there.
    pub fn connect(at: SocketAddr) -> io::Result<Registers> {
        let stream = TcpStream::connect_timeout(&at, PATIENCE)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        let mut r = Registers { stream, heard: vec![], went: Instant::now() };
        // Whoever connects finds it stopped.
        r.go_on()?;
        Ok(r)
    }

    /// The 32-bit registers at @addresses, all at one instant.
    pub fn read<const N: usize>(&mut self, addresses: [u32; N]) -> io::Result<[u32; N]> {
        self.stopped(|r| {
            let mut values = [0; N];
            for (value, at) in values.iter_mut().zip(addresses) {
                *value = r.word(at)?;
            }
            Ok(values)
        })
    }

    /// @f, with the chip standing still.
    pub fn stopped<T>(&mut self, f: impl FnOnce(&mut Registers) -> io::Result<T>) -> io::Result<T> {
        let why = self.stop()?;
        if !why.starts_with(ASKED) {
            self.leave()?;
            return Err(io::Error::other(format!("it stopped by itself: {why}")));
        }
        let got = f(self);
        self.go_on()?;
        got
    }

    /// Break in, and what it says of it. A break too soon after it goes on is
    /// lost, or answered with the next: some answer more than once.
    fn stop(&mut self) -> io::Result<String> {
        const SOON: Duration = Duration::from_millis(2);
        const AGAIN: Duration = Duration::from_millis(50);
        std::thread::sleep(SOON.saturating_sub(self.went.elapsed()));
        self.stream.set_read_timeout(Some(AGAIN))?;
        let mut why = Err(io::ErrorKind::TimedOut.into());
        for _ in 0..PATIENCE.as_millis() / AGAIN.as_millis() {
            self.stream.write_all(b"\x03")?;
            why = self.answer();
            if !why.as_ref().is_err_and(|e| matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)) {
                break;
            }
        }
        self.stream.set_read_timeout(Some(PATIENCE))?;
        why
    }

    fn go_on(&mut self) -> io::Result<()> {
        self.went = Instant::now();
        self.say("c")
    }

    /// A stop that nobody asked for: the program's crash, which esp-emu leaves
    /// to its debugger. Let go, it tells of it as with none.
    pub fn crashed(&mut self) -> io::Result<bool> {
        self.stream.set_nonblocking(true)?;
        let heard = self.answer();
        self.stream.set_nonblocking(false)?;
        match heard {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
            // An answer that came too late for whoever asked.
            Ok(why) if why.starts_with(ASKED) => self.go_on().map(|()| false),
            Ok(why) if why.starts_with(['T', 'S']) => self.leave().map(|()| true),
            Ok(_) => Ok(false),
        }
    }

    /// No longer its debugger: esp-emu closes the connection.
    fn leave(&mut self) -> io::Result<()> {
        self.say("D")?;
        self.answer().map(drop)
    }

    /// The register at @at, of a chip [stopped](Self::stopped).
    pub fn word(&mut self, at: u32) -> io::Result<u32> {
        let b = self.bytes(at, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// @len bytes of its memory from @at on.
    pub fn bytes(&mut self, at: u32, len: usize) -> io::Result<Vec<u8>> {
        const AT_ONCE: usize = 512;
        let mut read = Vec::with_capacity(len);
        while read.len() < len {
            let (from, n) = (at.wrapping_add(read.len() as u32), (len - read.len()).min(AT_ONCE));
            self.say(&format!("m{from:x},{n:x}"))?;
            let hex = self.told()?;
            let bytes = |h: &str| -> Option<Vec<u8>> {
                (0..n).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect()
            };
            let some = bytes(&hex).filter(|_| hex.len() == 2 * n);
            read.extend(some.ok_or_else(|| io::Error::other(format!("0x{from:x} reads {hex:?}")))?);
        }
        Ok(read)
    }

    pub fn write(&mut self, at: u32, value: u32) -> io::Result<()> {
        self.say(&format!("M{at:x},4:{:08x}", value.swap_bytes()))?;
        match self.told()?.as_str() {
            "OK" => Ok(()),
            no => Err(io::Error::other(format!("0x{at:x} takes no value: {no:?}"))),
        }
    }

    fn say(&mut self, packet: &str) -> io::Result<()> {
        let sum = packet.bytes().fold(0u8, u8::wrapping_add);
        self.stream.write_all(format!("${packet}#{sum:02x}").as_bytes())
    }

    /// What it answers, but to a break.
    fn told(&mut self) -> io::Result<String> {
        loop {
            let packet = self.answer()?;
            if !packet.starts_with(ASKED) {
                return Ok(packet);
            }
        }
    }

    /// The next packet it sends: `$...#` and two digits.
    fn answer(&mut self) -> io::Result<String> {
        loop {
            if let Some(from) = self.heard.iter().position(|b| *b == b'$') {
                if let Some(len) = self.heard[from..].iter().position(|b| *b == b'#') {
                    if self.heard.len() >= from + len + 3 {
                        let packet = String::from_utf8_lossy(&self.heard[from + 1..from + len]).into_owned();
                        self.heard.drain(..from + len + 3);
                        self.stream.write_all(b"+")?;
                        return Ok(packet);
                    }
                }
            }
            let mut some = [0; 256];
            match self.stream.read(&mut some)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => self.heard.extend_from_slice(&some[..n]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_register_is_read_as_a_debugger_does_and_the_chip_goes_on() {
        let stub = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = stub.local_addr().unwrap();
        let chip = std::thread::spawn(move || {
            let (mut s, _) = stub.accept().unwrap();
            let mut hear = |n: usize| {
                let mut b = vec![0; n];
                s.read_exact(&mut b).unwrap();
                String::from_utf8(b).unwrap()
            };
            assert_eq!(hear(6), "$c#63\x03");
            let mut s = s.try_clone().unwrap();
            s.write_all(b"+$T02thread:1;#d6").unwrap();
            let mut b = [0; 16];
            s.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"+$m60006048,4#65");
            s.write_all(b"+$1d04").unwrap();
            s.write_all(b"1c04#00").unwrap();
            let mut b = [0; 6];
            s.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"+$c#63");
        });
        assert_eq!(Registers::connect(at).unwrap().read([0x6000_6048]).unwrap(), [0x041c_041d]);
        chip.join().unwrap();
    }

    #[test]
    fn a_program_that_crashes_is_let_go_to_say_so() {
        let stub = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = stub.local_addr().unwrap();
        let mut chip = Registers::connect(at).unwrap();
        let (mut s, _) = stub.accept().unwrap();
        assert!(!chip.crashed().unwrap());
        let mut b = [0; 5];
        s.read_exact(&mut b).unwrap();
        s.write_all(b"+$T0bthread:2;#07$OK#9a").unwrap();
        while !chip.crashed().unwrap() {}
        let mut b = [0; 6];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"+$D#44");
    }
}
