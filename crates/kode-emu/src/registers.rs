//! A chip's registers, read while it runs, for what esp-emu keeps in them and
//! tells nobody: over its `--gdb`, as a debugger does. The chip stands still
//! for the moment it takes, and its emulated time with it.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(500);
/// What it says when it stops, before the signal.
const STOPPED: char = 'T';
/// That signal when it was asked to: any other, and the firmware crashed.
const ASKED: &str = "T02";

pub struct Registers {
    stream: TcpStream,
    heard: Vec<u8>,
}

impl Registers {
    /// To a chip whose esp-emu serves GDB there.
    pub fn connect(at: SocketAddr) -> io::Result<Registers> {
        let stream = TcpStream::connect_timeout(&at, PATIENCE)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        let mut r = Registers { stream, heard: vec![] };
        // Whoever connects finds it stopped.
        r.say("c")?;
        Ok(r)
    }

    /// The 32-bit registers at @addresses, all at one instant.
    pub fn read<const N: usize>(&mut self, addresses: [u32; N]) -> io::Result<[u32; N]> {
        let blocks = self.blocks(&addresses.map(|at| (at, 1)))?;
        Ok(std::array::from_fn(|i| blocks[i][0]))
    }

    /// As many registers in a row as each of @blocks says, from its address on:
    /// all at one instant.
    pub fn blocks(&mut self, blocks: &[(u32, usize)]) -> io::Result<Vec<Vec<u32>>> {
        self.stream.write_all(b"\x03")?;
        loop {
            let said = self.answer()?;
            if said.starts_with(ASKED) {
                break;
            } else if said.starts_with(STOPPED) {
                return self.leave();
            }
        }
        let values = blocks.iter().map(|&(at, words)| self.block(at, words)).collect();
        // Whatever it answered, it goes on.
        self.say("c")?;
        values
    }

    fn block(&mut self, at: u32, words: usize) -> io::Result<Vec<u32>> {
        self.say(&format!("m{at:x},{:x}", words * 4))?;
        let hex = loop {
            let said = self.answer()?;
            // It may have stopped by itself too, just then.
            if !said.starts_with(STOPPED) {
                break said;
            }
        };
        let values: Vec<u32> = (hex.as_bytes().chunks(8))
            .filter_map(|w| u32::from_str_radix(std::str::from_utf8(w).ok()?, 16).ok())
            .map(u32::swap_bytes)
            .collect();
        if hex.len() != words * 8 || values.len() != words {
            return Err(io::Error::other(format!("0x{at:x} reads {hex:?}")));
        }
        Ok(values)
    }

    /// Leaves it if it crashed: it then stands still for the debugger, and tells
    /// why it crashed once there is none. An error too when it is gone.
    pub fn look(&mut self) -> io::Result<()> {
        self.stream.set_nonblocking(true)?;
        let mut some = [0; 256];
        let read = self.stream.read(&mut some);
        self.stream.set_nonblocking(false)?;
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => self.heard.extend_from_slice(&some[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        }
        if self.heard.contains(&b'$') && self.answer()?.starts_with(STOPPED) {
            return self.leave();
        }
        Ok(())
    }

    fn leave<T>(&mut self) -> io::Result<T> {
        self.say("D")?;
        Err(io::Error::other("the firmware crashed"))
    }

    fn say(&mut self, packet: &str) -> io::Result<()> {
        let sum = packet.bytes().fold(0u8, u8::wrapping_add);
        self.stream.write_all(format!("${packet}#{sum:02x}").as_bytes())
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
    fn a_chip_that_crashed_is_left_to_say_why() {
        for asking in [true, false] {
            let stub = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut r = Registers::connect(stub.local_addr().unwrap()).unwrap();
            let (mut s, _) = stub.accept().unwrap();
            s.write_all(b"$T0bthread:1;#00").unwrap();
            let left = if asking {
                r.read([0x6000_6048]).map(|_| ())
            } else {
                (0..100).try_for_each(|_| {
                    std::thread::sleep(Duration::from_millis(5));
                    r.look()
                })
            };
            assert!(left.is_err());
            drop(r);
            let mut told = String::new();
            s.read_to_string(&mut told).unwrap();
            assert!(told.ends_with("+$D#44"), "{told:?}");
        }
    }
}
