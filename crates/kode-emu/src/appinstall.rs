//! Installing an app of apps.kode.diy, as the marketplace does with a Kode
//! Dot (ecosystem's `@kode/device-link`): by the road the Kode is reached by,
//! in its order.
//!
//! - **Cable**: the computer on the USB cable has kodeOS's serial console
//!   open. The image goes through it: `install src="terminal" ... run=on`,
//!   `>|ready chunk=4096`, then the bytes 4 KB at a time, each acknowledged
//!   (`>|ack`, but the last), and `>ok` once the image is verified and kept.
//! - **Bluetooth, the Kode with Wi-Fi**: the phone has kodeOS's Bluetooth
//!   console. Only the order goes over the radio, `install src="https://..."`,
//!   and kodeOS downloads the image itself, over its own Wi-Fi.
//! - **Bluetooth alone**: the bytes over the radio, as by cable.
//!
//! The marketplace's road through the cloud (a Kode claimed and online) has
//! no counterpart here.

/// The console's install by stream: kode-sdk's `install` (kode-sdk#73).
pub const CHUNK: usize = 4096;
/// The longest `src=` kodeOS takes (device-link's KODEOS_SRC_MAX).
pub const SRC_MAX: usize = 63;

/// The road an install takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Road {
    Cable,
    /// Over Bluetooth, the Kode downloading it over its Wi-Fi.
    BluetoothLink,
    /// Over Bluetooth, the bytes.
    BluetoothBytes,
}

impl Road {
    /// What the page says of it.
    pub fn said(self) -> &'static str {
        match self {
            Road::Cable => "by cable",
            Road::BluetoothLink => "by Bluetooth: the Kode Dot downloads it over its Wi-Fi",
            Road::BluetoothBytes => "by Bluetooth, the bytes over the radio",
        }
    }
}

/// The road, in the marketplace's order: the cable first, then the phone,
/// over the Kode's Wi-Fi when it has an address and the link fits.
pub fn road(cable: bool, phone: bool, wifi_up: bool, url: &str) -> Option<Road> {
    if cable {
        Some(Road::Cable)
    } else if phone {
        Some(if wifi_up && url_line(url).is_some() { Road::BluetoothLink } else { Road::BluetoothBytes })
    } else {
        None
    }
}

/// The line that opens an install by stream, `crc32` in decimal (kodeOS
/// reads digits only).
pub fn terminal_line(size: usize, crc32: u32) -> String {
    format!("install src=\"terminal\" dst=app size={size} crc32={crc32} run=on")
}

/// The line that has kodeOS download @url itself; None for a link it would
/// not take (not https, too long, or with a quote or a line break in it).
pub fn url_line(url: &str) -> Option<String> {
    let ok = url.starts_with("https://") && url.len() <= SRC_MAX && !url.contains(['"', '\\', '\r', '\n', '\0']);
    ok.then(|| format!("install src=\"{url}\" dst=app run=on"))
}

/// `wifi_info`'s answer: whether the Kode has an address
/// (`>|wifi=got_ip ssid=... ip=...`); None for another line.
pub fn wifi_up(line: &str) -> Option<bool> {
    let rest = line.trim().strip_prefix(">|wifi=")?;
    Some(rest.split_whitespace().next() == Some("got_ip"))
}

/// What a console line says of the install under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Ready,
    Ack,
    Ok,
    Err(String),
}

pub fn said(line: &str) -> Option<Said> {
    let l = line.trim();
    if l.starts_with(">|ready") {
        Some(Said::Ready)
    } else if l.starts_with(">|ack") {
        Some(Said::Ack)
    } else if l == ">ok" || l.starts_with(">ok ") {
        Some(Said::Ok)
    } else if l.starts_with(">err") {
        Some(Said::Err(l.to_string()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_road_is_the_marketplace_s_cable_first_then_the_phone() {
        let cdn = "https://cdn.kode.diy/firmware/1795208221884/mando_ir.bin";
        assert_eq!(road(true, true, true, cdn), Some(Road::Cable));
        assert_eq!(road(false, true, true, cdn), Some(Road::BluetoothLink));
        assert_eq!(road(false, true, false, cdn), Some(Road::BluetoothBytes), "no address: the bytes");
        let long = format!("https://cdn.kode.diy/{}", "x".repeat(60));
        assert_eq!(road(false, true, true, &long), Some(Road::BluetoothBytes), "a link kodeOS would not take");
        assert_eq!(road(false, false, true, cdn), None);
    }

    #[test]
    fn the_lines_are_kode_sdk_s() {
        assert_eq!(
            terminal_line(2578528, 3735928559),
            "install src=\"terminal\" dst=app size=2578528 crc32=3735928559 run=on"
        );
        assert_eq!(
            url_line("https://cdn.kode.diy/firmware/1/a.bin").unwrap(),
            "install src=\"https://cdn.kode.diy/firmware/1/a.bin\" dst=app run=on"
        );
        assert!(url_line("http://cdn.kode.diy/a.bin").is_none());
        assert!(url_line("https://x/\"a").is_none());
    }

    #[test]
    fn the_console_s_answers_are_read() {
        assert_eq!(wifi_up(">|wifi=got_ip ssid=kode-emu ip=192.168.4.2 rssi=-40 en=1"), Some(true));
        assert_eq!(wifi_up(">|wifi=idle en=1"), Some(false));
        assert_eq!(wifi_up("!I 12 kaos.net up"), None);
        assert_eq!(said(">|ready chunk=4096"), Some(Said::Ready));
        assert_eq!(said(">|ack"), Some(Said::Ack));
        assert_eq!(said(">ok"), Some(Said::Ok));
        assert_eq!(said(">err code=5 msg=crc"), Some(Said::Err(">err code=5 msg=crc".into())));
        assert_eq!(said("kode> help"), None);
    }
}
