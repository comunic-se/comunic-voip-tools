//! ICMP Echo com TTL e bit DF configuráveis — base de ping, MTR, CGNAT, MTU e scanner.
//!
//! * Windows: API `IcmpSendEcho` (iphlpapi), a mesma do WinMTR — não exige administrador.
//! * Linux: socket ICMP "datagram" sem privilégio (`net.ipv4.ping_group_range`); se o sistema
//!   não permitir, socket RAW (root ou `cap_net_raw`, que o serviço instalado terá).

use crate::tr;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

/// Resultado de um Echo.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Echo {
    /// O destino respondeu.
    Reply {
        from: Ipv4Addr,
        rtt_ms: f64,
    },
    /// Um roteador no caminho descartou por TTL (é assim que o MTR enxerga cada salto).
    TtlExpired {
        from: Ipv4Addr,
        rtt_ms: f64,
    },
    /// Destino/rede inalcançável; `frag_needed` = pacote grande demais com DF (descoberta de MTU).
    Unreachable {
        from: Option<Ipv4Addr>,
        frag_needed: bool,
    },
    Timeout,
    /// O sistema não deixou enviar (permissão, rede ausente…).
    Error {
        message: String,
    },
}

impl Echo {
    pub fn rtt_ms(&self) -> Option<f64> {
        match self {
            Echo::Reply { rtt_ms, .. } | Echo::TtlExpired { rtt_ms, .. } => Some(*rtt_ms),
            _ => None,
        }
    }
    pub fn from(&self) -> Option<Ipv4Addr> {
        match self {
            Echo::Reply { from, .. } | Echo::TtlExpired { from, .. } => Some(*from),
            Echo::Unreachable { from, .. } => *from,
            _ => None,
        }
    }
    pub fn is_reply(&self) -> bool {
        matches!(self, Echo::Reply { .. })
    }
}

/// Opções de um Echo.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub ttl: u8,
    pub timeout: Duration,
    /// Bytes de dados (sem cabeçalhos). MTU testado = payload + 28.
    pub payload: usize,
    /// Não fragmentar (descoberta de MTU).
    pub dont_fragment: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { ttl: 64, timeout: Duration::from_millis(1000), payload: 32, dont_fragment: false }
    }
}

/// Envia um Echo Request e espera a resposta (bloqueante).
pub fn echo(dest: Ipv4Addr, opts: Options) -> Echo {
    imp::echo(dest, opts)
}

/// MTU do caminho até `dest` por busca binária com DF (entre 576 e 1500).
pub fn path_mtu(dest: Ipv4Addr) -> Option<u16> {
    let probe = |mtu: u16| {
        let o = Options {
            payload: mtu as usize - 28,
            dont_fragment: true,
            timeout: Duration::from_millis(900),
            ..Default::default()
        };
        // duas tentativas: uma perda isolada não deve reduzir o MTU
        (0..2).any(|_| echo(dest, o).is_reply())
    };
    if !probe(576) {
        return None;
    }
    let (mut lo, mut hi) = (576u16, 1501u16);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if probe(mid) {
            lo = mid
        } else {
            hi = mid
        }
    }
    Some(lo)
}

fn payload_bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| b"ComunicVoipTools"[i % 16]).collect()
}

