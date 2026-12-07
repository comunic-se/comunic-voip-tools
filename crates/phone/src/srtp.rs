//! SRTP/SRTCP (RFC 3711) com AES_CM_128_HMAC_SHA1_80 e chave trocada por SDES no SDP (RFC 4568).
//! É o que Yeastar, Asterisk e a maioria dos PABX usam com TLS.

use aes::cipher::{KeyIvInit, StreamCipher};
use base64::Engine;
use comunic_core::tr;
use hmac::{Hmac, Mac};
use sha1::Sha1;

pub const SUITE: &str = "AES_CM_128_HMAC_SHA1_80";
const TAG: usize = 10;

type Ctr = ctr::Ctr128BE<aes::Aes128>;
type HmacSha1 = Hmac<Sha1>;

/// Chave mestra (16) + salt (14) aleatórios, em base64 para o a=crypto.
pub fn new_master_key() -> String {
    let mut k = [0u8; 30];
    getrandom::getrandom(&mut k).expect("gerador aleatório do sistema");
    base64::engine::general_purpose::STANDARD.encode(k)
}

fn aes_cm(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8]) {
    let mut c = Ctr::new(key.into(), iv.into());
    c.apply_keystream(data);
}

/// Derivação das chaves de sessão (kdr = 0).
fn derive(master: &[u8; 16], salt: &[u8; 14], label: u8, out: &mut [u8]) {
    let mut iv = [0u8; 16];
    iv[..14].copy_from_slice(salt);
    iv[7] ^= label;
    out.fill(0);
    aes_cm(master, &iv, out);
}

#[derive(Clone)]
struct Keys {
    enc: [u8; 16],
    salt: [u8; 14],
    auth: [u8; 20],
}

impl Keys {
    fn new(master: &[u8; 16], salt: &[u8; 14], base: u8) -> Keys {
        let mut k = Keys { enc: [0; 16], salt: [0; 14], auth: [0; 20] };
        derive(master, salt, base, &mut k.enc);
        derive(master, salt, base + 1, &mut k.auth);
        derive(master, salt, base + 2, &mut k.salt);
        k
    }
    fn iv(&self, ssrc: u32, index: u64) -> [u8; 16] {
        let mut iv = [0u8; 16];
        iv[..14].copy_from_slice(&self.salt);
        for (i, b) in ssrc.to_be_bytes().iter().enumerate() {
            iv[4 + i] ^= b;
        }
        for (i, b) in index.to_be_bytes()[2..].iter().enumerate() {
            iv[8 + i] ^= b;
        }
        iv
    }
    fn tag(&self, parts: &[&[u8]]) -> [u8; TAG] {
        let mut m = <HmacSha1 as Mac>::new_from_slice(&self.auth).expect("hmac");
        for p in parts {
            m.update(p);
        }
        let full = m.finalize().into_bytes();
        let mut t = [0u8; TAG];
        t.copy_from_slice(&full[..TAG]);
        t
    }
}

/// Contexto de um sentido (o nosso envio, ou a recepção do outro lado).
#[derive(Clone)]
pub struct Context {
    rtp: Keys,
    rtcp: Keys,
    roc: u32,
    s_l: Option<u16>,
    /// Janela anti-replay (64 índices).
    replay_max: u64,
    replay_bits: u64,
    rtcp_index: u32,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("srtp::Context { .. }")
    }
}

