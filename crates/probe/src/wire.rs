//! Protocolo entre o app e o Servidor Comunic (UDP, binário, big-endian).
//!
//! Toda mensagem de controle começa com [`MAGIC`] e o tipo. O primeiro byte de `MAGIC` (`'C'`, 0x43)
//! nunca é o de um pacote RTP versão 2 (0x80–0xBF), então controle e eco RTP dividem as mesmas portas.
//!
//! Regras contra reflexão/amplificação (o servidor fica exposto na internet):
//! * todo pedido de controle tem no mínimo [`MIN_REQUEST`] bytes e nenhuma resposta passa disso;
//! * eco RTP, agendamento de NAT e estatísticas exigem o *cookie* de [`Msg::Cookie`], que só chega
//!   ao endereço que pediu — um IP forjado nunca recebe o cookie;
//! * o eco devolve exatamente o tamanho recebido.
//!
//! Fluxo típico:
//! 1. `Hello` → `Cookie` (cookie + IP:porta público visto pelo servidor + portas do servidor);
//! 2. RTP com o cookie nos 16 primeiros bytes do payload → mesmo pacote de volta, com
//!    [`EchoTrailer`] no lugar do cookie (contagem, hora de chegada e TOS/DSCP visto);
//! 3. `StatsReq` → `Stats` (perda, jitter, ordem e DSCP no sentido computador → servidor);
//! 4. `NatSchedule` → `NatAck` agora e `NatBack` depois de N s de silêncio (expiração do NAT).

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

pub const MAGIC: &[u8; 4] = b"CVT1";
/// Tamanho mínimo de qualquer pedido de controle (o cliente completa com zeros).
pub const MIN_REQUEST: usize = 64;
pub const COOKIE_LEN: usize = 16;
/// Marca do trecho que o servidor escreve no lugar do cookie no eco.
pub const ECHO_MAGIC: &[u8; 4] = b"CVTE";
/// Payload RTP mínimo aceito para eco (cookie + espaço livre).
pub const MIN_RTP_PAYLOAD: usize = 32;
/// Maior espera aceita no teste de expiração do NAT.
pub const MAX_NAT_DELAY_S: u16 = 900;

/// Portas padrão do servidor.
pub const DEFAULT_SIP_PORT: u16 = 5060;
pub const DEFAULT_CONTROL_PORT: u16 = 7000;
pub const DEFAULT_ALT_PORT: u16 = 7001;
pub const DEFAULT_RTP_PORT: u16 = 16384;

/// DSCP EF (voz) — 46, ou TOS 0xB8.
pub const DSCP_EF: u8 = 46;

pub type Cookie = [u8; COOKIE_LEN];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ErrorCode {
    /// Cookie inválido ou vencido: peça outro com `Hello`.
    BadCookie = 1,
    /// Limite de uso atingido (pedidos demais deste IP).
    Busy = 2,
    /// Pedido fora das regras (ex.: espera maior que a permitida).
    Invalid = 3,
}

impl ErrorCode {
    fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::BadCookie,
            2 => Self::Busy,
            3 => Self::Invalid,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BadCookie => "cookie inválido ou vencido",
            Self::Busy => "servidor ocupado ou limite deste IP atingido",
            Self::Invalid => "pedido inválido",
        }
    }
}

