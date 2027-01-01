//! What talks through a serial port (a GPS, a CO₂ sensor), on any of the P4's.
//!
//! The P4 has five UARTs, and an app may put any of them on J3. esp-emu runs
//! the five, but joins what is plugged in to UART0 and UART1 only (1.7.0):
//! what an app says through the others gets nowhere. So kode-emu carries the
//! bytes of UART2 to UART4 itself, through the chip's registers.
//!
//! Such a UART's transmitter is kept full, with bytes that go nowhere: an app
//! that wants to say something finds no room and waits, as it does on a slow
//! line. Every [`EVERY`] there is room for a moment, and what is written then
//! comes out of the UART's own receiver (its loopback), where it is read; what
//! the part says goes in by the same way. The app's driver sees a UART whose
//! line takes some milliseconds more.
//!
//! The part itself does not change: it hears a second device on its own two
//! wires, the other way round, which is this.
//!
//! A bus of one wire (smart servos) goes through the registers on UART1 too:
//! esp-emu takes nothing plugged in to one pad for both ways. What the app
//! says comes back to it, as on the wire, and then what the servos answer,
//! which hear only who talks at their own speed. An answer takes some
//! milliseconds to come, or tens of them on a busy computer, whose esp-emu is
//! slow to stop. On UART0, the console's, there is no bus.
//!
//! What it does not do: an app that reads the receiver's FIFO without its
//! interrupts may find its own bytes there now and then; how fast each byte
//! goes by (of a part alone on its port, not even whether both have the same);
//! and an app's own CTS and RTS on these ports, which no part has.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cosim::{register, uart_rx, Claim, Client, Payload};
use kode_physics::{Bus, Smart};

use crate::registers::{Chip, Stopped, A0};

/// How often a UART in use is served, and how often the wires are looked at
/// while there is none.
const EVERY: Duration = Duration::from_millis(8);
const LOOKS: Duration = Duration::from_millis(40);
/// A bus is served this often instead while there is talk on it, and for how
/// long after the last of it: who asks a chain of servos asks one after another.
const TALKING: Duration = Duration::from_millis(2);
const LULL: Duration = Duration::from_millis(300);
/// How many turns with nothing asked for, and there is room all the same: for
/// who writes without waiting for the interrupt.
const ANYWAY: u32 = 5;
/// How long there is room.
const ROOM: Duration = Duration::from_micros(300);

/// The UARTs that esp-emu joins nothing to, and those that a bus may be on.
const OURS: &[u32] = &[2, 3, 4];
const BUSES: &[u32] = &[1, 2, 3, 4];

/// Something that talks through a serial port, by the GPIOs it is on.
#[derive(Clone, Debug)]
pub enum Talks {
    /// A part with a wire to hear and another to say.
    Alone { hears: u8, says: u8 },
    /// Smart servos, all on the same wire.
    Bus { on: u8, servos: Vec<Arc<Mutex<Smart>>> },
}

impl Talks {
    /// The GPIO it hears the app on, and the UARTs that are carried to it.
    fn hears(&self) -> (u8, &'static [u32]) {
        match self {
            Talks::Alone { hears, .. } => (*hears, OURS),
            Talks::Bus { on, .. } => (*on, BUSES),
        }
    }
}

// The P4's registers (ESP-IDF, soc/esp32p4/register/hw_ver3).
const fn uart(n: u32) -> u32 {
    0x500C_A000 + 0x1000 * n
}
const FIFO: u32 = 0x00;
const INT_ENA: u32 = 0x0C;
const INT_CLR: u32 = 0x10;
const CLKDIV: u32 = 0x14;
const STATUS: u32 = 0x1C;
const CONF0: u32 = 0x20;
const CONF1: u32 = 0x24;
const TOUT_CONF: u32 = 0x64;
/// How many bytes wait before RXFIFO_FULL; whether RXFIFO_TOUT is looked for.
const FULL_AT: u32 = 0xFF;
const TOUT_EN: u32 = 1 << 0;
const LOOPBACK: u32 = 1 << 12;
const TX_FLOW_EN: u32 = 1 << 13;
/// RXFIFO_FULL, PARITY_ERR, FRM_ERR, RXFIFO_OVF and RXFIFO_TOUT; TXFIFO_EMPTY.
const RX_INTS: u32 = 1 << 0 | 1 << 2 | 1 << 3 | 1 << 4 | 1 << 8;
/// What the driver waits for to write more, and to know that all is out:
/// TXFIFO_EMPTY and TX_DONE.
const TX_INTS: u32 = 1 << 1 | 1 << 14;
/// What a FIFO holds.
const DEEP: usize = 128;
/// As fast as the UART can, for what is in the way to be soon out of it.
const FAST: u32 = 3;

