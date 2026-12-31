//! The screen's panel, CO5300 (Chipone) behind a 410 x 502 AMOLED, on the
//! P4's MIPI-DSI link: every user command of its data sheet (V0.01) that
//! changes what is seen, whoever sends it, and not only what kode-sdk's
//! kdrv_display does with it.
//!
//! The picture lives in the panel's own memory. Video and memory writes (2Ch,
//! 3Ch) both go into it through the window (2Ah, 2Bh) in the direction of 36h,
//! and it stays on the glass with nobody driving the link. The glass is the
//! memory's columns 22 to 431: a program that leaves the window as it comes
//! up, or forgets the 22, sees its picture folded or cut, as on the real one.
//! What comes out is that glass after everything done to it on the way (partial
//! area, idle colours, inversion, all pixels on or off), as FB_RECT bands, and
//! whether it is lit and how bright, as PANEL.
//!
//! Its reset is GPIO7. Its logic and memory live on the board's 3.3 V, always
//! there; the expander's P7 gives it the supply that lights the glass.
//!
//! Where the data sheet does not say, or says two things:
//! - It comes up asleep, by the list of commands, and with brightness control
//!   on (53h at 28h) and the brightness at 0: black until 51h is written. The
//!   page of 53h has 00h.
//! - With brightness control off, 51h counts for nothing; the glass is then at
//!   its brightest here, as Espressif's own CO5300 has it.
//! - The memory is 454 columns, the default window's, and the glass is in the
//!   middle of them; 454 is what mirroring the columns (36h) turns about, and
//!   502 the rows. Bit 5 of 36h, swapping both, is not in the data sheet; every
//!   driver uses it and Espressif has seen it work, so it is here.
//! - A change of 36h's directions moves what is written from then on; its red
//!   and blue swap what is already there, as Espressif saw.
//! - Video goes on filling the window however long it is, from its first pixel
//!   again when it is full. The data sheet asks for C2h at 3 with video; a
//!   Kode Dot shows it without, and so does this one.
//! - Without its P7 the glass is dark, and registers and memory stay.
//! - Deep standby loses the memory.
//! - A command sent too soon after a reset or a change of sleep is obeyed, and
//!   told: the real one may miss it.
//! - The memory is a third of what its pixels take, and the chip compresses them
//!   into it. Nothing is published of how, nor of what is lost: here they are
//!   kept whole, 24 bits a pixel.
//! - A colour of 16 bits is made one of 24 with its top bits again below.
//!
//! - The porches are its maker's to set: a picture is 516 lines here, as the
//!   Kode Dot's video, and the end of each line, a tenth of it.
//! - A read of the memory gives the pixels as 3Ah has them. Its serial number
//!   (A1h) is the one of its table, and its checksums are 0.
//!
//! Its pins that the Kode Dot leaves unconnected are here too, for a board that
//! wires them: TE ([`Panel::te`]), and IM with the QSPI interface
//! ([`Panel::set_im`], [`Panel::spi`]). TE1, OLED_EN and SWIRE are not: nothing is
//! published of when they move.
//!
//! With dimming on (53h), as it comes up, the brightness goes to its new value in
//! [`DIM_US`], evenly: how it goes and how long it takes is not published, so this
//! is a guess.
//!
//! The emulator answers the P4's reads over DSI with zeros by itself. What the
//! panel answers is in [`Panel::read_word`], for who can hand it to the P4.

use cosim::{DpiPixels, Dsi};
use kodedot_chips::Event;

/// The glass, in pixels.
pub const W: usize = 410;
pub const H: usize = 502;
/// The memory's columns, and the first the glass shows.
const COLUMNS: usize = 454;
const LEFT: usize = 22;

const NOP: u8 = 0x00;
const SWRESET: u8 = 0x01;
const SLPIN: u8 = 0x10;
const SLPOUT: u8 = 0x11;
const PARON: u8 = 0x12;
const NORON: u8 = 0x13;
const INVOFF: u8 = 0x20;
const INVON: u8 = 0x21;
const ALLPOFF: u8 = 0x22;
const ALLPON: u8 = 0x23;
const DISPOFF: u8 = 0x28;
const DISPON: u8 = 0x29;
const CASET: u8 = 0x2A;
const RASET: u8 = 0x2B;
const RAMWR: u8 = 0x2C;
const RAMRD: u8 = 0x2E;
const PTLAR: u8 = 0x30;
const PTLAR_H: u8 = 0x31;
const TEOFF: u8 = 0x34;
const TEON: u8 = 0x35;
const MADCTL: u8 = 0x36;
const IDMOFF: u8 = 0x38;
const IDMON: u8 = 0x39;
const COLMOD: u8 = 0x3A;
const RAMWRC: u8 = 0x3C;
const RAMRDC: u8 = 0x3E;
const STESL: u8 = 0x44;
const DSTBON: u8 = 0x4F;
/// The sixteen colours that 1-1-1 and 1-1-1-1 pixels stand for, and how those and grey ones come.
const COLSET: u8 = 0x70;
const COLSET_LAST: u8 = 0x7F;
const COLOPT: u8 = 0x80;
const DSIPMODE: u8 = 0xC2;
const SPIMODE: u8 = 0xC4;
const WRDISBV: u8 = 0x51;
const WRCTRLD: u8 = 0x53;
const WRACL: u8 = 0x55;
const WRSRE: u8 = 0x58;
const WRHBMDISBV: u8 = 0x63;
const HBMEN: u8 = 0x66;
const PASSWD1: u8 = 0xF4;
const PASSWD2: u8 = 0xF5;
const PAGE: u8 = 0xFE;

// 36h.
const MY: u8 = 0x80;
const MX: u8 = 0x40;
const SWAP: u8 = 0x20;
const BGR: u8 = 0x08;
/// 53h: brightness control on, and its dimming.
const BCTRL: u8 = 0x20;
const DD: u8 = 0x08;

/// The page of the lock (FEh), and what locks it.
const LOCK_PAGE: u8 = 0x80;
const LOCKED: [u8; 2] = [0xAC, 0xE1];

/// A picture of the glass, at 60 Hz.
const FRAME_US: u64 = 16_667;
/// What dimming takes from a brightness to another.
const DIM_US: u64 = 32 * FRAME_US;
/// Its lines, with those of the porches, which go first.
const PORCH: u64 = 14;
const LINES: u64 = H as u64 + PORCH;
/// The shortest low of its reset that is one, and that ends deep standby.
const RESET_US: u64 = 5;
const WAKES_US: u64 = 3_000;
/// Before the next command, after a reset or a change of sleep.
const SETTLE_US: u64 = 5_000;
/// Before it goes to sleep once awake, or wakes once asleep or reset awake.
const SLEEP_US: u64 = 120_000;

const TOO_SOON: &str =
    "it got a command less than 5 ms after a reset or a change of sleep, which its data sheet does not allow";
const SLEEP_SOON: &str = "it was put to sleep or woken less than 120 ms after the last time, or after a reset while awake, which its data sheet does not allow";
const READ: &str =
    "one of its registers was read by a code that kode-emu could not follow: it got 0, and the real one answers with its value";