/// Estatísticas do sentido computador → servidor, medidas pelo servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    pub ssrc: u32,
    /// Pacotes recebidos (sem contar duplicados).
    pub received: u32,
    /// Pacotes esperados pela numeração (maior − menor + 1).
    pub expected: u32,
    pub duplicates: u32,
    /// Chegaram fora de ordem.
    pub reordered: u32,
    /// Jitter RFC 3550, em microssegundos (relógio RTP de 8 kHz).
    pub jitter_us: u32,
    /// TOS do último pacote (DSCP = TOS >> 2). 255 = desconhecido.
    pub last_tos: u8,
    /// Pacotes que chegaram com DSCP EF (46).
    pub ef_packets: u32,
    /// Pacotes que chegaram com outra marcação (inclui 0).
    pub other_packets: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    Hello,
    Cookie {
        cookie: Cookie,
        /// IP:porta de origem como o servidor viu (o endereço público, depois do NAT).
        seen: SocketAddrV4,
        server_time_us: u64,
        control_port: u16,
        alt_port: u16,
        rtp_port: u16,
    },
    NatSchedule {
        cookie: Cookie,
        id: u32,
        delay_s: u16,
        /// Responder pela porta alternativa (testa a filtragem do NAT).
        from_alt: bool,
    },
    NatAck {
        id: u32,
        seen: SocketAddrV4,
    },
    NatBack {
        id: u32,
        waited_s: u16,
        via_alt: bool,
    },
    StatsReq {
        cookie: Cookie,
        ssrc: u32,
    },
    Stats(Stats),
    Error(ErrorCode),
}

mod t {
    pub const HELLO: u8 = 0x01;
    pub const COOKIE: u8 = 0x02;
    pub const NAT_SCHEDULE: u8 = 0x03;
    pub const NAT_ACK: u8 = 0x04;
    pub const NAT_BACK: u8 = 0x05;
    pub const STATS_REQ: u8 = 0x06;
    pub const STATS: u8 = 0x07;
    pub const ERROR: u8 = 0x7f;
}

struct W(Vec<u8>);

impl W {
    fn new(kind: u8) -> Self {
        let mut v = Vec::with_capacity(MIN_REQUEST);
        v.extend_from_slice(MAGIC);
        v.push(kind);
        Self(v)
    }
    fn u8(mut self, x: u8) -> Self {
        self.0.push(x);
        self
    }
    fn u16(mut self, x: u16) -> Self {
        self.0.extend_from_slice(&x.to_be_bytes());
        self
    }
    fn u32(mut self, x: u32) -> Self {
        self.0.extend_from_slice(&x.to_be_bytes());
        self
    }
    fn u64(mut self, x: u64) -> Self {
        self.0.extend_from_slice(&x.to_be_bytes());
        self
    }
    fn bytes(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(b);
        self
    }
    fn addr(self, a: SocketAddrV4) -> Self {
        self.bytes(&a.ip().octets()).u16(a.port())
    }
    /// Pedidos são completados até [`MIN_REQUEST`].
    fn padded(mut self) -> Vec<u8> {
        if self.0.len() < MIN_REQUEST {
            self.0.resize(MIN_REQUEST, 0);
        }
        self.0
    }
}

struct R<'a>(&'a [u8]);

impl R<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        if self.0.len() < N {
            return None;
        }
        let (a, b) = self.0.split_at(N);
        self.0 = b;
        a.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_be_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_be_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_be_bytes)
    }
    fn addr(&mut self) -> Option<SocketAddrV4> {
        let ip: [u8; 4] = self.take()?;
        Some(SocketAddrV4::new(Ipv4Addr::from(ip), self.u16()?))
    }
}

/// É uma mensagem de controle (e não RTP)?
pub fn is_control(buf: &[u8]) -> bool {
    buf.len() >= 5 && &buf[..4] == MAGIC
}

/// Mensagens que o cliente manda (o servidor só aceita estas, e só com [`MIN_REQUEST`] bytes).
pub fn is_request(m: &Msg) -> bool {
    matches!(m, Msg::Hello | Msg::NatSchedule { .. } | Msg::StatsReq { .. })
}

