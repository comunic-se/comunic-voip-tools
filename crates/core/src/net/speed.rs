//! Teste de velocidade (servidores públicos da Cloudflare, sem cadastro).
//!
//! Latência por requisições vazias numa conexão aberta (descontando o tempo do servidor),
//! download e upload com várias conexões em paralelo por alguns segundos.
//!
//! Bufferbloat: enquanto o link está cheio, um ping a 1.1.1.1 mede quanto a latência sobe.
//! É a causa nº 1 de "a voz picota quando alguém baixa ou envia arquivo".

use crate::{tr, trf};
use serde::Serialize;
use std::io::Read;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::icmp::{echo, Options};
use super::util::br;
use crate::quality::RttStats;
use crate::verdict::{Finding, Level};
use crate::Cancel;

const BASE: &str = "https://speed.cloudflare.com";
const UA: &str = concat!("Mozilla/5.0 (compatible; Comunic-Voip-Tools/", env!("CARGO_PKG_VERSION"), ")");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum SpeedEvent {
    Latency { done: u32, total: u32 },
    Download { mbps: f64, progress: f64, loaded_ms: Option<f64> },
    Upload { mbps: f64, progress: f64, loaded_ms: Option<f64> },
}

/// Latência ociosa × com o link cheio, e a nota de A+ a F (mesma escala do teste Waveform).
#[derive(Debug, Clone, Serialize)]
pub struct Bufferbloat {
    pub idle_ms: f64,
    pub download_ms: Option<f64>,
    pub upload_ms: Option<f64>,
    /// Maior aumento (ms) entre download e upload.
    pub increase_ms: f64,
    pub grade: &'static str,
    pub finding: Finding,
}

fn grade(increase: f64) -> &'static str {
    match increase {
        x if x < 5.0 => "A+",
        x if x < 30.0 => "A",
        x if x < 60.0 => "B",
        x if x < 200.0 => "C",
        x if x < 400.0 => "D",
        _ => "F",
    }
}

fn median(v: &[f64]) -> Option<f64> {
    let mut v: Vec<f64> = v.to_vec();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

const PROBE: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);

/// Ping em segundo plano enquanto o link está carregado.
struct LoadProbe {
    samples: Arc<Mutex<Vec<f64>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoadProbe {
    fn start() -> Self {
        let samples: Arc<Mutex<Vec<f64>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (Arc::clone(&samples), Arc::clone(&stop));
        let handle = std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                let t0 = Instant::now();
                let o = Options { timeout: Duration::from_millis(1500), ..Default::default() };
                if let Some(r) = echo(PROBE, o).rtt_ms() {
                    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(r);
                }
                std::thread::sleep(Duration::from_millis(250).saturating_sub(t0.elapsed()));
            }
        });
        Self { samples, stop, handle: Some(handle) }
    }
    /// Mediana das últimas leituras (para mostrar ao vivo).
    fn recent(&self) -> Option<f64> {
        let s = self.samples.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        median(&s[s.len().saturating_sub(6)..])
    }
    fn finish(mut self) -> Option<f64> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let s = self.samples.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // descarta o primeiro segundo (o link ainda está enchendo)
        median(&s[s.len().min(4)..]).or_else(|| median(&s))
    }
}