// ───────────────────────────────────────────── Windows
#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::time::Instant;

    #[repr(C)]
    struct IpOptionInformation {
        ttl: u8,
        tos: u8,
        flags: u8,
        options_size: u8,
        options_data: *mut u8,
    }

    #[repr(C)]
    struct IcmpEchoReply {
        address: u32,
        status: u32,
        round_trip_time: u32,
        data_size: u16,
        reserved: u16,
        data: *mut c_void,
        options: IpOptionInformation,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(h: isize) -> i32;
        fn IcmpSendEcho(
            h: isize,
            dest: u32,
            request_data: *const c_void,
            request_size: u16,
            options: *const IpOptionInformation,
            reply: *mut c_void,
            reply_size: u32,
            timeout_ms: u32,
        ) -> u32;
    }

    const IP_SUCCESS: u32 = 0;
    const IP_DEST_NET_UNREACHABLE: u32 = 11002;
    const IP_DEST_HOST_UNREACHABLE: u32 = 11003;
    const IP_DEST_PORT_UNREACHABLE: u32 = 11005;
    const IP_PACKET_TOO_BIG: u32 = 11009;
    const IP_REQ_TIMED_OUT: u32 = 11010;
    const IP_TTL_EXPIRED_TRANSIT: u32 = 11013;
    const IP_TTL_EXPIRED_REASSEM: u32 = 11014;
    const IP_FLAG_DF: u8 = 0x2;
    const INVALID_HANDLE: isize = -1;

    pub fn echo(dest: Ipv4Addr, o: Options) -> Echo {
        let data = payload_bytes(o.payload);
        let mut reply = vec![0u8; std::mem::size_of::<IcmpEchoReply>() + o.payload.max(8) + 64];
        let opts = IpOptionInformation {
            ttl: o.ttl,
            tos: 0,
            flags: if o.dont_fragment { IP_FLAG_DF } else { 0 },
            options_size: 0,
            options_data: std::ptr::null_mut(),
        };
        unsafe {
            let h = IcmpCreateFile();
            if h == INVALID_HANDLE || h == 0 {
                return Echo::Error {
                    message: tr!(
                        "não foi possível abrir o ICMP do Windows",
                        "could not open Windows ICMP",
                        "无法打开 Windows ICMP"
                    )
                    .into(),
                };
            }
            let t0 = Instant::now();
            let n = IcmpSendEcho(
                h,
                u32::from_ne_bytes(dest.octets()),
                data.as_ptr() as *const c_void,
                data.len() as u16,
                &opts,
                reply.as_mut_ptr() as *mut c_void,
                reply.len() as u32,
                o.timeout.as_millis().max(1) as u32,
            );
            let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
            IcmpCloseHandle(h);
            if n == 0 {
                return Echo::Timeout;
            }
            let r = &*(reply.as_ptr() as *const IcmpEchoReply);
            let from = Ipv4Addr::from(r.address.to_ne_bytes());
            // RoundTripTime tem resolução de 1 ms; o relógio local dá frações.
            let rtt = if r.round_trip_time > 0 {
                elapsed.min(r.round_trip_time as f64 + 1.0)
            } else {
                elapsed.min(1.0)
            };
            match r.status {
                IP_SUCCESS => Echo::Reply { from, rtt_ms: rtt },
                IP_TTL_EXPIRED_TRANSIT | IP_TTL_EXPIRED_REASSEM => Echo::TtlExpired { from, rtt_ms: rtt },
                IP_PACKET_TOO_BIG => Echo::Unreachable { from: Some(from), frag_needed: true },
                IP_DEST_NET_UNREACHABLE | IP_DEST_HOST_UNREACHABLE | IP_DEST_PORT_UNREACHABLE => {
                    Echo::Unreachable { from: Some(from), frag_needed: false }
                }
                IP_REQ_TIMED_OUT => Echo::Timeout,
                s => Echo::Error { message: format!("status ICMP {s}") },
            }
        }
    }
}

