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
//! A bus of one wire (smart servos) gives the app what it says itself, as the
//! wire does, and then what the servos answer, which hear only who talks at
//! their own speed. esp-emu takes nothing plugged in to one pad for both ways,
//! so on UART1 the receiver is moved to a pad that the Kode Dot does not use
//! ([`SPARE`]), and esp-emu carries the bytes itself: the chip is stopped only
//! to read how fast they go. On UART2 to UART4 a bus goes through the registers
//! too, and the chip stands still for most of the time that there is talk on
//! it. On UART0, the console's, there is no bus.
//!
//! What it does not do: an app on a bus that empties its receiver right after it
//! has talked, to be rid of its own words, still gets them, as they come back
//! some microseconds late (and on UART2 to UART4 may take the question away from
//! the servos); an app that reads the receiver's FIFO without its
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
/// The scene that the servos move may be this far behind the chip, and no more: the
/// chip waits for it. Unless it gets no further in so long: it is not being run.
const BEHIND_NS: u64 = 5_000_000;
const STANDS: Duration = Duration::from_millis(30);
/// How long there is room.
const ROOM: Duration = Duration::from_micros(300);

/// The UARTs that esp-emu joins nothing to, and those that a bus may be on.
const OURS: &[u32] = &[2, 3, 4];
const BUSES: &[u32] = &[1, 2, 3, 4];
/// The one of them whose bytes esp-emu brings, and where it hears a bus: a GPIO
/// that is on nothing in the Kode Dot (kode-sdk's kbsp_pins.h has none there).
const JOINED: u32 = 1;
const SPARE: u8 = 53;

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
const CLKDIV: u32 = 0x14;
const STATUS: u32 = 0x1C;
const CONF0: u32 = 0x20;
const CONF1: u32 = 0x24;
const TOUT_CONF: u32 = 0x64;
const LOOPBACK: u32 = 1 << 12;
const TX_FLOW_EN: u32 = 1 << 13;
/// By CONF1, how many bytes there are in the receiver when it calls the app (never,
/// with all of these); and by TOUT_CONF, whether it does when no more come.
const NEVER_FULL: u32 = 0xFF;
const TOUT_EN: u32 = 1 << 0;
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
    /// esp-emu carries its bytes, until the app puts a UART there again.
    joined: Arc<AtomicBool>,
    /// For the app, once it has room.
    said: Arc<Mutex<Vec<u8>>>,
    end: End,
}

/// Who is at the other end.
enum End {
    Part(cosim::client::Sender),
    Servos(Arc<Mutex<Bus>>, cosim::client::Sender),
}

/// The emulated time, in ns since the chip's reset.
type Now = Box<dyn Fn() -> u64 + Send>;
/// Tells the scene to go on to an emulated time.
type GoesTo = Arc<dyn Fn(u64) + Send + Sync>;

