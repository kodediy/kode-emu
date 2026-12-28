// SPDX-License-Identifier: GPL-3.0-or-later
//! The Kode Camera module (KDCMR001): an OmniVision OV5640 on the Kode Dot's
//! J3, over DVP, as an esp-emu virtual part in its colour-bar test mode.
//!
//! Made from esp-emulator's OV2640 example part (`examples/parts/ov2640`,
//! Apache-2.0, Espressif Systems), for the sensor the Kode Camera SDK and
//! `esp_cam_sensor`'s OV5640 driver talk to:
//!
//! - SCCB is I2C at 0x3C with 16-bit register addresses, and the chip ID is
//!   0x5640 in 0x300A/0x300B.
//! - The output size is 0x3808 (width) and 0x380A (height); the format is
//!   0x4300 with the mux 0x501F; 0x3008 bit 7 resets, bit 6 powers down;
//!   0x4202 stops the frames.
//! - The focus MCU: once its firmware is loaded at 0x8000 and 0x3000 lets it
//!   go, it reads idle (0x70) in 0x3029 and answers the commands in 0x3022,
//!   clearing 0x3023.
//! - The module's resistors, which the SDK reads to know a camera is there
//!   (camera_bsp.h, "The fingerprint"): SCL and SDA held high (R401/R402),
//!   PWDN held low (R502). A part drives, so they are driven.
//!
//! - A scene: a picture it is shown (a webcam's JPEG, any size, or RGB888
//!   of [`SCENE_W`] x [`SCENE_H`]) is scaled to whatever size the firmware
//!   programs, the 5 MP still too, and sent in place of the bars.
//!
//! README.md lists what it leaves out. `Ov5640` is the device and knows
//! nothing about WebAssembly; `export_part!` at the end makes it a part.

use esp_part::camera::{fourcc, Mode, Sensor};
use esp_part::prelude::*;

/// The sensor's address on SCCB.
const DEFAULT_ADDR: u32 = 0x3C;

const CHIP_ID: [(u16, u8); 2] = [(0x300A, 0x56), (0x300B, 0x40)];
/// SYSTEM CTROL0: bit 7 a soft reset, bit 6 a software power-down.
const SYS_CTRL0: u16 = 0x3008;
const SYS_RESET: u8 = 0x80;
const SYS_POWER_DOWN: u8 = 0x40;
/// Its value out of reset: running.
const SYS_CTRL0_RESET: u8 = 0x02;
/// FRAME CTRL: low nibble set, no frames go out.
const FRAME_CTRL: u16 = 0x4202;
const X_OUT: u16 = 0x3808;
const Y_OUT: u16 = 0x380A;
/// TIMING TC REG21: bit 5 the JPEG compression.
const TIMING_21: u16 = 0x3821;
const JPEG_ON: u8 = 0x20;
const FORMAT_CTRL0: u16 = 0x4300;
const FORMAT_MUX: u16 = 0x501F;
/// The average luma the SDK reads for its auto flash: a lit room.
const AVERAGE_LUMA: u16 = 0x56A1;
const AVERAGE_LUMA_LIT: u8 = 0x60;

/// The focus MCU (OmniVision's AF firmware).
const MCU_RESET_REG: u16 = 0x3000;
const MCU_RESET: u8 = 0x20;
const FIRMWARE_BASE: u16 = 0x8000;
const AF_COMMAND: u16 = 0x3022;
const AF_ACK: u16 = 0x3023;
const AF_PARA0: u16 = 0x3024;
const AF_PARA4: u16 = 0x3028;
const AF_STATUS: u16 = 0x3029;
const AF_IDLE: u8 = 0x70;
const AF_FOCUSED: u8 = 0x10;
const AF_TRIGGER: u8 = 0x03;
const AF_RELEASE: u8 = 0x08;
const AF_SET_STEP: u8 = 0x1A;
const AF_GET_STEP: u8 = 0x1B;

/// The frame rate: the PLL and timing registers are not modelled. The
/// module's own 24 MHz clock runs esp_cam_sensor's "10 fps" 800 x 600 table
/// at about 14.3 a second, which the Camera SDK checks.
const DEFAULT_FPS: f64 = 14.3;