impl Msg {
    pub fn encode(&self) -> Vec<u8> {
        match *self {
            Msg::Hello => W::new(t::HELLO).padded(),
            Msg::Cookie { cookie, seen, server_time_us, control_port, alt_port, rtp_port } => {
                W::new(t::COOKIE)
                    .bytes(&cookie)
                    .addr(seen)
                    .u64(server_time_us)
                    .u16(control_port)
                    .u16(alt_port)
                    .u16(rtp_port)
                    .0
            }
            Msg::NatSchedule { cookie, id, delay_s, from_alt } => {
                W::new(t::NAT_SCHEDULE).bytes(&cookie).u32(id).u16(delay_s).u8(from_alt as u8).padded()
            }
            Msg::NatAck { id, seen } => W::new(t::NAT_ACK).u32(id).addr(seen).0,
            Msg::NatBack { id, waited_s, via_alt } => {
                W::new(t::NAT_BACK).u32(id).u16(waited_s).u8(via_alt as u8).0
            }
            Msg::StatsReq { cookie, ssrc } => W::new(t::STATS_REQ).bytes(&cookie).u32(ssrc).padded(),
            Msg::Stats(s) => {
                W::new(t::STATS)
                    .u32(s.ssrc)
                    .u32(s.received)
                    .u32(s.expected)
                    .u32(s.duplicates)
                    .u32(s.reordered)
                    .u32(s.jitter_us)
                    .u8(s.last_tos)
                    .u32(s.ef_packets)
                    .u32(s.other_packets)
                    .0
            }
            Msg::Error(code) => W::new(t::ERROR).u8(code as u8).0,
        }
    }

    pub fn decode(buf: &[u8]) -> Option<Msg> {
        if !is_control(buf) {
            return None;
        }
        let kind = buf[4];
        let mut r = R(&buf[5..]);
        Some(match kind {
            t::HELLO => Msg::Hello,
            t::COOKIE => Msg::Cookie {
                cookie: r.take()?,
                seen: r.addr()?,
                server_time_us: r.u64()?,
                control_port: r.u16()?,
                alt_port: r.u16()?,
                rtp_port: r.u16()?,
            },
            t::NAT_SCHEDULE => Msg::NatSchedule {
                cookie: r.take()?,
                id: r.u32()?,
                delay_s: r.u16()?,
                from_alt: r.u8()? != 0,
            },
            t::NAT_ACK => Msg::NatAck { id: r.u32()?, seen: r.addr()? },
            t::NAT_BACK => Msg::NatBack { id: r.u32()?, waited_s: r.u16()?, via_alt: r.u8()? != 0 },
            t::STATS_REQ => Msg::StatsReq { cookie: r.take()?, ssrc: r.u32()? },
            t::STATS => Msg::Stats(Stats {
                ssrc: r.u32()?,
                received: r.u32()?,
                expected: r.u32()?,
                duplicates: r.u32()?,
                reordered: r.u32()?,
                jitter_us: r.u32()?,
                last_tos: r.u8()?,
                ef_packets: r.u32()?,
                other_packets: r.u32()?,
            }),
            t::ERROR => Msg::Error(ErrorCode::from_u8(r.u8()?)?),
            _ => return None,
        })
    }
}

/// Cabeçalho RTP mínimo usado no teste (sem CSRC nem extensão).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpHeader {
    pub marker: bool,
    pub payload_type: u8,
    pub seq: u16,
    pub timestamp: u32,
    pub ssrc: u32,
}

pub const RTP_HEADER_LEN: usize = 12;

impl RtpHeader {
    pub fn write(&self, out: &mut [u8]) {
        out[0] = 0x80;
        out[1] = (self.marker as u8) << 7 | (self.payload_type & 0x7f);
        out[2..4].copy_from_slice(&self.seq.to_be_bytes());
        out[4..8].copy_from_slice(&self.timestamp.to_be_bytes());
        out[8..12].copy_from_slice(&self.ssrc.to_be_bytes());
    }

    /// Lê um RTP v2 sem CSRC nem extensão (o formato que o teste usa).
    pub fn parse(buf: &[u8]) -> Option<Self> {
        if buf.len() < RTP_HEADER_LEN || buf[0] != 0x80 {
            return None;
        }
        Some(Self {
            marker: buf[1] & 0x80 != 0,
            payload_type: buf[1] & 0x7f,
            seq: u16::from_be_bytes([buf[2], buf[3]]),
            timestamp: u32::from_be_bytes(buf[4..8].try_into().ok()?),
            ssrc: u32::from_be_bytes(buf[8..12].try_into().ok()?),
        })
    }
}

