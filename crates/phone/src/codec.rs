//! Codecs de voz: G.711 µ-law (PCMU), G.711 A-law (PCMA) e G.722 (HD, 64 kbit/s).
//!
//! O G.722 é uma adaptação do código de domínio público de Steve Underwood (spandsp), baseado na
//! implementação da CMU. Quadros de 20 ms: 160 amostras a 8 kHz (G.711) ou 320 a 16 kHz (G.722).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodecId {
    Pcmu,
    Pcma,
    G722,
}

impl CodecId {
    /// Payload type estático (RFC 3551).
    pub fn pt(self) -> u8 {
        match self {
            CodecId::Pcmu => 0,
            CodecId::Pcma => 8,
            CodecId::G722 => 9,
        }
    }
    pub fn from_pt(pt: u8) -> Option<CodecId> {
        match pt {
            0 => Some(CodecId::Pcmu),
            8 => Some(CodecId::Pcma),
            9 => Some(CodecId::G722),
            _ => None,
        }
    }
    /// Nome no SDP (rtpmap).
    pub fn sdp_name(self) -> &'static str {
        match self {
            CodecId::Pcmu => "PCMU",
            CodecId::Pcma => "PCMA",
            CodecId::G722 => "G722",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            CodecId::Pcmu => "G.711 µ-law",
            CodecId::Pcma => "G.711 A-law",
            CodecId::G722 => "G.722 (HD)",
        }
    }
    /// Taxa de amostragem do áudio.
    pub fn sample_rate(self) -> u32 {
        if self == CodecId::G722 {
            16_000
        } else {
            8_000
        }
    }
    /// Relógio do RTP (o G.722 usa 8000 por um erro histórico da RFC 1890).
    pub fn rtp_clock(self) -> u32 {
        8_000
    }
    pub fn from_name(name: &str) -> Option<CodecId> {
        match name.to_ascii_uppercase().as_str() {
            "PCMU" => Some(CodecId::Pcmu),
            "PCMA" => Some(CodecId::Pcma),
            "G722" => Some(CodecId::G722),
            _ => None,
        }
    }
    /// Qualidade estimada (E-model) usa a tabela do core.
    pub fn quality(self) -> comunic_core::quality::Codec {
        match self {
            CodecId::G722 => comunic_core::quality::Codec::G722,
            _ => comunic_core::quality::Codec::G711,
        }
    }
}

// ───────────────────────────────────────── G.711

const BIAS: i32 = 0x84;
const CLIP: i32 = 32_635;

pub fn ulaw_encode(s: i16) -> u8 {
    let mut pcm = s as i32;
    let sign = if pcm < 0 {
        pcm = -pcm;
        0x80
    } else {
        0
    };
    pcm = pcm.min(CLIP) + BIAS;
    let mut exp = 7;
    let mut mask = 0x4000;
    while pcm & mask == 0 && exp > 0 {
        exp -= 1;
        mask >>= 1;
    }
    let mant = (pcm >> (exp + 3)) & 0x0F;
    !(sign | (exp << 4) | mant) as u8
}

pub fn ulaw_decode(u: u8) -> i16 {
    let u = !u;
    let sign = u & 0x80;
    let exp = ((u >> 4) & 7) as i32;
    let mant = (u & 0x0F) as i32;
    let s = (((mant << 3) + BIAS) << exp) - BIAS;
    (if sign != 0 { -s } else { s }) as i16
}

const SEG_AEND: [i32; 8] = [0x1F, 0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF];

pub fn alaw_encode(s: i16) -> u8 {
    let mut pcm = (s as i32) >> 3;
    let mask = if pcm >= 0 {
        0xD5
    } else {
        pcm = -pcm - 1;
        0x55
    };
    let seg = SEG_AEND.iter().position(|&e| pcm <= e).unwrap_or(8) as i32;
    if seg >= 8 {
        return (0x7F ^ mask) as u8;
    }
    let mut aval = seg << 4;
    aval |= if seg < 2 { (pcm >> 1) & 0x0F } else { (pcm >> seg) & 0x0F };
    (aval ^ mask) as u8
}

pub fn alaw_decode(a: u8) -> i16 {
    let a = (a ^ 0x55) as i32;
    let mut t = (a & 0x0F) << 4;
    let seg = (a & 0x70) >> 4;
    match seg {
        0 => t += 8,
        1 => t += 0x108,
        _ => {
            t += 0x108;
            t <<= seg - 1;
        }
    }
    (if a & 0x80 != 0 { t } else { -t }) as i16
}

