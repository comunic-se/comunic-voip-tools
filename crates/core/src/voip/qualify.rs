//! Qualify: SIP OPTIONS contínuo para vários PABX/troncos ao mesmo tempo (o "qualify" do Asterisk).
//!
//! Qualquer resposta final conta como "vivo" (200, 401, 403, 404, 405…): o que importa é o
//! servidor SIP responder, e quanto tempo leva.

use crate::tr;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::transport::{resolve, Conn, Transport};
use super::{base_request, call_id, seen_from, tag};
use crate::net::ping::sleep_cancellable;
use crate::quality::RttStats;
use crate::Cancel;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualifyTarget {
    pub label: String,
    pub server: String,
    #[serde(default)]
    pub transport: Transport,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct QualifyStat {
    pub label: String,
    pub server: String,
    pub transport: Transport,
    /// IP:porta usado.
    pub target: Option<String>,
    pub sent: u64,
    pub received: u64,
    pub loss_pct: f64,
    pub last_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub jitter_ms: f64,
    /// Última resposta: "200 OK", "404 Not Found"…
    pub status: Option<String>,
    pub agent: Option<String>,
    pub public: Option<String>,
    /// Problema de resolução/conexão.
    pub error: Option<String>,
    /// Últimas 60 medidas (`None` = sem resposta).
    pub history: Vec<Option<f64>>,
    pub tls_verified: Option<bool>,
}

impl QualifyStat {
    fn apply(&mut self, s: &RttStats, rtt: Option<f64>) {
        self.sent = s.sent;
        self.received = s.received;
        self.loss_pct = s.loss_pct();
        self.last_ms = rtt;
        self.avg_ms = s.avg_ms();
        self.best_ms = s.best_ms;
        self.worst_ms = s.worst_ms;
        self.jitter_ms = s.jitter_ms;
        self.history.push(rtt);
        if self.history.len() > 60 {
            self.history.remove(0);
        }
    }
}

/// Um OPTIONS e a resposta final: (ms, status, agente, como o servidor nos vê).
/// `Err` = sem resposta ou falha de conexão.
pub fn probe(
    conn: &mut Conn,
    host: &str,
    timeout: Duration,
) -> Result<(f64, String, Option<String>, Option<String>), String> {
    let uri = format!("sip:{host}");
    let from = format!("<sip:qualify@{host}>;tag={}", tag());
    let req = base_request("OPTIONS", &uri, conn, &from, &format!("<sip:{host}>"), &call_id(&conn.local), 1)
        .h("Accept", "application/sdp")
        .render();
    let t0 = Instant::now();
    let end = t0 + timeout;
    let udp = conn.transport == Transport::Udp;
    let mut wait = Duration::from_millis(500);
    loop {
        conn.send(&req)?;
        let round = if udp { (Instant::now() + wait).min(end) } else { end };
        while let Some((m, _)) = conn.recv(round) {
            if m.status_code().unwrap_or(0) >= 200 && m.get("cseq").is_some_and(|c| c.contains("OPTIONS")) {
                let status = m.start_line.trim_start_matches("SIP/2.0 ").to_string();
                let public = m.get("via").and_then(|v| seen_from(v, conn.local.port()));
                return Ok((
                    t0.elapsed().as_secs_f64() * 1000.0,
                    status,
                    m.agent().map(str::to_string),
                    public,
                ));
            }
        }
        if Instant::now() >= end || !conn.alive() {
            return Err(if conn.alive() {
                tr!("sem resposta", "no answer", "无响应").into()
            } else {
                tr!("conexão fechada pelo servidor", "connection closed by the server", "连接被服务器关闭")
                    .into()
            });
        }
        wait = (wait * 2).min(Duration::from_secs(2));
    }
}

/// Roda até cancelar, um OPTIONS por destino a cada `interval`, avisando a cada rodada.
pub fn run(
    targets: Vec<QualifyTarget>,
    interval: Duration,
    cancel: &Cancel,
    mut on: impl FnMut(&[QualifyStat]),
) {
    let state: Arc<Mutex<Vec<QualifyStat>>> = Arc::new(Mutex::new(
        targets
            .iter()
            .map(|t| QualifyStat {
                label: t.label.clone(),
                server: t.server.clone(),
                transport: t.transport,
                ..Default::default()
            })
            .collect(),
    ));
    let interval = interval.max(Duration::from_millis(500));
    std::thread::scope(|s| {
        for (i, t) in targets.iter().enumerate() {
            let state = Arc::clone(&state);
            let cancel = cancel.clone();
            s.spawn(move || {
                let set = |f: &dyn Fn(&mut QualifyStat)| {
                    f(&mut state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[i])
                };
                let mut stats = RttStats::new();
                let mut conn: Option<Conn> = None;
                let mut target = None;
                let start = Instant::now();
                let mut n = 0u32;
                while !cancel.is_cancelled() {
                    if target.is_none() {
                        match resolve(&t.server, t.transport) {
                            Ok(tg) => {
                                set(&|q| q.target = Some(format!("{}:{}", tg.ip, tg.port)));
                                target = Some(tg);
                            }
                            Err(e) => {
                                set(&|q| q.error = Some(e.clone()));
                                return;
                            }
                        }
                    }
                    let tg = target.as_ref().unwrap();
                    if conn.as_ref().is_none_or(|c| !c.alive()) {
                        match Conn::open(tg, t.transport, Duration::from_secs(3)) {
                            Ok(c) => {
                                let v = c.tls.as_ref().map(|x| x.verified);
                                set(&|q| {
                                    q.error = None;
                                    q.tls_verified = v;
                                });
                                conn = Some(c);
                            }
                            Err(e) => {
                                stats.add(None);
                                set(&|q| {
                                    q.apply(&stats, None);
                                    q.error = Some(e.clone());
                                });
                            }
                        }
                    }
                    if let Some(c) = conn.as_mut() {
                        match probe(
                            c,
                            &tg.host,
                            Duration::from_secs(2).min(interval.max(Duration::from_secs(1))),
                        ) {
                            Ok((ms, status, agent, public)) => {
                                stats.add(Some(ms));
                                set(&|q| {
                                    q.apply(&stats, Some(ms));
                                    q.status = Some(status.clone());
                                    q.error = None;
                                    if agent.is_some() {
                                        q.agent = agent.clone();
                                    }
                                    if public.is_some() {
                                        q.public = public.clone();
                                    }
                                });
                            }
                            Err(e) => {
                                stats.add(None);
                                set(&|q| {
                                    q.apply(&stats, None);
                                    q.error = Some(e.clone());
                                });
                            }
                        }
                    }
                    n += 1;
                    let next = start + interval * n;
                    sleep_cancellable(next.saturating_duration_since(Instant::now()), &cancel);
                }
            });
        }
        while !cancel.is_cancelled() {
            sleep_cancellable(Duration::from_millis(500), cancel);
            on(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
    });
    on(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    #[test]
    fn qualifies_udp_server() {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut b = [0u8; 4096];
            while let Ok((n, from)) = s.recv_from(&mut b) {
                let m = crate::net::sip::SipMessage::parse(&String::from_utf8_lossy(&b[..n]));
                let r = format!(
                    "SIP/2.0 200 OK\r\nVia: {}\r\nCSeq: {}\r\nServer: Asterisk PBX 20\r\nContent-Length: 0\r\n\r\n",
                    m.get("via").unwrap(),
                    m.get("cseq").unwrap()
                );
                let _ = s.send_to(r.as_bytes(), from);
            }
        });
        let cancel = Cancel::new();
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1700));
            c2.cancel();
        });
        let mut last = Vec::new();
        let t = vec![
            QualifyTarget {
                label: "PABX".into(),
                server: format!("127.0.0.1:{port}"),
                transport: Transport::Udp,
            },
            QualifyTarget {
                label: "Fechado".into(),
                server: "127.0.0.1:1".into(),
                transport: Transport::Tcp,
            },
        ];
        run(t, Duration::from_millis(500), &cancel, |s| last = s.to_vec());
        assert!(last[0].received >= 2, "{:?}", last[0]);
        assert_eq!(last[0].agent.as_deref(), Some("Asterisk PBX 20"));
        assert_eq!(last[1].received, 0);
        assert!(last[1].error.as_deref().unwrap().contains("recusada"));
    }
}
