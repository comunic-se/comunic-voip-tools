use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Faixa 100.64.0.0/10 (RFC 6598), reservada para CGNAT.
pub fn is_cgnat(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// IPv4 privado (RFC 1918).
pub fn is_private(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

/// IP local que o sistema usaria para chegar a `dest` (nenhum pacote é enviado).
pub fn local_ip_for(dest: IpAddr) -> Option<IpAddr> {
    let bind: SocketAddr = if dest.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().ok()?;
    let s = UdpSocket::bind(bind).ok()?;
    s.connect(SocketAddr::new(dest, 9)).ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

/// Resolve um nome (ou IP em texto) para o primeiro IPv4.
pub fn resolve_v4(host: &str) -> Option<Ipv4Addr> {
    if let Ok(ip) = host.trim().parse::<Ipv4Addr>() {
        return Some(ip);
    }
    dns_lookup::lookup_host(host.trim()).ok()?.into_iter().find_map(|ip| match ip {
        IpAddr::V4(v4) => Some(v4),
        _ => None,
    })
}

/// Roda um comando do sistema com tempo limite e devolve a saída (vazia em caso de erro).
pub fn run(cmd: &str, args: &[&str], timeout: Duration) -> String {
    let mut c = Command::new(cmd);
    c.args(args).stdout(Stdio::piped()).stderr(Stdio::null()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sem piscar janela de console
    }
    let Ok(mut child) = c.spawn() else { return String::new() };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                break;
            }
        }
    }
    child.wait_with_output().map(|o| decode(&o.stdout)).unwrap_or_default()
}

/// Saída de comandos do Windows pode vir em CP850; UTF-8 é tentado primeiro.
fn decode(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| cp850(c)).collect(),
    }
}

fn cp850(c: u8) -> char {
    const HI: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
    if c < 128 {
        c as char
    } else {
        HI.chars().nth((c - 128) as usize).unwrap_or('?')
    }
}

/// Número no formato brasileiro (vírgula decimal).
pub fn br(x: f64, digits: usize) -> String {
    format!("{x:.digits$}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgnat_range() {
        assert!(is_cgnat("100.64.0.1".parse().unwrap()));
        assert!(is_cgnat("100.127.255.254".parse().unwrap()));
        assert!(!is_cgnat("100.128.0.1".parse().unwrap()));
        assert!(!is_cgnat("10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn brazilian_numbers() {
        assert_eq!(br(3.94, 1), "3,9");
    }
}
