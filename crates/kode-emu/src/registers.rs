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

    /// What stops it, from another thread.
    pub fn stopper(&self) -> io::Result<Stopper> {
        Ok(Stopper(self.stream.try_clone()?))
    }

    /// Wait until it stops, and why. A chip that runs says nothing for as long as it likes.
    pub fn stopped(&mut self) -> io::Result<String> {
        self.stream.set_read_timeout(None)?;
        let why = loop {
            match self.answer() {
                Ok(said) if !said.starts_with('T') => {}
                why => break why,
            }
        };
        self.stream.set_read_timeout(Some(PATIENCE))?;
        why
    }

    // What follows is for a chip that is stopped.

    pub fn go(&mut self) -> io::Result<()> {
        self.say("c")
    }

    /// It goes on as if nobody had been here.
    pub fn detach(&mut self) -> io::Result<()> {
        self.done("D")
    }

    fn ask(&mut self, packet: &str) -> io::Result<String> {
        self.say(packet)?;
        // It may have been told to stop again as it stopped, and says so again.
        loop {
            let said = self.answer()?;
            if !said.starts_with("T02") {
                return Ok(said);
            }
        }
    }

    fn done(&mut self, packet: &str) -> io::Result<()> {
        match self.ask(packet)?.as_str() {
            "OK" => Ok(()),
            no => Err(io::Error::other(format!("{packet} is answered {no:?}"))),
        }
    }

    fn hex(&mut self, packet: &str, len: usize) -> io::Result<Vec<u8>> {
        let said = self.ask(packet)?;
        let byte = |i: usize| said.get(2 * i..2 * i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
        let bytes: Option<Vec<u8>> = (0..len).map(byte).collect();
        bytes.ok_or_else(|| io::Error::other(format!("{packet} is answered {said:?}")))
    }

    pub fn memory(&mut self, at: u32, len: usize) -> io::Result<Vec<u8>> {
        let mut all = Vec::with_capacity(len);
        while all.len() < len {
            let n = (len - all.len()).min(0x1000);
            all.extend(self.hex(&format!("m{:x},{n:x}", at as usize + all.len()), n)?);
        }
        Ok(all)
    }

    pub fn word(&mut self, at: u32) -> io::Result<u32> {
        Ok(self.words(at, 1)?[0])
    }

    /// @n registers in a row.
    pub fn words(&mut self, at: u32, n: usize) -> io::Result<Vec<u32>> {
        let bytes = self.memory(at, 4 * n)?;
        Ok(bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
    }

    pub fn write(&mut self, at: u32, value: u32) -> io::Result<()> {
        self.done(&format!("M{at:x},4:{:08x}", value.swap_bytes()))
    }

    /// One of the processor's, 32 for its pc.
    pub fn register(&mut self, n: u8) -> io::Result<u32> {
        let b = self.hex(&format!("p{n:x}"), 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn set_register(&mut self, n: u8, v: u32) -> io::Result<()> {
        self.done(&format!("P{n:x}={:08x}", v.swap_bytes()))
    }

    /// Stop it, or not any more, before an instruction of @len bytes.
    pub fn breaks(&mut self, at: u32, len: u8, on: bool) -> io::Result<()> {
        self.done(&format!("{}0,{at:x},{len}", if on { 'Z' } else { 'z' }))
    }

    /// One instruction.
    pub fn step(&mut self) -> io::Result<()> {
        self.ask("s").map(drop)
    }

    /// The 32-bit registers at @addresses, all at one instant, of a chip that runs.
    pub fn read<const N: usize>(&mut self, addresses: [u32; N]) -> io::Result<[u32; N]> {
        self.stream.write_all(b"\x03")?;
        loop {
            let said = self.answer()?;
            if said.starts_with("T02") {
                break;
            } else if said.starts_with('T') {
                // It stands still for the debugger, and tells why once there is none.
                self.detach()?;
                return Err(io::Error::other("the firmware crashed"));
            }
        }
        let mut values = [0; N];
        let read = values.iter_mut().zip(addresses).try_for_each(|(v, at)| self.word(at).map(|w| *v = w));
        // Whatever it answered, it goes on.
        self.go()?;
        read.map(|()| values)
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

pub struct Stopper(TcpStream);

impl Stopper {
    pub fn stop(&self) -> io::Result<()> {
        (&self.0).write_all(b"\x03")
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
        let stub = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut r = Registers::connect(stub.local_addr().unwrap()).unwrap();
        let (mut s, _) = stub.accept().unwrap();
        s.write_all(b"$T0bthread:1;#00$OK#9a").unwrap();
        assert!(r.read([0x6000_6048]).is_err());
        drop(r);
        let mut told = String::new();
        s.read_to_string(&mut told).unwrap();
        assert!(told.ends_with("+$D#44+"), "{told:?}");
    }
}