/// The size it asks to be shown pictures at: the SDK's viewfinder.
const SCENE_W: u32 = 800;
const SCENE_H: u32 = 600;

/// The board's names for the sensor's pins: its 8-bit data bus (D0 is the
/// sensor's Y2), the pixel clock, VSYNC, HREF, SCCB's clock and data, and
/// PWDN. The module has its own oscillator: no XCLK.
const DATA: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];

struct Ov5640 {
    pclk: Option<u32>,
    vsync: Option<u32>,
    href: Option<u32>,
    data: [Option<u32>; 8],
    sioc: Option<u32>,
    siod: Option<u32>,
    pwdn: Option<u32>,
    addr: u32,
    /// Every register as written, by its 16-bit address.
    regs: Vec<u8>,
    /// The register an SCCB read starts at.
    pointer: u16,
    /// Whether any of the focus firmware was written, and what the MCU says
    /// once it runs: status and lens step.
    firmware: bool,
    af_status: u8,
    af_step: u8,
    /// The resistors' levels, put on the lines once.
    held: usize,
    /// The last picture it was shown, RGB888, and how many it has been
    /// shown; and the mode and picture its frames were last made for.
    scene: Option<(u32, u32, Vec<u8>)>,
    shown: u64,
    made: Option<(Mode, u64)>,
    camera: Sensor,
}

impl Default for Ov5640 {
    fn default() -> Self {
        let mut s = Self {
            pclk: None,
            vsync: None,
            href: None,
            data: [None; 8],
            sioc: None,
            siod: None,
            pwdn: None,
            addr: DEFAULT_ADDR,
            regs: vec![0; 1 << 16],
            pointer: 0,
            firmware: false,
            af_status: AF_IDLE,
            af_step: 0,
            held: 0,
            scene: None,
            shown: 0,
            made: None,
            camera: Sensor::default(),
        };
        s.reset();
        s
    }
}

impl Ov5640 {
    fn reg(&self, r: u16) -> u8 {
        self.regs[r as usize]
    }

    fn reg16(&self, r: u16) -> u32 {
        (u32::from(self.reg(r)) << 8) | u32::from(self.reg(r.wrapping_add(1)))
    }

    /// Every register back to its power-on value: the focus MCU held in reset.
    fn reset(&mut self) {
        self.regs.iter_mut().for_each(|r| *r = 0);
        self.regs[SYS_CTRL0 as usize] = SYS_CTRL0_RESET;
        self.regs[MCU_RESET_REG as usize] = MCU_RESET;
        self.regs[AVERAGE_LUMA as usize] = AVERAGE_LUMA_LIT;
        self.firmware = false;
        self.af_status = AF_IDLE;
    }

    /// The focus MCU runs: its firmware is in and 0x3000 let it go.
    fn mcu_runs(&self) -> bool {
        self.firmware && self.reg(MCU_RESET_REG) & MCU_RESET == 0
    }

    /// Frames go out: not powered down, not stopped.
    fn streams(&self) -> bool {
        self.reg(SYS_CTRL0) & SYS_POWER_DOWN == 0 && self.reg(FRAME_CTRL) & 0x0F == 0
    }

    /// The output the firmware programmed: `None` until it has set a size,
    /// or for a format the part does not make.
    fn mode(&self) -> Option<Mode> {
        let width = self.reg16(X_OUT) & 0x0FFF;
        let height = self.reg16(Y_OUT) & 0x07FF;
        if width == 0 || height == 0 {
            return None;
        }
        let fmt = self.reg(FORMAT_CTRL0);
        let name: &[u8; 4] = match self.reg(FORMAT_MUX) & 0x07 {
            0x00 if self.reg(TIMING_21) & JPEG_ON != 0 => b"JPEG",
            0x00 => match fmt {
                0x10 => b"GREY",
                0x30 => b"YUYV",
                0x31 => b"YVYU",
                0x32 => b"UYVY",
                0x33 => b"VYUY",
                _ => return None,
            },
            // RGB565: 0x61 sends {R, G[5:3]} first, 0x6F {G[2:0], B} first.
            0x01 => match fmt {
                0x61 => b"RGBP",
                0x6F => b"RGBR",
                _ => return None,
            },
            // The array's own Bayer bytes, in the order 0x4300 names.
            0x03 => match fmt & 0x03 {
                0 => b"BA81",
                1 => b"GBRG",
                2 => b"GRBG",
                _ => b"RGGB",
            },
            _ => return None,
        };
        Some(Mode { width, height, fourcc: fourcc(name) })
    }