/// HP_SYS_CLKRST: the clock of UART @n, and what divides it before the UART does.
const fn clocks(n: u32) -> [u32; 2] {
    [0x500E_6068 + 4 * n, 0x500E_606C + 4 * n]
}

const GPIO: u32 = 0x500E_0000;
/// Where each of the chip's inputs comes from, and what each GPIO puts out.
const fn in_sel(signal: u32) -> u32 {
    GPIO + 0x158 + 4 * signal
}
const fn out_sel(gpio: u8) -> u32 {
    GPIO + 0x558 + 4 * gpio as u32
}
/// The signals of UART @n: TXD and RXD have one number, CTS the next.
const fn data(n: u32) -> u32 {
    10 + 3 * n
}
/// An input through the matrix, and one that is always high.
const THROUGH_MATRIX: u32 = 1 << 7;
const HIGH: u32 = 0x3F;

/// The ROM's `esp_rom_gpio_connect_out_signal(gpio, signal, ...)`, by which an
/// app puts a UART on a pad: from there on, no byte of it is lost.
const CONNECT_OUT: u32 = 0x4FC0_0564;
/// And `esp_rom_gpio_connect_in_signal(gpio, signal, ...)`: a UART on a bus is
/// told to hear nobody, or it would hear what keeps its transmitter full.
const CONNECT_IN: u32 = 0x4FC0_0560;

/// The serial parts of one Kode Dot; dropped, nobody serves them.
pub struct Uarts {
    lines: Vec<cosim::client::Sender>,
    over: Arc<AtomicBool>,
    carries: Option<JoinHandle<()>>,
}

/// One part's two wires, or a bus's one.
struct Line {
    /// Where the part listens, and where it talks.
    hears: u8,
    talks: u8,
    /// The UARTs that are carried to it, and the one that the app has on them.
    ports: &'static [u32],
    on: Option<u32>,
    turns: u32,
    /// When the app last said something on a bus.
    talked: Option<Instant>,
    /// For the app, once it has room.
    said: Arc<Mutex<Vec<u8>>>,
    end: End,
}

/// Who is at the other end.
enum End {
    Part(cosim::client::Sender),
    Servos(Bus),
}

/// The emulated time, in ns since the chip's reset.
type Now = Box<dyn Fn() -> u64 + Send>;

impl Uarts {
    /// For the parts of [`crate::parts::serial`], plugged into the esp-emu at
    /// @cosim, whose P4 is @chip and whose clock says @now.
    pub fn serve(cosim: &str, chip: Chip, parts: &[Talks], now: Now) -> io::Result<Uarts> {
        let mut lines = vec![];
        for p in parts {
            lines.push(match p {
                Talks::Alone { hears, says } => Line::join(cosim, *hears, *says)?,
                Talks::Bus { on, servos } => Line::bus(*on, servos),
            });
        }
        let over = Arc::new(AtomicBool::new(false));
        let heard: Vec<(u8, &[u32])> = parts.iter().map(Talks::hears).collect();
        chip.break_at(
            CONNECT_OUT,
            Box::new(move |s| {
                let (gpio, signal) = (s.register(A0)?, s.register(A0 + 1)?);
                let ports = heard.iter().filter(|(h, _)| u32::from(*h) == gpio).flat_map(|(_, ports)| *ports);
                ports.copied().find(|n| data(*n) == signal).map_or(Ok(()), |n| hold(s, n))
            }),
        )?;
        let buses: Vec<u32> =
            parts.iter().filter(|p| matches!(p, Talks::Bus { .. })).map(|p| p.hears().0.into()).collect();
        let any_bus = !buses.is_empty();
        if any_bus {
            chip.break_at(
                CONNECT_IN,
                Box::new(move |s| {
                    let (gpio, signal) = (s.register(A0)?, s.register(A0 + 1)?);
                    let ours = buses.contains(&gpio) && BUSES.iter().any(|n| data(*n) == signal);
                    if ours {
                        s.set_registers(&[(A0, HIGH)])
                    } else {
                        Ok(())
                    }
                }),
            )?;
        }
        let senders = lines.iter().filter_map(|l| if let End::Part(p) = &l.end { Some(p.clone()) } else { None });
        let (senders, stop) = (senders.collect(), over.clone());
        let carries = std::thread::Builder::new().name("uarts".into()).spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                // While the chip crashes it cannot be reached: it comes back.
                for l in &mut lines {
                    let _ = l.turn(&chip, &now);
                }
                let talking = lines.iter().any(|l| l.talked.is_some_and(|at| at.elapsed() < LULL));
                let on = lines.iter().any(|l| l.on.is_some());
                std::thread::sleep(if talking {
                    TALKING
                } else if on {
                    EVERY
                } else {
                    LOOKS
                });
            }
            let _ = chip.unbreak(CONNECT_OUT);
            if any_bus {
                let _ = chip.unbreak(CONNECT_IN);
            }
            for (was, talks) in lines.iter().filter_map(|l| Some((l.on?, l.talks))) {
                let _ = chip.at_once(move |s| let_go(s, was, talks));
            }
        })?;
        Ok(Uarts { lines: senders, over, carries: Some(carries) })
    }
}