const NO_SUPPLY: &str = "it was turned on without its supply: pin P7 of the expander (0x20) must be driven high";
const MAKERS: &str = "one of its maker's own registers was written (a page of FEh other than 0): here that does nothing, and the picture may look different on the real one";
const UNKNOWN: &str = "it got a command that is not in its data sheet: here that does nothing";
const LOOKS: &str = "its current limit (55h) or its sunlight mode (58h) was turned on: here the picture looks the same";
const FORMAT: &str =
    "a pixel format (3Ah) that is for SPI only, or for nothing, was set: memory writes over DSI do nothing";
const WINDOW: &str =
    "its window (2Ah, 2Bh) starts at an odd column or row, or has an odd size, which its data sheet does not allow";
const OUTSIDE: &str = "part of the picture is out of the glass: its columns are 22 to 431 of the panel's memory (2Ah), and its rows 0 to 501 (2Bh)";
const FOLDED: &str = "the video is not as wide as the window (2Ah), so the picture comes out folded";

/// What the panel shows the page: a frame for the bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// An FB_RECT payload: x, y, w, h (u16 LE), then a byte of red, green and blue a pixel.
    Rect(Vec<u8>),
    /// A PANEL payload: lit (0/1), brightness in percent.
    Panel([u8; 2]),
}

/// What of the picture reaches the glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    /// Only the partial area.
    Partial,
    AllOff,
    AllOn,
}

/// The registers, which a reset puts back.
#[derive(Clone, Debug)]
struct Regs {
    awake: bool,
    on: bool,
    mode: Mode,
    inverted: bool,
    idle: bool,
    /// First and last column, and row.
    window: [(u16, u16); 2],
    /// The partial area's rows, and columns.
    partial: [(u16, u16); 2],
    direction: u8,
    format: u8,
    brightness: u8,
    control: u8,
    /// The high brightness mode's own, and whether it is on.
    high: u8,
    high_on: bool,
    page: u8,
    lock: [u8; 2],
    /// The tearing effect line: on, in its mode 2, and the line of its mode 3.
    te: bool,
    te_lines: bool,
    te_at: u16,
    colours: [[u8; 3]; 16],
    /// 80h, C2h, C4h, 55h and 58h, as written.
    options: u8,
    dsi_mode: u8,
    spi_mode: u8,
    limit: u8,
    sunlight: u8,
}

/// How a pixel comes, or goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Grey,
    Rgb332,
    /// Two to a byte, each a colour of 70h to 7Fh.
    Few,
    /// High byte first.
    Rgb565,
    /// As the video packs it, red in the low bits.
    Packed,
    /// A byte a colour, 666 or 888.
    Bytes,
}

impl Default for Regs {
    fn default() -> Self {
        let whole = (0, COLUMNS as u16 - 1);
        Regs {
            awake: false,
            on: false,
            mode: Mode::Normal,
            inverted: false,
            idle: false,
            window: [whole; 2],
            // Its rows too come up at 0 to 453.
            partial: [whole; 2],
            direction: 0,
            format: 0x77,
            brightness: 0,
            control: 0x28,
            high: 0,
            high_on: false,
            page: 0,
            lock: [0; 2],
            te: false,
            te_lines: false,
            te_at: 0,
            // Bits 2, 1 and 0 are red, green and blue; bit 3 counts for nothing.
            colours: std::array::from_fn(|i| [4, 2, 1].map(|bit| if i & bit != 0 { 0xFF } else { 0 })),
            options: 0x07,
            dsi_mode: 0,
            spi_mode: 0,
            limit: 0,
            sunlight: 0,
        }
    }
}

/// The last frame of the video, while it runs.
#[derive(Debug)]
struct Video {
    width: usize,
    height: usize,
    format: DpiPixels,
    pixels: Vec<Rgb>,
    /// Rows of it that have come.
    came: bool,
}

#[derive(Debug)]
pub struct Panel {
    r: Regs,
    memory: Vec<Rgb>,
    video: Option<Video>,
    /// Where the next pixel of a memory write goes in the window, and the
    /// bytes of one cut between two packets.
    at: usize,
    cut: Vec<u8>,
    /// And where the next of a read does.
    read_at: usize,
    /// Somebody hands its answers to the P4, and what is left of the last one.
    pub answers: bool,
    answer: Vec<u8>,
    /// Its IM pins: QSPI is heard, and what goes over DSI too.
    qspi: bool,
    now: u64,
    supplied: bool,
    /// Its reset is low, since when.
    low: Option<u64>,
    /// The reset of this low has begun.
    reset: bool,
    standby: bool,
    /// The last reset or change of sleep, and the last that asks for 120 ms.
    settles: Option<u64>,
    slept: Option<u64>,
    /// When the video fills the window anew, after a change.
    refill: Option<u64>,
    /// The rows of the glass that changed, and when they are shown next.
    dirty: Option<(usize, usize)>,
    next: u64,
    told: Option<[u8; 2]>,
    /// Where the brightness goes, and from which one since when.
    level: u8,
    dims: Option<(u8, u64)>,
    said: Vec<&'static str>,
    out: Vec<Shown>,
    odd: Vec<Event>,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            r: Regs::default(),
            memory: noise(),
            video: None,
            at: 0,
            cut: vec![],
            read_at: 0,
            answers: false,
            answer: vec![],
            qspi: false,
            now: 0,
            supplied: false,
            low: None,
            reset: false,
            standby: false,
            settles: None,
            slept: None,
            refill: None,
            dirty: Some((0, H)),
            next: 0,
            told: None,
            level: 0,
            dims: None,
            said: vec![],
            out: vec![],
            odd: vec![],
        }
    }
}

/// What the memory holds once it has power: anything.
fn noise() -> Vec<Rgb> {
    let mut x = 0x2545_F491u32;
    (0..COLUMNS * H)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            [x as u8, (x >> 8) as u8, (x >> 16) as u8]
        })
        .collect()
}

/// Red, green and blue.
type Rgb = [u8; 3];

fn to_565([r, g, b]: Rgb) -> u16 {
    (r as u16 >> 3) << 11 | (g as u16 >> 2) << 5 | b as u16 >> 3
}

fn of_565(v: u16) -> Rgb {
    let (r, g, b) = ((v >> 11) as u8, (v >> 5) as u8 & 63, v as u8 & 31);
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
}

fn inside((from, to): (u16, u16), i: usize) -> bool {
    let i = i as u16;
    if from <= to {
        (from..=to).contains(&i)
    } else {
        i >= from || i <= to
    }
}

/// How many columns or rows a window has.
fn span((from, to): (u16, u16)) -> usize {
    (to as usize + 1).saturating_sub(from as usize)
}

impl Panel {
    /// What the page has to show, oldest first.
    pub fn take_shown(&mut self) -> Vec<Shown> {
        std::mem::take(&mut self.out)
    }