    fn read(&self, r: u16) -> u8 {
        if let Some((_, v)) = CHIP_ID.iter().find(|(id, _)| *id == r) {
            return *v;
        }
        if self.mcu_runs() {
            match r {
                AF_STATUS => return self.af_status,
                AF_ACK => return 0,
                _ => {}
            }
        }
        self.reg(r)
    }

    fn write(&mut self, r: u16, v: u8) {
        if r == SYS_CTRL0 && v & SYS_RESET != 0 {
            self.reset();
            return;
        }
        if r >= FIRMWARE_BASE {
            self.firmware = true;
        }
        self.regs[r as usize] = v;
        if r == AF_COMMAND && self.mcu_runs() {
            self.command(v);
        }
    }

    /// A focus command: done at once, the lens where it was asked to be.
    fn command(&mut self, c: u8) {
        match c {
            AF_TRIGGER => {
                self.af_status = AF_FOCUSED;
                self.regs[AF_PARA0 as usize] = 1;
            }
            AF_RELEASE => self.af_status = AF_IDLE,
            AF_SET_STEP => self.af_step = self.reg(AF_PARA4),
            AF_GET_STEP => self.regs[AF_PARA4 as usize] = self.af_step,
            _ => {}
        }
    }

    /// The scene in @mode: scaled to fill it, the middle kept, and handed to
    /// the frames, once for each mode and picture.
    fn make_frames(&mut self, mode: Mode) {
        if mode.fourcc == fourcc(b"JPEG") || self.made == Some((mode, self.shown)) {
            return;
        }
        let Some((w, h, rgb)) = &self.scene else { return };
        let picture = fill(rgb, *w, *h, mode.width, mode.height);
        // Asked for in this mode, whatever its size: the picture never
        // crosses the part's buffer, it is made here.
        self.camera.video_format(Some(mode), DEFAULT_FPS, usize::MAX);
        if self.camera.video_in(Some(mode), &picture).is_ok() {
            self.made = Some((mode, self.shown));
        }
    }

    /// The module's resistors on the lines that have them, in order.
    fn holds(&self) -> Vec<(u32, bool)> {
        [(self.sioc, true), (self.siod, true), (self.pwdn, false)]
            .into_iter()
            .filter_map(|(p, level)| p.map(|p| (p, level)))
            .collect()
    }
}

impl Device for Ov5640 {
    const NAME: &'static str = "ov5640";
    const ON_BUS: bool = true;
    const ON_MESSAGE: bool = true;

    fn configure(&mut self, config: &PartConfig) {
        let pin = |name: &str| config.pins.get(name).copied();
        self.pclk = pin("PCLK");
        self.vsync = pin("VSYNC");
        self.href = pin("HREF");
        for (slot, name) in self.data.iter_mut().zip(DATA) {
            *slot = pin(name);
        }
        self.sioc = pin("SIOC");
        self.siod = pin("SIOD");
        self.pwdn = pin("PWDN");
        self.addr = if config.addr == 0 { DEFAULT_ADDR } else { config.addr };
    }

    /// SCCB's address on its two pins, the lines its resistors hold, and the
    /// DVP bus once its clock, VSYNC and the eight data pins are wired.
    fn claims(&self) -> Vec<Claim> {
        let mut claims = Vec::new();
        if self.sioc.is_some() || self.siod.is_some() {
            let i2c = I2cClaim { addr: self.addr, scl_pin: self.sioc, sda_pin: self.siod };
            claims.push(Claim { what: Some(claim::What::I2c(i2c)) });
        }
        let held = self.holds().iter().fold(0u64, |m, (p, _)| m | 1u64 << p);
        if held != 0 {
            claims.push(drives(held));
        }
        let data: Option<Vec<u32>> = self.data.iter().copied().collect();
        if let (Some(pclk), Some(vsync), Some(data)) = (self.pclk, self.vsync, data) {
            let data: [u32; 8] = data.try_into().expect("eight data pins");
            claims.push(dvp(pclk, vsync, data, self.href, None));
        }
        claims
    }

