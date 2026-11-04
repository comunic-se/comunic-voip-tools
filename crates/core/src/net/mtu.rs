//! MTU: da placa e do caminho até um destino (ping com "não fragmentar").
//! 1500 = normal; 1492 = PPPoE (fibra/ADSL); menos = túnel/VPN no caminho.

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
            "Não foi possível medir o MTU",
            "O destino não respondeu ao ping com \"não fragmentar\". Se nem o ping comum responde, o ICMP está bloqueado.",
        )
        .with_action("Teste contra 8.8.8.8 ou o gateway; ICMP bloqueado no caminho pode criar \"buraco negro\" de MTU."),
        Some(m) if m >= 1500 => Finding::new(Level::Ok, "MTU 1500 (normal)", "Pacotes SIP grandes passam sem fragmentar."),
        Some(m) if m >= 1492 => Finding::new(Level::Ok, format!("MTU {m} — PPPoE"), "Normal em links de fibra/ADSL com PPPoE."),
        Some(m) if m >= 1400 => Finding::new(
            Level::Warning,
            format!("MTU {m} — túnel ou VPN no caminho"),
            "INVITEs com SDP grande podem passar do limite e fragmentar; alguns firewalls descartam fragmentos (ligação que não completa).",
        )
        .with_action("Prefira SIP por TCP para esse destino ou reduza o MTU da placa/roteador."),
        Some(m) => Finding::new(
            Level::Critical,
            format!("MTU muito baixo ({m})"),
            "Mensagens SIP comuns vão fragmentar; chamadas podem não completar.",
        )
        .with_action("Verifique a VPN/túnel e use SIP por TCP."),
    };
    Ok(MtuResult { target: path.target, ip, adapter: path.adapter, interface_mtu, path_mtu, finding })
}
