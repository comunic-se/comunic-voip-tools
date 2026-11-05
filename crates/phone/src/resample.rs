//! Conversão de taxa de amostragem (placa de som 44,1/48 kHz ↔ 16 kHz interno ↔ 8 kHz do G.711).
//!
//! Interpolação linear com um filtro passa-baixa simples antes de reduzir a taxa — suficiente para
//! voz (banda até 7 kHz) e leve para rodar a cada 20 ms.

#[derive(Debug, Clone)]
pub struct Resampler {
    from: u32,
    to: u32,
    /// Posição fracionária na entrada.
    pos: f64,
    last: f32,
    /// Estado do passa-baixa (biquad).
    lp: Option<Biquad>,
}

#[derive(Debug, Clone)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    /// Butterworth passa-baixa em `fc` Hz para a taxa `fs`.
    fn lowpass(fc: f32, fs: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * fc / fs;
        let (s, c) = w.sin_cos();
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - c) / 2.0 / a0;
        Biquad { b: [b0, 2.0 * b0, b0], a: [-2.0 * c / a0, (1.0 - alpha) / a0], z: [0.0; 2] }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let lp = (to < from).then(|| Biquad::lowpass(to as f32 * 0.45, from as f32));
        Resampler { from, to, pos: 0.0, last: 0.0, lp }
    }

    pub fn rates(&self) -> (u32, u32) {
        (self.from, self.to)
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.from == self.to {
            out.extend_from_slice(input);
            return;
        }
        let step = self.from as f64 / self.to as f64;
        let filtered: Vec<f32>;
        let src: &[f32] = match &mut self.lp {
            Some(lp) => {
                filtered = input.iter().map(|&x| lp.run(x)).collect();
                &filtered
            }
            None => input,
        };
        // pos é relativo a "last" (índice -1) … src[n-1]
        let n = src.len() as f64;
        while self.pos < n {
            let i = self.pos.floor();
            let frac = (self.pos - i) as f32;
            let a = if i < 1.0 { self.last } else { src[i as usize - 1] };
            let b = src[i as usize];
            out.push(a + (b - a) * frac);
            self.pos += step;
        }
        self.pos -= n;
        if let Some(&l) = src.last() {
            self.last = l;
        }
    }

    pub fn process_i16(&mut self, input: &[i16]) -> Vec<i16> {
        let f: Vec<f32> = input.iter().map(|&s| s as f32).collect();
        let mut o = Vec::with_capacity(input.len() * self.to as usize / self.from as usize + 2);
        self.process(&f, &mut o);
        o.into_iter().map(|x| x.clamp(-32768.0, 32767.0) as i16).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_and_continuity() {
        for (a, b) in [(48_000, 16_000), (16_000, 48_000), (44_100, 16_000), (8_000, 16_000), (16_000, 8_000)]
        {
            let mut r = Resampler::new(a, b);
            let mut total = 0usize;
            for _ in 0..50 {
                let chunk: Vec<i16> = vec![1000; a as usize / 50];
                total += r.process_i16(&chunk).len();
            }
            let expect = b as usize; // 50 × 20 ms = 1 s
            assert!(total.abs_diff(expect) <= 2, "{a}→{b}: {total}");
        }
        // um tom de 1 kHz continua um tom de 1 kHz
        let x = crate::codec::sine(48_000, 1000.0, 48_000, 8000.0);
        let mut r = Resampler::new(48_000, 16_000);
        let y: Vec<i16> = x.chunks(960).flat_map(|c| r.process_i16(c)).collect();
        let reference = crate::codec::sine(16_000, 1000.0, 16_000, 8000.0);
        assert!(crate::codec::snr(&reference, &y, 20) > 15.0);
    }
}