    /// An SCCB transaction: the first two bytes written are the register,
    /// the rest stored from it on; a read answers from the register last
    /// named.
    fn on_bus(&mut self, request: &BusRequest) -> Option<BusReply> {
        let mut reply = BusReply { correlation_id: request.correlation_id, op: BusOp::I2c as i32, ..Default::default() };
        let Some(bus_request::Op::I2c(i2c)) = &request.op else { return Some(reply) };
        if i2c.addr != self.addr {
            return Some(reply);
        }
        if i2c.write.len() >= 2 {
            self.pointer = u16::from_be_bytes([i2c.write[0], i2c.write[1]]);
            for &v in &i2c.write[2..] {
                self.write(self.pointer, v);
                self.pointer = self.pointer.wrapping_add(1);
            }
        }
        reply.data = (0..i2c.read_len)
            .map(|_| {
                let v = self.read(self.pointer);
                self.pointer = self.pointer.wrapping_add(1);
                v
            })
            .collect();
        reply.ack = true;
        Some(reply)
    }

    fn on_dvp_format(&mut self, format: &DvpFormat, at_ns: u64) {
        self.camera.format(format.capturing, format.session, at_ns, DEFAULT_FPS);
    }

    /// First the resistors' levels, then the bars in the mode programmed now,
    /// a frame a period while it streams.
    fn poll(&mut self, now_ns: u64) -> Option<EmulatorMessage> {
        if let Some(&(pin, level)) = self.holds().get(self.held) {
            self.held += 1;
            return Some(drive(pin, level, now_ns));
        }
        let mode = if self.streams() { self.mode() } else { None };
        if let Some(m) = mode {
            self.make_frames(m);
        }
        self.camera.poll(now_ns, DEFAULT_FPS, PART_BUFFER, mode)
    }

    /// What to show it: in a JPEG mode a JPEG, as the OV2640 asks; in any
    /// other a scene of [`SCENE_W`] x [`SCENE_H`], whatever the mode's size.
    fn video_format(&mut self) -> Option<VideoFormat> {
        let mode = self.mode()?;
        if mode.fourcc == fourcc(b"JPEG") {
            return self.camera.video_format(Some(mode), DEFAULT_FPS, PART_BUFFER);
        }
        let fps = self.camera.fps(DEFAULT_FPS).round() as u32;
        Some(VideoFormat { width: SCENE_W, height: SCENE_H, fourcc: mode.fourcc, fps })
    }

    /// A picture: in a JPEG mode sent as it is; in any other the scene, a
    /// JPEG of any size or RGB888 of the scene's (or the mode's) size.
    fn video_in(&mut self, picture: &[u8]) -> Result<(), String> {
        let mode = self.mode();
        if mode.is_some_and(|m| m.fourcc == fourcc(b"JPEG")) {
            return self.camera.video_in(mode, picture);
        }
        let scene = if picture.starts_with(&[0xFF, 0xD8]) {
            decode(picture)?
        } else if picture.len() == (SCENE_W * SCENE_H * 3) as usize {
            (SCENE_W, SCENE_H, picture.to_vec())
        } else if let Some(m) = mode.filter(|m| picture.len() == (m.width * m.height * 3) as usize) {
            (m.width, m.height, picture.to_vec())
        } else {
            return Err(format!("a {}-byte picture is neither a JPEG nor {SCENE_W}x{SCENE_H} RGB888", picture.len()));
        };
        self.scene = Some(scene);
        self.shown += 1;
        Ok(())
    }

    /// `set:fps=<n>`: the frame rate, from 1 to 60 a second.
    fn on_input(&mut self, name: &str) {
        self.camera.on_input(name);
    }

    fn state(&self) -> Option<State> {
        let s = self.camera.state(self.mode(), DEFAULT_FPS);
        let scene = self.scene.as_ref().map_or("none".to_string(), |(w, h, _)| format!("{w}x{h}"));
        Some(
            s.set("streaming", self.streams())
                .set("focus", if self.mcu_runs() { "running" } else { "off" })
                .set("scene", scene),
        )
    }
}