fn bufferbloat(idle: f64, down: Option<f64>, up: Option<f64>) -> Bufferbloat {
    let inc = down.unwrap_or(idle).max(up.unwrap_or(idle)) - idle;
    let increase = inc.max(0.0);
    let g = grade(increase);
    let ms = br(increase, 0);
    let finding = match g {
        "A+" | "A" => Finding::new(
            Level::Ok,
            trf!("Bufferbloat nota {g}", "Bufferbloat grade {g}", "缓冲膨胀评分 {g}"),
            trf!("A latência sobe só {ms} ms com o link cheio: a voz não sofre quando alguém usa a internet.", "Latency rises only {ms} ms with the link full: voice doesn't suffer when someone uses the internet.", "链路满载时延迟仅上升 {ms} ms：有人使用互联网时语音不受影响。"),
        ),
        "B" => Finding::new(
            Level::Ok,
            tr!("Bufferbloat nota B", "Bufferbloat grade B", "缓冲膨胀评分 B"),
            trf!("A latência sobe {ms} ms com o link cheio: aceitável para voz.", "Latency rises {ms} ms with the link full: acceptable for voice.", "链路满载时延迟上升 {ms} ms：对语音而言可以接受。"),
        ),
        "C" => Finding::new(
            Level::Warning,
            tr!("Bufferbloat nota C", "Bufferbloat grade C", "缓冲膨胀评分 C"),
            trf!("A latência sobe {ms} ms com o link cheio: a voz pode picotar quando alguém baixa ou envia arquivos.", "Latency rises {ms} ms with the link full: voice may break up when someone downloads or uploads files.", "链路满载时延迟上升 {ms} ms：有人下载或上传文件时语音可能断续。"),
        )
        .with_action(tr!("Ative SQM/QoS (fq_codel ou CAKE) no roteador, ou limite a banda a ~90% do contratado e priorize a voz.", "Enable SQM/QoS (fq_codel or CAKE) on the router, or cap bandwidth at ~90% of the contracted rate and prioritize voice.", "在路由器上启用 SQM/QoS（fq_codel 或 CAKE），或将带宽限制在签约速率的约 90% 并优先保障语音。")),
        _ => Finding::new(
            Level::Critical,
            trf!("Bufferbloat nota {g}", "Bufferbloat grade {g}", "缓冲膨胀评分 {g}"),
            trf!("A latência sobe {ms} ms com o link cheio: a voz vai cortar sempre que a internet for usada.", "Latency rises {ms} ms with the link full: voice will break up whenever the internet is used.", "链路满载时延迟上升 {ms} ms：只要使用互联网，语音就会断续。"),
        )
        .with_action(tr!("Ative SQM/QoS (fq_codel ou CAKE) no roteador ou troque o equipamento; priorize a voz (DSCP EF).", "Enable SQM/QoS (fq_codel or CAKE) on the router or replace the equipment; prioritize voice (DSCP EF).", "在路由器上启用 SQM/QoS（fq_codel 或 CAKE）或更换设备；优先保障语音（DSCP EF）。")),
    };
    Bufferbloat { idle_ms: idle, download_ms: down, upload_ms: up, increase_ms: increase, grade: g, finding }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SpeedResult {
    /// Cidade/código do servidor da Cloudflare (ex.: "GRU").
    pub server: Option<String>,
    pub latency_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
    pub bufferbloat: Option<Bufferbloat>,
    pub errors: Vec<String>,
}

fn client(timeout: Duration) -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(timeout)
        .pool_max_idle_per_host(8)
        .build()
        .ok()
}

fn server_ms(r: &reqwest::blocking::Response) -> f64 {
    r.headers()
        .get("server-timing")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split("dur=").nth(1))
        .and_then(|s| s.split([';', ',']).next())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0.0)
}

pub fn run(cancel: &Cancel, duration: Duration, mut on: impl FnMut(SpeedEvent)) -> SpeedResult {
    let mut res = SpeedResult::default();
    let Some(c) = client(Duration::from_secs(20)) else {
        res.errors.push(
            tr!(
                "não foi possível iniciar o cliente HTTPS",
                "could not start the HTTPS client",
                "无法启动 HTTPS 客户端"
            )
            .into(),
        );
        return res;
    };
    if let Ok(t) = c.get("https://speed.cloudflare.com/cdn-cgi/trace").send().and_then(|r| r.text()) {
        res.server = t.lines().find_map(|l| l.strip_prefix("colo=")).map(str::to_string);
    }
    // Latência: 1ª requisição (handshake) descartada
    let total = 12;
    let mut st = RttStats::new();
    for i in 0..=total {
        if cancel.is_cancelled() {
            return res;
        }
        let t0 = Instant::now();
        match c.get(format!("{BASE}/__down?bytes=0")).send() {
            Ok(r) => {
                let ms = t0.elapsed().as_secs_f64() * 1000.0 - server_ms(&r);
                let _ = r.bytes();
                if i > 0 {
                    st.add(Some(ms.max(0.1)));
                }
            }
            Err(e) => {
                if i > 0 {
                    st.add(None);
                }
                res.errors.push(e.to_string());
            }
        }
        on(SpeedEvent::Latency { done: i, total });
    }
    res.latency_ms = st.avg_ms();
    res.jitter_ms = st.avg_ms().map(|_| st.jitter_ms);
    if st.received == 0 {
        res.errors.insert(
            0,
            tr!(
                "servidor de velocidade inacessível (DNS, firewall ou proxy)",
                "speed server unreachable (DNS, firewall or proxy)",
                "无法访问测速服务器（DNS、防火墙或代理）"
            )
            .into(),
        );
        res.errors.dedup();
        return res;
    }
    // Latência ociosa por ICMP (a mesma medida usada com o link cheio)
    let idle: Vec<f64> = (0..8)
        .filter_map(|_| {
            let r =
                echo(PROBE, Options { timeout: Duration::from_millis(1000), ..Default::default() }).rtt_ms();
            std::thread::sleep(Duration::from_millis(80));
            r
        })
        .collect();
    let idle = median(&idle);
    let probe = idle.map(|_| LoadProbe::start());
    res.download_mbps = measure(cancel, duration, 6, false, probe.as_ref(), &mut on, &mut res.errors);
    let loaded_down = probe.and_then(LoadProbe::finish);
    let probe = idle.map(|_| LoadProbe::start());
    res.upload_mbps = measure(cancel, duration, 4, true, probe.as_ref(), &mut on, &mut res.errors);
    let loaded_up = probe.and_then(LoadProbe::finish);
    if let (Some(i), true) = (idle, loaded_down.is_some() || loaded_up.is_some()) {
        res.bufferbloat = Some(bufferbloat(i, loaded_down, loaded_up));
    }
    res.errors.sort();
    res.errors.dedup();
    res
}

