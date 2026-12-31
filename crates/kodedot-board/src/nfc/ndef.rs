//! NDEF, what a card says to a phone: one record of text or a link.

/// The NFC Forum's URI prefixes, by their code.
const PREFIXES: [&str; 7] = ["", "http://www.", "https://www.", "http://", "https://", "tel:", "mailto:"];

/// A message of one record: a link when it looks like one, else text in English.
pub fn message(says: &str) -> Vec<u8> {
    let (kind, payload) = match (1..PREFIXES.len()).find(|i| says.starts_with(PREFIXES[*i])) {
        Some(i) => (b'U', [&[i as u8], &says.as_bytes()[PREFIXES[i].len()..]].concat()),
        None => (b'T', [b"\x02en", says.as_bytes()].concat()),
    };
    match u8::try_from(payload.len()) {
        Ok(n) => [&[0xD1, 1, n, kind], &payload[..]].concat(),
        Err(_) => [&[0xC1, 1][..], &(payload.len() as u32).to_be_bytes(), &[kind], &payload].concat(),
    }
}

/// What the first record of a message says, if it is text or a link.
pub fn says(message: &[u8]) -> Option<String> {
    let head = *message.first()?;
    let kind_len = usize::from(*message.get(1)?);
    let (len, mut at) = if head & 0x10 != 0 {
        (usize::from(*message.get(2)?), 3)
    } else {
        (u32::from_be_bytes(message.get(2..6)?.try_into().ok()?) as usize, 6)
    };
    let id_len = if head & 0x08 != 0 {
        at += 1;
        usize::from(*message.get(at - 1)?)
    } else {
        0
    };
    let kind = message.get(at..at + kind_len)?;
    let from = at + kind_len + id_len;
    let payload = message.get(from..from.checked_add(len)?)?;
    if head & 7 != 1 {
        return None;
    }
    match kind {
        b"T" => {
            let skip = 1 + usize::from(payload.first()? & 0x3F);
            Some(String::from_utf8_lossy(payload.get(skip..)?).into_owned())
        }
        b"U" => {
            let prefix = PREFIXES.get(usize::from(*payload.first()?)).unwrap_or(&"");
            Some(format!("{prefix}{}", String::from_utf8_lossy(&payload[1..])))
        }
        _ => None,
    }
}

/// A message in the TLV that Types 1, 2 and 5 keep it in, and the terminator.
pub fn tlv(message: &[u8]) -> Vec<u8> {
    let head = match u8::try_from(message.len()) {
        Ok(n) if n < 0xFF => vec![3, n],
        _ => [&[3, 0xFF][..], &(message.len() as u16).to_be_bytes()].concat(),
    };
    [&head, message, &[0xFE]].concat()
}

/// The message in an area of TLVs.
pub fn from_tlv(area: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    loop {
        let kind = *area.get(at)?;
        if kind == 0 {
            at += 1;
            continue;
        }
        if kind == 0xFE {
            return None;
        }
        let (len, body) = match *area.get(at + 1)? {
            0xFF => (usize::from(u16::from_be_bytes([*area.get(at + 2)?, *area.get(at + 3)?])), at + 4),
            n => (usize::from(n), at + 2),
        };
        if kind == 3 {
            return area.get(body..body + len);
        }
        at = body + len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_says_what_was_put_in_it() {
        for s in ["hola", "https://kode.diy", "", &"x".repeat(400)] {
            let m = message(s);
            assert_eq!(says(&m).as_deref(), Some(s));
            let area = [&[1, 3, 0xA0, 0x10, 0x44, 0][..], &tlv(&m), &[0; 9]].concat();
            assert_eq!(from_tlv(&area), Some(&m[..]), "after the lock's TLV and a null one");
        }
        assert_eq!(message("https://kode.diy")[4], 4, "its prefix is a code");
        assert_eq!(says(&[0xD1, 1, 200, b'T', 2]), None, "one that is cut short");
        assert_eq!(from_tlv(&[0xFE, 3, 0]), None);
    }
}