// ───────────────────────────────────────── G.722

const QMF: [i32; 12] = [3, -11, 12, 32, -210, 951, 3876, -805, 362, -156, 53, -11];
const Q6: [i32; 32] = [
    0, 35, 72, 110, 150, 190, 233, 276, 323, 370, 422, 473, 530, 587, 650, 714, 786, 858, 940, 1023, 1121,
    1219, 1339, 1458, 1612, 1765, 1980, 2195, 2557, 2919, 0, 0,
];
const ILN: [i32; 32] = [
    0, 63, 62, 31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8,
    7, 6, 5, 4, 0,
];
const ILP: [i32; 32] = [
    0, 61, 60, 59, 58, 57, 56, 55, 54, 53, 52, 51, 50, 49, 48, 47, 46, 45, 44, 43, 42, 41, 40, 39, 38, 37,
    36, 35, 34, 33, 32, 0,
];
const WL: [i32; 8] = [-60, -30, 58, 172, 334, 538, 1198, 3042];
const RL42: [i32; 16] = [0, 7, 6, 5, 4, 3, 2, 1, 7, 6, 5, 4, 3, 2, 1, 0];
const ILB: [i32; 32] = [
    2048, 2093, 2139, 2186, 2233, 2282, 2332, 2383, 2435, 2489, 2543, 2599, 2656, 2714, 2774, 2834, 2896,
    2960, 3025, 3091, 3158, 3228, 3298, 3371, 3444, 3520, 3597, 3676, 3756, 3838, 3922, 4008,
];
const QM4: [i32; 16] =
    [0, -20456, -12896, -8968, -6288, -4240, -2584, -1200, 20456, 12896, 8968, 6288, 4240, 2584, 1200, 0];
const QM6: [i32; 64] = [
    -136, -136, -136, -136, -24808, -21904, -19008, -16704, -14984, -13512, -12280, -11192, -10232, -9360,
    -8576, -7856, -7192, -6576, -6000, -5456, -4944, -4464, -4008, -3576, -3168, -2776, -2400, -2032, -1688,
    -1360, -1040, -728, 24808, 21904, 19008, 16704, 14984, 13512, 12280, 11192, 10232, 9360, 8576, 7856,
    7192, 6576, 6000, 5456, 4944, 4464, 4008, 3576, 3168, 2776, 2400, 2032, 1688, 1360, 1040, 728, 432, 136,
    -432, -136,
];
const QM2: [i32; 4] = [-7408, -1616, 7408, 1616];
const IHN: [i32; 3] = [0, 1, 0];
const IHP: [i32; 3] = [0, 3, 2];
const WH: [i32; 3] = [0, -214, 798];
const RH2: [i32; 4] = [2, 1, 2, 1];

fn sat(x: i32) -> i32 {
    x.clamp(-32768, 32767)
}

#[derive(Debug, Clone, Default)]
struct Band {
    s: i32,
    sp: i32,
    sz: i32,
    r: [i32; 3],
    a: [i32; 3],
    ap: [i32; 3],
    p: [i32; 3],
    d: [i32; 7],
    b: [i32; 7],
    bp: [i32; 7],
    sg: [i32; 7],
    nb: i32,
    det: i32,
}

fn block4(s: &mut Band, d: i32) {
    s.d[0] = d;
    s.r[0] = sat(s.s + d);
    s.p[0] = sat(s.sz + d);
    for i in 0..3 {
        s.sg[i] = s.p[i] >> 15;
    }
    let wd1 = sat(s.a[1] << 2);
    let mut wd2 = if s.sg[0] == s.sg[1] { -wd1 } else { wd1 };
    if wd2 > 32767 {
        wd2 = 32767;
    }
    let mut wd3 = (wd2 >> 7) + if s.sg[0] == s.sg[2] { 128 } else { -128 };
    wd3 += (s.a[2] * 32512) >> 15;
    s.ap[2] = wd3.clamp(-12288, 12288);
    s.sg[0] = s.p[0] >> 15;
    s.sg[1] = s.p[1] >> 15;
    let wd1 = if s.sg[0] == s.sg[1] { 192 } else { -192 };
    let wd2 = (s.a[1] * 32640) >> 15;
    s.ap[1] = sat(wd1 + wd2);
    let wd3 = sat(15360 - s.ap[2]);
    s.ap[1] = s.ap[1].clamp(-wd3, wd3);
    let wd1 = if d == 0 { 0 } else { 128 };
    s.sg[0] = d >> 15;
    for i in 1..7 {
        s.sg[i] = s.d[i] >> 15;
        let wd2 = if s.sg[i] == s.sg[0] { wd1 } else { -wd1 };
        let wd3 = (s.b[i] * 32640) >> 15;
        s.bp[i] = sat(wd2 + wd3);
    }
    for i in (1..7).rev() {
        s.d[i] = s.d[i - 1];
        s.b[i] = s.bp[i];
    }
    for i in (1..3).rev() {
        s.r[i] = s.r[i - 1];
        s.p[i] = s.p[i - 1];
        s.a[i] = s.ap[i];
    }
    let wd1 = (s.a[1] * sat(s.r[1] + s.r[1])) >> 15;
    let wd2 = (s.a[2] * sat(s.r[2] + s.r[2])) >> 15;
    s.sp = sat(wd1 + wd2);
    let mut sz = 0;
    for i in (1..7).rev() {
        sz += (s.b[i] * sat(s.d[i] + s.d[i])) >> 15;
    }
    s.sz = sat(sz);
    s.s = sat(s.sp + s.sz);
}