impl Uarts {
    /// For the parts of [`crate::parts::serial`], plugged into the esp-emu at
    /// @cosim, whose P4 is @chip and whose clock says @now, with a scene that @goes_to a time.
    pub fn serve(cosim: &str, chip: Chip, parts: &[Talks], now: Now, goes_to: GoesTo) -> io::Result<Uarts> {
        let mut lines = vec![];
        for p in parts {
            lines.push(match p {
                Talks::Alone { hears, says } => Line::join(cosim, *hears, *says)?,
                Talks::Bus { on, servos } => Line::bus(cosim, &chip, *on, servos, goes_to.clone())?,
            });
        }
        let over = Arc::new(AtomicBool::new(false));
        let heard: Vec<_> =
            parts.iter().zip(&lines).map(|(p, l)| (p.hears().0, p.hears().1, l.joined.clone())).collect();
        chip.break_at(
            CONNECT_OUT,
            Box::new(move |s| {
                let (gpio, signal) = (s.register(A0)?, s.register(A0 + 1)?);
                for (_, ports, joined) in heard.iter().filter(|(hears, ..)| u32::from(*hears) == gpio) {
                    joined.store(false, Ordering::SeqCst);
                    let bus = ports.contains(&JOINED);
                    if let Some(n) = ports.iter().find(|n| data(**n) == signal && !(bus && **n == JOINED)) {
                        return hold(s, *n);
                    }
                }
                Ok(())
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
                    match BUSES.iter().find(|n| data(**n) == signal).filter(|_| buses.contains(&gpio)) {
                        Some(&JOINED) => s.set_registers(&[(A0, SPARE.into())]),
                        Some(_) => s.set_registers(&[(A0, HIGH)]),
                        None => Ok(()),
                    }
                }),
            )?;
        }
        let senders = lines.iter().map(|l| match &l.end {
            End::Part(to) | End::Servos(_, to) => to.clone(),
        });
        let (senders, stop) = (senders.collect(), over.clone());
        let carries = std::thread::Builder::new().name("uarts".into()).spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                // While the chip crashes it cannot be reached: it comes back.
                for l in &mut lines {
                    let _ = l.turn(&chip, &now);
                }
                let talking = lines.iter().any(|l| l.talked.is_some_and(|at| at.elapsed() < LULL));
                let on = lines.iter().any(|l| l.on.is_some() && !l.joined.load(Ordering::SeqCst));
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
        let (joined, end) = (Arc::default(), End::Part(to_part));
        Ok(Line { hears, talks, ports: OURS, on: None, turns: 0, talked: None, joined, said, end })
    }

    /// Joins a bus to its wire, for when it is [`JOINED`] that the app has there.
    fn bus(cosim: &str, chip: &Chip, on: u8, servos: &[Arc<Mutex<Smart>>], goes_to: GoesTo) -> io::Result<Line> {
        let mut client = Client::connect(cosim, Duration::from_secs(5))?;
        client.send(&register("kodedot-bus", &[Claim::Uart { tx: on, rx: SPARE }]))?;
        let (to_app, chip) = (client.sender(), chip.clone());
        let servos = Arc::new(Mutex::new(Bus::new(servos.to_vec())));
        let (bus, back) = (servos.clone(), to_app.clone());
        std::thread::Builder::new().name("serial-bus".into()).spawn(move || {
            while let Ok(Some(m)) = client.next_message() {
                if let Payload::UartTx(bytes) = m.payload {
                    // The wire's own echo first. While the chip crashes it cannot be asked.
                    let _ = back.send(&uart_rx(&bytes));
                    let (scene, at) = (bus.clone(), m.sim_time_ns);
                    // It is told the time now and then, and not while the chip stands still.
                    goes_to(at);
                    let waits = move |s: &mut Stopped| {
                        let baud = baud(s, JOINED)?;
                        catch_up(&scene, at);
                        Ok(baud)
                    };
                    let Ok(baud) = chip.at_once(waits) else { continue };
                    let answer = bus.lock().unwrap_or_else(PoisonError::into_inner).hear(&bytes, m.sim_time_ns, baud);
                    for some in answer.chunks(DEEP) {
                        let _ = back.send(&uart_rx(some));
                    }
                }
            }
        })?;
        let (said, joined, end) = (Arc::default(), Arc::default(), End::Servos(servos, to_app));
        Ok(Line { hears: on, talks: on, ports: BUSES, on: None, turns: 0, talked: None, joined, said, end })
    }

    /// Carries what there is, both ways.
    fn turn(&mut self, chip: &Chip, now: &Now) -> io::Result<()> {
        if self.joined.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let joined = self.looks(chip, now);
        if !matches!(joined, Ok(true)) {
            self.joined.store(false, Ordering::SeqCst);
        }
        joined.map(drop)
    }

    /// As [`Line::turn`]. Says whether there is nothing to carry from now on.
    fn looks(&mut self, chip: &Chip, now: &Now) -> io::Result<bool> {
        let (hears, talks, was, ports) = (self.hears, self.talks, self.on, self.ports);
        let bus = matches!(self.end, End::Servos(..));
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
            if bus && on == Some(JOINED) {
                // The app had it there before the servos came.
                let hears = in_sel(data(JOINED));
                if s.words(&[hears])?[0] & 0xFF == u32::from(talks) | THROUGH_MATRIX {
                    s.write(&[(hears, u32::from(SPARE) | THROUGH_MATRIX)])?;
                }
                return Ok((on, vec![], None));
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
            End::Servos(bus, _) if !from_app.is_empty() => {
                let answer = bus.lock().unwrap_or_else(PoisonError::into_inner).hear(&from_app, now(), baud);
                self.talked = Some(Instant::now());
                self.said.lock().unwrap_or_else(PoisonError::into_inner).extend(answer);
            }
            End::Servos(..) => {}
        }
        Ok(bus && on == Some(JOINED))
    }
}

