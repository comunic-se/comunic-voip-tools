//! Status da Rede: IP interno e externo, gateway, roteador e link — as respostas rápidas.
//! CGNAT, SIP ALG e acesso à internet têm módulos próprios (levam alguns segundos).

use crate::{tr, trf};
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
                s += &trf!(" · sinal {sig}%", " · signal {sig}%", " · 信号 {sig}%");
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
        (None, _, _) => Finding::new(
            Level::Critical,
            tr!("Sem rede", "No network", "无网络"),
            tr!(
                "Nenhuma placa com IP e rota padrão.",
                "No adapter with an IP and a default route.",
                "没有带 IP 和默认路由的网卡。"
            ),
        )
        .with_action(tr!(
            "Conecte o cabo ou o Wi-Fi e confira o DHCP do roteador.",
            "Connect the cable or Wi-Fi and check the router's DHCP.",
            "请连接网线或 Wi-Fi，并检查路由器的 DHCP。"
        )),
        (Some(ip), _, _) if ip.is_link_local() => Finding::new(
            Level::Critical,
            tr!("Sem endereço do DHCP", "No DHCP address", "未获得 DHCP 地址"),
            tr!(
                "IP 169.254.x.x: o roteador não entregou endereço.",
                "IP 169.254.x.x: the router did not hand out an address.",
                "IP 为 169.254.x.x：路由器未分配地址。"
            ),
        ),
        (_, Some(_), None) => Finding::new(
            Level::Warning,
            tr!("Gateway não responde a ping", "Gateway doesn't answer ping", "网关不响应 ping"),
            tr!(
                "Pode ser só bloqueio de ICMP no roteador; confira o acesso à internet.",
                "It may just be ICMP blocking on the router; check internet access.",
                "可能只是路由器屏蔽了 ICMP；请检查互联网访问。"
            ),
        ),
        _ => Finding::new(
            Level::Ok,
            tr!("Rede local ok", "Local network ok", "局域网正常"),
            tr!(
                "Placa com IP e gateway respondendo.",
                "Adapter with IP and gateway answering.",
                "网卡已获得 IP，网关有响应。"
            ),
        ),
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
