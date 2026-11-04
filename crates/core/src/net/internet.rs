//! Acesso à internet: DNS, conexão TCP e HTTP (detecta portal cativo / proxy).

use serde::Serialize;
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct InternetStatus {
    pub online: bool,
    pub dns_ok: bool,
    pub dns_ms: Option<f64>,
    pub tcp_ok: bool,
    pub http_ok: bool,
    pub finding: Finding,
}

pub fn check() -> InternetStatus {
    let t0 = Instant::now();
    let dns_ok = ["cloudflare.com", "google.com"].iter().any(|h| dns_lookup::lookup_host(h).is_ok());
    let dns_ms = dns_ok.then(|| t0.elapsed().as_secs_f64() * 1000.0);
    let tcp_ok = ["1.1.1.1:443", "8.8.8.8:443"].iter().any(|a| {
        let addr: SocketAddr = a.parse().unwrap();
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok()
    });
    let http_ok = dns_ok && captive_free();
    let online = tcp_ok || http_ok;
    let finding = if online && dns_ok && http_ok {
        Finding::new(Level::Ok, "Com acesso à internet", "DNS, conexão e HTTP funcionando.")
    } else if online && !dns_ok {
        Finding::new(Level::Critical, "Internet sem DNS", "Conecta por IP, mas os nomes não resolvem.")
            .with_action("Confira o DNS do adaptador/roteador; teste 1.1.1.1 ou 8.8.8.8.")
    } else if online && !http_ok {
        Finding::new(
            Level::Warning,
            "Internet com bloqueio",
            "Conecta, mas o teste HTTP foi interceptado (portal cativo ou proxy).",
        )
        .with_action("Verifique proxy, firewall com inspeção ou login de rede de visitantes.")
    } else {
        Finding::new(Level::Critical, "Sem acesso à internet", "Nenhum servidor externo respondeu.")
            .with_action("Verifique cabo/Wi-Fi, o gateway e o link da operadora.")
    };
    InternetStatus { online, dns_ok, dns_ms, tcp_ok, http_ok, finding }
}

/// `cp.cloudflare.com` responde 204 vazio; outra coisa = portal cativo ou proxy no meio.
fn captive_free() -> bool {
    let Ok(c) = reqwest::blocking::Client::builder().timeout(Duration::from_secs(4)).build() else {
        return false;
    };
    c.get("http://cp.cloudflare.com/generate_204").send().is_ok_and(|r| r.status().as_u16() == 204)
}
