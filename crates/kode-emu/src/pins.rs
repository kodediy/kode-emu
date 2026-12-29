//! `pins.h`: where the circuit puts each part, for the app to be compiled
//! with, so that a pin is written once, in hardware/circuit.json. kode-emu
//! writes it beside the app's sources when a project is opened. The compiled
//! app keeps the file's own mark, so one made with other wires is told.

use std::path::Path;

use crate::parts::{self, Kind};

const FIRST: &str = "/* Made by Kode Emu from hardware/circuit.json. Do not edit: change the circuit. */";
const MARK: &str = "kode-pins:";

/// One part and the GPIO that each of its signals is on.
#[derive(Debug)]
pub struct Reached {
    pub id: String,
    pub kind: &'static Kind,
    pub gpios: Vec<(&'static str, u8)>,
}

/// What the Robotics' library calls the place on its connectors of @gpio.
fn place(gpio: u8) -> Option<&'static str> {
    Some(match gpio {
        8 => "I2C_SCL",
        9 => "I2C_SDA",
        10 => "J403_2",
        11 => "SERVO",
        15 => "J404_2",
        16 => "J404_3",
        17 => "J404_4",
        18 => "J404_5",
        _ => return None,
    })
}

/// The file for @parts, through a Robotics module or not.
pub fn header(all: &[Reached], robotics: bool) -> String {
    let mut lines = vec![];
    for p in all {
        let id = p.id.to_ascii_uppercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        // Its library calls what is on its connectors by theirs.
        let on = |g: u8| p.gpios.iter().any(|(_, at)| *at == g);
        let connector = match p.kind.id {
            "tt_motor" if on(20) => Some("ROBOTICS_MOTOR_A"),
            "tt_motor" if on(13) => Some("ROBOTICS_MOTOR_B"),
            "sg90" if robotics && on(11) => Some("ROBOTICS_SERVO_1"),
            _ => None,
        };
        if let Some(c) = connector {
            lines.push((id, c.to_string()));
            continue;
        }
        for (pin, gpio) in &p.gpios {
            let id = if p.kind.pins.len() == 1 { id.clone() } else { format!("{id}_{pin}") };
            // The module goes in either way round, and its library knows which.
            let place = place(*gpio).filter(|_| robotics);
            lines.push(match place {
                Some(place) => (format!("{id}_POSITION"), format!("ROBOTICS_BSP_POSITION_{place}")),
                None if p.kind.pins.len() == 1 => (format!("{id}_PIN"), gpio.to_string()),
                None => (id, gpio.to_string()),
            });
        }
    }
    let wide = lines.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let defines: String = lines.iter().map(|(name, to)| format!("#define {name:wide$}  {to}\n")).collect();
    // FNV-1a: only to tell two circuits apart.
    let sum = defines.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let how = if defines.contains("_POSITION") {
        "/* Of each _POSITION, robotics_header_position() gives the pin: the module goes in either way round. */\n"
    } else {
        ""
    };
    format!(
        "{FIRST}\n#pragma once\n\n{how}{defines}\n\
         /* It stays in the compiled app: by it Kode Emu knows which wires it was made for. */\n\
         __attribute__((used, retain)) static const char kode_pins[] = \"{MARK}{sum:08x}\";\n"
    )
}

/// @header beside the sources of @app, if it is not there yet. One that is
/// not kode-emu's is left alone, and so is a folder nobody can write in.
pub fn write(app: &Path, header: &str) {
    let main = app.join("main");
    let file = main.join("pins.h");
    let there = std::fs::read_to_string(&file).ok();
    let ours = there.as_ref().is_none_or(|t| t.starts_with(FIRST));
    if main.is_dir() && ours && there.as_deref() != Some(header) {
        let _ = std::fs::write(&file, header);
    }
}

/// Whether @image, a compiled app, was made with another pins.h than @header.
/// One made with none says nothing of its pins.
pub fn stale(image: &[u8], header: &str) -> bool {
    let mark = |text: &[u8]| {
        let at = text.windows(MARK.len()).position(|w| w == MARK.as_bytes())?;
        text.get(at..at + MARK.len() + 8).map(<[u8]>::to_vec)
    };
    mark(image).is_some_and(|made| Some(made) != mark(header.as_bytes()))
}

/// The parts of @j3's kinds with a pin on each of @kind's signals.
pub fn reached(id: &str, kind: &'static Kind, at: &serde_json::Map<String, serde_json::Value>) -> Reached {
    let gpio = |pin: &str| at.get(pin)?.as_str()?.strip_prefix("IO")?.parse().ok().filter(|g| parts::J3.contains(g));
    let gpios = kind.pins.iter().filter_map(|(pin, _)| Some((*pin, gpio(pin)?))).collect();
    Reached { id: id.to_string(), kind, gpios }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, kind: &str, gpios: &[(&'static str, u8)]) -> Reached {
        Reached { id: id.into(), kind: parts::kind(kind).unwrap(), gpios: gpios.to_vec() }
    }

    #[test]
    fn each_signal_is_called_as_its_part() {
        let all = [
            part("tt-motor-left", "tt_motor", &[("1", 20), ("2", 21)]),
            part("tt-motor-right", "tt_motor", &[("1", 14), ("2", 13)]),
            part("servo", "sg90", &[("SIG", 11)]),
            part("line-sensor", "line_sensor", &[("OUT1", 16), ("OUT2", 17), ("OUT3", 18)]),
            part("led-2", "led", &[("A", 15)]),
        ];
        let h = header(&all, true);
        for line in [
            "#define TT_MOTOR_LEFT              ROBOTICS_MOTOR_A",
            "#define TT_MOTOR_RIGHT             ROBOTICS_MOTOR_B",
            "#define SERVO                      ROBOTICS_SERVO_1",
            "#define LINE_SENSOR_OUT3_POSITION  ROBOTICS_BSP_POSITION_J404_5",
            "#define LED_2_POSITION             ROBOTICS_BSP_POSITION_J404_2",
        ] {
            assert!(h.contains(line), "{line}\n{h}");
        }
        assert!(header(&all, false).contains("#define SERVO_PIN "));
    }

    #[test]
    fn an_app_of_other_wires_is_told() {
        let (one, two) =
            (header(&[part("led", "led", &[("A", 11)])], false), header(&[part("led", "led", &[("A", 12)])], false));
        let app = |h: &str| [b"\xE9...", h.split('"').nth(1).unwrap().as_bytes(), b"\0..."].concat();
        assert!(!stale(&app(&one), &one) && stale(&app(&one), &two));
        assert!(!stale(b"an app that has its pins by hand", &one));
    }

    #[test]
    fn a_file_by_hand_is_left_alone() {
        let t = crate::build::tests::Tmp::new("pins");
        std::fs::create_dir_all(t.0.join("main")).unwrap();
        let file = t.0.join("main/pins.h");
        let h = header(&[], false);
        write(&t.0, &h);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), h);
        std::fs::write(&file, "#define MINE 1").unwrap();
        write(&t.0, &h);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "#define MINE 1");
    }
}
