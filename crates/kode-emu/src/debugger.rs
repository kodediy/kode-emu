//! A chip's `--gdb` in esp-emu, held for as long as it runs: breakpoints, and
//! what it has in its registers and memory while it stands at one.
//!
//! What is asked goes out all together and is answered all together, so a
//! hundred reads take what one does.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::fd::AsRawFd;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_millis(500);
/// How many times it is asked to stop: now and then it does not hear.
const TIMES: usize = 8;
/// The program counter's number, after the 32 registers.
const PC: usize = 32;

/// Why it stands still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// At a breakpoint.
    There,
    /// Because it was asked to.
    Asked,
    /// The firmware crashed.
    Crashed,
}

/// The core's registers, as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regs(pub [u32; 33]);

impl Regs {
    pub fn pc(&self) -> u32 {
        self.0[PC]
    }
}

/// Things to do, in order, that are sent as one.
#[derive(Default)]
pub struct Batch(Vec<String>);

impl Batch {
    pub fn write(&mut self, at: u32, words: &[u32]) -> &mut Self {
        let hex: String = words.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect();
        self.0.push(format!("M{at:x},{:x}:{hex}", words.len() * 4));
        self
    }

    pub fn byte(&mut self, at: u32, to: u8) -> &mut Self {
        self.0.push(format!("M{at:x},1:{to:02x}"));
        self
    }

    pub fn reg(&mut self, n: usize, to: u32) -> &mut Self {
        self.0.push(format!("P{n:x}={:08x}", to.swap_bytes()));
        self
    }

    pub fn pc(&mut self, to: u32) -> &mut Self {
        self.reg(PC, to)
    }

    /// Past the breakpoint it stands at.
    pub fn over(&mut self, at: u32) -> &mut Self {
        self.0.extend([format!("z1,{at:x},2"), "s".into(), format!("Z1,{at:x},2")]);
        self
    }
}

pub struct Debugger {
    stream: TcpStream,
    heard: Vec<u8>,
}

impl Debugger {
    /// Whoever connects finds the chip standing still.
    pub fn connect(at: SocketAddr) -> io::Result<Debugger> {
        let stream = TcpStream::connect_timeout(&at, PATIENCE)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        Ok(Debugger { stream, heard: vec![] })
    }

    pub fn fd(&self) -> i32 {
        self.stream.as_raw_fd()
    }

    /// Stop at each of those from now on.
    pub fn stop_at(&mut self, places: impl Iterator<Item = u32>) -> io::Result<()> {
        self.run(&Batch(places.map(|at| format!("Z1,{at:x},2")).collect()))
    }

    /// Do all that.
    pub fn run(&mut self, batch: &Batch) -> io::Result<()> {
        self.say(&batch.0)?;
        for asked in &batch.0 {
            // A step's answer is that it stopped.
            let step = asked == "s";
            let said = self.answer(step)?;
            if !step && said != "OK" {
                return Err(io::Error::other(format!("{asked:.40} is answered {said:?}")));
            }
        }
        Ok(())
    }

    /// The words at each of @places: where, and how many.
    pub fn read(&mut self, places: &[(u32, usize)]) -> io::Result<Vec<Vec<u32>>> {
        let asked: Vec<_> = places.iter().map(|(at, n)| format!("m{at:x},{:x}", n * 4)).collect();
        self.say(&asked)?;
        places.iter().map(|&(_, n)| words(&self.answer(false)?, n)).collect()
    }

    pub fn regs(&mut self) -> io::Result<Regs> {
        self.say(&["g".into()])?;
        let all = words(&self.answer(false)?, PC + 1)?;
        Ok(Regs(std::array::from_fn(|i| all[i])))
    }

    pub fn go(&mut self) -> io::Result<()> {
        self.say(&["c".into()])
    }

    /// Stand still. It may have been stopping by itself just then.
    pub fn stop(&mut self) -> io::Result<Stopped> {
        let mut heard = Err(ErrorKind::TimedOut.into());
        for _ in 0..TIMES {
            self.stream.write_all(b"\x03")?;
            heard = self.answer(true).map(|said| why(&said));
            let late = |e: &io::Error| matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
            if !heard.as_ref().is_err_and(late) {
                break;
            }
        }
        heard
    }

    /// If it said by itself that it stopped, why.
    pub fn stopped(&mut self) -> io::Result<Option<Stopped>> {
        self.stream.set_nonblocking(true)?;
        let some = self.hear();
        self.stream.set_nonblocking(false)?;
        match some {
            Err(e) if e.kind() != ErrorKind::WouldBlock => return Err(e),
            _ => {}
        }
        Ok(self.packet()?.map(|said| why(&said)))
    }