impl Drop for Uarts {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // It takes its breakpoint out, which who comes next puts in again.
        let _ = self.carries.take().map(JoinHandle::join);
        self.lines.iter().for_each(cosim::client::Sender::close);
    }
}

impl Line {
    /// Joins the part's wires, the other way round.
    fn join(cosim: &str, hears: u8, talks: u8) -> io::Result<Line> {
        let mut client = Client::connect(cosim, Duration::from_secs(5))?;
        client.send(&register("kodedot-serial", &[Claim::Uart { tx: talks, rx: hears }]))?;
        let (to_part, said) = (client.sender(), Arc::new(Mutex::new(vec![])));
        let from_part = said.clone();
        std::thread::Builder::new().name("serial-part".into()).spawn(move || {
            while let Ok(Some(m)) = client.next_message() {
                if let Payload::UartTx(bytes) = m.payload {
                    let mut said = from_part.lock().unwrap_or_else(PoisonError::into_inner);
                    said.extend_from_slice(&bytes);
                    // Nobody reads them: a line keeps nothing.
                    let old = said.len().saturating_sub(1 << 16);
                    said.drain(..old);
                }
            }
        })?;
        Ok(Line { hears, talks, ports: OURS, on: None, turns: 0, talked: None, said, end: End::Part(to_part) })
    }

    fn bus(on: u8, servos: &[Arc<Mutex<Smart>>]) -> Line {
        let end = End::Servos(Bus::new(servos.to_vec()));
        Line { hears: on, talks: on, ports: BUSES, on: None, turns: 0, talked: None, said: Arc::default(), end }
    }

    /// Carries what there is, both ways.
    fn turn(&mut self, chip: &Chip, now: &Now) -> io::Result<()> {
        let (hears, talks, was, ports) = (self.hears, self.talks, self.on, self.ports);
        let bus = matches!(self.end, End::Servos(_));
        self.turns = self.turns.wrapping_add(1);
        let anyway = self.turns.is_multiple_of(ANYWAY);
        let mut for_app = std::mem::take(&mut *self.said.lock().unwrap_or_else(PoisonError::into_inner));
        // No more at once than a receiver holds: the app has to empty it.
        let left = for_app.split_off(for_app.len().min(DEEP - 8));
        let (on, from_app, baud) = chip.at_once(move |s| {
            let on = port_on(s, ports, hears, talks)?;
            if let Some(was) = was.filter(|was| Some(*was) != on) {
                let_go(s, was, talks)?;
            }
            let from_app = on.map_or(Ok(vec![]), |port| carry(s, port, &for_app, bus, anyway))?;
            let baud = if bus && !from_app.is_empty() { on.map_or(Ok(None), |port| baud(s, port))? } else { None };
            Ok((on, from_app, baud))
        })?;
        self.on = on;
        if on.is_some() && !left.is_empty() {
            self.said.lock().unwrap_or_else(PoisonError::into_inner).splice(..0, left);
        }
        match &mut self.end {
            End::Part(to_part) => {
                for some in from_app.chunks(DEEP) {
                    to_part.send(&uart_rx(some))?;
                }
            }
            End::Servos(bus) if !from_app.is_empty() => {
                let answer = bus.hear(&from_app, now(), baud);
                self.talked = Some(Instant::now());
                self.said.lock().unwrap_or_else(PoisonError::into_inner).extend(answer);
            }
            End::Servos(_) => {}
        }
        Ok(())
    }
}

