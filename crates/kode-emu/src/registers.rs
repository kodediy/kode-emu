//! A chip's registers, read while it runs, for what esp-emu keeps in them and
//! tells nobody: over its `--gdb`, as a debugger does. The chip stands still
//! for the moment it takes, and its emulated time with it.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(500);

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
        self.stream.write_all(b"\x03")?;
        self.answer()?;
        let mut values = [0; N];
        for (value, at) in values.iter_mut().zip(addresses) {
            self.say(&format!("m{at:x},4"))?;
            let hex = self.answer()?;
            let word = u32::from_str_radix(&hex, 16).ok().filter(|_| hex.len() == 8);
            *value = word.ok_or_else(|| io::Error::other(format!("0x{at:x} reads {hex:?}")))?.swap_bytes();
        }
        self.say("c")?;
        Ok(values)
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
}
