//! CGNAT (RFC 6598) — sem servidor próprio, com duas evidências independentes:
//! 1. rota até a internet: salto em 100.64.0.0/10 = CGNAT; IP privado depois do gateway = NAT duplo;
//! 2. "traceroute" até o próprio IP público: se responde no 1º/2º salto, está no roteador do cliente.

use crate::{tr, trf};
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
    let mut status = tr!("Inconclusivo", "Inconclusive", "无法确定");
    if let (Some(l), Some(p)) = (local_ip, public_ip) {
        if l == p {
            ev.push(
                tr!(
                    "O computador usa o IP público diretamente (sem NAT).",
                    "The computer uses the public IP directly (no NAT).",
                    "此电脑直接使用公网 IP（无 NAT）。"
                )
                .into(),
            );
            return finish(Some(false), tr!("Não", "No", "否"), public_ip, local_ip, vec![], ev);
        }
    }
    let mut route = trace("1.1.1.1".parse().unwrap(), 6);
    if !route.iter().any(|h| h.addr.is_some()) {
        route = trace("8.8.8.8".parse().unwrap(), 6);
    }
    if let Some(h) = route.iter().find(|h| h.kind == "cgnat") {
        cgnat = Some(true);
        status = tr!("Sim", "Yes", "是");
        ev.push(trf!(
            "Salto {} ({}) está na faixa 100.64.0.0/10, reservada para CGNAT da operadora.",
            "Hop {} ({}) is in the 100.64.0.0/10 range, reserved for ISP CGNAT.",
            "第 {} 跳（{}）位于 100.64.0.0/10 网段，这是运营商 CGNAT 的保留地址段。",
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
                    status = tr!("Não", "No", "否");
                }
                ev.push(trf!(
                    "O IP público {p} responde no salto {} — está no próprio roteador.",
                    "Public IP {p} answers at hop {} — it's on the router itself.",
                    "公网 IP {p} 在第 {} 跳响应 —— 位于路由器本身。",
                    h.ttl
                ));
            }
            Some(h) => {
                if cgnat.is_none() {
                    cgnat = Some(true);
                    status = tr!("Sim", "Yes", "是");
                }
                ev.push(trf!(
                    "O IP público {p} só aparece no salto {} — fica fora do roteador do cliente.",
                    "Public IP {p} only shows up at hop {} — it's outside the customer's router.",
                    "公网 IP {p} 直到第 {} 跳才出现 —— 位于客户路由器之外。",
                    h.ttl
                ));
            }
            None if cgnat.is_none() && own.iter().any(|h| h.addr.is_some()) => {
                cgnat = Some(true);
                status = tr!("Provável", "Likely", "可能");
                ev.push(trf!(
                    "O IP público {p} não está nos primeiros saltos — provavelmente pertence à operadora.",
                    "Public IP {p} is not in the first hops — it probably belongs to the ISP.",
                    "公网 IP {p} 不在前几跳中 —— 很可能属于运营商。"
                ));
            }
            None => {}
        }
    }
    if let Some(h) = private_after_gw {
        if cgnat != Some(true) || status == tr!("Provável", "Likely", "可能") {
            ev.push(trf!(
                "Há IP privado ({}) depois do gateway: NAT duplo (roteador da operadora + roteador do cliente).", "There is a private IP ({}) after the gateway: double NAT (ISP router + customer router).", "网关之后还有私网 IP（{}）：双重 NAT（运营商路由器 + 客户路由器）。",
                h.addr.unwrap()
            ));
            if cgnat.is_none() {
                cgnat = Some(true);
                status = tr!("Provável", "Likely", "可能");
            }
        }
    }
    if cgnat.is_none() {
        ev.push(
            tr!(
                "Não foi possível concluir (ICMP bloqueado ou sem internet).",
                "Could not conclude (ICMP blocked or no internet).",
                "无法得出结论（ICMP 被阻断或无互联网）。"
            )
            .into(),
        );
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
            if status == tr!("Sim", "Yes", "是") {
                tr!("CGNAT ativo", "CGNAT active", "已启用 CGNAT")
            } else {
                tr!("CGNAT ou NAT duplo provável", "CGNAT or double NAT likely", "可能存在 CGNAT 或双重 NAT")
            },
            tr!(
                "Não é possível receber conexões de fora (redirecionamento de portas).",
                "Incoming connections from outside are not possible (port forwarding).",
                "无法接收外部连接（端口转发不可用）。"
            ),
        )
        .with_action(tr!(
            "Use registro com keep-alive/rport e PABX na nuvem, ou peça IP público à operadora.",
            "Use registration with keep-alive/rport and a cloud PBX, or ask the ISP for a public IP.",
            "使用带保活/rport 的注册和云端 PBX，或向运营商申请公网 IP。"
        )),
        Some(false) => Finding::new(
            Level::Ok,
            tr!("Sem CGNAT", "No CGNAT", "无 CGNAT"),
            tr!(
                "O IP público está no roteador do cliente.",
                "The public IP is on the customer's router.",
                "公网 IP 位于客户路由器上。"
            ),
        ),
        None => Finding::new(
            Level::NoData,
            tr!("CGNAT inconclusivo", "CGNAT inconclusive", "CGNAT 无法确定"),
            tr!(
                "ICMP bloqueado no caminho ou sem internet.",
                "ICMP blocked along the path or no internet.",
                "路径上 ICMP 被阻断或无互联网。"
            ),
        ),
    };
    CgnatResult { cgnat, status, public_ip, local_ip, route, evidence, finding }
}