/// A JPEG as RGB888: its width, height and pixels.
fn decode(jpeg: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut d = jpeg_decoder::Decoder::new(jpeg);
    let px = d.decode().map_err(|e| format!("not a JPEG it can read: {e}"))?;
    let info = d.info().ok_or("a JPEG with no size")?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px,
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&l| [l, l, l]).collect(),
        other => return Err(format!("a {other:?} JPEG: RGB or grey only")),
    };
    Ok((u32::from(info.width), u32::from(info.height), rgb))
}

/// @rgb (@w x @h) scaled to fill @to_w x @to_h, the middle kept where the
/// shapes differ: the nearest pixel, as a sensor's scaler would.
fn fill(rgb: &[u8], w: u32, h: u32, to_w: u32, to_h: u32) -> Vec<u8> {
    // The part of the picture that has the frame's shape.
    let (cw, ch) = if u64::from(w) * u64::from(to_h) > u64::from(h) * u64::from(to_w) {
        ((u64::from(h) * u64::from(to_w) / u64::from(to_h)) as u32, h)
    } else {
        (w, (u64::from(w) * u64::from(to_h) / u64::from(to_w)) as u32)
    };
    let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
    let mut out = Vec::with_capacity((to_w * to_h * 3) as usize);
    for y in 0..to_h {
        let sy = y0 + (u64::from(y) * u64::from(ch) / u64::from(to_h)) as u32;
        let row = (sy * w) as usize * 3;
        for x in 0..to_w {
            let sx = x0 + (u64::from(x) * u64::from(cw) / u64::from(to_w)) as u32;
            let i = row + sx as usize * 3;
            out.extend_from_slice(&rgb[i..i + 3]);
        }
    }
    out
}

// A picture it is shown comes in whole: RGB888 of the scene, or a JPEG.
esp_part::export_part!(Ov5640, buffer = 1572864, sees);

#[cfg(test)]
mod tests {
    use super::*;
    use esp_part::Payload;

    /// The module upright on J3, as camera_bsp.h has it.
    fn wired() -> Ov5640 {
        let mut sensor = Ov5640::default();
        let pins = [
            ("SIOC", 8), ("SIOD", 9), ("VSYNC", 10), ("PWDN", 11), ("HREF", 12), ("D7", 13), ("D6", 14),
            ("D5", 21), ("PCLK", 19), ("D4", 20), ("D0", 17), ("D3", 18), ("D1", 15), ("D2", 16),
        ];
        let config = PartConfig { pins: pins.iter().map(|(n, p)| (n.to_string(), *p)).collect(), ..Default::default() };
        sensor.configure(&config);
        sensor
    }

    fn sccb(sensor: &mut Ov5640, write: &[u8], read_len: u32) -> Vec<u8> {
        let i2c = I2cTransaction { bus: 0, addr: DEFAULT_ADDR, write: write.to_vec(), read_len, continues: false };
        let reply = sensor.on_bus(&BusRequest { correlation_id: 7, op: Some(bus_request::Op::I2c(i2c)) }).unwrap();
        assert!(reply.ack && reply.correlation_id == 7);
        reply.data
    }

    fn set(sensor: &mut Ov5640, reg: u16, v: u8) {
        let [h, l] = reg.to_be_bytes();
        sccb(sensor, &[h, l, v], 0);
    }

    fn get(sensor: &mut Ov5640, reg: u16) -> u8 {
        let [h, l] = reg.to_be_bytes();
        sccb(sensor, &[h, l], 1)[0]
    }

    /// What esp_cam_sensor's 800 x 600 RGB565 "BE" table ends on.
    fn program_svga_rgb565(sensor: &mut Ov5640) {
        for (r, v) in [(0x3808, 0x03), (0x3809, 0x20), (0x380A, 0x02), (0x380B, 0x58), (0x4300, 0x6F), (0x501F, 0x01)] {
            set(sensor, r, v);
        }
    }

    #[test]
    fn it_claims_sccb_the_resistors_lines_and_the_dvp_bus() {
        let claims = wired().claims();
        assert!(matches!(&claims[0].what, Some(claim::What::I2c(c)) if c.addr == 0x3C && c.scl_pin == Some(8) && c.sda_pin == Some(9)));
        assert!(matches!(&claims[1].what, Some(claim::What::Gpio(g)) if g.drive_pins == (1 << 8) | (1 << 9) | (1 << 11)));
        assert!(matches!(&claims[2].what, Some(claim::What::Dvp(d))
            if d.pclk_pin == 19 && d.vsync_pin == 10 && d.de_pin == Some(12) && d.data_pins == [17, 15, 16, 18, 20, 21, 14, 13]));
        assert!(Ov5640::default().claims().is_empty(), "unwired, it claims nothing");
    }