fn scale(nb: i32, shift: i32) -> i32 {
    let wd1 = (nb >> 6) & 31;
    let wd2 = shift - (nb >> 11);
    let wd3 = if wd2 < 0 { ILB[wd1 as usize] << -wd2 } else { ILB[wd1 as usize] >> wd2 };
    wd3 << 2
}

#[derive(Debug, Clone)]
pub struct G722 {
    x: [i32; 24],
    band: [Band; 2],
}

impl Default for G722 {
    fn default() -> Self {
        let mut band: [Band; 2] = Default::default();
        band[0].det = 32;
        band[1].det = 8;
        G722 { x: [0; 24], band }
    }
}

impl G722 {
    /// 16 kHz PCM (par de amostras) → 1 byte por par.
    pub fn encode(&mut self, pcm: &[i16], out: &mut Vec<u8>) {
        for pair in pcm.chunks_exact(2) {
            self.x.copy_within(2..24, 0);
            self.x[22] = pair[0] as i32;
            self.x[23] = pair[1] as i32;
            let (mut sumeven, mut sumodd) = (0i32, 0i32);
            for i in 0..12 {
                sumodd += self.x[2 * i] * QMF[i];
                sumeven += self.x[2 * i + 1] * QMF[11 - i];
            }
            let xlow = (sumeven + sumodd) >> 14;
            let xhigh = (sumeven - sumodd) >> 14;

            let b = &mut self.band[0];
            let el = sat(xlow - b.s);
            let wd = if el >= 0 { el } else { -(el + 1) };
            let mut i = 1;
            while i < 30 {
                if wd < (Q6[i] * b.det) >> 12 {
                    break;
                }
                i += 1;
            }
            let ilow = if el < 0 { ILN[i] } else { ILP[i] };
            let ril = (ilow >> 2) as usize;
            let dlow = (b.det * QM4[ril]) >> 15;
            let il4 = RL42[ril] as usize;
            b.nb = (((b.nb * 127) >> 7) + WL[il4]).clamp(0, 18432);
            b.det = scale(b.nb, 8);
            block4(b, dlow);

            let b = &mut self.band[1];
            let eh = sat(xhigh - b.s);
            let wd = if eh >= 0 { eh } else { -(eh + 1) };
            let mih = if wd >= (564 * b.det) >> 12 { 2 } else { 1 };
            let ihigh = if eh < 0 { IHN[mih] } else { IHP[mih] };
            let dhigh = (b.det * QM2[ihigh as usize]) >> 15;
            let ih2 = RH2[ihigh as usize] as usize;
            b.nb = (((b.nb * 127) >> 7) + WH[ih2]).clamp(0, 22528);
            b.det = scale(b.nb, 10);
            block4(b, dhigh);
            out.push(((ihigh << 6) | ilow) as u8);
        }
    }