/// O que o servidor escreve no lugar do cookie em cada eco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EchoTrailer {
    /// Pacotes desta sessão recebidos pelo servidor até este (inclusive).
    pub received: u32,
    /// Hora de chegada no servidor (µs desde 1970, relógio do servidor).
    pub rx_time_us: u64,
}

impl EchoTrailer {
    pub fn write(&self, slot: &mut [u8]) {
        slot[..4].copy_from_slice(ECHO_MAGIC);
        slot[4..8].copy_from_slice(&self.received.to_be_bytes());
        slot[8..16].copy_from_slice(&self.rx_time_us.to_be_bytes());
    }

    pub fn read(slot: &[u8]) -> Option<Self> {
        if slot.len() < COOKIE_LEN || &slot[..4] != ECHO_MAGIC {
            return None;
        }
        Some(Self {
            received: u32::from_be_bytes(slot[4..8].try_into().ok()?),
            rx_time_us: u64::from_be_bytes(slot[8..16].try_into().ok()?),
        })
    }
}

/// Converte para IPv4 (o servidor e o teste são só IPv4 por enquanto).
pub fn v4(a: SocketAddr) -> Option<SocketAddrV4> {
    match a {
        SocketAddr::V4(a) => Some(a),
        SocketAddr::V6(a) => a.ip().to_ipv4_mapped().map(|ip| SocketAddrV4::new(ip, a.port())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Msg> {
        let seen = SocketAddrV4::new(Ipv4Addr::new(177, 10, 20, 30), 51234);
        vec![
            Msg::Hello,
            Msg::Cookie {
                cookie: [7; 16],
                seen,
                server_time_us: 1_700_000_000_000_000,
                control_port: 7000,
                alt_port: 7001,
                rtp_port: 16384,
            },
            Msg::NatSchedule { cookie: [1; 16], id: 9, delay_s: 120, from_alt: true },
            Msg::NatAck { id: 9, seen },
            Msg::NatBack { id: 9, waited_s: 120, via_alt: false },
            Msg::StatsReq { cookie: [2; 16], ssrc: 0xdead_beef },
            Msg::Stats(Stats {
                ssrc: 1,
                received: 2,
                expected: 3,
                duplicates: 4,
                reordered: 5,
                jitter_us: 6,
                last_tos: 0xb8,
                ef_packets: 7,
                other_packets: 8,
            }),
            Msg::Error(ErrorCode::BadCookie),
        ]
    }

    #[test]
    fn roundtrip() {
        for m in all() {
            assert_eq!(Msg::decode(&m.encode()), Some(m.clone()), "{m:?}");
        }
    }

    #[test]
    fn requests_are_padded_and_replies_never_bigger() {
        for m in all() {
            let n = m.encode().len();
            if is_request(&m) {
                assert_eq!(n, MIN_REQUEST, "{m:?}");
            } else {
                assert!(n <= MIN_REQUEST, "{m:?} tem {n} bytes");
            }
        }
    }

    #[test]
    fn control_never_looks_like_rtp() {
        let b = Msg::Hello.encode();
        assert!(RtpHeader::parse(&b).is_none());
        let mut rtp = [0u8; 44];
        RtpHeader { marker: false, payload_type: 0, seq: 1, timestamp: 160, ssrc: 5 }.write(&mut rtp);
        assert!(!is_control(&rtp));
        assert_eq!(RtpHeader::parse(&rtp).unwrap().seq, 1);
    }

    #[test]
    fn garbage_is_ignored() {
        assert!(Msg::decode(b"CVT1").is_none());
        assert!(Msg::decode(b"CVT1\x02short").is_none());
        assert!(Msg::decode(b"CVT1\x55aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_none());
        assert!(Msg::decode(b"INVITE sip:x SIP/2.0").is_none());
    }

    #[test]
    fn trailer_roundtrip() {
        let mut slot = [0u8; 16];
        let t = EchoTrailer { received: 42, rx_time_us: 123_456 };
        t.write(&mut slot);
        assert_eq!(EchoTrailer::read(&slot), Some(t));
    }
}
