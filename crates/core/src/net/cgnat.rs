//! CGNAT (RFC 6598) — sem servidor próprio, com duas evidências independentes:
//! 1. rota até a internet: salto em 100.64.0.0/10 = CGNAT; IP privado depois do gateway = NAT duplo;
//! 2. "traceroute" até o próprio IP público: se responde no 1º/2º salto, está no roteador do cliente.

use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

use super::icmp::{echo, Echo, Options};
use super::util::is_cgnat;
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct TraceHop {
    pub ttl: u8,
    pub addr: Option<Ipv4Addr>,
    pub rtt_ms: Option<f64>,
    /// "cgnat", "private", "public" ou "?".
    pub kind: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct CgnatResult {
    /// `Some(true)` = CGNAT/NAT duplo; `None` = inconclusivo.
    pub cgnat: Option<bool>,
    /// "Sim", "Provável", "Não" ou "Inconclusivo".
    pub status: &'static str,
    pub public_ip: Option<Ipv4Addr>,
    pub local_ip: Option<Ipv4Addr>,
    pub route: Vec<TraceHop>,
    pub evidence: Vec<String>,
    pub finding: Finding,
}

fn kind(ip: Option<Ipv4Addr>) -> &'static str {
    match ip {
        None => "?",
        Some(ip) if is_cgnat(ip) => "cgnat",
        Some(ip) if ip.is_private() => "private",
        Some(_) => "public",
    }
}

fn trace(dest: Ipv4Addr, max: u8) -> Vec<TraceHop> {
    let mut hops = Vec::new();
    for ttl in 1..=max {
        let got = (0..2)
            .map(|_| echo(dest, Options { ttl, timeout: Duration::from_millis(800), ..Default::default() }))
            .find(|r| r.from().is_some());
        let addr = got.as_ref().and_then(Echo::from);
        hops.push(TraceHop { ttl, addr, rtt_ms: got.as_ref().and_then(Echo::rtt_ms), kind: kind(addr) });
        if got.is_some_and(|g| g.is_reply()) {
            break;
        }
    }
    hops
}

pub fn detect(public_ip: Option<Ipv4Addr>) -> CgnatResult {
    let local_ip = super::local_ip_for("1.1.1.1".parse().unwrap()).and_then(|ip| match ip {
        std::net::IpAddr::V4(v) => Some(v),
        _ => None,
    });
    let mut ev = Vec::new();
    let mut cgnat: Option<bool> = None;
    let mut status = "Inconclusivo";
    if let (Some(l), Some(p)) = (local_ip, public_ip) {
        if l == p {
            ev.push("O computador usa o IP público diretamente (sem NAT).".into());
            return finish(Some(false), "Não", public_ip, local_ip, vec![], ev);
        }
    }
    let mut route = trace("1.1.1.1".parse().unwrap(), 6);
    if !route.iter().any(|h| h.addr.is_some()) {
        route = trace("8.8.8.8".parse().unwrap(), 6);
    }
    if let Some(h) = route.iter().find(|h| h.kind == "cgnat") {
        cgnat = Some(true);
        status = "Sim";
        ev.push(format!(
            "Salto {} ({}) está na faixa 100.64.0.0/10, reservada para CGNAT da operadora.",
            h.ttl,
            h.addr.unwrap()
        ));
    }
    let private_after_gw = route.iter().skip(1).find(|h| h.kind == "private");
    if let Some(p) = public_ip {
        let own = trace(p, 4);
        match own.iter().find(|h| h.addr == Some(p)) {
            Some(h) if h.ttl <= 2 => {
                if cgnat.is_none() {
                    cgnat = Some(false);
                    status = "Não";
                }
                ev.push(format!("O IP público {p} responde no salto {} — está no próprio roteador.", h.ttl));
            }
            Some(h) => {
                if cgnat.is_none() {
                    cgnat = Some(true);
                    status = "Sim";
                }
                ev.push(format!(
                    "O IP público {p} só aparece no salto {} — fica fora do roteador do cliente.",
                    h.ttl
                ));
            }
            None if cgnat.is_none() && own.iter().any(|h| h.addr.is_some()) => {
                cgnat = Some(true);
                status = "Provável";
                ev.push(format!(
                    "O IP público {p} não está nos primeiros saltos — provavelmente pertence à operadora."
                ));
            }
            None => {}
        }
    }
    if let Some(h) = private_after_gw {
        if cgnat != Some(true) || status == "Provável" {
            ev.push(format!(
                "Há IP privado ({}) depois do gateway: NAT duplo (roteador da operadora + roteador do cliente).",
                h.addr.unwrap()
            ));
            if cgnat.is_none() {
                cgnat = Some(true);
                status = "Provável";
            }
        }
    }
    if cgnat.is_none() {
        ev.push("Não foi possível concluir (ICMP bloqueado ou sem internet).".into());
    }
    finish(cgnat, status, public_ip, local_ip, route, ev)
}

fn finish(
    cgnat: Option<bool>,
    status: &'static str,
    public_ip: Option<Ipv4Addr>,
    local_ip: Option<Ipv4Addr>,
    route: Vec<TraceHop>,
    evidence: Vec<String>,
) -> CgnatResult {
    let finding = match cgnat {
        Some(true) => Finding::new(
            Level::Warning,
            if status == "Sim" { "CGNAT ativo" } else { "CGNAT ou NAT duplo provável" },
            "Não é possível receber conexões de fora (redirecionamento de portas).",
        )
        .with_action("Use registro com keep-alive/rport e PABX na nuvem, ou peça IP público à operadora."),
        Some(false) => Finding::new(Level::Ok, "Sem CGNAT", "O IP público está no roteador do cliente."),
        None => {
            Finding::new(Level::NoData, "CGNAT inconclusivo", "ICMP bloqueado no caminho ou sem internet.")
        }
    };
    CgnatResult { cgnat, status, public_ip, local_ip, route, evidence, finding }
}
