//! Pilha SIP própria: transporte (UDP/TCP/TLS), mensagens, autenticação digest e os testes de VoIP.
//!
//! É a mesma base que o discador (softphone) usa: o teste de registro faz exatamente o que o
//! telefone faria, e mostra a troca de mensagens (ladder) para o técnico.

pub mod digest;
pub mod discover;
pub mod qualify;
pub mod register;
pub mod transport;

use serde::{Deserialize, Serialize};

use crate::net::sip::{rand_token, USER_AGENT};
pub use transport::{Conn, Target, Transport};

/// Conta SIP (ramal) — usada no teste de registro e no discador.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Account {
    /// PABX ou proxy: "pabx.cliente.com.br", "200.0.0.10:5070", "sip:pabx;transport=tcp".
    pub server: String,
    /// Domínio SIP (vazio = o host do servidor).
    #[serde(default)]
    pub domain: String,
    /// Ramal / usuário.
    pub user: String,
    /// Usuário de autenticação (vazio = o ramal). No Yeastar costuma ser igual ao ramal.
    #[serde(default)]
    pub auth_user: String,
    #[serde(default, skip_serializing)]
    pub password: String,
    #[serde(default)]
    pub transport: Transport,
    #[serde(default)]
    pub display_name: String,
}

impl Account {
    pub fn auth_user(&self) -> &str {
        if self.auth_user.trim().is_empty() {
            self.user.trim()
        } else {
            self.auth_user.trim()
        }
    }
    /// Domínio efetivo (o do servidor quando não informado).
    pub fn domain(&self, target: &Target) -> String {
        if self.domain.trim().is_empty() {
            target.host.clone()
        } else {
            self.domain.trim().to_string()
        }
    }
}

/// Requisição SIP montada cabeçalho a cabeçalho.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn new(method: &str, uri: &str) -> Self {
        Self { method: method.into(), uri: uri.into(), headers: Vec::new(), body: String::new() }
    }
    pub fn h(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
    /// Troca (ou acrescenta) um cabeçalho.
    pub fn set(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        match self.headers.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(k)) {
            Some(h) => h.1 = v,
            None => self.headers.push((k.into(), v)),
        }
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    pub fn render(&self) -> String {
        let mut s = format!("{} {} SIP/2.0\r\n", self.method, self.uri);
        for (k, v) in &self.headers {
            s.push_str(&format!("{k}: {v}\r\n"));
        }
        s.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        s.push_str(&self.body);
        s
    }
}

pub fn branch() -> String {
    format!("z9hG4bK{}", rand_token(14))
}

pub fn tag() -> String {
    rand_token(10)
}

pub fn call_id(local: &std::net::SocketAddr) -> String {
    format!("{}@{}", rand_token(20), local.ip())
}

/// Cabeçalhos comuns de toda requisição fora de diálogo.
pub fn base_request(
    method: &str,
    uri: &str,
    conn: &Conn,
    from: &str,
    to: &str,
    call_id: &str,
    cseq: u32,
) -> Request {
    let l = conn.local;
    Request::new(method, uri)
        .h(
            "Via",
            format!("SIP/2.0/{} {}:{};branch={};rport", conn.transport.name(), l.ip(), l.port(), branch()),
        )
        .h("Max-Forwards", "70")
        .h("From", from)
        .h("To", to)
        .h("Call-ID", call_id)
        .h("CSeq", format!("{cseq} {method}"))
        .h("User-Agent", USER_AGENT)
}

/// Endereço que o servidor viu (Via received/rport), quando ele informa.
pub fn seen_from(via: &str, fallback_port: u16) -> Option<String> {
    let params: Vec<(&str, &str)> = via.split(';').skip(1).filter_map(|x| x.split_once('=')).collect();
    let get = |k: &str| params.iter().find(|(a, _)| a.trim().eq_ignore_ascii_case(k)).map(|(_, v)| v.trim());
    let ip = get("received")?;
    Some(format!("{ip}:{}", get("rport").and_then(|p| p.parse::<u16>().ok()).unwrap_or(fallback_port)))
}

/// Uma linha da troca de mensagens (ladder), para mostrar ao técnico.
#[derive(Debug, Clone, Serialize)]
pub struct LadderLine {
    pub t_ms: f64,
    /// "out" = enviado; "in" = recebido; "note" = observação.
    pub dir: &'static str,
    pub summary: String,
    pub raw: String,
}

/// Resumo de uma mensagem SIP: "REGISTER (CSeq 2)" ou "401 Unauthorized".
pub fn summarize(raw: &str) -> String {
    let first = raw.lines().next().unwrap_or("").trim();
    if let Some(r) = first.strip_prefix("SIP/2.0 ") {
        return r.to_string();
    }
    let method = first.split_whitespace().next().unwrap_or("?");
    let cseq = raw
        .lines()
        .find_map(|l| l.strip_prefix("CSeq:").or_else(|| l.strip_prefix("CSeq :")))
        .map(|c| c.split_whitespace().next().unwrap_or("").to_string());
    match cseq {
        Some(c) => format!("{method} (CSeq {c})"),
        None => method.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_summarizes() {
        let mut r = Request::new("REGISTER", "sip:pabx").h("CSeq", "1 REGISTER").h("Expires", "60");
        r.set("expires", "0");
        let s = r.render();
        assert!(s.starts_with("REGISTER sip:pabx SIP/2.0\r\n"));
        assert!(s.contains("Expires: 0\r\n") && s.ends_with("Content-Length: 0\r\n\r\n"));
        assert_eq!(summarize(&s), "REGISTER (CSeq 1)");
        assert_eq!(summarize("SIP/2.0 401 Unauthorized\r\n"), "401 Unauthorized");
        assert_eq!(
            seen_from("SIP/2.0/UDP 10.0.0.2:5060;branch=x;received=200.1.2.3;rport=40000", 5060).unwrap(),
            "200.1.2.3:40000"
        );
    }
}