    #[test]
    fn the_lines_with_resistors_hold_scl_and_sda_high_and_pwdn_low() {
        let mut sensor = wired();
        let mut held = Vec::new();
        while let Some(EmulatorMessage { payload: Some(Payload::GpioDrive(d)), .. }) = sensor.poll(5) {
            held.push((d.pin, d.level));
        }
        assert_eq!(held, [(8, true), (9, true), (11, false)]);
    }

    #[test]
    fn the_chip_id_is_0x5640_with_16_bit_registers() {
        let mut sensor = wired();
        assert_eq!(sccb(&mut sensor, &[0x30, 0x0A], 2), [0x56, 0x40]);
    }

    #[test]
    fn the_output_is_the_size_and_format_programmed() {
        let mut sensor = wired();
        assert_eq!(sensor.mode(), None, "nothing programmed");
        program_svga_rgb565(&mut sensor);
        assert_eq!(sensor.mode(), Some(Mode { width: 800, height: 600, fourcc: fourcc(b"RGBR") }));
        set(&mut sensor, 0x4300, 0x61);
        assert_eq!(sensor.mode().map(|m| m.fourcc), Some(fourcc(b"RGBP")));
        // The 5 MP still: the whole array.
        sccb(&mut sensor, &[0x38, 0x08, 0x0A, 0x20, 0x07, 0x98], 0);
        assert_eq!(sensor.mode().map(|m| (m.width, m.height)), Some((2592, 1944)));
        set(&mut sensor, 0x501F, 0x03);
        set(&mut sensor, 0x4300, 0x00);
        assert_eq!(sensor.mode().map(|m| m.fourcc), Some(fourcc(b"BA81")), "RAW8");
        set(&mut sensor, 0x501F, 0x00);
        set(&mut sensor, 0x4300, 0x30);
        assert_eq!(sensor.mode().map(|m| m.fourcc), Some(fourcc(b"YUYV")));
        set(&mut sensor, 0x3821, 0x27);
        assert_eq!(sensor.mode().map(|m| m.fourcc), Some(fourcc(b"JPEG")));
        set(&mut sensor, 0x3008, 0x82);
        assert_eq!(sensor.mode(), None, "a soft reset forgets it all");
        assert_eq!(get(&mut sensor, 0x3008), 0x02, "and runs again");
    }