/// Which of @ports the app has on these two GPIOs: on both, or on one of them
/// when the other is no UART's.
fn port_on(s: &mut Stopped, ports: &[u32], hears: u8, talks: u8) -> io::Result<Option<u32>> {
    let w = s.words(&[out_sel(hears), in_sel(data(1)), in_sel(data(2)), in_sel(data(3)), in_sel(data(4))])?;
    let says = |n: &&u32| w[0] & 0x1FF == data(**n);
    let listens = |n: &&u32| w[**n as usize] & 0xFF == u32::from(talks) | THROUGH_MATRIX;
    Ok(ports.iter().find(says).or_else(|| ports.iter().find(listens)).copied())
}

/// How fast UART @n goes, by its registers; None, its clock is no exact one.
fn baud(s: &mut Stopped, n: u32) -> io::Result<Option<u32>> {
    let [from, by] = clocks(n);
    let w = s.words(&[from, by, uart(n) + CLKDIV])?;
    let clock = match w[0] >> 24 & 3 {
        0 => 40e6,
        2 => 80e6,
        _ => return Ok(None),
    };
    let byte = |at: u32| f64::from(w[1] >> at & 0xFF);
    let first = 1.0 + byte(0) + if byte(16) > 0.0 { byte(8) / byte(16) } else { 0.0 };
    let then = f64::from(w[2] & 0xFFF) + f64::from(w[2] >> 20 & 0xF) / 16.0;
    Ok((then > 0.0).then(|| (clock / first / then).round() as u32))
}

/// UART @n's transmitter full, and nothing going out of it.
fn hold(s: &mut Stopped, n: u32) -> io::Result<()> {
    let conf = s.words(&[uart(n) + CONF0])?[0] & !LOOPBACK;
    // Its receiver hears nobody either: on a pad of both ways it would hear these.
    let deaf = HIGH | THROUGH_MATRIX;
    s.write(&[(in_sel(data(n)), deaf), (in_sel(data(n) + 1), deaf), (uart(n) + CONF0, conf | TX_FLOW_EN)])?;
    s.put(uart(n) + FIFO, &[0; DEEP])
}

/// UART @n as esp-emu has it, hearing the GPIO @talks, for an app that has
/// taken it off the part, or a part unplugged.
fn let_go(s: &mut Stopped, n: u32, talks: u8) -> io::Result<()> {
    let w = s.words(&[uart(n) + CONF0, in_sel(data(n))])?;
    let conf = w[0];
    if w[1] & 0xFF == HIGH | THROUGH_MATRIX {
        s.write(&[(in_sel(data(n)), u32::from(talks) | THROUGH_MATRIX)])?;
    }
    if conf & TX_FLOW_EN != 0 {
        s.write(&[(uart(n) + CONF0, conf & !TX_FLOW_EN & !LOOPBACK)])?;
    }
    Ok(())
}

/// What the app says through UART @n, taken, and @for_app given to it. With
/// neither, nothing is done unless @anyway. @echoes, on a bus: the app hears
/// what it says as it says it, and the answer apart, later.
fn carry(s: &mut Stopped, n: u32, for_app: &[u8], echoes: bool, anyway: bool) -> io::Result<Vec<u8>> {
    let at = |r: u32| uart(n) + r;
    let w = s.words(&[at(STATUS), at(CONF0), at(INT_ENA), at(CLKDIV), at(CONF1), at(TOUT_CONF)])?;
    let [status, conf, ints, div, full, tout] = [w[0], w[1], w[2], w[3], w[4], w[5]];
    if conf & TX_FLOW_EN == 0 || status >> 16 & 0xFF < DEEP as u32 {
        hold(s, n)?;
    }
    if ints & TX_INTS == 0 && for_app.is_empty() && !anyway {
        return Ok(vec![]);
    }
    // What the app has not read yet: out of the way, and back in its place.
    let unread = drain(s, n)?;
    let open = conf & !TX_FLOW_EN | LOOPBACK;
    // Its interrupts alone are not enough: an app that empties its receiver in between
    // (`uart_flush_input`) turns them on again, and would read what it says before it is taken.
    s.write(&[
        (at(INT_ENA), ints & !RX_INTS),
        (at(INT_CLR), RX_INTS),
        (at(CONF1), full | FULL_AT),
        (at(TOUT_CONF), tout & !TOUT_EN),
        (at(CLKDIV), FAST),
        (at(CONF0), open),
    ])?;
    s.go_on(ROOM)?;
    let from_app = drain(s, n)?;
    s.write(&[(at(CONF1), full), (at(TOUT_CONF), tout)])?;
    let echo: &[u8] = if echoes { &from_app } else { &[] };
    if [&unread, for_app, echo].iter().any(|b| !b.is_empty()) {
        s.put(at(FIFO), &unread)?;
        s.put(at(FIFO), for_app)?;
        s.put(at(FIFO), echo)?;
    } else {
        s.write(&[(at(INT_CLR), RX_INTS)])?;
    }
    hold(s, n)?;
    // As the app has them now: it may have changed them meanwhile.
    let now = s.words(&[at(INT_ENA), at(CLKDIV)])?;
    s.write(&[(at(INT_ENA), now[0] | ints & RX_INTS), (at(CLKDIV), if now[1] == FAST { div } else { now[1] })])?;
    Ok(from_app)
}

