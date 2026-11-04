//! Teste de velocidade (servidores públicos da Cloudflare, sem cadastro).
//!
//! Latência por requisições vazias numa conexão aberta (descontando o tempo do servidor),
//! download e upload com várias conexões em paralelo por alguns segundos.

use serde::Serialize;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::quality::RttStats;
use crate::Cancel;

const BASE: &str = "https://speed.cloudflare.com";
const UA: &str = concat!("Mozilla/5.0 (compatible; Comunic-Voip-Tools/", env!("CARGO_PKG_VERSION"), ")");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum SpeedEvent {
    Latency { done: u32, total: u32 },
    Download { mbps: f64, progress: f64 },
    Upload { mbps: f64, progress: f64 },
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SpeedResult {
    /// Cidade/código do servidor da Cloudflare (ex.: "GRU").
    pub server: Option<String>,
    pub latency_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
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
        res.errors.push("não foi possível iniciar o cliente HTTPS".into());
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
        res.errors.insert(0, "servidor de velocidade inacessível (DNS, firewall ou proxy)".into());
        res.errors.dedup();
        return res;
    }
    res.download_mbps = measure(cancel, duration, 6, false, &mut on, &mut res.errors);
    res.upload_mbps = measure(cancel, duration, 4, true, &mut on, &mut res.errors);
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
                            errs.lock().unwrap().push(e.to_string());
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
            on(if upload {
                SpeedEvent::Upload { mbps, progress }
            } else {
                SpeedEvent::Download { mbps, progress }
            });
        }
    });
    errors.extend(errs.lock().unwrap().drain(..));
    best.filter(|m| *m > 0.0)
}
