//! Tabela ARP do sistema (IP → MAC dos vizinhos na rede local).

use std::collections::HashMap;
use std::net::Ipv4Addr;

use super::oui::normalize_mac;

/// IP → MAC ("AA:BB:CC:DD:EE:FF"), só entradas completas.
pub fn table() -> HashMap<Ipv4Addr, String> {
    imp::table()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    pub fn table() -> HashMap<Ipv4Addr, String> {
        let text = std::fs::read_to_string("/proc/net/arp").unwrap_or_default();
        text.lines()
            .skip(1)
            .filter_map(|l| {
                let c: Vec<&str> = l.split_whitespace().collect();
                if c.len() < 4 || c[2] == "0x0" {
                    return None;
                }
                Some((c[0].parse().ok()?, normalize_mac(c[3])?))
            })
            .collect()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    #[repr(C)]
    struct MibIpNetRow {
        index: u32,
        phys_len: u32,
        phys: [u8; 8],
        addr: u32,
        kind: u32,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIpNetTable(table: *mut u8, size: *mut u32, order: i32) -> u32;
    }

    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const MIB_IPNET_TYPE_INVALID: u32 = 2;

    pub fn table() -> HashMap<Ipv4Addr, String> {
        let mut out = HashMap::new();
        let mut size: u32 = 0;
        unsafe {
            if GetIpNetTable(std::ptr::null_mut(), &mut size, 0) != ERROR_INSUFFICIENT_BUFFER || size == 0 {
                return out;
            }
            // u32 para alinhamento correto das linhas
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
            if GetIpNetTable(buf.as_mut_ptr() as *mut u8, &mut size, 0) != 0 {
                return out;
            }
            let n = buf[0] as usize;
            let rows = buf.as_ptr().add(1) as *const MibIpNetRow;
            for i in 0..n {
                let r = &*rows.add(i);
                if r.kind == MIB_IPNET_TYPE_INVALID || r.phys_len != 6 {
                    continue;
                }
                let mac = r.phys[..6].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
                if let Some(mac) = normalize_mac(&mac) {
                    out.insert(Ipv4Addr::from(r.addr.to_ne_bytes()), mac);
                }
            }
        }
        out
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::*;
    pub fn table() -> HashMap<Ipv4Addr, String> {
        HashMap::new()
    }
}
