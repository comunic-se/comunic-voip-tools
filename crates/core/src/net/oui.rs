//! Fabricante pelo MAC (base `manuf` do Wireshark, embutida e compactada).

use crate::tr;
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../../data/manuf.tsv.gz");

/// Fabricantes de telefonia IP / PABX / ATA destacados no scanner.
const VOIP_KEYWORDS: &[&str] = &[
    "yeastar",
    "yealink",
    "grandstream",
    "intelbras",
    "fanvil",
    "polycom",
    "poly ",
    "snom",
    "htek",
    "gigaset",
    "panasonic",
    "avaya",
    "mitel",
    "aastra",
    "cisco",
    "khomp",
    "akuvox",
    "algo comm",
    "obihai",
    "digium",
    "sangoma",
    "alcatel",
    "unify",
    "siemens",
    "nec platforms",
    "audiocodes",
    "flyingvoice",
    "escene",
    "atcom",
    "linksys",
    "spectralink",
    "ascom",
    "zycoo",
    "dinstar",
    "openvox",
    "3cx",
    "leucotron",
    "tellescom",
    "xorcom",
    "ip-com",
    "jablocom",
];

struct Table {
    /// (bits do prefixo, prefixo → fabricante), do mais específico ao mais genérico.
    by_len: Vec<(u32, HashMap<u64, String>)>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut text = String::new();
        let _ = flate2::read::GzDecoder::new(DATA).read_to_string(&mut text);
        let mut maps: HashMap<u32, HashMap<u64, String>> = HashMap::new();
        for line in text.lines() {
            let Some((prefix, vendor)) = line.split_once('\t') else { continue };
            let (hex, bits) = match prefix.split_once('/') {
                Some((h, b)) => (h, b.parse().unwrap_or(24)),
                None => (prefix, 24),
            };
            let Some(mac) = parse_hex(hex) else { continue };
            maps.entry(bits).or_default().insert(mac >> (48 - bits), vendor.trim().to_string());
        }
        let mut by_len: Vec<_> = maps.into_iter().collect();
        by_len.sort_by_key(|e| std::cmp::Reverse(e.0));
        Table { by_len }
    })
}

fn parse_hex(s: &str) -> Option<u64> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() < 6 {
        return None;
    }
    let v = u64::from_str_radix(&hex, 16).ok()?;
    Some(v << (4 * (12 - hex.len().min(12))))
}

/// "aa-bb-cc-dd-ee-ff" / "aabb.ccdd.eeff" → "AA:BB:CC:DD:EE:FF".
pub fn normalize_mac(mac: &str) -> Option<String> {
    let hex: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_uppercase();
    if hex.len() != 12 || hex == "000000000000" || hex == "FFFFFFFFFFFF" {
        return None;
    }
    Some(hex.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(":"))
}

/// Fabricante do MAC, se conhecido. MACs aleatórios (privacidade) não têm fabricante.
pub fn vendor(mac: &str) -> Option<String> {
    let mac = parse_hex(&normalize_mac(mac)?)?;
    if (mac >> 40) & 0x02 != 0 {
        return Some(tr!("MAC aleatório (privacidade)", "Random MAC (privacy)", "随机 MAC（隐私）").into());
    }
    table().by_len.iter().find_map(|(bits, m)| m.get(&(mac >> (48 - bits))).cloned())
}

/// O fabricante é de telefonia IP / PABX?
pub fn is_voip_vendor(vendor: &str) -> bool {
    let v = vendor.to_lowercase();
    VOIP_KEYWORDS.iter().any(|k| v.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_yeastar_and_flags_voip() {
        let v = vendor("f4-b5-49-12-34-56").unwrap();
        assert!(v.contains("Yeastar"), "{v}");
        assert!(is_voip_vendor(&v));
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize_mac("aabb.ccdd.eeff").as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(normalize_mac("00:00:00:00:00:00"), None);
    }

    #[test]
    fn random_mac_is_reported() {
        assert_eq!(vendor("02:11:22:33:44:55").as_deref(), Some("MAC aleatório (privacidade)"));
    }
}
