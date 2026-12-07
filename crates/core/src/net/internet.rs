//! Acesso à internet: DNS, conexão TCP e HTTP (detecta portal cativo / proxy).

use crate::tr;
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
        Finding::new(
            Level::Ok,
            tr!("Com acesso à internet", "Internet access", "可访问互联网"),
            tr!(
                "DNS, conexão e HTTP funcionando.",
                "DNS, connection and HTTP working.",
                "DNS、连接和 HTTP 均正常。"
            ),
        )
    } else if online && !dns_ok {
        Finding::new(
            Level::Critical,
            tr!("Internet sem DNS", "Internet without DNS", "互联网无 DNS"),
            tr!(
                "Conecta por IP, mas os nomes não resolvem.",
                "Connects by IP, but names don't resolve.",
                "可通过 IP 连接，但名称无法解析。"
            ),
        )
        .with_action(tr!(
            "Confira o DNS do adaptador/roteador; teste 1.1.1.1 ou 8.8.8.8.",
            "Check the adapter/router DNS; try 1.1.1.1 or 8.8.8.8.",
            "检查网卡/路由器的 DNS；试试 1.1.1.1 或 8.8.8.8。"
        ))
    } else if online && !http_ok {
        Finding::new(
            Level::Warning,
            tr!("Internet com bloqueio", "Internet with blocking", "互联网受阻"),
            tr!(
                "Conecta, mas o teste HTTP foi interceptado (portal cativo ou proxy).",
                "Connects, but the HTTP test was intercepted (captive portal or proxy).",
                "能连接，但 HTTP 测试被拦截（强制门户或代理）。"
            ),
        )
        .with_action(tr!(
            "Verifique proxy, firewall com inspeção ou login de rede de visitantes.",
            "Check the proxy, a firewall with inspection or a guest network login.",
            "请检查代理、带检测功能的防火墙或访客网络登录。"
        ))
    } else {
        Finding::new(
            Level::Critical,
            tr!("Sem acesso à internet", "No internet access", "无法访问互联网"),
            tr!("Nenhum servidor externo respondeu.", "No external server answered.", "没有外部服务器响应。"),
        )
        .with_action(tr!(
            "Verifique cabo/Wi-Fi, o gateway e o link da operadora.",
            "Check cable/Wi-Fi, the gateway and the ISP link.",
            "请检查网线/Wi-Fi、网关和运营商链路。"
        ))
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
