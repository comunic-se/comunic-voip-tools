//! SDP (RFC 4566/3264): oferta, leitura da resposta e negociação de codec, DTMF, direção
//! (espera) e chave SRTP (SDES, RFC 4568).

use std::net::IpAddr;

use crate::codec::CodecId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    SendRecv,
    SendOnly,
    RecvOnly,
    Inactive,
}

impl Direction {
    pub fn attr(self) -> &'static str {
        match self {
            Direction::SendRecv => "sendrecv",
            Direction::SendOnly => "sendonly",
            Direction::RecvOnly => "recvonly",
            Direction::Inactive => "inactive",
        }
    }
    /// A direção que respondemos para a direção oferecida (o nosso lado), limitada pelo que queremos.
    pub fn answer(offer: Direction, ours: Direction) -> Direction {
        let (o_send, o_recv) = offer.flags();
        let (w_send, w_recv) = ours.flags();
        Direction::from_flags(o_recv && w_send, o_send && w_recv)
    }
    fn flags(self) -> (bool, bool) {
        match self {
            Direction::SendRecv => (true, true),
            Direction::SendOnly => (true, false),
            Direction::RecvOnly => (false, true),
            Direction::Inactive => (false, false),
        }
    }
    fn from_flags(send: bool, recv: bool) -> Direction {
        match (send, recv) {
            (true, true) => Direction::SendRecv,
            (true, false) => Direction::SendOnly,
            (false, true) => Direction::RecvOnly,
            (false, false) => Direction::Inactive,
        }
    }
    pub fn sends(self) -> bool {
        self.flags().0
    }
    pub fn receives(self) -> bool {
        self.flags().1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crypto {
    pub tag: u32,
    pub suite: String,
    /// Chave mestra + salt, base64.
    pub key: String,
}

#[derive(Debug, Clone, Default)]
pub struct Media {
    pub port: u16,
    pub proto: String,
    pub payloads: Vec<u8>,
    pub rtpmap: Vec<(u8, String, u32)>,
    pub direction: Direction,
    pub crypto: Vec<Crypto>,
    pub ptime: Option<u32>,
    pub conn: Option<IpAddr>,
    pub rtcp_mux: bool,
    /// Porta RTCP explícita (a=rtcp:).
    pub rtcp_port: Option<u16>,
}

#[derive(Debug, Clone, Default)]
pub struct Sdp {
    pub conn: Option<IpAddr>,
    /// Primeira mídia de áudio.
    pub audio: Option<Media>,
    /// Direção no nível da sessão (vale para as mídias sem a sua).
    pub session_direction: Option<Direction>,
}

impl Sdp {
    pub fn parse(s: &str) -> Option<Sdp> {
        let mut sdp = Sdp::default();
        let mut cur: Option<Media> = None;
        let mut in_audio = false;
        let mut found_audio = false;
        for line in s.lines() {
            let line = line.trim();
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "c" => {
                    let ip = v.split_whitespace().nth(2).and_then(|a| a.split('/').next()?.parse().ok());
                    match cur.as_mut() {
                        Some(m) if in_audio => m.conn = ip,
                        None => sdp.conn = ip,
                        _ => {}
                    }
                }
                "m" => {
                    if in_audio {
                        sdp.audio = cur.take();
                        in_audio = false;
                    }
                    let mut it = v.split_whitespace();
                    let kind = it.next().unwrap_or("");
                    if kind == "audio" && !found_audio {
                        found_audio = true;
                        in_audio = true;
                        let port = it.next().and_then(|p| p.split('/').next()?.parse().ok()).unwrap_or(0);
                        let proto = it.next().unwrap_or("").to_string();
                        let payloads = it.filter_map(|p| p.parse().ok()).collect();
                        cur = Some(Media {
                            port,
                            proto,
                            payloads,
                            direction: sdp.session_direction.unwrap_or_default(),
                            ..Default::default()
                        });
                    } else {
                        cur = Some(Media::default());
                    }
                }
                "a" => {
                    let (name, val) = v.split_once(':').unwrap_or((v, ""));
                    let dir = match name {
                        "sendrecv" => Some(Direction::SendRecv),
                        "sendonly" => Some(Direction::SendOnly),
                        "recvonly" => Some(Direction::RecvOnly),
                        "inactive" => Some(Direction::Inactive),
                        _ => None,
                    };
                    if cur.is_none() {
                        if dir.is_some() {
                            sdp.session_direction = dir;
                        }
                        continue;
                    }
                    if !in_audio {
                        continue;
                    }
                    let m = cur.as_mut().unwrap();
                    if let Some(d) = dir {
                        m.direction = d;
                        continue;
                    }
                    match name {
                        "rtpmap" => {
                            let mut it = val.split_whitespace();
                            let pt = it.next().and_then(|p| p.parse().ok());
                            let enc = it.next().unwrap_or("");
                            let mut e = enc.split('/');
                            let n = e.next().unwrap_or("").to_string();
                            let rate = e.next().and_then(|r| r.parse().ok()).unwrap_or(8000);
                            if let Some(pt) = pt {
                                m.rtpmap.push((pt, n, rate));
                            }
                        }
                        "crypto" => {
                            let mut it = val.split_whitespace();
                            let tag = it.next().and_then(|t| t.parse().ok());
                            let suite = it.next().unwrap_or("").to_string();
                            let key = it
                                .next()
                                .and_then(|k| k.strip_prefix("inline:"))
                                .map(|k| k.split('|').next().unwrap_or("").to_string());
                            if let (Some(tag), Some(key)) = (tag, key) {
                                m.crypto.push(Crypto { tag, suite, key });
                            }
                        }
                        "ptime" => m.ptime = val.trim().parse().ok(),
                        "rtcp-mux" => m.rtcp_mux = true,
                        "rtcp" => m.rtcp_port = val.split_whitespace().next().and_then(|p| p.parse().ok()),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if in_audio {
            sdp.audio = cur;
        }
        Some(sdp)
    }

    /// IP de mídia efetivo da faixa de áudio.
    pub fn media_ip(&self) -> Option<IpAddr> {
        self.audio.as_ref().and_then(|m| m.conn).or(self.conn)
    }
}

impl Media {
    /// Nome do codec de um payload type (rtpmap, ou tabela estática).
    pub fn name_of(&self, pt: u8) -> Option<(String, u32)> {
        if let Some((_, n, r)) = self.rtpmap.iter().find(|(p, _, _)| *p == pt) {
            return Some((n.clone(), *r));
        }
        CodecId::from_pt(pt).map(|c| (c.sdp_name().to_string(), 8000))
    }
    pub fn dtmf_pt(&self) -> Option<u8> {
        self.rtpmap
            .iter()
            .find(|(p, n, r)| {
                n.eq_ignore_ascii_case("telephone-event") && *r == 8000 && self.payloads.contains(p)
            })
            .map(|(p, _, _)| *p)
    }
    pub fn secure(&self) -> bool {
        self.proto.contains("SAVP")
    }
}

/// O que ficou combinado para a chamada.
#[derive(Debug, Clone, PartialEq)]
pub struct Negotiated {
    pub codec: CodecId,
    pub pt: u8,
    pub dtmf_pt: Option<u8>,
    /// Chave que o outro lado usa para enviar (SRTP).
    pub remote_crypto: Option<Crypto>,
    pub ptime: u32,
}

/// Escolhe o codec: na resposta a uma oferta, a nossa preferência entre os oferecidos;
/// lendo uma resposta, o primeiro que o outro lado listou.
pub fn negotiate(m: &Media, prefs: &[CodecId], we_offered: bool) -> Option<Negotiated> {
    let pick = if we_offered {
        m.payloads.iter().find_map(|&pt| {
            let (n, _) = m.name_of(pt)?;
            CodecId::from_name(&n).filter(|c| prefs.contains(c)).map(|c| (c, pt))
        })
    } else {
        prefs.iter().find_map(|c| {
            m.payloads
                .iter()
                .find(|&&pt| m.name_of(pt).is_some_and(|(n, _)| n.eq_ignore_ascii_case(c.sdp_name())))
                .map(|&pt| (*c, pt))
        })
    }?;
    let remote_crypto = m.crypto.iter().find(|c| c.suite == crate::srtp::SUITE).cloned();
    Some(Negotiated {
        codec: pick.0,
        pt: pick.1,
        dtmf_pt: m.dtmf_pt(),
        remote_crypto,
        ptime: m.ptime.unwrap_or(20).clamp(10, 60),
    })
}

/// Parâmetros para montar o nosso SDP.
#[derive(Debug, Clone)]
pub struct Local {
    pub session_id: u64,
    pub version: u64,
    pub ip: IpAddr,
    pub port: u16,
    pub direction: Direction,
    /// Codecs na ordem (com o payload type a usar).
    pub codecs: Vec<(CodecId, u8)>,
    pub dtmf_pt: Option<u8>,
    /// Nossa chave SRTP (tag, chave base64) — com `secure`, o perfil vira RTP/SAVP.
    pub crypto: Option<(u32, String)>,
    pub secure: bool,
    pub rtcp_mux: bool,
}

impl Local {
    pub fn render(&self) -> String {
        let ipv = if self.ip.is_ipv4() { "IP4" } else { "IP6" };
        let mut pts: Vec<String> = self.codecs.iter().map(|(_, pt)| pt.to_string()).collect();
        if let Some(d) = self.dtmf_pt {
            pts.push(d.to_string());
        }
        let proto = if self.secure { "RTP/SAVP" } else { "RTP/AVP" };
        let mut s = format!(
            "v=0\r\no=Comunic {} {} IN {ipv} {}\r\ns=Comunic\r\nc=IN {ipv} {}\r\nt=0 0\r\nm=audio {} {proto} {}\r\n",
            self.session_id,
            self.version,
            self.ip,
            self.ip,
            self.port,
            pts.join(" ")
        );
        for (c, pt) in &self.codecs {
            s.push_str(&format!("a=rtpmap:{pt} {}/{}\r\n", c.sdp_name(), c.rtp_clock()));
        }
        if let Some(d) = self.dtmf_pt {
            s.push_str(&format!("a=rtpmap:{d} telephone-event/8000\r\na=fmtp:{d} 0-16\r\n"));
        }
        if let Some((tag, key)) = &self.crypto {
            s.push_str(&format!("a=crypto:{tag} {} inline:{key}\r\n", crate::srtp::SUITE));
        }
        if self.rtcp_mux {
            s.push_str("a=rtcp-mux\r\n");
        }
        s.push_str(&format!("a=ptime:20\r\na=maxptime:150\r\na={}\r\n", self.direction.attr()));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YEASTAR: &str = "v=0\r\no=- 1 2 IN IP4 10.0.0.5\r\ns=Yeastar\r\nc=IN IP4 10.0.0.5\r\nt=0 0\r\n\
m=audio 12000 RTP/SAVP 8 0 9 101\r\na=rtpmap:8 PCMA/8000\r\na=rtpmap:0 PCMU/8000\r\na=rtpmap:9 G722/8000\r\n\
a=rtpmap:101 telephone-event/8000\r\na=fmtp:101 0-16\r\n\
a=crypto:1 AES_CM_128_HMAC_SHA1_80 inline:WVNfX19zZW1jdGwgKCkgewkyMjA7fQp9CnVubGVz|2^20|1:4\r\na=ptime:20\r\na=sendonly\r\n\
m=video 0 RTP/AVP 96\r\na=sendrecv\r\n";

    #[test]
    fn parses_and_negotiates() {
        let s = Sdp::parse(YEASTAR).unwrap();
        let m = s.audio.as_ref().unwrap();
        assert_eq!(m.port, 12000);
        assert!(m.secure());
        assert_eq!(m.direction, Direction::SendOnly);
        assert_eq!(s.media_ip().unwrap().to_string(), "10.0.0.5");
        assert_eq!(m.crypto[0].key, "WVNfX19zZW1jdGwgKCkgewkyMjA7fQp9CnVubGVz");
        // respondendo à oferta: nossa preferência G.722 primeiro
        let n = negotiate(m, &[CodecId::G722, CodecId::Pcma], false).unwrap();
        assert_eq!((n.codec, n.pt, n.dtmf_pt), (CodecId::G722, 9, Some(101)));
        // lendo resposta: o primeiro dele
        let n = negotiate(m, &[CodecId::G722, CodecId::Pcma], true).unwrap();
        assert_eq!(n.codec, CodecId::Pcma);
        assert!(n.remote_crypto.is_some());
        assert_eq!(Direction::answer(Direction::SendOnly, Direction::SendRecv), Direction::RecvOnly);
        assert_eq!(Direction::answer(Direction::SendRecv, Direction::SendOnly), Direction::SendOnly);
        assert!(negotiate(m, &[CodecId::Pcmu], false).is_some());
    }

    #[test]
    fn renders() {
        let l = Local {
            session_id: 1,
            version: 2,
            ip: "192.168.0.10".parse().unwrap(),
            port: 4000,
            direction: Direction::SendRecv,
            codecs: vec![(CodecId::G722, 9), (CodecId::Pcma, 8)],
            dtmf_pt: Some(101),
            crypto: Some((1, "abc".into())),
            secure: true,
            rtcp_mux: false,
        };
        let s = Sdp::parse(&l.render()).unwrap();
        let m = s.audio.unwrap();
        assert_eq!(m.payloads, vec![9, 8, 101]);
        assert_eq!(m.dtmf_pt(), Some(101));
        assert!(m.secure());
    }
}