impl Context {
    pub fn from_b64(key: &str) -> Result<Context, String> {
        let b = base64::engine::general_purpose::STANDARD
            .decode(key.trim())
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(key.trim()))
            .map_err(|_| {
                tr!("chave SRTP inválida (base64)", "invalid SRTP key (base64)", "SRTP 密钥无效（base64）")
                    .to_string()
            })?;
        if b.len() < 30 {
            return Err("chave SRTP curta".into());
        }
        let master: [u8; 16] = b[..16].try_into().unwrap();
        let salt: [u8; 14] = b[16..30].try_into().unwrap();
        Ok(Context {
            rtp: Keys::new(&master, &salt, 0),
            rtcp: Keys::new(&master, &salt, 3),
            roc: 0,
            s_l: None,
            replay_max: 0,
            replay_bits: 0,
            rtcp_index: 0,
        })
    }

    /// RTP → SRTP (cifra o payload e acrescenta a etiqueta de 10 bytes).
    pub fn protect(&mut self, pkt: &[u8]) -> Option<Vec<u8>> {
        let hl = crate::rtp::header_len(pkt)?;
        let seq = u16::from_be_bytes([pkt[2], pkt[3]]);
        let ssrc = u32::from_be_bytes(pkt[8..12].try_into().ok()?);
        if let Some(prev) = self.s_l {
            if seq < prev && prev - seq > 0x8000 {
                self.roc = self.roc.wrapping_add(1);
            }
        }
        if self.s_l.is_none_or(|p| seq.wrapping_sub(p) < 0x8000) {
            self.s_l = Some(seq);
        }
        let index = ((self.roc as u64) << 16) | seq as u64;
        let mut out = pkt.to_vec();
        aes_cm(&self.rtp.enc, &self.rtp.iv(ssrc, index), &mut out[hl..]);
        let t = self.rtp.tag(&[&out, &self.roc.to_be_bytes()]);
        out.extend_from_slice(&t);
        Some(out)
    }

    /// SRTP → RTP. `None` = autenticação falhou ou pacote repetido.
    pub fn unprotect(&mut self, pkt: &[u8]) -> Option<Vec<u8>> {
        if pkt.len() < 12 + TAG {
            return None;
        }
        let body = &pkt[..pkt.len() - TAG];
        let hl = crate::rtp::header_len(body)?;
        let seq = u16::from_be_bytes([pkt[2], pkt[3]]);
        let ssrc = u32::from_be_bytes(pkt[8..12].try_into().ok()?);
        // estimativa do ROC (RFC 3711, apêndice A)
        let roc = match self.s_l {
            None => self.roc,
            Some(s_l) => {
                if s_l < 0x8000 {
                    if seq > s_l && seq - s_l > 0x8000 {
                        self.roc.wrapping_sub(1)
                    } else {
                        self.roc
                    }
                } else if s_l - 0x8000 > seq {
                    self.roc.wrapping_add(1)
                } else {
                    self.roc
                }
            }
        };
        let index = ((roc as u64) << 16) | seq as u64;
        if self.s_l.is_some() {
            if index + 64 <= self.replay_max {
                return None;
            }
            if index <= self.replay_max && self.replay_bits & (1 << (self.replay_max - index)) != 0 {
                return None;
            }
        }
        let t = self.rtp.tag(&[body, &roc.to_be_bytes()]);
        if !constant_eq(&t, &pkt[pkt.len() - TAG..]) {
            return None;
        }
        let mut out = body.to_vec();
        aes_cm(&self.rtp.enc, &self.rtp.iv(ssrc, index), &mut out[hl..]);
        // atualiza ROC, s_l e a janela
        if self.s_l.is_none() || index > self.replay_max {
            let shift = index.saturating_sub(self.replay_max);
            self.replay_bits =
                if self.s_l.is_none() || shift >= 64 { 1 } else { (self.replay_bits << shift) | 1 };
            self.replay_max = index;
            self.roc = roc;
            self.s_l = Some(seq);
        } else {
            self.replay_bits |= 1 << (self.replay_max - index);
        }
        Some(out)
    }

    /// RTCP → SRTCP (cifrado, com o índice E||31 bits).
    pub fn protect_rtcp(&mut self, pkt: &[u8]) -> Option<Vec<u8>> {
        if pkt.len() < 8 {
            return None;
        }
        let ssrc = u32::from_be_bytes(pkt[4..8].try_into().ok()?);
        self.rtcp_index = (self.rtcp_index + 1) & 0x7FFF_FFFF;
        let idx = self.rtcp_index;
        let mut out = pkt.to_vec();
        aes_cm(&self.rtcp.enc, &self.rtcp.iv(ssrc, idx as u64), &mut out[8..]);
        out.extend_from_slice(&(idx | 0x8000_0000).to_be_bytes());
        let t = self.rtcp.tag(&[&out]);
        out.extend_from_slice(&t);
        Some(out)
    }

    pub fn unprotect_rtcp(&mut self, pkt: &[u8]) -> Option<Vec<u8>> {
        if pkt.len() < 8 + 4 + TAG {
            return None;
        }
        let auth_end = pkt.len() - TAG;
        let t = self.rtcp.tag(&[&pkt[..auth_end]]);
        if !constant_eq(&t, &pkt[auth_end..]) {
            return None;
        }
        let e_idx = u32::from_be_bytes(pkt[auth_end - 4..auth_end].try_into().ok()?);
        let mut out = pkt[..auth_end - 4].to_vec();
        if e_idx & 0x8000_0000 != 0 {
            let ssrc = u32::from_be_bytes(out[4..8].try_into().ok()?);
            aes_cm(&self.rtcp.enc, &self.rtcp.iv(ssrc, (e_idx & 0x7FFF_FFFF) as u64), &mut out[8..]);
        }
        Some(out)
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Vetores da RFC 3711, apêndice B.3 (derivação de chaves).
    #[test]
    fn rfc3711_key_derivation() {
        let master: [u8; 16] = hex("E1F97A0D3E018BE0D64FA32C06DE4139").try_into().unwrap();
        let salt: [u8; 14] = hex("0EC675AD498AFEEBB6960B3AABE6").try_into().unwrap();
        let k = Keys::new(&master, &salt, 0);
        assert_eq!(k.enc.to_vec(), hex("C61E7A93744F39EE10734AFE3FF7A087"));
        assert_eq!(k.salt.to_vec(), hex("30CBBC08863D8C85D49DB34A9AE1"));
        assert_eq!(k.auth.to_vec(), hex("CEBE321F6FF7716B6FD4AB49AF256A156D38BAA4"));
    }

    #[test]
    fn roundtrip_and_replay() {
        let key = new_master_key();
        let mut tx = Context::from_b64(&key).unwrap();
        let mut rx = Context::from_b64(&key).unwrap();
        let mut seq: u16 = 65530;
        for i in 0..20u32 {
            let p = crate::rtp::Header { pt: 0, marker: false, seq, ts: i * 160, ssrc: 99 }
                .write(&[i as u8; 160]);
            let s = tx.protect(&p).unwrap();
            assert_ne!(&s[12..172], &p[12..]);
            let back = rx.unprotect(&s).unwrap();
            assert_eq!(back, p);
            assert!(rx.unprotect(&s).is_none(), "replay");
            seq = seq.wrapping_add(1);
        }
        let mut bad = tx
            .protect(&crate::rtp::Header { pt: 0, marker: false, seq, ts: 0, ssrc: 99 }.write(&[1; 10]))
            .unwrap();
        bad[14] ^= 1;
        assert!(rx.unprotect(&bad).is_none());
        let r = crate::rtp::build_report(99, None, &mut Default::default(), "x");
        let s = tx.protect_rtcp(&r).unwrap();
        assert_eq!(rx.unprotect_rtcp(&s).unwrap(), r);
    }
}

