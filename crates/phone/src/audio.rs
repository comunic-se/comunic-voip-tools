//! Áudio do computador: microfone e fone/alto-falante escolhidos pelo técnico (cpal: WASAPI no
//! Windows, ALSA/PulseAudio no Linux). Internamente tudo é mono, 16 kHz, quadros de 20 ms.
//!
//! O dispositivo só fica aberto enquanto há chamada ou toque — o Windows mostra o microfone em
//! uso apenas durante a ligação.

use comunic_core::{tr, trf};
use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;

use crate::resample::Resampler;

pub const RATE: u32 = 16_000;
pub const FRAME: usize = 320;

/// Entrada e saída de áudio do motor de mídia (um quadro de 20 ms por vez).
pub trait AudioIo: Send {
    /// Abre/fecha o dispositivo (o motor chama conforme há chamada ou toque).
    fn set_active(&mut self, on: bool) -> Result<(), String>;
    /// Preenche `out` com o próximo quadro do microfone (silêncio se não houver).
    fn capture(&mut self, out: &mut [i16]);
    fn play(&mut self, frame: &[i16]);
    /// Nível do microfone no último quadro (0–1), para o medidor.
    fn level(&self) -> f32 {
        0.0
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

pub fn devices() -> Devices {
    let host = cpal::default_host();
    fn names(it: Option<impl Iterator<Item = cpal::Device>>) -> Vec<String> {
        let mut v: Vec<String> = it.map(|d| d.filter_map(|x| x.name().ok()).collect()).unwrap_or_default();
        v.dedup();
        v
    }
    let inputs = names(host.input_devices().ok());
    let outputs = names(host.output_devices().ok());
    Devices {
        inputs,
        outputs,
        default_input: host.default_input_device().and_then(|d| d.name().ok()),
        default_output: host.default_output_device().and_then(|d| d.name().ok()),
    }
}

// ───────────────────────────────────────── dispositivo real

#[derive(Default)]
struct Shared {
    cap: VecDeque<i16>,
    play: VecDeque<i16>,
    level: f32,
}

pub struct DeviceAudio {
    pub input: Option<String>,
    pub output: Option<String>,
    shared: Arc<Mutex<Shared>>,
    stop: Option<mpsc::Sender<()>>,
    /// Volume (1.0 = normal) do microfone e do fone.
    pub mic_gain: f32,
    pub speaker_gain: f32,
}

impl DeviceAudio {
    pub fn new(input: Option<String>, output: Option<String>) -> Self {
        DeviceAudio { input, output, shared: Arc::default(), stop: None, mic_gain: 1.0, speaker_gain: 1.0 }
    }
}

fn pick(host: &cpal::Host, name: Option<&str>, input: bool) -> Option<cpal::Device> {
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        let mut it: Box<dyn Iterator<Item = cpal::Device>> =
            if input { Box::new(host.input_devices().ok()?) } else { Box::new(host.output_devices().ok()?) };
        if let Some(d) = it.find(|d| d.name().ok().as_deref() == Some(n)) {
            return Some(d);
        }
    }
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

fn open_streams(
    input: Option<String>,
    output: Option<String>,
    shared: Arc<Mutex<Shared>>,
) -> Result<(cpal::Stream, cpal::Stream), String> {
    let host = cpal::default_host();
    let indev = pick(&host, input.as_deref(), true).ok_or(tr!(
        "nenhum microfone encontrado",
        "no microphone found",
        "未找到麦克风"
    ))?;
    let outdev = pick(&host, output.as_deref(), false).ok_or(tr!(
        "nenhum fone/alto-falante encontrado",
        "no headset/speaker found",
        "未找到耳机/扬声器"
    ))?;
    let icfg =
        indev.default_input_config().map_err(|e| trf!("microfone: {e}", "microphone: {e}", "麦克风：{e}"))?;
    let ocfg = outdev.default_output_config().map_err(|e| trf!("fone: {e}", "headset: {e}", "耳机：{e}"))?;
    let err = |e: cpal::StreamError| log::warn!("áudio: {e}");

    // microfone → 16 kHz mono
    let ich = icfg.channels() as usize;
    let mut rs_in = Resampler::new(icfg.sample_rate().0, RATE);
    let sh = Arc::clone(&shared);
    let mut on_input = move |data: &[f32]| {
        let mono: Vec<f32> = data.chunks(ich).map(|c| c.iter().sum::<f32>() / ich as f32 * 32767.0).collect();
        let mut o = Vec::with_capacity(mono.len() / 2);
        rs_in.process(&mono, &mut o);
        let mut s = sh.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        s.cap.extend(o.iter().map(|x| x.clamp(-32768.0, 32767.0) as i16));
        // segura no máximo 200 ms (o motor consome 20 ms por vez)
        let max = RATE as usize / 5;
        if s.cap.len() > max {
            let extra = s.cap.len() - max;
            s.cap.drain(..extra);
        }
    };
    let icfg2: cpal::StreamConfig = icfg.config();
    let istream = match icfg.sample_format() {
        cpal::SampleFormat::F32 => {
            indev.build_input_stream(&icfg2, move |d: &[f32], _: &_| on_input(d), err, None)
        }
        cpal::SampleFormat::I16 => indev.build_input_stream(
            &icfg2,
            move |d: &[i16], _: &_| on_input(&d.iter().map(|&x| x as f32 / 32768.0).collect::<Vec<_>>()),
            err,
            None,
        ),
        cpal::SampleFormat::U16 => indev.build_input_stream(
            &icfg2,
            move |d: &[u16], _: &_| {
                on_input(&d.iter().map(|&x| (x as f32 - 32768.0) / 32768.0).collect::<Vec<_>>())
            },
            err,
            None,
        ),
        f => {
            return Err(trf!(
                "formato do microfone não suportado: {f:?}",
                "microphone format not supported: {f:?}",
                "不支持的麦克风格式：{f:?}"
            ))
        }
    }
    .map_err(|e| {
        trf!(
            "não foi possível abrir o microfone: {e}",
            "could not open the microphone: {e}",
            "无法打开麦克风：{e}"
        )
    })?;

    // 16 kHz mono → fone
    let och = ocfg.channels() as usize;
    let mut rs_out = Resampler::new(RATE, ocfg.sample_rate().0);
    let mut pending: VecDeque<f32> = VecDeque::new();
    let sh = Arc::clone(&shared);
    let mut fill = move |frames: usize| -> Vec<f32> {
        while pending.len() < frames {
            let chunk: Vec<f32> = {
                let mut s = sh.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let n = s.play.len().min(FRAME);
                if n == 0 {
                    vec![0.0; FRAME]
                } else {
                    s.play.drain(..n).map(|x| x as f32).collect()
                }
            };
            let mut o = Vec::new();
            rs_out.process(&chunk, &mut o);
            pending.extend(o);
        }
        pending.drain(..frames).collect()
    };
    let ocfg2: cpal::StreamConfig = ocfg.config();
    macro_rules! out_stream {
        ($t:ty, $conv:expr) => {
            outdev.build_output_stream(
                &ocfg2,
                move |d: &mut [$t], _: &_| {
                    let frames = d.len() / och;
                    let src = fill(frames);
                    for (f, v) in d.chunks_mut(och).zip(src) {
                        let x = (v / 32768.0).clamp(-1.0, 1.0);
                        for s in f {
                            *s = $conv(x);
                        }
                    }
                },
                err,
                None,
            )
        };
    }
    let ostream = match ocfg.sample_format() {
        cpal::SampleFormat::F32 => out_stream!(f32, |x: f32| x),
        cpal::SampleFormat::I16 => out_stream!(i16, |x: f32| (x * 32767.0) as i16),
        cpal::SampleFormat::U16 => out_stream!(u16, |x: f32| ((x + 1.0) * 32767.5) as u16),
        f => {
            return Err(trf!(
                "formato do fone não suportado: {f:?}",
                "headset format not supported: {f:?}",
                "不支持的耳机格式：{f:?}"
            ))
        }
    }
    .map_err(|e| {
        trf!("não foi possível abrir o fone: {e}", "could not open the headset: {e}", "无法打开耳机：{e}")
    })?;
    istream.play().map_err(|e| trf!("microfone: {e}", "microphone: {e}", "麦克风：{e}"))?;
    ostream.play().map_err(|e| trf!("fone: {e}", "headset: {e}", "耳机：{e}"))?;
    Ok((istream, ostream))
}

impl AudioIo for DeviceAudio {
    fn set_active(&mut self, on: bool) -> Result<(), String> {
        if on == self.stop.is_some() {
            return Ok(());
        }
        if !on {
            self.stop = None; // a thread fecha os streams ao perceber o canal fechado
            let mut s = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            s.cap.clear();
            s.play.clear();
            return Ok(());
        }
        // os streams do cpal não podem trocar de thread: uma thread dona deles
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (i, o, sh) = (self.input.clone(), self.output.clone(), Arc::clone(&self.shared));
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || match open_streams(i, o, sh) {
                Ok(streams) => {
                    let _ = ready_tx.send(Ok(()));
                    let _ = stop_rx.recv();
                    drop(streams);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {
                self.stop = Some(stop_tx);
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(tr!(
                "o dispositivo de áudio não respondeu",
                "the audio device did not respond",
                "音频设备无响应"
            )
            .into()),
        }
    }

    fn capture(&mut self, out: &mut [i16]) {
        let mut s = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // atraso acumulado (relógio da placa ≠ do motor): descarta o excesso
        if s.cap.len() > out.len() * 4 {
            let extra = s.cap.len() - out.len() * 2;
            s.cap.drain(..extra);
        }
        let n = s.cap.len().min(out.len());
        let mut peak = 0f32;
        for (o, v) in out.iter_mut().zip(s.cap.drain(..n)) {
            let x = (v as f32 * self.mic_gain).clamp(-32768.0, 32767.0);
            peak = peak.max(x.abs());
            *o = x as i16;
        }
        out[n..].fill(0);
        s.level = peak / 32768.0;
    }

    fn play(&mut self, frame: &[i16]) {
        let mut s = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.play.len() > FRAME * 6 {
            let extra = s.play.len() - FRAME * 2;
            s.play.drain(..extra);
        }
        let g = self.speaker_gain;
        s.play.extend(frame.iter().map(|&x| (x as f32 * g).clamp(-32768.0, 32767.0) as i16));
    }

    fn level(&self) -> f32 {
        self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).level
    }
}

// ───────────────────────────────────────── áudio de teste (sem placa de som)

/// Fonte de teste: tom contínuo no "microfone" e tudo que tocaria no fone fica gravado.
pub struct TestAudio {
    pub tone_hz: f32,
    phase: f32,
    pub recorded: Arc<Mutex<Vec<i16>>>,
    pub active: bool,
}

impl TestAudio {
    pub fn new(tone_hz: f32) -> (Self, Arc<Mutex<Vec<i16>>>) {
        let rec = Arc::new(Mutex::new(Vec::new()));
        (TestAudio { tone_hz, phase: 0.0, recorded: Arc::clone(&rec), active: false }, rec)
    }
}

impl AudioIo for TestAudio {
    fn set_active(&mut self, on: bool) -> Result<(), String> {
        self.active = on;
        Ok(())
    }
    fn capture(&mut self, out: &mut [i16]) {
        let step = 2.0 * std::f32::consts::PI * self.tone_hz / RATE as f32;
        for o in out {
            *o = if self.tone_hz > 0.0 { (self.phase.sin() * 8000.0) as i16 } else { 0 };
            self.phase = (self.phase + step) % (2.0 * std::f32::consts::PI);
        }
    }
    fn play(&mut self, frame: &[i16]) {
        let mut r = self.recorded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if r.len() < RATE as usize * 600 {
            r.extend_from_slice(frame);
        }
    }
}

/// Frequência dominante (Goertzel entre 100 e 4000 Hz), para os testes conferirem o áudio.
pub fn dominant_hz(x: &[i16], rate: u32) -> Option<(f32, f32)> {
    if x.len() < 400 {
        return None;
    }
    let energy: f64 = x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / x.len() as f64;
    if energy < 1000.0 {
        return None;
    }
    let mut best = (0f32, 0f64);
    let mut hz = 100.0;
    while hz <= 4000.0 {
        let w = 2.0 * std::f64::consts::PI * hz as f64 / rate as f64;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0f64, 0f64);
        for &v in x {
            let s0 = v as f64 + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let p = s1 * s1 + s2 * s2 - c * s1 * s2;
        if p > best.1 {
            best = (hz, p);
        }
        hz += 10.0;
    }
    Some((best.0, energy.sqrt() as f32))
}
