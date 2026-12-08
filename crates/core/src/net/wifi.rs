//! Wi-Fi: redes próximas, ocupação dos canais e o melhor canal para o roteador.
//!
//! No Windows 11 (24H2+) listar redes exige a Localização do Windows ligada; isso é detectado
//! e explicado ao técnico em vez de mostrar uma lista vazia.

use crate::{tr, trf};
use serde::Serialize;
use std::time::Duration;

use super::adapters::{self, AdapterKind};
use super::util::run;
use crate::verdict::{Finding, Level};

#[derive(Debug, Clone, Serialize)]
pub struct WifiNetwork {
    pub ssid: String,
    pub bssid: Option<String>,
    pub signal_pct: u8,
    pub channel: u16,
    /// "2,4 GHz", "5 GHz" ou "6 GHz".
    pub band: &'static str,
    pub security: Option<String>,
    pub radio: Option<String>,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChannelLoad {
    pub channel: u16,
    pub networks: u32,
    /// Ocupação relativa (soma dos sinais, com sobreposição em 2,4 GHz).
    pub load: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WifiSurvey {
    pub has_adapter: bool,
    pub networks: Vec<WifiNetwork>,
    pub channels_24: Vec<ChannelLoad>,
    pub channels_5: Vec<ChannelLoad>,
    pub best_24: Option<u16>,
    pub best_5: Option<u16>,
    pub findings: Vec<Finding>,
}

fn band(channel: u16, hint: Option<&str>) -> &'static str {
    if hint.is_some_and(|h| h.trim_start().starts_with('6')) {
        return "6 GHz";
    }
    if channel <= 14 {
        "2,4 GHz"
    } else {
        "5 GHz"
    }
}

/// `netsh wlan show networks mode=bssid` (português ou inglês).
fn parse_netsh(out: &str) -> Vec<WifiNetwork> {
    let mut nets = Vec::new();
    let mut ssid = String::new();
    let mut security: Option<String> = None;
    let mut cur: Option<WifiNetwork> = None;
    let mut band_hint: Option<String> = None;
    let push = |cur: &mut Option<WifiNetwork>, hint: &Option<String>, nets: &mut Vec<WifiNetwork>| {
        if let Some(mut n) = cur.take() {
            n.band = band(n.channel, hint.as_deref());
            if n.channel > 0 {
                nets.push(n);
            }
        }
    };
    for line in out.lines() {
        let Some((k, v)) = line.split_once(" : ").or_else(|| line.split_once(": ")) else { continue };
        let (k, v) = (k.trim().to_lowercase(), v.trim().to_string());
        if k.starts_with("ssid ") {
            push(&mut cur, &band_hint, &mut nets);
            ssid = v;
            security = None;
        } else if k.starts_with("autentica") || k == "authentication" {
            security = Some(v);
        } else if k.starts_with("bssid ") {
            push(&mut cur, &band_hint, &mut nets);
            band_hint = None;
            cur = Some(WifiNetwork {
                ssid: if ssid.is_empty() { "(oculta)".into() } else { ssid.clone() },
                bssid: Some(v.to_uppercase()),
                signal_pct: 0,
                channel: 0,
                band: "2,4 GHz",
                security: security.clone(),
                radio: None,
                connected: false,
            });
        } else if let Some(n) = cur.as_mut() {
            match k.as_str() {
                "sinal" | "signal" => n.signal_pct = v.trim_end_matches('%').trim().parse().unwrap_or(0),
                "canal" | "channel" => n.channel = v.parse().unwrap_or(0),
                "banda" | "band" => band_hint = Some(v),
                k if k.starts_with("tipo de r") || k == "radio type" => n.radio = Some(v),
                _ => {}
            }
        }
    }
    push(&mut cur, &band_hint, &mut nets);
    nets
}

/// `nmcli -t -f IN-USE,SSID,BSSID,SIGNAL,CHAN,FREQ,SECURITY dev wifi list`
fn parse_nmcli(out: &str) -> Vec<WifiNetwork> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<String> =
                line.replace("\\:", "\u{1}").split(':').map(|s| s.replace('\u{1}', ":")).collect();
            if f.len() < 7 {
                return None;
            }
            let channel: u16 = f[4].parse().ok()?;
            let freq: u32 = f[5].split_whitespace().next()?.parse().unwrap_or(0);
            Some(WifiNetwork {
                ssid: if f[1].is_empty() { "(oculta)".into() } else { f[1].clone() },
                bssid: Some(f[2].to_uppercase()),
                signal_pct: f[3].parse().unwrap_or(0),
                channel,
                band: if freq >= 5925 { "6 GHz" } else { band(channel, None) },
                security: Some(f[6].clone()).filter(|s| !s.is_empty() && s != "--"),
                radio: None,
                connected: f[0].trim() == "*",
            })
        })
        .collect()
}

