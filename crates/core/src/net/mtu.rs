//! MTU: da placa e do caminho até um destino (ping com "não fragmentar").
//! 1500 = normal; 1492 = PPPoE (fibra/ADSL); menos = túnel/VPN no caminho.

use crate::{tr, trf};
use serde::Serialize;
use std::net::Ipv4Addr;

use super::{icmp, routes};
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct MtuResult {
    pub target: String,
    pub ip: Ipv4Addr,
    pub adapter: Option<String>,
    pub interface_mtu: Option<u32>,
    pub path_mtu: Option<u16>,
    pub finding: Finding,
}

pub fn check(target: &str) -> Result<MtuResult, String> {
    let path = routes::route_to(target)?;
    let ip = path.ip;
    let interface_mtu = path.local_ip.and_then(|l| {
        super::adapters::list()
            .into_iter()
            .find(|a| a.ipv4.iter().any(|c| c.split('/').next() == Some(&l.to_string())))
            .and_then(|a| a.mtu)
    });
    let path_mtu = icmp::path_mtu(ip);
    let finding = match path_mtu {
        None => Finding::new(
            Level::Warning,
            tr!("Não foi possível medir o MTU", "Could not measure the MTU", "无法测量 MTU"),
            tr!("O destino não respondeu ao ping com \"não fragmentar\". Se nem o ping comum responde, o ICMP está bloqueado.", "The target did not answer ping with \"don't fragment\". If not even a normal ping answers, ICMP is blocked.", "目标未响应带“不分片”标志的 ping。如果连普通 ping 都不响应，则 ICMP 被阻断。"),
        )
        .with_action(tr!("Teste contra 8.8.8.8 ou o gateway; ICMP bloqueado no caminho pode criar \"buraco negro\" de MTU.", "Test against 8.8.8.8 or the gateway; ICMP blocked along the path can create an MTU \"black hole\".", "请对 8.8.8.8 或网关进行测试；路径上的 ICMP 阻断可能造成 MTU“黑洞”。")),
        Some(m) if m >= 1500 => Finding::new(Level::Ok, tr!("MTU 1500 (normal)", "MTU 1500 (normal)", "MTU 1500（正常）"), tr!("Pacotes SIP grandes passam sem fragmentar.", "Large SIP packets go through without fragmenting.", "大型 SIP 数据包可以不分片地通过。")),
        Some(m) if m >= 1492 => Finding::new(Level::Ok, format!("MTU {m} — PPPoE"), tr!("Normal em links de fibra/ADSL com PPPoE.", "Normal on fiber/ADSL links with PPPoE.", "在使用 PPPoE 的光纤/ADSL 链路上属于正常。")),
        Some(m) if m >= 1400 => Finding::new(
            Level::Warning,
            trf!("MTU {m} — túnel ou VPN no caminho", "MTU {m} — tunnel or VPN along the path", "MTU {m} — 路径上有隧道或 VPN"),
            tr!("INVITEs com SDP grande podem passar do limite e fragmentar; alguns firewalls descartam fragmentos (ligação que não completa).", "INVITEs with large SDP may exceed the limit and fragment; some firewalls drop fragments (calls that don't connect).", "带大型 SDP 的 INVITE 可能超出限制而分片；部分防火墙会丢弃分片（导致呼叫无法接通）。"),
        )
        .with_action(tr!("Prefira SIP por TCP para esse destino ou reduza o MTU da placa/roteador.", "Prefer SIP over TCP to this target or lower the adapter/router MTU.", "对该目标优先使用 TCP 传输 SIP，或降低网卡/路由器的 MTU。")),
        Some(m) => Finding::new(
            Level::Critical,
            trf!("MTU muito baixo ({m})", "MTU very low ({m})", "MTU 过低（{m}）"),
            tr!("Mensagens SIP comuns vão fragmentar; chamadas podem não completar.", "Ordinary SIP messages will fragment; calls may not connect.", "普通 SIP 消息也会分片；呼叫可能无法接通。"),
        )
        .with_action(tr!("Verifique a VPN/túnel e use SIP por TCP.", "Check the VPN/tunnel and use SIP over TCP.", "请检查 VPN/隧道，并使用 TCP 传输 SIP。")),
    };
    Ok(MtuResult { target: path.target, ip, adapter: path.adapter, interface_mtu, path_mtu, finding })
}