/// Bytes contados enquanto o corpo do upload é lido pelo cliente HTTP.
struct CountingReader {
    left: u64,
    counter: Arc<AtomicU64>,
    /// O que este envio contou (descontado do total se a requisição falhar).
    mine: Arc<AtomicU64>,
    stop: Instant,
}

impl Read for CountingReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 || Instant::now() >= self.stop {
            return Ok(0);
        }
        let n = buf.len().min(16 * 1024).min(self.left as usize);
        buf[..n].fill(0x5a);
        self.left -= n as u64;
        self.counter.fetch_add(n as u64, Ordering::Relaxed);
        self.mine.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn measure(
    cancel: &Cancel,
    duration: Duration,
    workers: usize,
    upload: bool,
    probe: Option<&LoadProbe>,
    on: &mut impl FnMut(SpeedEvent),
    errors: &mut Vec<String>,
) -> Option<f64> {
    let counter = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let stop = start + duration;
    let errs = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let warmup = Duration::from_millis(1500);
    let mut best = None;
    std::thread::scope(|s| {
        for _ in 0..workers {
            let counter = Arc::clone(&counter);
            let errs = Arc::clone(&errs);
            let cancel = cancel.clone();
            s.spawn(move || {
                let Some(c) = client(duration + Duration::from_secs(10)) else { return };
                while Instant::now() < stop && !cancel.is_cancelled() {
                    let mine = Arc::new(AtomicU64::new(0));
                    let r = if upload {
                        let body = reqwest::blocking::Body::sized(
                            CountingReader {
                                left: 25_000_000,
                                counter: Arc::clone(&counter),
                                mine: Arc::clone(&mine),
                                stop,
                            },
                            25_000_000,
                        );
                        c.post(format!("{BASE}/__up"))
                            .header("content-type", "application/octet-stream")
                            .body(body)
                            .send()
                            .map(|_| ())
                    } else {
                        c.get(format!("{BASE}/__down?bytes=50000000")).send().map(|mut r| {
                            let mut buf = vec![0u8; 64 * 1024];
                            while Instant::now() < stop && !cancel.is_cancelled() {
                                match r.read(&mut buf) {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => {
                                        counter.fetch_add(n as u64, Ordering::Relaxed);
                                    }
                                }
                            }
                        })
                    };
                    if let Err(e) = r {
                        // upload interrompido no fim da janela não é erro
                        if Instant::now() < stop {
                            counter.fetch_sub(mine.load(Ordering::Relaxed), Ordering::Relaxed);
                            errs.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(e.to_string());
                            std::thread::sleep(Duration::from_millis(300));
                        }
                    }
                }
            });
        }
        // Relata a cada 250 ms; a velocidade conta só depois do aquecimento das conexões.
        let mut base: Option<(Instant, u64)> = None;
        while Instant::now() < stop && !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(250));
            let now = Instant::now();
            let bytes = counter.load(Ordering::Relaxed);
            if base.is_none() && now - start >= warmup {
                base = Some((now, bytes));
            }
            let mbps = base.and_then(|(t, b)| {
                let secs = (now - t).as_secs_f64();
                (secs > 0.2).then(|| (bytes - b) as f64 * 8.0 / secs / 1e6)
            });
            if let Some(m) = mbps {
                best = Some(m);
            }
            let progress = ((now - start).as_secs_f64() / duration.as_secs_f64()).min(1.0);
            let mbps = mbps.unwrap_or(bytes as f64 * 8.0 / (now - start).as_secs_f64().max(0.1) / 1e6);
            let loaded_ms = probe.and_then(LoadProbe::recent);
            on(if upload {
                SpeedEvent::Upload { mbps, progress, loaded_ms }
            } else {
                SpeedEvent::Download { mbps, progress, loaded_ms }
            });
        }
    });
    errors.extend(errs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..));
    best.filter(|m| *m > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades() {
        assert_eq!(grade(2.0), "A+");
        assert_eq!(grade(45.0), "B");
        assert_eq!(grade(250.0), "D");
        let b = bufferbloat(20.0, Some(180.0), Some(40.0));
        assert_eq!(b.grade, "C");
        assert_eq!(b.finding.level, Level::Warning);
        assert!(bufferbloat(20.0, Some(10.0), None).increase_ms == 0.0);
    }
}