    /// Let the chip be, with no breakpoints: one that crashed says what it has
    /// to say only then.
    pub fn leave(&mut self) {
        let _ = self.say(&["D".into()]);
    }

    fn say(&mut self, packets: &[String]) -> io::Result<()> {
        let mut all = vec![];
        for p in packets {
            let sum = p.bytes().fold(0u8, u8::wrapping_add);
            all.extend(format!("${p}#{sum:02x}").bytes());
        }
        self.stream.write_all(&all)
    }

    /// The next answer: that it stopped, or any other. One of the first may
    /// come between the others, from a stop asked for as it was stopping.
    fn answer(&mut self, stop: bool) -> io::Result<String> {
        loop {
            while let Some(said) = self.packet()? {
                if said.starts_with('T') == stop {
                    return Ok(said);
                }
            }
            self.hear()?;
        }
    }

    fn hear(&mut self) -> io::Result<()> {
        let mut some = [0; 4096];
        match self.stream.read(&mut some)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            n => {
                self.heard.extend_from_slice(&some[..n]);
                Ok(())
            }
        }
    }

    /// The next whole packet heard: `$...#` and two digits.
    fn packet(&mut self) -> io::Result<Option<String>> {
        let Some(from) = self.heard.iter().position(|b| *b == b'$') else { return Ok(None) };
        let Some(len) = self.heard[from..].iter().position(|b| *b == b'#') else { return Ok(None) };
        if self.heard.len() < from + len + 3 {
            return Ok(None);
        }
        let packet = String::from_utf8_lossy(&self.heard[from + 1..from + len]).into_owned();
        self.heard.drain(..from + len + 3);
        self.stream.write_all(b"+")?;
        Ok(Some(packet))
    }
}

fn why(said: &str) -> Stopped {
    match said.get(..3) {
        Some("T05") => Stopped::There,
        Some("T02") => Stopped::Asked,
        _ => Stopped::Crashed,
    }
}

/// As many words as that, in the hexadecimal of their bytes.
fn words(hex: &str, many: usize) -> io::Result<Vec<u32>> {
    let all: Option<Vec<u32>> = hex
        .as_bytes()
        .chunks(8)
        .map(|w| u32::from_str_radix(std::str::from_utf8(w).ok()?, 16).ok().map(u32::swap_bytes))
        .collect();
    let whole = |all: &Vec<u32>| all.len() == many && hex.len() == many * 8;
    all.filter(whole).ok_or_else(|| io::Error::other(format!("{many} words read {hex:.80?}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn all_that_is_asked_goes_at_once_and_a_late_stop_is_no_answer() {
        let stub = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = stub.local_addr().unwrap();
        let chip = std::thread::spawn(move || {
            let (mut s, _) = stub.accept().unwrap();
            let mut b = [0; 1];
            s.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"\x03");
            s.write_all(b"+$T05swbreak:;thread:1;#00").unwrap();
            let asked = b"+$m60006010,4#58$m60006048,8#65";
            let mut b = [0; 31];
            s.read_exact(&mut b).unwrap();
            assert_eq!(String::from_utf8_lossy(&b[..15]), String::from_utf8_lossy(&asked[..15]));
            // The stop that was asked for, late, and the answers in pieces.
            s.write_all(b"$T02thread:1;#00$01000000#00$0200").unwrap();
            s.write_all(b"000003000000#00").unwrap();
            // Until the other one has gone.
            let _ = s.read_to_end(&mut vec![]);
        });
        let mut d = Debugger::connect(at).unwrap();
        assert_eq!(d.stop().unwrap(), Stopped::There);
        assert_eq!(d.read(&[(0x6000_6010, 1), (0x6000_6048, 2)]).unwrap(), [vec![1], vec![2, 3]]);
        drop(d);
        chip.join().unwrap();
    }

    #[test]
    fn words_are_in_the_order_of_their_bytes() {
        assert_eq!(words("1d041c04", 1).unwrap(), [0x041c_041d]);
        assert!(words("1d041c", 1).is_err());
        assert!(words("E01", 1).is_err());
        let mut b = Batch::default();
        b.write(0x600b_0c14, &[0x1234, 5]).reg(10, 1).pc(0x4080_0000).over(0x4080_0002);
        assert_eq!(b.0[..3], ["M600b0c14,8:3412000005000000", "Pa=01000000", "P20=00008040"]);
        assert_eq!(b.0[3..], ["z1,40800002,2", "s", "Z1,40800002,2"]);
    }
}