    #[test]
    fn frames_go_out_only_while_it_streams() {
        let mut sensor = wired();
        while sensor.poll(0).is_some() {}
        program_svga_rgb565(&mut sensor);
        set(&mut sensor, 0x3008, 0x42);
        sensor.on_dvp_format(&DvpFormat { capturing: true, session: 1, ..Default::default() }, 0);
        assert!(sensor.poll(1_000_000_000).is_none(), "powered down: nothing");
        set(&mut sensor, 0x3008, 0x02);
        set(&mut sensor, 0x4202, 0x0F);
        assert!(sensor.poll(1_000_000_000).is_none(), "the frames stopped: nothing");
        set(&mut sensor, 0x4202, 0x00);
        let mut bytes = 0;
        loop {
            match sensor.poll(1_000_000_000) {
                Some(EmulatorMessage { payload: Some(Payload::CamFrame(f)), .. }) => {
                    bytes += f.data.len();
                    if f.end_of_frame {
                        assert_eq!((f.width, f.height, f.fourcc), (800, 600, fourcc(b"RGBR")));
                        break;
                    }
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(bytes, 800 * 600 * 2);
    }

    #[test]
    fn the_focus_mcu_boots_on_its_firmware_and_answers_its_commands() {
        let mut sensor = wired();
        set(&mut sensor, 0x3000, 0x20);
        sccb(&mut sensor, &[0x80, 0x00, 0x02, 0x0F, 0xD6], 0);
        set(&mut sensor, 0x3029, 0x7F);
        assert_eq!(get(&mut sensor, 0x3029), 0x7F, "held in reset: what was written");
        set(&mut sensor, 0x3000, 0x00);
        assert_eq!(get(&mut sensor, 0x3029), 0x70, "booted: idle");
        set(&mut sensor, 0x3023, 0x01);
        set(&mut sensor, 0x3022, 0x03);
        assert_eq!((get(&mut sensor, 0x3023), get(&mut sensor, 0x3029)), (0x00, 0x10), "acked, focused");
        assert_ne!(get(&mut sensor, 0x3024), 0, "a zone in focus");
        set(&mut sensor, 0x3028, 42);
        set(&mut sensor, 0x3022, 0x1A);
        set(&mut sensor, 0x3028, 0);
        set(&mut sensor, 0x3022, 0x1B);
        assert_eq!(get(&mut sensor, 0x3028), 42, "the lens where it was put");
        set(&mut sensor, 0x3022, 0x08);
        assert_eq!(get(&mut sensor, 0x3029), 0x70);
    }

    /// A whole frame as the part sends it now.
    fn frame(sensor: &mut Ov5640, at: u64) -> (u32, u32, Vec<u8>) {
        let mut data = Vec::new();
        loop {
            match sensor.poll(at) {
                Some(EmulatorMessage { payload: Some(Payload::CamFrame(f)), .. }) => {
                    data.extend(&f.data);
                    if f.end_of_frame {
                        return (f.width, f.height, data);
                    }
                }
                Some(EmulatorMessage { payload: Some(Payload::GpioDrive(_)), .. }) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    /// A JPEG of one colour, made by the encoder the tests carry.
    fn jpeg_of(w: u16, h: u16, rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        let pixels: Vec<u8> = (0..usize::from(w) * usize::from(h)).flat_map(|_| rgb).collect();
        jpeg_encoder::Encoder::new(&mut out, 95).encode(&pixels, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
        out
    }

    #[test]
    fn a_webcam_s_jpeg_of_any_size_is_its_scene_in_every_mode() {
        let mut sensor = wired();
        program_svga_rgb565(&mut sensor);
        let f = sensor.video_format().unwrap();
        assert_eq!((f.width, f.height), (800, 600), "it asks for the scene's size");
        // Red, at the webcam's own size: the 800 x 600 RGB565 frame is red.
        assert_eq!(sensor.video_in(&jpeg_of(320, 240, [255, 0, 0])), Ok(()));
        sensor.on_dvp_format(&DvpFormat { capturing: true, session: 1, ..Default::default() }, 0);
        let (w, h, px) = frame(&mut sensor, 1_000_000_000);
        assert_eq!((w, h, px.len()), (800, 600, 800 * 600 * 2));
        assert_eq!(&px[..2], &[0x00, 0xF8], "red, low byte first (0x4300 = 0x6F)");
        assert_eq!(&px[px.len() - 2..], &[0x00, 0xF8]);
        // The 5 MP still, which no picture of its size could reach: red too.
        sccb(&mut sensor, &[0x38, 0x08, 0x0A, 0x20, 0x07, 0x98], 0);
        let (w, h, px) = frame(&mut sensor, 2_000_000_000);
        assert_eq!((w, h), (2592, 1944));
        assert_eq!(&px[2592 * 2 * 1000..2592 * 2 * 1000 + 2], &[0x00, 0xF8]);
        // A new picture replaces it.
        assert_eq!(sensor.video_in(&jpeg_of(64, 48, [0, 0, 255])), Ok(()));
        let (_, _, px) = frame(&mut sensor, 3_000_000_000);
        assert_eq!(&px[..2], &[0x1F, 0x00], "blue");
    }

    #[test]
    fn an_rgb888_picture_of_the_scene_s_size_is_taken_and_anything_else_refused() {
        let mut sensor = wired();
        program_svga_rgb565(&mut sensor);
        assert_eq!(sensor.video_in(&vec![0x80; 800 * 600 * 3]), Ok(()));
        assert!(sensor.video_in(&[1, 2, 3]).is_err());
        assert_eq!(sensor.state().unwrap().get("scene"), Some("800x600"));
    }

    #[test]
    fn the_average_luma_says_a_lit_room() {
        assert_eq!(get(&mut wired(), 0x56A1), 0x60);
    }
}
