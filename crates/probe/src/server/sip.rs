//! Espelho SIP para o teste de SIP ALG.
//!
//! Para um INVITE, responde com duas mensagens, no formato que o app já entende:
//! * `180 Body contains mirrored request first line and headers` — corpo = base64 do cabeçalho recebido;
//! * `500 Body contains mirrored request body` — corpo = base64 do SDP recebido.
//!
//! Comparando o que mandou com o que voltou, o app sabe se algo no caminho (SIP ALG) reescreveu
//! cabeçalhos ou o SDP. OPTIONS recebe `200 OK` (teste de qualify/porta). ACK é ignorado.

use base64::Engine;
use std::net::SocketAddr;

pub const USER_AGENT: &str = concat!("Comunic-Probe/", env!("CARGO_PKG_VERSION"));
/// Maior mensagem SIP aceita.
pub const MAX_MESSAGE: usize = 8 * 1024;

fn header<'a>(head: &'a str, name: &str, compact: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        let k = k.trim();
        (k.eq_ignore_ascii_case(name) || (!compact.is_empty() && k.eq_ignore_ascii_case(compact)))
            .then(|| v.trim())
    })
}

/// Via de cima com `received` e `rport` preenchidos (RFC 3581).
fn via_with_received(via: &str, from: SocketAddr) -> String {
    let mut parts: Vec<String> = via
        .split(';')
        .map(str::trim)
        .filter(|p| {
            let k = p.split('=').next().unwrap_or("").trim().to_ascii_lowercase();
            k != "received" && k != "rport"
        })
        .map(String::from)
        .collect();
    parts.push(format!("received={}", from.ip()));
    parts.push(format!("rport={}", from.port()));
    parts.join(";")
}

fn reply(
    head: &str,
    from: SocketAddr,
    status: &str,
    body: &str,
    content_type: Option<&str>,
) -> Option<String> {
    let via = header(head, "via", "v")?;
    let mut to = header(head, "to", "t")?.to_string();
    if !to.to_ascii_lowercase().contains(";tag=") {
        to.push_str(";tag=cvtprobe");
    }
    let mut lines = vec![
        format!("SIP/2.0 {status}"),
        format!("Via: {}", via_with_received(via, from)),
        format!("From: {}", header(head, "from", "f")?),
        format!("To: {to}"),
        format!("Call-ID: {}", header(head, "call-id", "i")?),
        format!("CSeq: {}", header(head, "cseq", "")?),
        format!("Server: {USER_AGENT}"),
    ];
    if let Some(ct) = content_type {
        lines.push(format!("Content-Type: {ct}"));
    }
    lines.push(format!("Content-Length: {}", body.len()));
    Some(lines.join("\r\n") + "\r\n\r\n" + body)
}

/// Respostas para uma mensagem SIP recebida de `from` (vazio = não responder).
pub fn respond(raw: &[u8], from: SocketAddr) -> Vec<String> {
    if raw.len() > MAX_MESSAGE {
        return vec![];
    }
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let method = head.split_whitespace().next().unwrap_or("");
    if !head.lines().next().unwrap_or("").ends_with("SIP/2.0") {
        return vec![]; // respostas e lixo não recebem nada
    }
    let enc = |t: &str| base64::engine::general_purpose::STANDARD.encode(t);
    let out = match method {
        "INVITE" => vec![
            reply(
                head,
                from,
                "180 Body contains mirrored request first line and headers",
                &enc(head),
                Some("text/plain"),
            ),
            reply(head, from, "500 Body contains mirrored request body", &enc(body), Some("text/plain")),
        ],
        "OPTIONS" => vec![reply(head, from, "200 OK", "", None).map(|r| {
            r.replacen(
                "Content-Length: 0",
                "Allow: INVITE, ACK, BYE, OPTIONS\r\nAccept: application/sdp\r\nContent-Length: 0",
                1,
            )
        })],
        "ACK" => vec![],
        "BYE" | "CANCEL" => vec![reply(head, from, "200 OK", "", None)],
        _ => vec![reply(head, from, "501 Not Implemented", "", None)],
    };
    out.into_iter().flatten().collect()
}

