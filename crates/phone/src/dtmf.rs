//! DTMF: eventos RFC 4733 (telephone-event) no RTP, SIP INFO como alternativa e o tom local
//! para o técnico ouvir a tecla.

/// Código do evento para a tecla (0–9, *, #, A–D).
pub fn event_code(key: char) -> Option<u8> {
    Some(match key.to_ascii_uppercase() {
        c @ '0'..='9' => c as u8 - b'0',
        '*' => 10,
        '#' => 11,
        c @ 'A'..='D' => 12 + (c as u8 - b'A'),
        _ => return None,
    })
}

pub fn event_key(code: u8) -> Option<char> {
    Some(match code {
        0..=9 => (b'0' + code) as char,
        10 => '*',
        11 => '#',
        12..=15 => (b'A' + code - 12) as char,
        _ => return None,
    })
}

/// Payload de 4 bytes do telephone-event.
pub fn payload(code: u8, end: bool, volume: u8, duration: u16) -> [u8; 4] {
    let d = duration.to_be_bytes();
    [code, (if end { 0x80 } else { 0 }) | (volume & 0x3F), d[0], d[1]]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub code: u8,
    pub end: bool,
    pub duration: u16,
}

pub fn parse(p: &[u8]) -> Option<Event> {
    (p.len() >= 4).then(|| Event {
        code: p[0],
        end: p[1] & 0x80 != 0,
        duration: u16::from_be_bytes([p[2], p[3]]),
    })
}

/// Detecta teclas recebidas sem repetir a mesma (o fim do evento vem 3 vezes).
#[derive(Debug, Default)]
pub struct Receiver {
    last_ts: Option<u32>,
}

impl Receiver {
    /// Devolve a tecla na primeira vez que um evento (pelo timestamp) aparece.
    pub fn feed(&mut self, ts: u32, p: &[u8]) -> Option<char> {
        let e = parse(p)?;
        if self.last_ts == Some(ts) {
            return None;
        }
        self.last_ts = Some(ts);
        event_key(e.code)
    }
}

/// Frequências (baixa, alta) da tecla.
pub fn freqs(key: char) -> Option<(f32, f32)> {
    let rows = [697.0, 770.0, 852.0, 941.0];
    let cols = [1209.0, 1336.0, 1477.0, 1633.0];
    let (r, c) = match key.to_ascii_uppercase() {
        '1' => (0, 0),
        '2' => (0, 1),
        '3' => (0, 2),
        'A' => (0, 3),
        '4' => (1, 0),
        '5' => (1, 1),
        '6' => (1, 2),
        'B' => (1, 3),
        '7' => (2, 0),
        '8' => (2, 1),
        '9' => (2, 2),
        'C' => (2, 3),
        '*' => (3, 0),
        '0' => (3, 1),
        '#' => (3, 2),
        'D' => (3, 3),
        _ => return None,
    };
    Some((rows[r], cols[c]))
}

/// Corpo do SIP INFO (application/dtmf-relay).
pub fn info_body(key: char, duration_ms: u32) -> String {
    format!("Signal={key}\r\nDuration={duration_ms}\r\n")
}

/// Tecla de um SIP INFO recebido (dtmf-relay ou dtmf).
pub fn parse_info(content_type: &str, body: &str) -> Option<char> {
    let ct = content_type.to_ascii_lowercase();
    let v = if ct.contains("dtmf-relay") {
        body.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            k.trim().eq_ignore_ascii_case("signal").then(|| v.trim().to_string())
        })?
    } else if ct.contains("application/dtmf") {
        body.trim().to_string()
    } else {
        return None;
    };
    let c = v.chars().next()?;
    if let Ok(n) = v.parse::<u8>() {
        return event_key(n);
    }
    event_code(c).map(|_| c.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        for k in "0123456789*#ABCD".chars() {
            assert_eq!(event_key(event_code(k).unwrap()), Some(k));
        }
        let p = payload(11, true, 10, 800);
        assert_eq!(parse(&p), Some(Event { code: 11, end: true, duration: 800 }));
        let mut r = Receiver::default();
        assert_eq!(r.feed(160, &payload(5, false, 10, 160)), Some('5'));
        assert_eq!(r.feed(160, &payload(5, true, 10, 800)), None);
        assert_eq!(parse_info("application/dtmf-relay", "Signal=#\r\nDuration=160\r\n"), Some('#'));
        assert_eq!(parse_info("application/dtmf-relay", "Signal=11\r\n"), Some('#'));
    }
}
