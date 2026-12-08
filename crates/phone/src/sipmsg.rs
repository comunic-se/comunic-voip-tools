//! Utilidades de mensagens SIP para o discador: endereços, parâmetros, respostas e cabeçalhos
//! repetidos (Via, Record-Route).

use comunic_core::net::sip::{SipMessage, USER_AGENT};
use comunic_core::tr;

pub const ALLOW: &str = "INVITE, ACK, CANCEL, BYE, OPTIONS, INFO, NOTIFY, REFER, UPDATE, MESSAGE";
pub const SUPPORTED: &str = "replaces, norefersub";

/// Todos os valores de um cabeçalho, separando também por vírgula fora de <> e aspas.
pub fn all(m: &SipMessage, name: &str) -> Vec<String> {
    let n = name.to_lowercase();
    m.headers.iter().filter(|(k, _)| *k == n).flat_map(|(_, v)| split_commas(v)).collect()
}

pub fn split_commas(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut cur) = (0i32, false, String::new());
    for c in v.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => depth += 1,
            '>' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// URI de um name-addr: `"Nome" <sip:1001@pabx;transport=tcp>;tag=x` → `sip:1001@pabx;transport=tcp`.
pub fn uri_of(v: &str) -> String {
    if let (Some(a), Some(b)) = (v.find('<'), v.find('>')) {
        if a < b {
            return v[a + 1..b].trim().to_string();
        }
    }
    v.split(';').next().unwrap_or(v).trim().to_string()
}

/// Nome exibido (entre aspas ou antes do <).
pub fn display_of(v: &str) -> Option<String> {
    let v = v.trim();
    if let Some(rest) = v.strip_prefix('"') {
        let end = rest.find('"')?;
        let n = rest[..end].trim();
        return (!n.is_empty()).then(|| n.to_string());
    }
    let a = v.find('<')?;
    let n = v[..a].trim();
    (!n.is_empty()).then(|| n.to_string())
}

/// O usuário (número) de uma URI: `sip:1001@pabx` → `1001`.
pub fn user_of(uri: &str) -> String {
    let u = uri.trim_start_matches("sips:").trim_start_matches("sip:").trim_start_matches("tel:");
    let u = u.split(['@', ';', '?']).next().unwrap_or(u);
    u.to_string()
}

/// Parâmetro de cabeçalho fora do <> (`;tag=`).
pub fn param(v: &str, name: &str) -> Option<String> {
    let tail = match v.rfind('>') {
        Some(i) => &v[i + 1..],
        None => v,
    };
    tail.split(';').skip(1).find_map(|p| {
        let (k, val) = p.split_once('=').unwrap_or((p, ""));
        k.trim().eq_ignore_ascii_case(name).then(|| val.trim().trim_matches('"').to_string())
    })
}

pub fn tag_of(v: &str) -> Option<String> {
    param(v, "tag")
}

/// (número, método) do CSeq.
pub fn cseq(m: &SipMessage) -> (u32, String) {
    let c = m.get("cseq").unwrap_or("");
    let mut it = c.split_whitespace();
    let n = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    (n, it.next().unwrap_or("").to_uppercase())
}

pub fn method(m: &SipMessage) -> String {
    m.start_line.split_whitespace().next().unwrap_or("").to_uppercase()
}

pub fn request_uri(m: &SipMessage) -> String {
    m.start_line.split_whitespace().nth(1).unwrap_or("").to_string()
}

pub fn reason_text(code: u16) -> &'static str {
    match code {
        100 => "Trying",
        180 => "Ringing",
        183 => "Session Progress",
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        405 => "Method Not Allowed",
        415 => "Unsupported Media Type",
        480 => "Temporarily Unavailable",
        481 => "Call/Transaction Does Not Exist",
        486 => "Busy Here",
        487 => "Request Terminated",
        488 => "Not Acceptable Here",
        491 => "Request Pending",
        500 => "Server Internal Error",
        603 => "Decline",
        _ => "OK",
    }
}

/// Resposta a uma requisição recebida. `to_tag` acrescenta a nossa tag ao To quando faltar.
pub fn response(
    req: &SipMessage,
    code: u16,
    to_tag: Option<&str>,
    extra: &[(&str, String)],
    body: Option<(&str, &str)>,
) -> String {
    let mut s = format!("SIP/2.0 {code} {}\r\n", reason_text(code));
    for (k, v) in &req.headers {
        if k == "via" {
            s.push_str(&format!("Via: {v}\r\n"));
        }
    }
    if code > 100 {
        for (k, v) in &req.headers {
            if k == "record-route" {
                s.push_str(&format!("Record-Route: {v}\r\n"));
            }
        }
    }
    s.push_str(&format!("From: {}\r\n", req.get("from").unwrap_or("")));
    let to = req.get("to").unwrap_or("");
    match to_tag {
        Some(t) if tag_of(to).is_none() && code > 100 => s.push_str(&format!("To: {to};tag={t}\r\n")),
        _ => s.push_str(&format!("To: {to}\r\n")),
    }
    s.push_str(&format!("Call-ID: {}\r\n", req.get("call-id").unwrap_or("")));
    s.push_str(&format!("CSeq: {}\r\n", req.get("cseq").unwrap_or("")));
    s.push_str(&format!("User-Agent: {USER_AGENT}\r\n"));
    for (k, v) in extra {
        s.push_str(&format!("{k}: {v}\r\n"));
    }
    match body {
        Some((ct, b)) => {
            s.push_str(&format!("Content-Type: {ct}\r\nContent-Length: {}\r\n\r\n{b}", b.len()));
        }
        None => s.push_str("Content-Length: 0\r\n\r\n"),
    }
    s
}