fn loads(nets: &[WifiNetwork], channels: &[u16], overlap: bool, band_label: &str) -> Vec<ChannelLoad> {
    channels
        .iter()
        .map(|&ch| {
            let mut load = 0.0;
            let mut count = 0;
            for n in nets.iter().filter(|n| n.band == band_label) {
                let d = (n.channel as i32 - ch as i32).unsigned_abs() as f64;
                let w = if overlap {
                    (1.0 - d / 5.0).max(0.0)
                } else if d == 0.0 {
                    1.0
                } else {
                    0.0
                };
                if w > 0.0 {
                    load += w * n.signal_pct as f64 / 100.0;
                    if d == 0.0 {
                        count += 1;
                    }
                }
            }
            ChannelLoad { channel: ch, networks: count, load: (load * 100.0).round() / 100.0 }
        })
        .collect()
}

pub fn survey() -> WifiSurvey {
    let wifi_adapters: Vec<_> =
        adapters::list().into_iter().filter(|a| a.kind == AdapterKind::Wifi).collect();
    let current = wifi_adapters.iter().find_map(|a| a.wifi.clone().filter(|w| w.ssid.is_some()));
    let mut findings = Vec::new();
    #[cfg(windows)]
    let raw = run("netsh", &["wlan", "show", "networks", "mode=bssid"], Duration::from_secs(8));
    #[cfg(not(windows))]
    let raw = run(
        "nmcli",
        &["-t", "-f", "IN-USE,SSID,BSSID,SIGNAL,CHAN,FREQ,SECURITY", "dev", "wifi", "list"],
        Duration::from_secs(10),
    );
    let mut networks = if cfg!(windows) { parse_netsh(&raw) } else { parse_nmcli(&raw) };
    if let Some(c) = &current {
        let ch: Option<u16> = c.channel.as_deref().and_then(|x| x.trim().parse().ok());
        for n in networks.iter_mut() {
            if Some(&n.ssid) == c.ssid.as_ref() && (ch.is_none() || Some(n.channel) == ch) {
                n.connected = true;
            }
        }
    }
    networks.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal_pct.cmp(&a.signal_pct)));

    let ch24: Vec<u16> = (1..=13).collect();
    let ch5: Vec<u16> = vec![
        36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 149, 153, 157,
        161, 165,
    ];
    let channels_24 = loads(&networks, &ch24, true, "2,4 GHz");
    let channels_5 = loads(&networks, &ch5, false, "5 GHz");
    let pick = |l: &[ChannelLoad], allowed: &[u16]| {
        l.iter()
            .filter(|c| allowed.contains(&c.channel))
            .min_by(|a, b| a.load.total_cmp(&b.load))
            .map(|c| c.channel)
    };
    // Só recomenda canal com redes lidas de verdade; sem leitura, qualquer canal "pareceria" livre.
    let seen = |b: &str| networks.iter().any(|n| n.band == b);
    let best_24 = if seen("2,4 GHz") { pick(&channels_24, &[1, 6, 11]) } else { None };
    // canais sem DFS: o roteador não precisa sair do ar ao detectar radar
    let best_5 = if seen("5 GHz") { pick(&channels_5, &[36, 40, 44, 48, 149, 153, 157, 161]) } else { None };

    if wifi_adapters.is_empty() {
        findings.push(Finding::new(
            Level::NoData,
            tr!("Sem placa Wi-Fi", "No Wi-Fi adapter", "无 Wi-Fi 网卡"),
            tr!(
                "Este computador não tem adaptador sem fio ativo.",
                "This computer has no active wireless adapter.",
                "此电脑没有已启用的无线网卡。"
            ),
        ));
    } else if networks.is_empty() {
        let lower = raw.to_lowercase();
        if lower.contains("locali") || lower.contains("location") {
            findings.push(
                Finding::new(Level::Warning, tr!("O Windows bloqueou a lista de redes Wi-Fi", "Windows blocked the Wi-Fi network list", "Windows 阻止了 Wi-Fi 网络列表"), tr!("No Windows 11, listar redes próximas exige a Localização ligada.", "On Windows 11, listing nearby networks requires Location to be on.", "在 Windows 11 上，列出附近网络需要开启“定位”。"))
                    .with_action(tr!("Ative em Configurações → Privacidade e segurança → Localização, e permita para aplicativos da área de trabalho.", "Turn it on in Settings → Privacy & security → Location, and allow it for desktop apps.", "在 设置 → 隐私和安全性 → 定位 中开启，并允许桌面应用使用。")),
            );
        } else {
            findings.push(Finding::new(
                Level::NoData,
                tr!("Nenhuma rede Wi-Fi encontrada", "No Wi-Fi network found", "未找到 Wi-Fi 网络"),
                tr!(
                    "A placa não listou redes próximas.",
                    "The adapter did not list nearby networks.",
                    "网卡未列出附近的网络。"
                ),
            ));
        }
    }
    if let Some(cur) = networks.iter().find(|n| n.connected) {
        let (list, best) =
            if cur.band == "2,4 GHz" { (&channels_24, best_24) } else { (&channels_5, best_5) };
        let here = list.iter().find(|c| c.channel == cur.channel);
        let best_load = best.and_then(|b| list.iter().find(|c| c.channel == b)).map_or(0.0, |c| c.load);
        if let (Some(h), Some(b)) = (here, best) {
            if h.load > best_load + 0.8 && b != cur.channel {
                findings.push(
                    Finding::new(
                        Level::Warning,
                        trf!("Canal {} congestionado", "Channel {} congested", "信道 {} 拥挤", cur.channel),
                        trf!(
                            "{} rede(s) disputam o canal onde você está ({}).",
                            "{} network(s) compete for the channel you are on ({}).",
                            "有 {} 个网络与你所在的信道（{}）竞争。",
                            h.networks.max(1),
                            cur.band
                        ),
                    )
                    .with_action(trf!(
                        "Mude o roteador para o canal {b}.",
                        "Move the router to channel {b}.",
                        "将路由器切换到信道 {b}。"
                    )),
                );
            }
        }
        if cur.band == "2,4 GHz" && networks.iter().any(|n| n.ssid == cur.ssid && n.band != "2,4 GHz") {
            findings.push(
                Finding::new(
                    Level::Warning,
                    tr!("Conectado em 2,4 GHz", "Connected on 2.4 GHz", "连接在 2.4 GHz"),
                    tr!("A mesma rede existe em 5 GHz, que tem menos interferência e é melhor para voz.", "The same network exists on 5 GHz, which has less interference and is better for voice.", "同一网络也有 5 GHz 频段，干扰更少，更适合语音。"),
                )
                .with_action(tr!("Conecte o telefone/computador na rede de 5 GHz.", "Connect the phone/computer to the 5 GHz network.", "将电话/电脑连接到 5 GHz 网络。")),
            );
        }
        if findings.is_empty() {
            findings.push(Finding::new(
                Level::Ok,
                tr!("Canal Wi-Fi tranquilo", "Quiet Wi-Fi channel", "Wi-Fi 信道空闲"),
                trf!(
                    "Pouca disputa no canal {} ({}).",
                    "Little contention on channel {} ({}).",
                    "信道 {}（{}）竞争很少。",
                    cur.channel,
                    cur.band
                ),
            ));
        }
    }
    WifiSurvey {
        has_adapter: !wifi_adapters.is_empty(),
        networks,
        channels_24,
        channels_5,
        best_24,
        best_5,
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_netsh_ptbr() {
        let out = "\nSSID 1 : Comunic\n    Tipo de rede            : Infraestrutura\n    Autenticação            : WPA2-Personal\n    BSSID 1                 : aa:bb:cc:dd:ee:01\n         Sinal             : 82%\n         Tipo de rádio     : 802.11ax\n         Banda             : 5 GHz\n         Canal             : 36\n    BSSID 2                 : aa:bb:cc:dd:ee:02\n         Sinal             : 60%\n         Banda             : 2,4 GHz\n         Canal             : 6\nSSID 2 : Vizinho\n    Autenticação            : WPA2-Personal\n    BSSID 1                 : 11:22:33:44:55:66\n         Sinal             : 70%\n         Canal             : 6\n";
        let n = parse_netsh(out);
        assert_eq!(n.len(), 3);
        assert_eq!((n[0].channel, n[0].band, n[0].signal_pct), (36, "5 GHz", 82));
        assert_eq!(n[0].bssid.as_deref(), Some("AA:BB:CC:DD:EE:01"));
        assert_eq!((n[1].channel, n[1].band), (6, "2,4 GHz"));
        assert_eq!(n[2].ssid, "Vizinho");
    }

    #[test]
    fn parses_nmcli() {
        let n = parse_nmcli("*:Comunic:AA\\:BB\\:CC\\:DD\\:EE\\:01:82:36:5180 MHz:WPA2\n :Vizinho:11\\:22\\:33\\:44\\:55\\:66:40:6:2437 MHz:WPA2\n");
        assert_eq!(n.len(), 2);
        assert!(n[0].connected);
        assert_eq!(n[0].bssid.as_deref(), Some("AA:BB:CC:DD:EE:01"));
        assert_eq!(n[1].band, "2,4 GHz");
    }

    #[test]
    fn picks_free_channel() {
        let net = |ch, s| WifiNetwork {
            ssid: "x".into(),
            bssid: None,
            signal_pct: s,
            channel: ch,
            band: "2,4 GHz",
            security: None,
            radio: None,
            connected: false,
        };
        let nets = vec![net(1, 90), net(2, 80), net(6, 70)];
        let l = loads(&nets, &(1..=13).collect::<Vec<_>>(), true, "2,4 GHz");
        let best = l
            .iter()
            .filter(|c| [1, 6, 11].contains(&c.channel))
            .min_by(|a, b| a.load.total_cmp(&b.load))
            .unwrap();
        assert_eq!(best.channel, 11);
    }
}