/// All that UART @n's receiver has. It may hold more than it counts.
fn drain(s: &mut Stopped, n: u32) -> io::Result<Vec<u8>> {
    let mut all = vec![];
    loop {
        let there = s.words(&[uart(n) + STATUS])?[0] & 0xFF;
        if there == 0 {
            return Ok(all);
        }
        all.append(&mut s.bytes(uart(n) + FIFO, there as usize)?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::process::{Command, Stdio};

    /// On a real esp-emu: KODE_EMU_ECHO_FIRMWARE is an app for the P4 that
    /// writes to UART2, on GPIO8 and GPIO9, says `same` for each time that it
    /// reads what it wrote and `DIFFERENT` for the others, and `probe: end`.
    #[test]
    #[ignore = "needs esp-emu and an app"]
    fn a_part_hears_and_answers_a_uart_that_esp_emu_joins_to_nothing() {
        let app = std::env::var("KODE_EMU_ECHO_FIRMWARE").unwrap();
        let free = || TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (gdb, cosim) = (free(), free().to_string());
        let mut emu = Command::new(crate::emu::ensure_esp_emu().unwrap())
            .args(["--chip", "esp32p4", "--gdb", &gdb.port().to_string(), "--cosim-tcp", &cosim])
            .args(["--gdb-halt", "--exit-on", "probe: end", "--firmware", &app])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut echo = (0..100)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                Client::connect(&cosim, Duration::from_secs(1)).ok()
            })
            .unwrap();
        echo.send(&register("echo", &[Claim::Uart { tx: 8, rx: 9 }])).unwrap();
        let back = echo.sender();
        std::thread::spawn(move || {
            while let Ok(Some(m)) = echo.next_message() {
                if let Payload::UartTx(bytes) = m.payload {
                    back.send(&uart_rx(&bytes)).unwrap();
                }
            }
        });
        let _uarts =
            Uarts::serve(&cosim, Chip::connect(gdb).unwrap(), &[Talks::Alone { hears: 8, says: 9 }], Box::new(|| 0))
                .unwrap();
        let mut said = String::new();
        emu.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        emu.wait().unwrap();
        said.lines().filter(|l| l.contains("back")).for_each(|l| eprintln!("{l}"));
        assert!(said.contains("same") && !said.contains("DIFFERENT"));
    }

    /// On a real esp-emu: KODE_EMU_BUS_FIRMWARE is an app for the P4 that has
    /// UART1 at 1 Mbps on GPIO8, both ways, then UART2, then UART1 at 115200.
    /// It pings servo 1 through each, says what it reads after `uart1 ping` in
    /// hexadecimal, and `probe: end`.
    #[test]
    #[ignore = "needs esp-emu and an app"]
    fn a_smart_servo_answers_on_one_wire() {
        let app = std::env::var("KODE_EMU_BUS_FIRMWARE").unwrap();
        let free = || TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (gdb, cosim) = (free(), free().to_string());
        let mut emu = Command::new(crate::emu::ensure_esp_emu().unwrap())
            .args(["--chip", "esp32p4", "--gdb", &gdb.port().to_string(), "--cosim-tcp", &cosim])
            .args(["--gdb-halt", "--exit-on", "probe: end", "--firmware", &app])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let chip = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            Chip::connect(gdb).ok()
        });
        let servo = Arc::new(Mutex::new(Smart::new(1)));
        let bus = Talks::Bus { on: 8, servos: vec![servo] };
        let _uarts = Uarts::serve(&cosim, chip.unwrap(), &[bus], Box::new(|| 0)).unwrap();
        let mut said = String::new();
        emu.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        emu.wait().unwrap();
        let pings: Vec<&str> =
            said.lines().filter_map(|l| Some(l.split_once(" ping")?.1.split_once(": ")?.1)).collect();
        let (asked, answered) = ("ff ff 01 02 01 fb", "ff ff 01 02 00 fc");
        let both = format!("{asked} {answered}");
        assert_eq!(pings, [&both, &both, asked], "at another speed, its own echo and nothing else");
    }
}