    /// What was asked of it that the real one would not do, or this one does not.
    pub fn take_odd(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.odd)
    }

    fn say(&mut self, what: &'static str) {
        if !self.said.contains(&what) {
            self.said.push(what);
            self.odd.push(Event::Odd { chip: "CO5300", what });
        }
    }

    // ---- Its two lines ------------------------------------------------------

    /// The supply of the glass, the expander's P7.
    pub fn set_power(&mut self, on: bool) {
        if on != self.supplied {
            self.supplied = on;
            self.state();
        }
    }

    /// Its reset line, held low or not.
    pub fn set_reset(&mut self, held: bool, now_us: u64) {
        self.tick(now_us);
        match (held, self.low) {
            (true, None) => {
                self.low = Some(now_us);
                self.reset = false;
            }
            (false, Some(since)) => {
                self.low = None;
                if self.standby && now_us - since >= WAKES_US {
                    self.standby = false;
                }
                if std::mem::take(&mut self.reset) {
                    self.settles = Some(now_us);
                    self.refill = Some(now_us + FRAME_US);
                }
            }
            _ => {}
        }
    }

    /// Its IM pins. With 10 it hears its QSPI interface as well as the DSI
    /// link, and with 00 or 01, as the Kode Dot's, the link alone.
    pub fn set_im(&mut self, im: u8) {
        self.qspi = im == 0b10;
    }

    /// Its tearing effect line, which tells when the glass is not being
    /// drawn from the memory. A change of 35h or 44h is seen at once and
    /// not from the next picture on.
    pub fn te(&mut self, now_us: u64) -> bool {
        self.tick(now_us);
        if !self.r.te || !self.r.awake || self.deaf() {
            return false;
        }
        // In tenths of a line.
        let at = now_us % FRAME_US * LINES * 10 / FRAME_US;
        let line = at / 10;
        match (self.r.te_lines, self.r.te_at) {
            (true, _) => line < PORCH || at % 10 == 9,
            (false, 0) => line < PORCH,
            (false, n) => line == n as u64,
        }
    }

    /// Every register as it comes up; the memory stays.
    fn restart(&mut self) {
        // 120 ms before it wakes again, if it was awake.
        self.slept = self.r.awake.then_some(self.now);
        self.settles = Some(self.now);
        self.r = Regs::default();
        self.all_dirty();
        self.state();
    }

    /// It hears nothing: held in its reset, or in deep standby.
    fn deaf(&self) -> bool {
        self.reset || self.standby
    }

    /// Time goes on, in us since the board has power.
    pub fn tick(&mut self, now_us: u64) {
        self.now = now_us;
        if !self.reset && self.low.is_some_and(|since| now_us - since >= RESET_US) {
            self.reset = true;
            self.restart();
        }
        if self.refill.is_some_and(|at| now_us >= at) {
            self.refill = None;
            if let Some(height) = self.video.as_ref().filter(|v| v.came).map(|v| v.height) {
                self.fill(0, height);
            }
        }
        if now_us >= self.next {
            self.show();
        }
        if self.dims.is_some() {
            self.state();
        }
    }

    // ---- The link -----------------------------------------------------------

    pub fn event(&mut self, e: Dsi, now_us: u64) {
        self.tick(now_us);
        match e {
            // DCS and generic writes, which it takes alike.
            Dsi::Command { dt: 0x05 | 0x15 | 0x39 | 0x03 | 0x13 | 0x23 | 0x29, data } => {
                if let Some((&command, v)) = data.split_first() {
                    if !self.deaf() {
                        self.command(command, v);
                    }
                }
            }
            // Reads. The panel's ID and its state are what drivers ask only to log.
            Dsi::Command { dt: 0x06 | 0x04 | 0x14 | 0x24, data } => {
                if !self.answers && !matches!(data.first(), None | Some(0x04 | 0x0A | 0xDA..=0xDC)) {
                    self.say(READ);
                }
            }
            Dsi::Command { .. } => {}
            Dsi::Format { streaming, width, height, pixels } => {
                self.video = (streaming && matches!(pixels, DpiPixels::Rgb565 | DpiPixels::Bgr888)).then(|| Video {
                    width: width as usize,
                    height: height as usize,
                    format: pixels,
                    pixels: vec![[0; 3]; width as usize * height as usize],
                    came: false,
                });
            }
            Dsi::Rows { y, rows, pixels, .. } => self.rows(y as usize, rows as usize, &pixels),
        }
    }

    /// The P4 restarted, and its video with it; the panel did not.
    pub fn link_reset(&mut self) {
        self.video = None;
    }

    fn command(&mut self, c: u8, v: &[u8]) {
        if c == NOP {
            return;
        }
        if self.settles.is_some_and(|at| self.now - at < SETTLE_US) {
            self.say(TOO_SOON);
        }
        if c == PAGE {
            self.r.page = v.first().copied().unwrap_or(0);
            return;
        }
        if self.r.page != 0 {
            match (self.r.page, c, v.first()) {
                (LOCK_PAGE, PASSWD1, Some(&b)) => self.r.lock[0] = b,
                (LOCK_PAGE, PASSWD2, Some(&b)) => self.r.lock[1] = b,
                _ => self.say(MAKERS),
            }
            return;
        }
        if self.r.lock == LOCKED {
            return;
        }
        if let (COLSET..=COLSET_LAST, Some(rgb)) = (c, v.first_chunk()) {
            self.r.colours[(c - COLSET) as usize] = *rgb;
            return;
        }
        let first = v.first().copied();
        let pair = || {
            let v: &[u8; 4] = v.get(..4)?.try_into().ok()?;
            Some((u16::from_be_bytes([v[0] & 3, v[1]]), u16::from_be_bytes([v[2] & 3, v[3]])))
        };
        match (c, first) {
            (SWRESET, _) => {
                self.restart();
                self.refill = Some(self.now + FRAME_US);
                return;
            }
            (SLPIN | SLPOUT, _) => {
                let awake = c == SLPOUT;
                if awake != self.r.awake {
                    if self.slept.is_some_and(|at| self.now - at < SLEEP_US) {
                        self.say(SLEEP_SOON);
                    }
                    self.settles = Some(self.now);
                    self.slept = Some(self.now);
                    self.r.awake = awake;
                }
            }
            (DISPOFF, _) => self.r.on = false,
            (DISPON, _) => {
                self.r.on = true;
                if !self.supplied {
                    self.say(NO_SUPPLY);
                }
            }
            (DSTBON, Some(b)) if b & 1 != 0 => {
                self.r = Regs::default();
                self.memory = noise();
                self.standby = true;
            }
            (PARON, _) => self.r.mode = Mode::Partial,
            (NORON, _) => self.r.mode = Mode::Normal,
            (ALLPOFF, _) => self.r.mode = Mode::AllOff,
            (ALLPON, _) => self.r.mode = Mode::AllOn,
            (INVOFF | INVON, _) => self.r.inverted = c == INVON,
            (IDMOFF | IDMON, _) => self.r.idle = c == IDMON,
            (PTLAR | PTLAR_H, _) => {
                if let Some(p) = pair() {
                    self.r.partial[(c == PTLAR_H) as usize] = p;
                }
            }
            (CASET | RASET, _) => {
                if let Some(p) = pair() {
                    if !p.0.is_multiple_of(2) || !span(p).is_multiple_of(2) {
                        self.say(WINDOW);
                    }
                    self.r.window[(c == RASET) as usize] = p;
                    self.refill = Some(self.now + FRAME_US);
                }
                return;
            }
            (MADCTL, Some(b)) => {
                self.r.direction = b;
                self.refill = Some(self.now + FRAME_US);
            }
            (COLMOD, Some(b)) => {
                self.r.format = b;
                if self.format(self.qspi).is_none() {
                    self.say(FORMAT);
                }
                return;
            }
            (RAMWR | RAMWRC, _) => {
                if c == RAMWR {
                    self.at = 0;
                    self.cut.clear();
                }
                self.write(v, self.format(false));
                return;
            }
            (WRDISBV, Some(b)) => self.r.brightness = b,
            (WRCTRLD, Some(b)) => self.r.control = b,
            (WRHBMDISBV, Some(b)) => self.r.high = b,
            (HBMEN, Some(b)) => self.r.high_on = b & 2 != 0,
            (WRACL | WRSRE, Some(b)) => {
                *if c == WRACL { &mut self.r.limit } else { &mut self.r.sunlight } = b;
                if b != 0 {
                    self.say(LOOKS);
                }
                return;
            }
            (TEOFF, _) => {
                self.r.te = false;
                return;
            }
            (TEON, b) => {
                self.r.te = true;
                self.r.te_lines = b.unwrap_or(0) & 1 != 0;
                return;
            }
            // 44h turns the line on too.
            (STESL, Some(high)) => {
                self.r.te = true;
                self.r.te_at = u16::from_be_bytes([high, v.get(1).copied().unwrap_or(0)]);
                return;
            }
            (COLOPT, Some(b)) => {
                self.r.options = b;
                return;
            }
            (DSIPMODE, Some(b)) => {
                self.r.dsi_mode = b;
                return;
            }
            (SPIMODE, Some(b)) => {
                self.r.spi_mode = b;
                return;
            }
            (STESL | COLSET..=COLSET_LAST | COLOPT | DSIPMODE | SPIMODE, _) => return,
            // A command short of its parameter does nothing.
            (DSTBON | MADCTL | COLMOD | WRDISBV | WRCTRLD | WRACL | WRSRE | WRHBMDISBV | HBMEN, _) => return,
            _ => {
                self.say(UNKNOWN);
                return;
            }
        }
        if !matches!(c, SLPIN | SLPOUT | DISPOFF | DISPON | WRDISBV..=HBMEN) {
            self.all_dirty();
        }
        self.state();
    }

    // ---- Its QSPI interface -------------------------------------------------

    /// One access, its chip select low from beginning to end, and what it
    /// answers. The bytes are whatever number of lines they came by: 02h writes a command
    /// and what goes with it, 03h reads, and 12h, 32h, 52h and 72h write pixels
    /// on two or four lines. The changes of mode (38h, 3Bh, FFh) say how many
    /// lines the next ones come by, which is not seen here.
    pub fn spi(&mut self, tx: &[u8], read_len: usize, now_us: u64) -> Vec<u8> {
        self.tick(now_us);
        let mut answer = vec![0; read_len];
        let Some((&[how, _, c, _], v)) = tx.split_first_chunk() else { return answer };
        if !self.qspi || self.deaf() {
            return answer;
        }
        match (how, c) {
            (0x02 | 0x12 | 0x32 | 0x52 | 0x72, RAMWR | RAMWRC) => {
                self.command(c, &[]);
                // C4h lets the interface into the memory.
                if self.r.spi_mode & 0x80 != 0 && self.r.page == 0 && self.r.lock != LOCKED {
                    self.write(v, self.format(true));
                }
            }
            (0x02, _) => self.command(c, v),
            (0x03, _) => {
                for (to, from) in answer.iter_mut().zip(self.register(c, read_len, true)) {
                    *to = from;
                }
            }
            _ => {}
        }
        answer
    }

    /// Four bytes of what it answers to a read of @c over DSI: the @first ones, or those that follow.
    pub fn read_word(&mut self, c: u8, first: bool) -> u32 {
        if first {
            self.answer = if self.deaf() { vec![] } else { self.register(c, 4, false) };
        }
        while !self.deaf() && matches!(c, RAMRD | RAMRDC) && self.answer.len() < 4 {
            let more = self.register(RAMRDC, 1, false);
            self.answer.extend(more);
        }
        let rest = self.answer.split_off(self.answer.len().min(4));
        std::mem::replace(&mut self.answer, rest).iter().rev().fold(0, |w, b| w << 8 | *b as u32)
    }

    /// What a read of a command gives, by its list of commands.
    fn register(&mut self, c: u8, n: usize, qspi: bool) -> Vec<u8> {
        let r = &self.r;
        let bits = |all: [bool; 8]| all.iter().fold(0, |v, &b| v << 1 | b as u8);
        let of = |(from, to): (u16, u16)| [from.to_be_bytes(), to.to_be_bytes()].concat();
        if r.page != 0 && c != 0xFF {
            return vec![];
        }
        match c {
            0x04 => vec![0x33, 0x11, 0x00],
            0x0A => {
                let partial = r.mode == Mode::Partial;
                vec![bits([r.awake, r.idle, partial, r.awake, r.mode == Mode::Normal, r.on, false, false])]
            }
            0x0B => vec![r.direction],
            0x0C => vec![r.format],
            0x0D => {
                let (on, off) = (r.mode == Mode::AllOn, r.mode == Mode::AllOff);
                vec![bits([false, false, r.inverted, on, off, false, false, false])]
            }
            0x0E => vec![bits([r.te, r.te_lines, false, false, false, false, false, false])],
            CASET => of(r.window[0]),
            RASET => of(r.window[1]),
            PTLAR => of(r.partial[0]),
            PTLAR_H => of(r.partial[1]),
            RAMRD | RAMRDC => {
                if c == RAMRD {
                    self.read_at = 0;
                }
                self.read(n, self.format(qspi))
            }
            STESL => r.te_at.to_be_bytes().to_vec(),
            0x45 => ((self.now % FRAME_US * LINES / FRAME_US) as u16).to_be_bytes().to_vec(),
            0x52 => vec![r.brightness],
            0x54 => vec![r.control],
            0x56 => vec![r.limit],
            0x59 => vec![r.sunlight],
            0x64 => vec![r.high],
            COLSET..=COLSET_LAST => r.colours[(c - COLSET) as usize].to_vec(),
            0xA1 | 0xA8 => vec![0x33, 0x10, 0x00, 0x00, 0xFF],
            DSIPMODE => vec![r.dsi_mode],
            SPIMODE => vec![r.spi_mode],
            0xDA | 0xE1 => vec![0x33],
            0xDB | 0xE2 => vec![0x10],
            0xFF => vec![r.page],
            _ => vec![],
        }
    }

    // ---- The memory ---------------------------------------------------------

    /// The format of 3Ah: bits 0 to 2, or 4 to 6 over QSPI with its bit 7. The
    /// shortest are for QSPI alone.
    fn format(&self, qspi: bool) -> Option<Format> {
        let f = self.r.format;
        Some(match if qspi && f & 0x80 != 0 { f >> 4 & 7 } else { f & 7 } {
            1 if qspi => Format::Grey,
            2 if qspi => Format::Rgb332,
            3 if qspi => Format::Few,
            5 if qspi => Format::Rgb565,
            5 => Format::Packed,
            6 | 7 => Format::Bytes,
            _ => return None,
        })
    }

    /// `n` bytes of the memory's pixels, from where the last read left off.
    fn read(&mut self, n: usize, format: Option<Format>) -> Vec<u8> {
        let [columns, rows] = self.r.window;
        let (width, area) = (span(columns), span(columns) * span(rows));
        let mut out = vec![];
        while area != 0 && out.len() < n {
            let i = self.read_at % area;
            self.read_at = i + 1;
            let at = self.cell(columns.0 as usize + i % width, rows.0 as usize + i / width);
            let v = at.map_or([0; 3], |(c, r)| self.memory[r * COLUMNS + c]);
            match format {
                Some(Format::Rgb565) => out.extend(to_565(v).to_be_bytes()),
                Some(Format::Packed) => out.extend(to_565([v[2], v[1], v[0]]).to_le_bytes()),
                _ => out.extend(v),
            }
        }
        out
    }

    /// Where a pixel at a column and a row of the window's lies in the memory.
    fn cell(&self, column: usize, row: usize) -> Option<(usize, usize)> {
        let d = self.r.direction;
        let (c, r) = if d & SWAP != 0 { (row, column) } else { (column, row) };
        let c = if d & MX != 0 { (COLUMNS - 1).checked_sub(c)? } else { c };
        let r = if d & MY != 0 { (H - 1).checked_sub(r)? } else { r };
        (c < COLUMNS && r < H).then_some((c, r))
    }

    /// The pixel of this place in the window's order.
    fn put(&mut self, i: usize, v: Rgb) {
        let [columns, rows] = self.r.window;
        let width = span(columns);
        match self.cell(columns.0 as usize + i % width, rows.0 as usize + i / width) {
            Some((c, r)) => {
                self.memory[r * COLUMNS + c] = v;
                self.mark(r, r + 1);
                if !(LEFT..LEFT + W).contains(&c) {
                    self.say(OUTSIDE);
                }
            }
            None => self.say(OUTSIDE),
        }
    }

    /// A memory write's pixels: those of 16 bits high byte first over QSPI, and over DSI as its video packs them,
    /// low byte first, but with red in the low bits (kode-sdk's gram_pixels, seen on the glass).
    fn write(&mut self, v: &[u8], format: Option<Format>) {
        let area = span(self.r.window[0]) * span(self.r.window[1]);
        let Some(format) = format.filter(|_| area != 0) else { return };
        let mut bytes = std::mem::take(&mut self.cut);
        bytes.extend_from_slice(v);
        let pixels = bytes.chunks_exact(match format {
            Format::Rgb565 | Format::Packed => 2,
            Format::Bytes => 3,
            _ => 1,
        });
        self.cut = pixels.remainder().to_vec();
        let (colours, options) = (self.r.colours, self.r.options);
        let mut put = |v| {
            self.put(self.at % area, v);
            self.at = (self.at + 1) % area;
        };
        for px in pixels {
            match *px {
                [r, g, b] => put([r, g, b]),
                [low, high] if format == Format::Packed => {
                    let [b, g, r] = of_565(u16::from_be_bytes([high, low]));
                    put([r, g, b]);
                }
                [high, low] => put(of_565(u16::from_be_bytes([high, low]))),
                [b] if format == Format::Rgb332 => {
                    let full = |v: u8, most: u16| (v as u16 * 255 / most) as u8;
                    put([full(b >> 5, 7), full(b >> 2 & 7, 7), full(b & 3, 3)]);
                }
                // 80h says which of red, green and blue a grey lights.
                [b] if format == Format::Grey => {
                    put([4, 2, 1].map(|bit| if options & bit != 0 { b } else { 0 }));
                }
                [b] => {
                    // 00RGBRGB, 0RGB0RGB, or four bits a pixel.
                    let two = match (options & 0x08 != 0, options & 0x40 != 0) {
                        (true, _) => [b >> 4, b & 15],
                        (_, true) => [b >> 4 & 7, b & 7],
                        _ => [b >> 3 & 7, b & 7],
                    };
                    for i in two {
                        put(colours[i as usize]);
                    }
                }
                _ => {}
            }
        }
        // The video's next frame goes over it.
        if self.video.is_some() && self.refill.is_none() {
            self.refill = Some(self.now + FRAME_US);
        }
    }

    fn rows(&mut self, y: usize, rows: usize, bytes: &[u8]) {
        let Some(v) = &mut self.video else { return };
        let (from, to) = (y * v.width, (y + rows) * v.width);
        if rows == 0 || y + rows > v.height {
            return;
        }
        let into = &mut v.pixels[from..to];
        match v.format {
            DpiPixels::Rgb565 if bytes.len() >= into.len() * 2 => {
                for (p, b) in into.iter_mut().zip(bytes.as_chunks::<2>().0) {
                    *p = of_565(u16::from_le_bytes(*b));
                }
            }
            DpiPixels::Bgr888 if bytes.len() >= into.len() * 3 => {
                for (p, b) in into.iter_mut().zip(bytes.as_chunks::<3>().0) {
                    *p = [b[2], b[1], b[0]];
                }
            }
            _ => return,
        }
        v.came = true;
        // A window or a direction that has just changed is for all of it.
        if self.refill.is_none() {
            self.fill(y, rows);
            self.show();
        }
    }

    /// The window filled with these rows of the video.
    fn fill(&mut self, y: usize, rows: usize) {
        let [columns, lines] = self.r.window;
        let (width, area) = (span(columns), span(columns) * span(lines));
        if self.deaf() || area == 0 {
            return;
        }
        let Some(v) = self.video.take() else { return };
        if v.width != width {
            self.say(FOLDED);
        }
        let plain = v.width == width
            && self.r.direction & (MX | MY | SWAP) == 0
            && columns.0 as usize == LEFT
            && width == W
            && span(lines) >= v.height
            && lines.0 as usize + v.height <= H;
        if plain {
            for row in y..y + rows {
                let r = lines.0 as usize + row;
                let to = r * COLUMNS + LEFT;
                self.memory[to..to + W].copy_from_slice(&v.pixels[row * W..][..W]);
            }
            self.mark(lines.0 as usize + y, lines.0 as usize + y + rows);
        } else {
            // What a later pixel of the same frame goes over is not put.
            let whole = v.pixels.len();
            let from = (y * v.width).max(whole.saturating_sub(area));
            for (i, p) in v.pixels.iter().enumerate().take((y + rows) * v.width).skip(from) {
                self.put(i % area, *p);
            }
        }
        self.video = Some(v);
    }

    // ---- The glass ----------------------------------------------------------

    fn mark(&mut self, from: usize, to: usize) {
        let (a, b) = self.dirty.unwrap_or((from, to));
        self.dirty = Some((a.min(from), b.max(to)));
    }

    fn all_dirty(&mut self) {
        self.dirty = Some((0, H));
    }

    fn lit(&self) -> bool {
        self.supplied && !self.deaf() && self.r.awake && self.r.on
    }

    /// Whether it is lit and how bright, if that is news.
    fn state(&mut self) {
        let r = &self.r;
        let lit = self.lit();
        let level = match (r.high_on, r.control & BCTRL != 0) {
            (true, _) => r.high,
            (_, true) => r.brightness,
            _ => 0xFF,
        };
        let was = self.told.is_some_and(|t| t[0] == 1);
        if level != self.level {
            self.dims = (lit && was && r.control & DD != 0).then(|| (self.shown_level(), self.now));
            self.level = level;
        }
        if !lit || self.dims.is_some_and(|(_, since)| self.now >= since + DIM_US) {
            self.dims = None;
        }
        let level = self.shown_level();
        let percent = if level == 0 { 0 } else { (((level as u32 + 1) * 100 + 128) / 256).max(1) as u8 };
        let state = [lit as u8, percent];
        if self.told != Some(state) {
            if lit && self.told.is_none_or(|t| t[0] == 0) {
                self.show();
            }
            self.told = Some(state);
            self.out.push(Shown::Panel(state));
        }
    }

    /// The brightness now, on its way or there.
    fn shown_level(&self) -> u8 {
        match self.dims {
            None => self.level,
            Some((from, since)) => {
                let (gone, all) = ((self.now - since).min(DIM_US) as i64, DIM_US as i64);
                (from as i64 + (self.level as i64 - from as i64) * gone / all) as u8
            }
        }
    }

    /// A pixel of the glass, from the memory to the eye.
    fn seen(&self, c: usize, r: usize) -> Rgb {
        let regs = &self.r;
        match regs.mode {
            Mode::AllOff => return [0; 3],
            Mode::AllOn => return [0xFF; 3],
            Mode::Partial if !inside(regs.partial[0], r) || !inside(regs.partial[1], c) => {
                return [0; 3];
            }
            _ => {}
        }
        let mut v = self.memory[r * COLUMNS + c];
        if regs.direction & BGR != 0 {
            v.reverse();
        }
        if regs.idle {
            v = v.map(|c| if c & 0x80 != 0 { 0xFF } else { 0 });
        }
        if regs.inverted {
            v = v.map(|c| !c);
        }
        v
    }

    /// The rows that changed, to the page.
    fn show(&mut self) {
        // Dark, there is nothing to see: it waits for the light.
        if !self.lit() {
            return;
        }
        let Some((from, to)) = self.dirty.take() else { return };
        self.next = self.now + FRAME_US;
        let mut p = Vec::with_capacity(8 + W * (to - from) * 3);
        for v in [0, from, W, to - from] {
            p.extend_from_slice(&(v as u16).to_le_bytes());
        }
        let regs = &self.r;
        let plain = regs.mode == Mode::Normal && !regs.inverted && !regs.idle && regs.direction & BGR == 0;
        for r in from..to {
            if plain {
                let row = &self.memory[r * COLUMNS + LEFT..][..W];
                p.extend_from_slice(row.as_flattened());
            } else {
                p.extend((LEFT..LEFT + W).flat_map(|c| self.seen(c, r)));
            }
        }
        self.out.push(Shown::Rect(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1000;

    /// The panel, the time and a way to talk to it.
    struct Bench {
        p: Panel,
        now: u64,
    }

    impl Bench {
        /// With its supply, and nothing sent.
        fn new() -> Bench {
            let mut p = Panel::default();
            p.set_power(true);
            Bench { p, now: 0 }
        }

        /// kode-sdk's bring-up, at full brightness.
        fn up() -> Bench {
            let mut b = Bench::new();
            b.send(&[0xFE, 0]).send(&[0x3A, 0x55]).send(&[0x35, 0]).send(&[0x53, 0x20]).send(&[0x51, 0xFF]);
            b.send(&[0x63, 0xFF]).send(&[0x2A, 0, 0x16, 1, 0xAF]).send(&[0x2B, 0, 0, 1, 0xF5]);
            b.send(&[0x11]).wait(60).send(&[0x29]).wait(17);
            assert_eq!(b.odd(), 0);
            b
        }

        fn send(&mut self, bytes: &[u8]) -> &mut Self {
            let dt = [0, 0x05, 0x15].get(bytes.len()).copied().unwrap_or(0x39);
            self.p.event(Dsi::Command { dt, data: bytes.to_vec() }, self.now);
            self
        }

        fn wait(&mut self, ms: u64) -> &mut Self {
            for _ in 0..ms {
                self.now += MS;
                self.p.tick(self.now);
            }
            self
        }

        fn window(&mut self, x: [u16; 2], y: [u16; 2]) -> &mut Self {
            for (c, [a, b]) in [(0x2A, x), (0x2B, y)] {
                self.send(&[c, (a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8]);
            }
            self
        }

        fn stream(&mut self, width: u32, height: u32, pixels: DpiPixels) -> &mut Self {
            self.p.event(Dsi::Format { streaming: true, width, height, pixels }, self.now);
            self
        }

        fn rows(&mut self, y: u32, rows: u32, pixels: Vec<u8>) -> &mut Self {
            self.p.event(Dsi::Rows { frame: 1, y, rows, pixels }, self.now);
            self
        }

        /// A whole frame, each pixel by its column and row.
        fn frame(&mut self, w: u32, h: u32, f: impl Fn(u32, u32) -> u16) -> &mut Self {
            let px =
                (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| f(x, y).to_le_bytes()).collect();
            self.rows(0, h, px)
        }

        fn at(&self, x: usize, y: usize) -> u16 {
            to_565(self.p.seen(LEFT + x, y))
        }

        fn odd(&mut self) -> usize {
            self.p.take_odd().len()
        }

        fn state(&self) -> [u8; 2] {
            self.p.told.unwrap()
        }
    }

    #[test]
    fn the_bring_up_lights_it_at_the_brightness_it_was_given() {
        let mut b = Bench::new();
        b.send(&[0x11]).wait(60).send(&[0x29]);
        assert_eq!(b.state(), [1, 0], "black until it is given a brightness");
        b.send(&[0x53, 0x20]);
        for (dbv, percent) in [(0x80, 50), (0xFF, 100), (0x01, 1), (0, 0)] {
            assert_eq!(b.send(&[0x51, dbv]).state(), [1, percent]);
        }
        b.send(&[0x63, 0x80]).send(&[0x66, 2]);
        assert_eq!(b.state(), [1, 50], "high brightness has its own");
        assert_eq!(b.send(&[0x66, 0]).send(&[0x53, 0]).state(), [1, 100]);
        assert_eq!(b.send(&[0x28]).state(), [0, 100]);
        assert_eq!(b.odd(), 0);
        // Its ID is read by every driver; another register, by who believes the answer.
        b.p.event(Dsi::Command { dt: 0x06, data: vec![0x04, 0] }, b.now);
        assert_eq!(b.odd(), 0);
        b.p.event(Dsi::Command { dt: 0x06, data: vec![0x52, 0] }, b.now);
        assert_eq!(b.odd(), 1);
    }

    #[test]
    fn it_answers_a_read_word_by_word() {
        let mut b = Bench::up();
        b.p.answers = true;
        let mut read = |c: u8, words: usize| (0..words).map(|n| b.p.read_word(c, n == 0)).collect::<Vec<_>>();
        assert_eq!(read(0x0A, 1), [0x9C], "awake, normal and on");
        assert_eq!(read(0x04, 1), [0x1133]);
        assert_eq!(read(0x2A, 1), [0xAF01_1600]);
        assert_eq!(read(0xA1, 2), [0x0000_1033, 0xFF]);
        assert_eq!(read(0xA1, 1), [0x0000_1033], "from its beginning again");
        assert_eq!(read(0x99, 1), [0], "nothing there");
        b.send(&[0x2C, 0x1F, 0x00, 0xE0, 0x07, 0x34, 0x12]);
        assert_eq!(b.p.read_word(0x2E, true), 0x07E0_001F, "as they were written");
        assert_eq!(b.p.read_word(0x2E, false) as u16, 0x1234);
        b.p.event(Dsi::Command { dt: 0x06, data: vec![0x52, 0] }, b.now);
        assert_eq!(b.odd(), 0);
    }

    #[test]
    fn it_dims_only_if_it_is_asked_to() {
        let mut b = Bench::up();
        assert_eq!(b.send(&[0x51, 0x80]).state(), [1, 50]);
        assert_eq!(b.send(&[0x53, 0x28]).send(&[0x51, 0]).state(), [1, 50]);
        let half = b.wait(DIM_US / 2000).state()[1];
        assert!((23..=27).contains(&half), "{half}");
        b.send(&[0x51, 0xFF]);
        let back = b.wait(DIM_US / 2000).state()[1];
        assert!((60..=65).contains(&back), "from where it was: {back}");
        assert_eq!(b.wait(DIM_US / 1000).state(), [1, 100]);
        b.p.take_shown();
        b.wait(100);
        assert!(b.p.take_shown().is_empty(), "there, it stays");
    }

    #[test]
    fn video_rows_become_a_band_as_wide_as_the_glass() {
        let mut b = Bench::up();
        b.p.take_shown();
        b.stream(W as u32, H as u32, DpiPixels::Rgb565).rows(500, 2, vec![0xAB; W * 2 * 2]);
        let shown = b.p.take_shown();
        let [Shown::Rect(r)] = &shown[..] else { panic!("{} frames", shown.len()) };
        assert_eq!(&r[..8], &[0, 0, 0xF4, 1, 0x9A, 1, 2, 0]);
        assert_eq!(r[8..], [0xAD, 0x75, 0x5A].repeat(W * 2));
        b.rows(501, 2, vec![0; W * 2 * 2]);
        assert!(b.p.take_shown().is_empty(), "past the last row");
        // Red, as three bytes: blue, green, red.
        b.stream(W as u32, H as u32, DpiPixels::Bgr888).rows(0, 1, [1, 2, 0xFF].repeat(W));
        assert_eq!(b.p.seen(LEFT, 0), [0xFF, 2, 1], "all of its bits");
        assert_eq!(b.odd(), 0);
    }

    #[test]
    fn a_window_left_as_it_comes_up_folds_the_video() {
        let mut b = Bench::up();
        b.window([0, 453], [0, 501]);
        b.stream(W as u32, H as u32, DpiPixels::Rgb565).frame(W as u32, H as u32, |x, _| x as u16).wait(20);
        // The first row begins 22 columns out of the glass, and the second right after its end.
        assert_eq!([b.at(0, 0), b.at(387, 0), b.at(388, 0)], [22, 409, 0]);
        assert_eq!(b.odd(), 2, "folded, and out of the glass");
        // The window put right, the same video fills it with nothing sent again.
        b.window([22, 431], [0, 501]).wait(20);
        assert_eq!([b.at(0, 0), b.at(409, 0), b.at(0, 1)], [0, 409, 0]);
    }

    #[test]
    fn memory_writes_fill_the_window_and_stay() {
        let mut b = Bench::up();
        b.window([22 + 10, 22 + 13], [100, 101]).send(&[0x2C, 0x1F, 0x00, 0xE0, 0x07, 0x00]);
        b.send(&[0x3C, 0xF8, 0x22, 0xA2, 0x6A, 0xC6]);
        assert_eq!([0, 1, 2, 3].map(|x| b.at(10 + x, 100)), [0xF800, 0x07E0, 0x001F, 0x1234]);
        assert_eq!(b.at(10, 101), 0x5678);
        b.p.take_shown();
        b.wait(17);
        assert!(matches!(&b.p.take_shown()[..], [Shown::Rect(r)] if r[2..8] == [100, 0, 0x9A, 1, 2, 0]));
        // Other formats, and none.
        b.send(&[0x3A, 0x77]).send(&[0x2C, 0xFF, 0, 0, 0, 0xFF, 0]);
        assert_eq!([b.at(10, 100), b.at(11, 100)], [0xF800, 0x07E0]);
        assert_eq!(b.odd(), 0);
        b.send(&[0x3A, 0x72]).send(&[0x2C, 1, 2, 3]);
        assert_eq!((b.at(10, 100), b.odd()), (0xF800, 1));
        // Asleep and off it keeps the picture.
        b.wait(60).send(&[0x28]).send(&[0x10]).wait(130).send(&[0x11]).wait(60).send(&[0x29]);
        assert_eq!((b.at(10, 100), b.state(), b.odd()), (0xF800, [1, 100], 0));
    }

    #[test]
    fn the_video_goes_over_a_memory_write_and_leaves_its_last_frame() {
        let mut b = Bench::up();
        b.stream(W as u32, H as u32, DpiPixels::Rgb565).frame(W as u32, H as u32, |_, _| 7);
        b.send(&[0x2C, 0, 9 << 3]);
        assert_eq!(b.at(0, 0), 9);
        b.wait(20);
        assert_eq!(b.at(0, 0), 7);
        b.p.event(Dsi::Format { streaming: false, width: 0, height: 0, pixels: DpiPixels::Rgb565 }, b.now);
        b.send(&[0x2C, 0, 9 << 3]).wait(20);
        assert_eq!([b.at(0, 0), b.at(1, 0)], [9, 7]);
    }

    #[test]
    fn the_directions_are_for_what_is_written_next_and_the_colours_for_all() {
        let mut b = Bench::up();
        let put = |b: &mut Bench, d: u8, v: u8| {
            b.send(&[0x36, d]).window([22, 23], [0, 1]).send(&[0x2C, 0, v << 3]);
        };
        for (d, v, at) in [(0x00, 1, (0, 0)), (0x40, 2, (409, 0)), (0x80, 3, (0, 501)), (0xC0, 4, (409, 501))] {
            put(&mut b, d, v);
            assert_eq!(b.at(at.0, at.1), v as u16);
        }
        assert_eq!(b.at(0, 0), 1, "what was there does not move");
        b.send(&[0x36, 0x20]).window([4, 5], [30, 31]).send(&[0x2C, 0, 5 << 3, 0, 6 << 3]);
        assert_eq!([b.at(8, 4), b.at(8, 5)], [5, 6], "columns are rows");
        b.send(&[0x36, 0x08]);
        assert_eq!(b.at(0, 0), 1 << 11);
    }

    #[test]
    fn what_changes_the_glass_leaves_the_memory() {
        let mut b = Bench::up();
        b.stream(W as u32, H as u32, DpiPixels::Rgb565).frame(W as u32, H as u32, |_, _| 0xC208);
        let mut see = |c: &[u8]| {
            b.send(c);
            b.at(5, 5)
        };
        assert_eq!(see(&[0x21]), !0xC208);
        assert_eq!(see(&[0x20]), 0xC208);
        assert_eq!(see(&[0x39]), 0xF800, "each colour by its top bit");
        assert_eq!(see(&[0x38]), 0xC208);
        assert_eq!([see(&[0x22]), see(&[0x23]), see(&[0x13])], [0, 0xFFFF, 0xC208]);
        // A partial area of rows 6 to 9, then what is not between them, and of columns.
        see(&[0x30, 0, 6, 0, 9]);
        assert_eq!(see(&[0x12]), 0);
        assert_eq!(see(&[0x30, 0, 9, 0, 5]), 0xC208);
        assert_eq!(see(&[0x31, 0, 28, 0, 40]), 0, "column 27 of the memory");
        assert_eq!(see(&[0x13]), 0xC208);
    }

    #[test]
    fn its_reset_puts_back_the_registers_and_not_the_memory() {
        let mut b = Bench::up();
        b.send(&[0x2C, 0, 9 << 3]);
        b.p.set_reset(true, b.now);
        b.p.set_reset(false, b.now + 2);
        assert_eq!(b.state(), [1, 100], "too short to be one");
        b.p.set_reset(true, b.now);
        b.wait(5);
        assert_eq!(b.state(), [0, 0]);
        b.send(&[0x11]);
        b.p.set_reset(false, b.now);
        b.wait(120).send(&[0x51, 0xFF]).send(&[0x29]);
        assert_eq!(b.state()[0], 0, "it heard nothing while it was held");
        assert_eq!(b.send(&[0x11]).state(), [1, 100]);
        assert_eq!((b.at(0, 0), b.odd()), (9, 0));
        b.wait(5).send(&[0x01]);
        assert_eq!(b.state(), [0, 0]);
        b.send(&[0x11]);
        assert_eq!(b.odd(), 2, "5 ms, and 120 after a reset while awake");
    }

    #[test]
    fn deep_standby_ends_with_a_long_reset() {
        let mut b = Bench::up();
        b.send(&[0x4F, 1]).wait(10).send(&[0x11]).wait(60).send(&[0x29]);
        assert_eq!(b.state()[0], 0);
        for (low, wakes) in [(1, 0), (4, 1)] {
            b.p.set_reset(true, b.now);
            b.wait(low);
            b.p.set_reset(false, b.now);
            b.wait(10).send(&[0x11]).wait(60).send(&[0x29]);
            assert_eq!(b.state()[0], wakes);
        }
    }

    #[test]
    fn without_its_supply_it_is_dark_and_says_so() {
        let mut b = Bench { p: Panel::default(), now: 0 };
        b.send(&[0x11]).wait(60).send(&[0x51, 0xFF]).send(&[0x29]);
        assert_eq!((b.state(), b.odd()), ([0, 100], 1));
        assert!(b.p.take_shown().iter().all(|s| matches!(s, Shown::Panel(_))), "nothing to see");
        b.p.set_power(true);
        assert_eq!(b.state(), [1, 100]);
        assert!(b.p.take_shown().iter().any(|s| matches!(s, Shown::Rect(_))));
    }

    #[test]
    fn the_maker_s_pages_are_told_and_the_lock_locks() {
        let mut b = Bench::up();
        b.send(&[0xFE, 0x20]).send(&[0x51, 0]).send(&[0xFE, 0]);
        assert_eq!((b.state(), b.odd()), ([1, 100], 1), "51h is another register there");
        b.send(&[0xFE, 0x80]).send(&[0xF4, 0xAC]).send(&[0xF5, 0xE1]).send(&[0xFE, 0]).send(&[0x28]);
        assert_eq!(b.state(), [1, 100]);
        b.send(&[0xFE, 0x80]).send(&[0xF4, 0]).send(&[0xF5, 0]).send(&[0xFE, 0]).send(&[0x28]);
        assert_eq!((b.state(), b.odd()), ([0, 100], 0));
        b.send(&[0x99, 1]).window([23, 24], [0, 1]);
        assert_eq!(b.odd(), 2);
    }

    #[test]
    fn its_tearing_effect_line_tells_of_the_porches() {
        let mut b = Bench::up();
        let high = |b: &mut Bench| (0..FRAME_US).filter(|t| b.p.te(FRAME_US * 100 + t)).count() as u64;
        b.send(&[0x34]);
        assert_eq!(high(&mut b), 0);
        b.send(&[0x35, 0]);
        let porch = high(&mut b);
        assert!((440..470).contains(&porch), "14 lines of 516: {porch}");
        b.send(&[0x35, 1]);
        assert!(high(&mut b) > porch + 1000, "the end of each line too");
        b.send(&[0x35, 0]).send(&[0x44, 1, 0]);
        assert!((30..36).contains(&high(&mut b)), "a line");
        b.send(&[0x34]);
        assert_eq!(high(&mut b), 0);
    }

    #[test]
    fn qspi_is_heard_only_with_its_im_pins() {
        let mut b = Bench::up();
        let now = b.now;
        b.p.spi(&[0x02, 0, 0x51, 0, 0x80], 0, now);
        assert_eq!(b.p.r.brightness, 0xFF, "its IM is the DSI link's");
        b.p.set_im(0b10);
        b.p.spi(&[0x02, 0, 0x51, 0, 0x80], 0, now);
        assert_eq!(b.p.spi(&[0x03, 0, 0x52, 0], 1, now), [0x80]);
        assert_eq!(b.p.spi(&[0x03, 0, 0x04, 0], 3, now), [0x33, 0x11, 0]);
        assert_eq!(b.p.spi(&[0x03, 0, 0x0A, 0], 1, now), [0x9C], "awake, normal and on");
        b.p.spi(&[0x02, 0, 0x2A, 0, 0, 100, 0, 103], 0, now);
        b.p.spi(&[0x02, 0, 0x2B, 0, 0, 0, 0, 1], 0, now);
        b.p.spi(&[0x02, 0, 0x3A, 0, 0x55], 0, now);
        b.p.spi(&[0x32, 0, 0x2C, 0, 0xF8, 0, 0x07, 0xE0], 0, now);
        assert_ne!(b.p.spi(&[0x03, 0, 0x2E, 0], 4, now), [0xF8, 0, 0x07, 0xE0], "C4h keeps the memory shut");
        b.p.spi(&[0x02, 0, 0xC4, 0, 0x80], 0, now);
        b.p.spi(&[0x32, 0, 0x2C, 0, 0xF8, 0, 0x07, 0xE0], 0, now);
        assert_eq!(b.p.spi(&[0x03, 0, 0x2E, 0], 4, now), [0xF8, 0, 0x07, 0xE0]);
        // The formats that are for it alone, each from the window's first pixel.
        for (format, option, pixels, seen) in [
            (0x11, 0x07, vec![0xFF, 0x00], [0xFFFF, 0]),
            (0x11, 0x04, vec![0xFF, 0x00], [0xF800, 0]),
            (0x22, 0x07, vec![0xE0, 0x03], [0xF800, 0x001F]),
            (0x33, 0x07, vec![0b00_100_001], [0xF800, 0x001F]),
            (0x33, 0x47, vec![0b0100_0001], [0xF800, 0x001F]),
            (0x33, 0x0F, vec![0b1100_0010], [0xF800, 0x07E0]),
        ] {
            b.p.spi(&[0x02, 0, 0x3A, 0, format], 0, now);
            b.p.spi(&[0x02, 0, 0x80, 0, option], 0, now);
            b.p.spi(&[&[0x32, 0, 0x2C, 0], &pixels[..]].concat(), 0, now);
            b.p.spi(&[0x02, 0, 0x3A, 0, 0x55], 0, now);
            let got = b.p.spi(&[0x03, 0, 0x2E, 0], 4, now);
            let got = [0, 2].map(|i| u16::from_be_bytes([got[i], got[i + 1]]));
            assert_eq!(got, seen, "{format:02x} {option:02x}");
        }
    }
}