    /// 1 byte → par de amostras a 16 kHz.
    pub fn decode(&mut self, data: &[u8], out: &mut Vec<i16>) {
        for &code in data {
            let code = code as i32;
            let mut wd1 = code & 0x3F;
            let ihigh = (code >> 6) & 0x03;
            let wd2 = QM6[wd1 as usize];
            wd1 >>= 2;
            let b = &mut self.band[0];
            let rlow = (b.s + ((b.det * wd2) >> 15)).clamp(-16384, 16383);
            let dlowt = (b.det * QM4[wd1 as usize]) >> 15;
            b.nb = (((b.nb * 127) >> 7) + WL[RL42[wd1 as usize] as usize]).clamp(0, 18432);
            b.det = scale(b.nb, 8);
            block4(b, dlowt);

            let b = &mut self.band[1];
            let dhigh = (b.det * QM2[ihigh as usize]) >> 15;
            let rhigh = (dhigh + b.s).clamp(-16384, 16383);
            b.nb = (((b.nb * 127) >> 7) + WH[RH2[ihigh as usize] as usize]).clamp(0, 22528);
            b.det = scale(b.nb, 10);
            block4(b, dhigh);

            self.x.copy_within(2..24, 0);
            self.x[22] = rlow + rhigh;
            self.x[23] = rlow - rhigh;
            let (mut xout1, mut xout2) = (0i32, 0i32);
            for i in 0..12 {
                xout2 += self.x[2 * i] * QMF[i];
                xout1 += self.x[2 * i + 1] * QMF[11 - i];
            }
            out.push(sat(xout1 >> 11) as i16);
            out.push(sat(xout2 >> 11) as i16);
        }
    }
}

/// Codificador/decodificador com estado de um lado da chamada.
#[derive(Debug, Clone)]
pub struct Codec {
    pub id: CodecId,
    enc: G722,
    dec: G722,
}

impl Codec {
    pub fn new(id: CodecId) -> Self {
        Codec { id, enc: G722::default(), dec: G722::default() }
    }
    /// Amostras por quadro de 20 ms.
    pub fn frame_samples(&self) -> usize {
        self.id.sample_rate() as usize / 50
    }
    pub fn encode(&mut self, pcm: &[i16]) -> Vec<u8> {
        match self.id {
            CodecId::Pcmu => pcm.iter().map(|&s| ulaw_encode(s)).collect(),
            CodecId::Pcma => pcm.iter().map(|&s| alaw_encode(s)).collect(),
            CodecId::G722 => {
                let mut v = Vec::with_capacity(pcm.len() / 2);
                self.enc.encode(pcm, &mut v);
                v
            }
        }
    }
    pub fn decode(&mut self, data: &[u8]) -> Vec<i16> {
        match self.id {
            CodecId::Pcmu => data.iter().map(|&b| ulaw_decode(b)).collect(),
            CodecId::Pcma => data.iter().map(|&b| alaw_decode(b)).collect(),
            CodecId::G722 => {
                let mut v = Vec::with_capacity(data.len() * 2);
                self.dec.decode(data, &mut v);
                v
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn sine(rate: u32, hz: f64, n: usize, amp: f64) -> Vec<i16> {
    (0..n).map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin()) as i16).collect()
}

/// Relação sinal/ruído (dB) entre o original e o decodificado, com o melhor atraso.
#[cfg(test)]
pub(crate) fn snr(a: &[i16], b: &[i16], max_delay: usize) -> f64 {
    (0..=max_delay)
        .map(|d| {
            let n = a.len().min(b.len().saturating_sub(d));
            let (mut sig, mut noise) = (0f64, 0f64);
            for i in 200..n {
                let x = a[i] as f64;
                let e = x - b[i + d] as f64;
                sig += x * x;
                noise += e * e;
            }
            10.0 * (sig / noise.max(1.0)).log10()
        })
        .fold(f64::MIN, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g711_roundtrip() {
        for s in [-32768i16, -1000, -1, 0, 1, 1000, 12345, 32767] {
            let u = ulaw_decode(ulaw_encode(s));
            let a = alaw_decode(alaw_encode(s));
            let tol = (s as i32).abs() / 16 + 16;
            assert!((u as i32 - s as i32).abs() <= tol.max(140), "µ {s} → {u}");
            assert!((a as i32 - s as i32).abs() <= tol.max(140), "A {s} → {a}");
        }
        // valores conhecidos
        assert_eq!(ulaw_encode(0), 0xFF);
        assert_eq!(alaw_encode(0), 0xD5);
        let x = sine(8000, 440.0, 8000, 12000.0);
        let mut c = Codec::new(CodecId::Pcma);
        let y = c.decode(&c.clone().encode(&x));
        assert!(snr(&x, &y, 0) > 30.0);
    }

    #[test]
    fn g722_roundtrip() {
        let x = sine(16000, 1000.0, 16000, 10000.0);
        let mut c = Codec::new(CodecId::G722);
        let mut y = Vec::new();
        for f in x.chunks(320) {
            let enc = c.encode(f);
            assert_eq!(enc.len(), 160);
            y.extend(c.decode(&enc));
        }
        let s = snr(&x, &y, 40);
        assert!(s > 20.0, "SNR G.722 = {s:.1} dB");
    }
}