/// Escapa a URI de Replaces para dentro do Refer-To.
pub fn replaces_param(call_id: &str, to_tag: &str, from_tag: &str) -> String {
    let esc = |s: &str| {
        s.chars()
            .map(|c| match c {
                '@' => "%40".to_string(),
                ';' => "%3B".to_string(),
                '=' => "%3D".to_string(),
                ' ' => "%20".to_string(),
                c => c.to_string(),
            })
            .collect::<String>()
    };
    format!("{}%3Bto-tag%3D{}%3Bfrom-tag%3D{}", esc(call_id), esc(to_tag), esc(from_tag))
}

/// Desfaz o escape de %XX.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Replaces (call-id, to-tag, from-tag) de um cabeçalho Replaces.
pub fn parse_replaces(v: &str) -> Option<(String, String, String)> {
    let mut it = v.split(';');
    let cid = it.next()?.trim().to_string();
    let (mut to, mut from) = (None, None);
    for p in it {
        let (k, val) = p.split_once('=')?;
        match k.trim().to_ascii_lowercase().as_str() {
            "to-tag" => to = Some(val.trim().to_string()),
            "from-tag" => from = Some(val.trim().to_string()),
            _ => {}
        }
    }
    Some((cid, to?, from?))
}

/// Refer-To → (URI de destino sem os cabeçalhos, Replaces opcional).
pub fn parse_refer_to(v: &str) -> (String, Option<String>) {
    let uri = uri_of(v);
    match uri.split_once('?') {
        Some((base, headers)) => {
            let rep = headers.split('&').find_map(|h| {
                let (k, val) = h.split_once('=')?;
                k.eq_ignore_ascii_case("replaces").then(|| unescape(val))
            });
            (base.to_string(), rep)
        }
        None => (uri, None),
    }
}

/// Explica uma resposta de erro da chamada em português.
pub fn call_failure(code: u16) -> &'static str {
    match code {
        400 => tr!("requisição inválida", "invalid request", "请求无效"),
        401 | 407 => tr!(
            "autenticação recusada (senha do ramal)",
            "authentication refused (extension password)",
            "认证被拒绝（分机密码）"
        ),
        403 => tr!(
            "chamada proibida pelo PABX (permissão de rota ou ramal)",
            "call forbidden by the PBX (route or extension permission)",
            "PBX 禁止该呼叫（路由或分机权限）"
        ),
        404 => tr!("número não encontrado", "number not found", "号码不存在"),
        408 => tr!("sem resposta (tempo esgotado)", "no answer (timed out)", "无响应（超时）"),
        410 => tr!("número não existe mais", "number no longer exists", "号码已不存在"),
        480 => tr!("indisponível no momento", "unavailable right now", "当前不可用"),
        484 => tr!("número incompleto", "incomplete number", "号码不完整"),
        486 | 600 => "ocupado",
        487 => tr!("chamada cancelada", "call cancelled", "呼叫已取消"),
        488 | 606 => tr!(
            "codec ou mídia incompatível (confira G.711/G.722 e SRTP)",
            "incompatible codec or media (check G.711/G.722 and SRTP)",
            "编解码器或媒体不兼容（请检查 G.711/G.722 和 SRTP）"
        ),
        500 => tr!("erro interno do PABX", "PBX internal error", "PBX 内部错误"),
        502 | 503 => tr!("PABX ou tronco indisponível", "PBX or trunk unavailable", "PBX 或中继不可用"),
        504 => tr!("tempo esgotado no PABX", "timeout on the PBX", "PBX 超时"),
        603 => "recusada",
        _ => "falhou",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let v = "\"João Silva\" <sip:1001@pabx.local;transport=tcp>;tag=abc123";
        assert_eq!(uri_of(v), "sip:1001@pabx.local;transport=tcp");
        assert_eq!(display_of(v).as_deref(), Some("João Silva"));
        assert_eq!(tag_of(v).as_deref(), Some("abc123"));
        assert_eq!(user_of(&uri_of(v)), "1001");
        assert_eq!(tag_of("<sip:1@x;tag=no>"), None);
        assert_eq!(split_commas("<sip:a;lr>, <sip:b,c>").len(), 2);
        let r = replaces_param("abc@1.2.3.4", "t1", "f1");
        let (u, rep) = parse_refer_to(&format!("<sip:1002@pabx?Replaces={r}>"));
        assert_eq!(u, "sip:1002@pabx");
        assert_eq!(parse_replaces(&rep.unwrap()), Some(("abc@1.2.3.4".into(), "t1".into(), "f1".into())));
    }
}