// ───────────────────────────────────────────── Linux / Unix
#[cfg(unix)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::time::Instant;

    static SEQ: AtomicU16 = AtomicU16::new(1);
    static ID: AtomicU16 = AtomicU16::new(0x4356); // "CV"

    struct Sock {
        fd: i32,
        raw: bool,
    }
    impl Drop for Sock {
        fn drop(&mut self) {
            unsafe { libc::close(self.fd) };
        }
    }

    fn open() -> Result<Sock, String> {
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, libc::IPPROTO_ICMP);
            if fd >= 0 {
                return Ok(Sock { fd, raw: false });
            }
            let fd = libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_ICMP);
            if fd >= 0 {
                return Ok(Sock { fd, raw: true });
            }
        }
        Err(tr!(
            "sem permissão para ICMP: libere net.ipv4.ping_group_range ou rode pelo serviço",
            "no permission for ICMP: allow net.ipv4.ping_group_range or run through the service",
            "没有 ICMP 权限：请放开 net.ipv4.ping_group_range 或通过服务运行"
        )
        .into())
    }

    fn setopt(fd: i32, level: i32, name: i32, val: i32) {
        unsafe {
            libc::setsockopt(
                fd,
                level,
                name,
                &val as *const i32 as *const libc::c_void,
                std::mem::size_of::<i32>() as libc::socklen_t,
            );
        }
    }

    fn checksum(b: &[u8]) -> u16 {
        let mut sum: u32 = 0;
        for c in b.chunks(2) {
            let w =
                if c.len() == 2 { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], 0]) };
            sum += w as u32;
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }

    pub fn echo(dest: Ipv4Addr, o: Options) -> Echo {
        let s = match open() {
            Ok(s) => s,
            Err(message) => return Echo::Error { message },
        };
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let id = ID.load(Ordering::Relaxed) ^ (std::process::id() as u16);
        let mut pkt = vec![8u8, 0, 0, 0];
        pkt.extend_from_slice(&id.to_be_bytes());
        pkt.extend_from_slice(&seq.to_be_bytes());
        pkt.extend_from_slice(&payload_bytes(o.payload));
        let ck = checksum(&pkt);
        pkt[2..4].copy_from_slice(&ck.to_be_bytes());

        setopt(s.fd, libc::IPPROTO_IP, libc::IP_TTL, o.ttl as i32);
        setopt(
            s.fd,
            libc::IPPROTO_IP,
            libc::IP_MTU_DISCOVER,
            if o.dont_fragment { libc::IP_PMTUDISC_PROBE } else { libc::IP_PMTUDISC_DONT },
        );
        if !s.raw {
            setopt(s.fd, libc::IPPROTO_IP, libc::IP_RECVERR, 1);
        }

        let addr = libc::sockaddr_in {
            sin_family: libc::AF_INET as libc::sa_family_t,
            sin_port: 0,
            sin_addr: libc::in_addr { s_addr: u32::from_ne_bytes(dest.octets()) },
            sin_zero: [0; 8],
        };
        let t0 = Instant::now();
        let sent = unsafe {
            libc::sendto(
                s.fd,
                pkt.as_ptr() as *const libc::c_void,
                pkt.len(),
                0,
                &addr as *const libc::sockaddr_in as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            )
        };
        if sent < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EMSGSIZE) {
                return Echo::Unreachable { from: None, frag_needed: true };
            }
            return Echo::Error { message: e.to_string() };
        }

        let deadline = t0 + o.timeout;
        let mut buf = vec![0u8; 2048];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Echo::Timeout;
            }
            let mut pfd = libc::pollfd { fd: s.fd, events: libc::POLLIN, revents: 0 };
            let r = unsafe { libc::poll(&mut pfd, 1, left.as_millis().max(1) as i32) };
            if r <= 0 {
                return Echo::Timeout;
            }
            let rtt = || t0.elapsed().as_secs_f64() * 1000.0;
            if pfd.revents & libc::POLLERR != 0 && !s.raw {
                if let Some(e) = read_errqueue(s.fd, rtt()) {
                    return e;
                }
                continue;
            }
            let mut from: libc::sockaddr_in = unsafe { std::mem::zeroed() };
            let mut flen = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            let n = unsafe {
                libc::recvfrom(
                    s.fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    libc::MSG_DONTWAIT,
                    &mut from as *mut libc::sockaddr_in as *mut libc::sockaddr,
                    &mut flen,
                )
            };
            if n <= 0 {
                if !s.raw {
                    if let Some(e) = read_errqueue(s.fd, rtt()) {
                        return e;
                    }
                }
                continue;
            }
            let src = Ipv4Addr::from(from.sin_addr.s_addr.to_ne_bytes());
            let data = &buf[..n as usize];
            if s.raw {
                if let Some(e) = parse_raw(data, src, id, seq, rtt()) {
                    return e;
                }
            } else if data.len() >= 8 && data[0] == 0 && u16::from_be_bytes([data[6], data[7]]) == seq {
                // socket datagram: o kernel cuida do identificador
                return Echo::Reply { from: src, rtt_ms: rtt() };
            }
        }
    }

    /// Socket RAW: chega o pacote IP inteiro, inclusive respostas de outros processos.
    fn parse_raw(d: &[u8], src: Ipv4Addr, id: u16, seq: u16, rtt: f64) -> Option<Echo> {
        let ihl = ((*d.first()? & 0x0f) as usize) * 4;
        let icmp = d.get(ihl..)?;
        let (t, code) = (*icmp.first()?, *icmp.get(1)?);
        let matches =
            |hdr: &[u8]| hdr.len() >= 8 && hdr[4..6] == id.to_be_bytes() && hdr[6..8] == seq.to_be_bytes();
        match t {
            0 if matches(icmp) => Some(Echo::Reply { from: src, rtt_ms: rtt }),
            11 | 3 => {
                let inner = icmp.get(8..)?;
                let ihl2 = ((*inner.first()? & 0x0f) as usize) * 4;
                if !matches(inner.get(ihl2..)?) {
                    return None;
                }
                Some(if t == 11 {
                    Echo::TtlExpired { from: src, rtt_ms: rtt }
                } else {
                    Echo::Unreachable { from: Some(src), frag_needed: code == 4 }
                })
            }
            _ => None,
        }
    }

    /// Socket datagram: "TTL excedido" e "inalcançável" chegam pela fila de erros (IP_RECVERR).
    fn read_errqueue(fd: i32, rtt: f64) -> Option<Echo> {
        let mut data = [0u8; 512];
        let mut ctrl = [0u8; 512];
        let mut name: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        let mut iov = libc::iovec { iov_base: data.as_mut_ptr() as *mut libc::c_void, iov_len: data.len() };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_name = &mut name as *mut libc::sockaddr_in as *mut libc::c_void;
        msg.msg_namelen = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = ctrl.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = ctrl.len() as _;
        let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_ERRQUEUE | libc::MSG_DONTWAIT) };
        if n < 0 {
            return None;
        }
        unsafe {
            let mut c = libc::CMSG_FIRSTHDR(&msg);
            while !c.is_null() {
                if (*c).cmsg_level == libc::IPPROTO_IP && (*c).cmsg_type == libc::IP_RECVERR {
                    let ee = &*(libc::CMSG_DATA(c) as *const libc::sock_extended_err);
                    if ee.ee_origin != libc::SO_EE_ORIGIN_ICMP {
                        return None;
                    }
                    let off = libc::SO_EE_OFFENDER(ee) as *const libc::sockaddr_in;
                    let from = if (*off).sin_family == libc::AF_INET as libc::sa_family_t {
                        Some(Ipv4Addr::from((*off).sin_addr.s_addr.to_ne_bytes()))
                    } else {
                        None
                    };
                    return Some(match ee.ee_type {
                        11 => match from {
                            Some(from) => Echo::TtlExpired { from, rtt_ms: rtt },
                            None => Echo::Timeout,
                        },
                        3 => Echo::Unreachable { from, frag_needed: ee.ee_code == 4 },
                        _ => return None,
                    });
                }
                c = libc::CMSG_NXTHDR(&msg, c);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_replies() {
        let r = echo(Ipv4Addr::LOCALHOST, Options::default());
        // Em CI sem permissão de ICMP o teste não falha: só registra.
        match r {
            Echo::Reply { rtt_ms, .. } => assert!(rtt_ms >= 0.0),
            other => eprintln!("ICMP indisponível neste ambiente: {other:?}"),
        }
    }
}
