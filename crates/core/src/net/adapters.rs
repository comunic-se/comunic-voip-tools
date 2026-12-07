//! Placas de rede instaladas: nome, MAC, fabricante, IPs, gateway, DNS, MTU, velocidade e Wi-Fi —
//! e os alertas que costumam derrubar VoIP (duas placas na mesma rede, VPN com rota padrão…).

use crate::{tr, trf};
use serde::Serialize;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::Duration;

use super::oui;
use super::util::run;
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Ethernet,
    Wifi,
    Vpn,
    Virtual,
    Loopback,
    Other,
}

impl AdapterKind {
    pub fn label(self) -> &'static str {
        match self {
            AdapterKind::Ethernet => tr!("Cabo (Ethernet)", "Cable (Ethernet)", "有线（以太网）"),
            AdapterKind::Wifi => "Wi-Fi",
            AdapterKind::Vpn => "VPN",
            AdapterKind::Virtual => "Virtual",
            AdapterKind::Loopback => "Loopback",
            AdapterKind::Other => tr!("Outro", "Other", "其他"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WifiInfo {
    pub ssid: Option<String>,
    /// Sinal em % (0–100).
    pub signal_pct: Option<u8>,
    pub channel: Option<String>,
    pub rate: Option<String>,
    pub radio: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Adapter {
    /// Nome técnico (Linux: eth0; Windows: GUID).
    pub id: String,
    /// Nome que o técnico reconhece ("Ethernet", "Wi-Fi", "wlan0").
    pub name: String,
    pub description: Option<String>,
    pub kind: AdapterKind,
    pub kind_label: &'static str,
    pub up: bool,
    /// Placa usada pela rota padrão (é por ela que a voz sai).
    pub is_default: bool,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    /// "192.168.0.23/24"
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub gateway: Option<Ipv4Addr>,
    pub gateway_mac: Option<String>,
    pub dns: Vec<String>,
    pub mtu: Option<u32>,
    pub speed_mbps: Option<u64>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub wifi: Option<WifiInfo>,
}

const VPN_WORDS: &[&str] = &[
    "vpn",
    "wireguard",
    "openvpn",
    "tap-windows",
    "tailscale",
    "zerotier",
    "fortinet",
    "forticlient",
    "anyconnect",
    "globalprotect",
    "pangp",
    "sonicwall",
    "wintun",
    "ppp",
    "tun",
    "wg",
    "nordlynx",
    "radmin",
];
const VIRTUAL_WORDS: &[&str] = &[
    "virtual",
    "vmware",
    "virtualbox",
    "hyper-v",
    "vethernet",
    "docker",
    "veth",
    "br-",
    "virbr",
    "vmnet",
    "vboxnet",
    "bluetooth",
    "ifb",
    "dummy",
    "loopback",
    "npcap",
    "wsl",
    "isatap",
    "teredo",
    "6to4",
    "kernel debug",
    "wan miniport",
];

fn classify(i: &netdev::Interface) -> AdapterKind {
    use netdev::interface::types::InterfaceType as T;
    let text = format!(
        "{} {} {}",
        i.name,
        i.friendly_name.as_deref().unwrap_or(""),
        i.description.as_deref().unwrap_or("")
    )
    .to_lowercase();
    let has = |words: &[&str]| {
        words.iter().any(|w| {
            // palavras curtas ("tun", "wg", "ppp") só no início do nome técnico
            if w.len() <= 3 {
                i.name.to_lowercase().starts_with(w)
            } else {
                text.contains(w)
            }
        })
    };
    if i.is_loopback() || i.if_type == T::Loopback {
        return AdapterKind::Loopback;
    }
    if has(VPN_WORDS) || matches!(i.if_type, T::Ppp | T::Tunnel) {
        return AdapterKind::Vpn;
    }
    if has(VIRTUAL_WORDS) || i.if_type == T::ProprietaryVirtual {
        return AdapterKind::Virtual;
    }
    if i.if_type == T::Wireless80211
        || text.contains("wi-fi")
        || text.contains("wireless")
        || i.name.starts_with("wl")
    {
        return AdapterKind::Wifi;
    }
    if matches!(i.if_type, T::Ethernet | T::GigabitEthernet | T::FastEthernetT | T::FastEthernetFx)
        || i.name.starts_with("en")
        || i.name.starts_with("eth")
    {
        return AdapterKind::Ethernet;
    }
    AdapterKind::Other
}

/// Todas as placas, a da rota padrão primeiro.
pub fn list() -> Vec<Adapter> {
    let wifi = wifi_info();
    let mut out: Vec<Adapter> = netdev::get_interfaces()
        .into_iter()
        .map(|i| {
            let kind = classify(&i);
            let name = i.friendly_name.clone().unwrap_or_else(|| i.name.clone());
            let mac = i.mac_addr.and_then(|m| oui::normalize_mac(&m.to_string()));
            let gateway = i.gateway.as_ref().and_then(|g| g.ipv4.first().copied());
            let gateway_mac = i.gateway.as_ref().and_then(|g| oui::normalize_mac(&g.mac_addr.to_string()));
            let wifi = (kind == AdapterKind::Wifi).then(|| {
                wifi.get(&name.to_lowercase())
                    .or_else(|| wifi.get(&i.name.to_lowercase()))
                    .or_else(|| (wifi.len() == 1).then(|| wifi.values().next()).flatten())
                    .cloned()
                    .unwrap_or_default()
            });
            Adapter {
                id: i.name.clone(),
                description: i.description.clone().filter(|d| *d != name),
                kind,
                kind_label: kind.label(),
                up: i.is_up() && (i.is_oper_up() || !i.ipv4.is_empty()),
                is_default: i.default,
                vendor: mac.as_deref().and_then(oui::vendor),
                mac,
                ipv4: i.ipv4.iter().map(|n| format!("{}/{}", n.addr(), n.prefix_len())).collect(),
                ipv6: i.ipv6.iter().map(|n| format!("{}/{}", n.addr(), n.prefix_len())).collect(),
                gateway,
                gateway_mac,
                dns: i.dns_servers.iter().map(|d| d.to_string()).collect(),
                mtu: i.mtu,
                speed_mbps: i
                    .transmit_speed
                    .or(i.receive_speed)
                    .filter(|s| *s > 0 && *s < u64::MAX / 2)
                    .map(|s| s / 1_000_000),
                rx_bytes: i.stats.as_ref().map(|s| s.rx_bytes),
                tx_bytes: i.stats.as_ref().map(|s| s.tx_bytes),
                wifi,
                name,
            }
        })
        .collect();
    out.sort_by_key(|a| {
        (!a.is_default, !a.up, a.kind == AdapterKind::Loopback, a.kind == AdapterKind::Virtual)
    });
    out
}

/// A placa da rota padrão.
pub fn default_adapter() -> Option<Adapter> {
    list().into_iter().find(|a| a.is_default && !a.ipv4.is_empty())
}

/// Primeiro IPv4 e prefixo de uma placa.
pub fn first_v4(a: &Adapter) -> Option<(Ipv4Addr, u8)> {
    let (ip, p) = a.ipv4.first()?.split_once('/')?;
    Some((ip.parse().ok()?, p.parse().ok()?))
}

/// Situações que costumam causar problema em VoIP.
pub fn warnings(adapters: &[Adapter]) -> Vec<Finding> {
    let mut out = Vec::new();
    let real: Vec<&Adapter> = adapters
        .iter()
        .filter(|a| a.up && matches!(a.kind, AdapterKind::Ethernet | AdapterKind::Wifi | AdapterKind::Other))
        .collect();
    for a in &real {
        if a.ipv4.iter().any(|i| i.starts_with("169.254.")) {
            out.push(
                Finding::new(
                    Level::Critical,
                    trf!("{} sem endereço do DHCP", "{} has no DHCP address", "{} 未获得 DHCP 地址", a.name),
                    tr!(
                        "A placa ficou com IP 169.254.x.x: o roteador não entregou endereço.",
                        "The adapter got a 169.254.x.x IP: the router did not hand out an address.",
                        "网卡获得了 169.254.x.x 地址：路由器未分配地址。"
                    ),
                )
                .with_action(tr!(
                    "Verifique o cabo/Wi-Fi e o servidor DHCP do roteador.",
                    "Check the cable/Wi-Fi and the router's DHCP server.",
                    "请检查网线/Wi-Fi 和路由器的 DHCP 服务器。"
                )),
            );
        }
    }
    let mut nets: HashMap<String, Vec<&str>> = HashMap::new();
    for a in &real {
        if let Some((ip, p)) = first_v4(a) {
            if ip.is_link_local() {
                continue;
            }
            let mask = if p == 0 { 0 } else { u32::MAX << (32 - p as u32) };
            nets.entry(format!("{}/{p}", Ipv4Addr::from(u32::from(ip) & mask))).or_default().push(&a.name);
        }
    }
    for (net, names) in &nets {
        if names.len() > 1 {
            out.push(
                Finding::new(
                    Level::Warning,
                    trf!("{} na mesma rede ({net})", "{} on the same network ({net})", "{} 在同一网络（{net}）", names.join(" e ")),
                    tr!("O sistema pode alternar a saída: o SIP registra por uma placa e o áudio sai pela outra.", "The system may switch the outgoing adapter: SIP registers through one adapter and audio goes out the other.", "系统可能会切换出口网卡：SIP 通过一张网卡注册，而音频从另一张网卡发出。"),
                )
                .with_action(tr!("Deixe só uma placa conectada durante o atendimento.", "Keep only one adapter connected while on the job.", "处理期间只保持一张网卡连接。")),
            );
        }
    }
    let with_gw: Vec<&&Adapter> = real.iter().filter(|a| a.gateway.is_some()).collect();
    if with_gw.len() > 1 && !nets.values().any(|n| n.len() > 1) {
        out.push(Finding::new(
            Level::Warning,
            tr!(
                "Mais de uma placa com rota padrão",
                "More than one adapter with a default route",
                "多张网卡都有默认路由"
            ),
            trf!(
                "{} têm gateway. Confira qual o sistema usa para a voz.",
                "{} have a gateway. Check which one the system uses for voice.",
                "{} 都有网关。请确认系统用哪一个传输语音。",
                with_gw.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
            ),
        ));
    }
    if let Some(v) =
        adapters.iter().find(|a| a.up && a.kind == AdapterKind::Vpn && (a.gateway.is_some() || a.is_default))
    {
        out.push(
            Finding::new(
                Level::Warning,
                trf!(
                    "VPN ativa com rota padrão ({})",
                    "VPN active with default route ({})",
                    "VPN 已启用且带默认路由（{}）",
                    v.name
                ),
                tr!(
                    "O tráfego de voz pode estar passando pelo túnel.",
                    "Voice traffic may be going through the tunnel.",
                    "语音流量可能正经过隧道。"
                ),
            )
            .with_action(tr!(
                "Desconecte a VPN ou configure split-tunnel para o PABX.",
                "Disconnect the VPN or set up split tunneling for the PBX.",
                "断开 VPN，或为 PBX 配置分离隧道。"
            )),
        );
    }
    for a in &real {
        if let Some(sig) = a.wifi.as_ref().and_then(|w| w.signal_pct) {
            if sig < 60 {
                out.push(
                    Finding::new(
                        if sig < 40 { Level::Critical } else { Level::Warning },
                        trf!(
                            "Sinal do Wi-Fi fraco ({sig}%)",
                            "Weak Wi-Fi signal ({sig}%)",
                            "Wi-Fi 信号弱（{sig}%）"
                        ),
                        tr!(
                            "Sinal fraco causa perda e jitter: a voz corta.",
                            "A weak signal causes loss and jitter: the voice breaks up.",
                            "信号弱会导致丢包和抖动：语音断续。"
                        ),
                    )
                    .with_action(tr!(
                        "Prefira cabo para o telefone/softphone ou aproxime do roteador.",
                        "Prefer a cable for the phone/softphone or move closer to the router.",
                        "电话/软电话优先使用网线，或靠近路由器。"
                    )),
                );
            }
        }
        if a.kind == AdapterKind::Ethernet {
            if let Some(s) = a.speed_mbps.filter(|s| *s <= 100) {
                out.push(
                    Finding::new(
                        if s <= 10 { Level::Critical } else { Level::Warning },
                        trf!(
                            "{} negociou só {s} Mbps",
                            "{} negotiated only {s} Mbps",
                            "{} 仅协商到 {s} Mbps",
                            a.name
                        ),
                        tr!(
                            "Cabo com par rompido, cabo ruim ou porta de switch antiga.",
                            "Cable with a broken pair, bad cable or old switch port.",
                            "网线有断芯、质量差或交换机端口老旧。"
                        ),
                    )
                    .with_action(tr!(
                        "Troque o cabo ou a porta do switch.",
                        "Replace the cable or the switch port.",
                        "更换网线或交换机端口。"
                    )),
                );
            }
        }
    }
    if out.is_empty() && !real.is_empty() {
        out.push(Finding::new(
            Level::Ok,
            tr!("Placas de rede sem alertas", "Network adapters without alerts", "网卡无告警"),
            trf!("{} placa(s) ativa(s).", "{} active adapter(s).", "{} 张网卡已启用。", real.len()),
        ));
    }
    out
}

/// Nome da placa (minúsculas) → dados do Wi-Fi conectado.
fn wifi_info() -> HashMap<String, WifiInfo> {
    #[cfg(windows)]
    {
        parse_netsh(&run("netsh", &["wlan", "show", "interfaces"], Duration::from_secs(6)))
    }
    #[cfg(not(windows))]
    {
        parse_nmcli(&run(
            "nmcli",
            &["-t", "-f", "ACTIVE,SSID,SIGNAL,CHAN,RATE,DEVICE", "dev", "wifi"],
            Duration::from_secs(6),
        ))
    }
}

/// `netsh wlan show interfaces` em português ou inglês.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_netsh(out: &str) -> HashMap<String, WifiInfo> {
    let mut res = HashMap::new();
    let mut name: Option<String> = None;
    let mut cur = WifiInfo::default();
    for line in out.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim().to_lowercase(), v.trim().to_string());
        if v.is_empty() {
            continue;
        }
        match k.as_str() {
            "name" | "nome" => {
                if let Some(n) = name.take() {
                    res.insert(n, std::mem::take(&mut cur));
                }
                name = Some(v.to_lowercase());
            }
            "ssid" => cur.ssid = Some(v),
            "signal" | "sinal" => cur.signal_pct = v.trim_end_matches('%').trim().parse().ok(),
            "channel" | "canal" => cur.channel = Some(v),
            "radio type" | "tipo de rádio" | "tipo de radio" => cur.radio = Some(v),
            k if k.starts_with("receive rate") || k.starts_with("taxa de recep") => {
                cur.rate = Some(format!("{v} Mbps"))
            }
            _ => {}
        }
    }
    if let Some(n) = name {
        res.insert(n, cur);
    }
    res
}

/// `nmcli -t -f ACTIVE,SSID,SIGNAL,CHAN,RATE,DEVICE dev wifi` (":" no SSID vem como "\:").
#[cfg_attr(windows, allow(dead_code))]
fn parse_nmcli(out: &str) -> HashMap<String, WifiInfo> {
    let mut res = HashMap::new();
    for line in out.lines() {
        let f: Vec<String> =
            line.replace("\\:", "\u{1}").split(':').map(|s| s.replace('\u{1}', ":")).collect();
        if f.len() >= 6 && (f[0] == "yes" || f[0] == "sim") {
            res.insert(
                f[5].to_lowercase(),
                WifiInfo {
                    ssid: Some(f[1].clone()).filter(|s| !s.is_empty()),
                    signal_pct: f[2].parse().ok(),
                    channel: Some(f[3].clone()),
                    rate: Some(f[4].clone()),
                    radio: None,
                },
            );
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_netsh_pt_br() {
        let out = "    Nome                   : Wi-Fi\n    SSID                   : Comunic 5G\n    Canal                  : 44\n    Taxa de recepção (Mbps)  : 866.7\n    Sinal                  : 54%\n";
        let m = parse_netsh(out);
        let w = &m["wi-fi"];
        assert_eq!(w.ssid.as_deref(), Some("Comunic 5G"));
        assert_eq!(w.signal_pct, Some(54));
        assert_eq!(w.channel.as_deref(), Some("44"));
    }

    #[test]
    fn parses_nmcli_with_colon_in_ssid() {
        let m = parse_nmcli("no:Outra:40:1:54 Mbit/s:wlan0\nyes:Loja\\:01:72:36:270 Mbit/s:wlan0\n");
        assert_eq!(m["wlan0"].ssid.as_deref(), Some("Loja:01"));
        assert_eq!(m["wlan0"].signal_pct, Some(72));
    }

    #[test]
    fn lists_without_panicking() {
        let l = list();
        assert!(l.iter().any(|a| a.kind == AdapterKind::Loopback) || !l.is_empty());
    }
}