#[cfg(test)]
mod interop {
    use super::*;
    /// Gera pacotes para conferir com a libsrtp (scripts de teste): `cargo test -- --ignored srtp_dump`.
    #[test]
    #[ignore]
    fn srtp_dump() {
        let key = "WVNfX19zZW1jdGwgKCkgewkyMjA7fQp9CnVubGVz";
        let mut tx = Context::from_b64(key).unwrap();
        let mut out = String::new();
        for i in 0..5u16 {
            let p = crate::rtp::Header {
                pt: 8,
                marker: false,
                seq: 65534u16.wrapping_add(i),
                ts: i as u32 * 160,
                ssrc: 0x1234,
            }
            .write(&[i as u8; 160]);
            let s = tx.protect(&p).unwrap();
            out.push_str(&format!("{} {}\n", hexs(&p), hexs(&s)));
        }
        let r = crate::rtp::build_report(0x1234, Some((1, 2, 3)), &mut Default::default(), "x");
        out.push_str(&format!("{} {}\n", hexs(&r), hexs(&tx.protect_rtcp(&r).unwrap())));
        std::fs::write(std::env::var("SRTP_DUMP").unwrap(), out).unwrap();
        // pacotes da libsrtp para abrir aqui
        if let Ok(s) = std::fs::read_to_string(std::env::var("SRTP_IN").unwrap_or_default()) {
            let mut rx = Context::from_b64(key).unwrap();
            for l in s.lines() {
                let (plain, enc) = l.split_once(' ').unwrap();
                assert_eq!(hexs(&rx.unprotect(&unhex(enc)).expect("libsrtp→rust")), plain);
            }
        }
    }
    fn hexs(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
}
