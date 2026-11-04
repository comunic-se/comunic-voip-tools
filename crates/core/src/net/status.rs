//! Status da Rede: IP interno e externo, gateway, roteador e link — as respostas rápidas.
//! CGNAT, SIP ALG e acesso à internet têm módulos próprios (levam alguns segundos).

use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

use super::adapters::{self, first_v4, AdapterKind};
use super::icmp::{echo, Options};
use super::{arp, oui, scanner, stun};
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct LocalStatus {
    pub adapter: Option<String>,
    pub link_kind: Option<&'static str>,
    /// "Cabo · 1 Gbps", "Wi-Fi · Escritório · sinal 72%".
    pub link: Option<String>,
    pub internal_ip: Option<Ipv4Addr>,
    pub prefix: Option<u8>,
    pub gateway: Option<Ipv4Addr>,
    pub gateway_ms: Option<f64>,
    pub router_mac: Option<String>,
    pub router_vendor: Option<String>,
    /// Título da página de administração (costuma trazer o modelo).
    pub router_title: Option<String>,
    pub dns: Vec<String>,
    pub finding: Finding,
}

pub fn local() -> LocalStatus {
    let a = adapters::default_adapter();
    let (internal_ip, prefix) =
        a.as_ref().and_then(first_v4).map_or((None, None), |(i, p)| (Some(i), Some(p)));
    let gateway = a.as_ref().and_then(|a| a.gateway);
    let gateway_ms = gateway.and_then(|g| {
        (0..3).find_map(|_| {
            echo(g, Options { timeout: Duration::from_millis(700), ..Default::default() }).rtt_ms()
        })
    });
    let router_mac = a
        .as_ref()
        .and_then(|a| a.gateway_mac.clone())
        .or_else(|| gateway.and_then(|g| arp::table().remove(&g)));
    let router_vendor = router_mac.as_deref().and_then(oui::vendor);
    let router_title =
        gateway.and_then(|g| scanner::http_title(g, 80).or_else(|| scanner::http_title(g, 443)));
    let link = a.as_ref().map(|a| match (a.kind, &a.wifi) {
        (AdapterKind::Wifi, Some(w)) => {
            let mut s = "Wi-Fi".to_string();
            if let Some(ssid) = &w.ssid {
                s += &format!(" · {ssid}");
            }
            if let Some(sig) = w.signal_pct {
                s += &format!(" · sinal {sig}%");
            }
            s
        }
        (k, _) => match a.speed_mbps {
            Some(m) if m >= 1000 => format!("{} · {} Gbps", k.label(), m / 1000),
            Some(m) => format!("{} · {m} Mbps", k.label()),
            None => k.label().to_string(),
        },
    });
    let finding = match (internal_ip, gateway, gateway_ms) {
        (None, _, _) => Finding::new(Level::Critical, "Sem rede", "Nenhuma placa com IP e rota padrão.")
            .with_action("Conecte o cabo ou o Wi-Fi e confira o DHCP do roteador."),
        (Some(ip), _, _) if ip.is_link_local() => Finding::new(
            Level::Critical,
            "Sem endereço do DHCP",
            "IP 169.254.x.x: o roteador não entregou endereço.",
        ),
        (_, Some(_), None) => Finding::new(
            Level::Warning,
            "Gateway não responde a ping",
            "Pode ser só bloqueio de ICMP no roteador; confira o acesso à internet.",
        ),
        _ => Finding::new(Level::Ok, "Rede local ok", "Placa com IP e gateway respondendo."),
    };
    LocalStatus {
        adapter: a.as_ref().map(|a| a.name.clone()),
        link_kind: a.as_ref().map(|a| a.kind_label),
        link,
        internal_ip,
        prefix,
        gateway,
        gateway_ms,
        router_mac,
        router_vendor,
        router_title,
        dns: a.map(|a| a.dns).unwrap_or_default(),
        finding,
    }
}

/// IP público: STUN (UDP) e, se bloqueado, HTTPS.
pub fn public_ip() -> Option<Ipv4Addr> {
    stun::public_ip().or_else(|| {
        let c = reqwest::blocking::Client::builder().timeout(Duration::from_secs(5)).build().ok()?;
        let t = c.get("https://1.1.1.1/cdn-cgi/trace").send().ok()?.text().ok()?;
        t.lines().find_map(|l| l.strip_prefix("ip="))?.parse().ok()
    })
}
