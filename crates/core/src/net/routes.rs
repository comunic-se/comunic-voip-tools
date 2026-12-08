//! Tabela de rotas e "por onde sai" o tráfego para um destino (placa, IP local e gateway).

use crate::trf;
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use super::{adapters, local_ip_for, resolve_v4};

#[derive(Debug, Clone, Serialize)]
pub struct Route {
    /// "0.0.0.0/0", "192.168.0.0/24"
    pub destination: String,
    pub prefix: u8,
    /// `None` = rede ligada direto à placa.
    pub gateway: Option<Ipv4Addr>,
    pub interface: String,
    pub metric: u32,
    pub is_default: bool,
    #[serde(skip)]
    net: u32,
}

fn route(net: u32, mask: u32, gw: u32, interface: String, metric: u32) -> Route {
    let prefix = mask.count_ones() as u8;
    Route {
        destination: format!("{}/{prefix}", Ipv4Addr::from(net)),
        prefix,
        gateway: (gw != 0).then(|| Ipv4Addr::from(gw)),
        interface,
        metric,
        is_default: prefix == 0,
        net: net & mask,
    }
}

/// Rotas IPv4, a padrão primeiro, depois das mais específicas às mais genéricas.
pub fn table() -> Vec<Route> {
    let names: HashMap<u32, String> = netdev::get_interfaces()
        .into_iter()
        .map(|i| (i.index, i.friendly_name.clone().unwrap_or(i.name)))
        .collect();
    let mut r = imp::table(&names);
    r.retain(|x| {
        !x.destination.starts_with("127.")
            && !x.destination.starts_with("224.")
            && !x.destination.starts_with("255.")
    });
    r.sort_by(|a, b| {
        b.is_default.cmp(&a.is_default).then(b.prefix.cmp(&a.prefix)).then(a.metric.cmp(&b.metric))
    });
    r
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    pub fn table(_names: &HashMap<u32, String>) -> Vec<Route> {
        let text = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        text.lines()
            .skip(1)
            .filter_map(|l| {
                let c: Vec<&str> = l.split_whitespace().collect();
                if c.len() < 8 {
                    return None;
                }
                // /proc/net/route traz os endereços em hexadecimal na ordem da memória (little-endian)
                let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(u32::swap_bytes);
                let flags = u32::from_str_radix(c[3], 16).ok()?;
                if flags & 0x1 == 0 {
                    return None; // rota desativada
                }
                Some(route(hex(c[1])?, hex(c[7])?, hex(c[2])?, c[0].to_string(), c[6].parse().ok()?))
            })
            .collect()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    #[repr(C)]
    struct Row {
        dest: u32,
        mask: u32,
        policy: u32,
        next_hop: u32,
        if_index: u32,
        kind: u32,
        proto: u32,
        age: u32,
        next_hop_as: u32,
        metric1: u32,
        metric2: u32,
        metric3: u32,
        metric4: u32,
        metric5: u32,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIpForwardTable(table: *mut u8, size: *mut u32, order: i32) -> u32;
    }

    pub fn table(names: &HashMap<u32, String>) -> Vec<Route> {
        let mut size: u32 = 0;
        let mut out = Vec::new();
        unsafe {
            GetIpForwardTable(std::ptr::null_mut(), &mut size, 1);
            if size == 0 {
                return out;
            }
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
            if GetIpForwardTable(buf.as_mut_ptr() as *mut u8, &mut size, 1) != 0 {
                return out;
            }
            let n = buf[0] as usize;
            let rows = buf.as_ptr().add(1) as *const Row;
            for i in 0..n {
                let r = &*rows.add(i);
                let be = |v: u32| u32::from_be_bytes(v.to_ne_bytes());
                let iface =
                    names.get(&r.if_index).cloned().unwrap_or_else(|| format!("interface {}", r.if_index));
                let gw = if r.kind == 4 { be(r.next_hop) } else { 0 }; // 4 = via gateway, 3 = rede direta
                out.push(route(be(r.dest), be(r.mask), gw, iface, r.metric1));
            }
        }
        out
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::*;
    pub fn table(_n: &HashMap<u32, String>) -> Vec<Route> {
        Vec::new()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PathInfo {
    pub target: String,
    pub ip: Ipv4Addr,
    pub local_ip: Option<IpAddr>,
    pub adapter: Option<String>,
    pub gateway: Option<Ipv4Addr>,
    pub route: Option<Route>,
    /// O destino está na mesma rede (sem gateway).
    pub on_link: bool,
}

/// Por onde o sistema manda o tráfego para `target` (maior prefixo que casa, menor métrica).
pub fn route_to(target: &str) -> Result<PathInfo, String> {
    let ip = resolve_v4(target).ok_or_else(|| {
        trf!(
            "Não foi possível resolver \"{}\".",
            "Could not resolve \"{}\".",
            "无法解析“{}”。",
            target.trim()
        )
    })?;
    let n = u32::from(ip);
    let best = table()
        .into_iter()
        .filter(|r| {
            let mask = if r.prefix == 0 { 0 } else { u32::MAX << (32 - r.prefix as u32) };
            n & mask == r.net
        })
        .max_by(|a, b| a.prefix.cmp(&b.prefix).then(b.metric.cmp(&a.metric)));
    let local_ip = local_ip_for(IpAddr::V4(ip));
    let adapter = local_ip.and_then(|l| {
        adapters::list()
            .into_iter()
            .find(|a| a.ipv4.iter().any(|c| c.split('/').next() == Some(&l.to_string())))
            .map(|a| a.name)
    });
    Ok(PathInfo {
        target: target.trim().to_string(),
        ip,
        local_ip,
        adapter: adapter.or_else(|| best.as_ref().map(|r| r.interface.clone())),
        gateway: best.as_ref().and_then(|r| r.gateway),
        on_link: best.as_ref().is_some_and(|r| r.gateway.is_none()),
        route: best,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_table_and_finds_default() {
        let t = table();
        if let Some(d) = t.iter().find(|r| r.is_default) {
            assert_eq!(d.destination, "0.0.0.0/0");
        }
        let p = route_to("127.0.0.1").unwrap();
        assert_eq!(p.ip, Ipv4Addr::LOCALHOST);
    }
}