/// Waits, with the chip standing still, for the scene of @bus to get to the emulated time @ns.
/// On a computer that is slow for that scene, the servos would be told where to go seconds early.
fn catch_up(bus: &Mutex<Bus>, ns: u64) {
    let (mut least, mut since) = (u64::MAX, Instant::now());
    loop {
        let behind = bus.lock().unwrap_or_else(PoisonError::into_inner).behind(ns);
        if behind < least {
            (least, since) = (behind, Instant::now());
        }
        if behind <= BEHIND_NS || since.elapsed() > STANDS {
            return;
        }
        std::thread::sleep(Duration::from_micros(500));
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
    if [HIGH, SPARE.into()].contains(&(w[1] & 0x3F)) && w[1] & THROUGH_MATRIX != 0 {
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
    let [status, conf, ints, div, calls, quiet] = [w[0], w[1], w[2], w[3], w[4], w[5]];
    if conf & TX_FLOW_EN == 0 || status >> 16 & 0xFF < DEEP as u32 {
        hold(s, n)?;
    }
    if ints & TX_INTS == 0 && for_app.is_empty() && !anyway {
        return Ok(vec![]);
    }
    // What the app has not read yet: out of the way, and back in its place.
    let unread = drain(s, n)?;
    let open = conf & !TX_FLOW_EN | LOOPBACK;
    // Nothing calls the app to what it says, or it would read it itself. Not by INT_ENA: who empties
    // the receiver and then asks (uart_flush_input) turns those interrupts on again in between.
    let alone = [(at(CONF1), calls | NEVER_FULL), (at(TOUT_CONF), quiet & !TOUT_EN)];
    s.write(&[alone[0], alone[1], (at(CLKDIV), FAST), (at(CONF0), open)])?;
    // With an answer and nothing to hear, no moment for the app: the answer is there sooner.
    if ints & TX_INTS != 0 || for_app.is_empty() {
        s.go_on(ROOM)?;
    }
    let from_app = drain(s, n)?;
    s.write(&[(at(CONF1), calls), (at(TOUT_CONF), quiet)])?;
    let echo: &[u8] = if echoes { &from_app } else { &[] };
    for some in [&unread, for_app, echo].concat().chunks(DEEP) {
        s.put(at(FIFO), some)?;
    }
    hold(s, n)?;
    // Its speed as the app has it now: it may have changed it meanwhile.
    if s.words(&[at(CLKDIV)])?[0] == FAST {
        s.write(&[(at(CLKDIV), div)])?;
    }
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
        let _uarts = Uarts::serve(
            &cosim,
            Chip::connect(gdb).unwrap(),
            &[Talks::Alone { hears: 8, says: 9 }],
            Box::new(|| 0),
            Arc::new(|_| ()),
        )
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
        let _uarts = Uarts::serve(&cosim, chip.unwrap(), &[bus], Box::new(|| 0), Arc::new(|_| ())).unwrap();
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