/// Separa mensagens completas de um fluxo TCP (cabeçalho + Content-Length).
/// Devolve `None` se o fluxo passou do tamanho máximo sem formar uma mensagem (fechar a conexão).
pub fn split_stream(buf: &mut Vec<u8>) -> Option<Vec<Vec<u8>>> {
    let mut out = vec![];
    loop {
        // CRLF soltos são keep-alive (RFC 5626)
        while buf.starts_with(b"\r\n") {
            buf.drain(..2);
        }
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return (buf.len() <= MAX_MESSAGE).then_some(out);
        };
        let head = String::from_utf8_lossy(&buf[..pos]);
        let clen: usize = header(&head, "content-length", "l").and_then(|v| v.parse().ok()).unwrap_or(0);
        if pos + 4 + clen > MAX_MESSAGE {
            return None;
        }
        if buf.len() < pos + 4 + clen {
            return Some(out);
        }
        out.push(buf.drain(..pos + 4 + clen).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INVITE: &str = "INVITE sip:sip-alg-detector-daemon@1.2.3.4:5060 SIP/2.0\r\n\
Via: SIP/2.0/UDP 192.168.0.10:5062;rport;branch=z9hG4bKabc\r\n\
Max-Forwards: 5\r\n\
To: <sip:sip-alg-detector-daemon@1.2.3.4:5060>\r\n\
From: \"Comunic\" <sip:comunic-voip-tools@comunic.se>;tag=111\r\n\
Call-ID: xyz@192.168.0.10\r\n\
CSeq: 1 INVITE\r\n\
Content-Type: application/sdp\r\n\
Content-Length: 23\r\n\r\n\
c=IN IP4 192.168.0.10\r\n";

    fn from() -> SocketAddr {
        "177.10.20.30:40001".parse().unwrap()
    }

    #[test]
    fn mirrors_invite() {
        let r = respond(INVITE.as_bytes(), from());
        assert_eq!(r.len(), 2);
        assert!(r[0].starts_with("SIP/2.0 180 Body contains mirrored request first line and headers"));
        assert!(r[0].contains("received=177.10.20.30;rport=40001"));
        assert!(r[0].contains("To: <sip:sip-alg-detector-daemon@1.2.3.4:5060>;tag=cvtprobe"));
        let b64 = r[1].split("\r\n\r\n").nth(1).unwrap();
        let body = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        assert_eq!(body, b"c=IN IP4 192.168.0.10\r\n");
    }

    #[test]
    fn options_ok_and_ack_silent() {
        let opt = INVITE.replace("INVITE sip", "OPTIONS sip").replace("CSeq: 1 INVITE", "CSeq: 1 OPTIONS");
        let r = respond(opt.as_bytes(), from());
        assert_eq!(r.len(), 1);
        assert!(r[0].starts_with("SIP/2.0 200 OK") && r[0].contains("Allow: INVITE"));
        assert!(respond(INVITE.replace("INVITE sip", "ACK sip").as_bytes(), from()).is_empty());
        assert!(respond(b"SIP/2.0 200 OK\r\n\r\n", from()).is_empty());
        assert!(respond(b"\x00\x01garbage", from()).is_empty());
    }

    #[test]
    fn splits_tcp_stream() {
        let mut buf = format!("\r\n\r\n{INVITE}{INVITE}").into_bytes();
        buf.extend_from_slice(b"INVITE sip:x SIP/2.0\r\nContent-Length: 10\r\n\r\nabc");
        let msgs = split_stream(&mut buf).unwrap();
        assert_eq!(msgs.len(), 2);
        assert!(buf.starts_with(b"INVITE sip:x"));
        let mut huge = vec![b'a'; MAX_MESSAGE + 1];
        assert!(split_stream(&mut huge).is_none());
    }
}
