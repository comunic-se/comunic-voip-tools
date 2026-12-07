//! Histórico em SQLite: amostras brutas por 48 h, resumo por hora e eventos pelo período de
//! retenção (30 dias por padrão). Um arquivo só, `monitor.db`, na pasta de dados.

use comunic_core::trf;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

use crate::checks::Outcome;
use comunic_core::verdict::Level;

/// Amostras brutas ficam 48 h; depois disso só o resumo por hora.
pub const RAW_HOURS: i64 = 48;

pub struct Store(Mutex<Connection>);

#[derive(Debug, Clone, Serialize)]
pub struct Point {
    /// Início do intervalo (unix, s).
    pub t: i64,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    /// Média de perda (%) informada pelos pings.
    pub loss: Option<f64>,
    /// Fração das verificações que falharam (0–1).
    pub fail: f64,
    /// Pior nível no intervalo.
    pub level: Level,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub id: i64,
    pub target: String,
    pub ts: i64,
    pub level: Level,
    /// "down", "degraded", "recovered", "ip_changed", "cert".
    pub kind: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct Summary {
    /// Disponibilidade (%) no período.
    pub uptime: Option<f64>,
    pub avg_ms: Option<f64>,
    pub loss: Option<f64>,
    pub checks: i64,
}

fn lvl(n: i64) -> Level {
    match n {
        1 => Level::Ok,
        2 => Level::Warning,
        3 => Level::Critical,
        _ => Level::NoData,
    }
}
fn num(l: Level) -> i64 {
    match l {
        Level::NoData => 0,
        Level::Ok => 1,
        Level::Warning => 2,
        Level::Critical => 3,
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let c = Connection::open(path).map_err(|e| {
            trf!(
                "não foi possível abrir o histórico: {e}",
                "could not open the history: {e}",
                "无法打开历史记录：{e}"
            )
        })?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS samples(
                 target TEXT NOT NULL, ts INTEGER NOT NULL, ok INTEGER NOT NULL, level INTEGER NOT NULL,
                 ms REAL, loss REAL, jitter REAL, mos REAL, detail TEXT, extra TEXT);
             CREATE INDEX IF NOT EXISTS ix_samples ON samples(target, ts);
             CREATE TABLE IF NOT EXISTS hourly(
                 target TEXT NOT NULL, hour INTEGER NOT NULL, n INTEGER NOT NULL, fail_n INTEGER NOT NULL,
                 ms_n INTEGER NOT NULL, ms_sum REAL NOT NULL, ms_max REAL, loss_n INTEGER NOT NULL, loss_sum REAL NOT NULL,
                 worst INTEGER NOT NULL, PRIMARY KEY(target, hour));
             CREATE TABLE IF NOT EXISTS events(
                 id INTEGER PRIMARY KEY AUTOINCREMENT, target TEXT NOT NULL, ts INTEGER NOT NULL, level INTEGER NOT NULL,
                 kind TEXT NOT NULL, title TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS ix_events ON events(target, ts);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Store(Mutex::new(c)))
    }

    pub fn memory() -> Store {
        Store::open(Path::new(":memory:")).expect("sqlite em memória")
    }

    pub fn add_sample(&self, target: &str, ts: i64, o: &Outcome) {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = c.execute(
            "INSERT INTO samples(target, ts, ok, level, ms, loss, jitter, mos, detail, extra) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![target, ts, o.ok as i64, num(o.level), o.ms, o.loss, o.jitter, o.mos, o.detail, o.extra.to_string()],
        );
        let hour = ts - ts.rem_euclid(3600);
        let _ = c.execute(
            "INSERT INTO hourly(target, hour, n, fail_n, ms_n, ms_sum, ms_max, loss_n, loss_sum, worst)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(target, hour) DO UPDATE SET
               n = n + 1, fail_n = fail_n + excluded.fail_n, ms_n = ms_n + excluded.ms_n, ms_sum = ms_sum + excluded.ms_sum,
               ms_max = MAX(COALESCE(ms_max, 0), COALESCE(excluded.ms_max, 0)), loss_n = loss_n + excluded.loss_n,
               loss_sum = loss_sum + excluded.loss_sum, worst = MAX(worst, excluded.worst)",
            params![
                target,
                hour,
                (!o.ok) as i64,
                o.ms.is_some() as i64,
                o.ms.unwrap_or(0.0),
                o.ms,
                o.loss.is_some() as i64,
                o.loss.unwrap_or(0.0),
                num(o.level)
            ],
        );
    }

    pub fn add_event(
        &self,
        target: &str,
        ts: i64,
        level: Level,
        kind: &str,
        title: &str,
        detail: &str,
    ) -> Event {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = c.execute(
            "INSERT INTO events(target, ts, level, kind, title, detail) VALUES (?1,?2,?3,?4,?5,?6)",
            params![target, ts, num(level), kind, title, detail],
        );
        Event {
            id: c.last_insert_rowid(),
            target: target.into(),
            ts,
            level,
            kind: kind.into(),
            title: title.into(),
            detail: detail.into(),
        }
    }

    /// Eventos mais recentes (de um alvo ou de todos), ou só os depois de `after_id`.
    pub fn events(&self, target: Option<&str>, after_id: Option<i64>, limit: i64) -> Vec<Event> {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut st = c
            .prepare(
                "SELECT id, target, ts, level, kind, title, detail FROM events
                 WHERE (?1 IS NULL OR target = ?1) AND id > COALESCE(?2, 0) ORDER BY id DESC LIMIT ?3",
            )
            .unwrap();
        st.query_map(params![target, after_id, limit], |r| {
            Ok(Event {
                id: r.get(0)?,
                target: r.get(1)?,
                ts: r.get(2)?,
                level: lvl(r.get(3)?),
                kind: r.get(4)?,
                title: r.get(5)?,
                detail: r.get(6)?,
            })
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
    }

    pub fn last_event_id(&self) -> i64 {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        c.query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0)).unwrap_or(0)
    }

    /// Série para o gráfico: ~`points` intervalos entre `from` e `to`.
    pub fn series(&self, target: &str, from: i64, to: i64, points: i64) -> Vec<Point> {
        let span = (to - from).max(1);
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = to;
        if from >= now - RAW_HOURS * 3600 {
            let bucket = (span / points.max(1)).max(1);
            let mut st = c
                .prepare(
                    "SELECT (ts - ?2) / ?4 AS b, AVG(ms), MAX(ms), AVG(loss), AVG(1 - ok), MAX(level)
                     FROM samples WHERE target = ?1 AND ts >= ?2 AND ts < ?3 GROUP BY b ORDER BY b",
                )
                .unwrap();
            st.query_map(params![target, from, to, bucket], |r| {
                Ok(Point {
                    t: from + r.get::<_, i64>(0)? * bucket,
                    avg_ms: r.get(1)?,
                    max_ms: r.get(2)?,
                    loss: r.get(3)?,
                    fail: r.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
                    level: lvl(r.get(5)?),
                })
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
        } else {
            let bucket = ((span / points.max(1)).max(3600) / 3600) * 3600;
            let mut st = c
                .prepare(
                    "SELECT (hour - ?2) / ?4 AS b, SUM(ms_sum) / NULLIF(SUM(ms_n), 0), MAX(ms_max),
                            SUM(loss_sum) / NULLIF(SUM(loss_n), 0), CAST(SUM(fail_n) AS REAL) / SUM(n), MAX(worst)
                     FROM hourly WHERE target = ?1 AND hour >= ?2 AND hour < ?3 GROUP BY b ORDER BY b",
                )
                .unwrap();
            st.query_map(params![target, from - from.rem_euclid(3600), to, bucket], |r| {
                Ok(Point {
                    t: from - from.rem_euclid(3600) + r.get::<_, i64>(0)? * bucket,
                    avg_ms: r.get(1)?,
                    max_ms: r.get(2)?,
                    loss: r.get(3)?,
                    fail: r.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
                    level: lvl(r.get(5)?),
                })
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
        }
    }

    /// Disponibilidade e médias no período (usa o resumo por hora).
    pub fn summary(&self, target: &str, from: i64) -> Summary {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        c.query_row(
            "SELECT SUM(n), SUM(fail_n), SUM(ms_sum) / NULLIF(SUM(ms_n), 0), SUM(loss_sum) / NULLIF(SUM(loss_n), 0)
             FROM hourly WHERE target = ?1 AND hour >= ?2",
            params![target, from - from.rem_euclid(3600)],
            |r| {
                let n: Option<i64> = r.get(0)?;
                let f: Option<i64> = r.get(1)?;
                Ok(Summary {
                    uptime: n.filter(|n| *n > 0).map(|n| 100.0 * (n - f.unwrap_or(0)) as f64 / n as f64),
                    avg_ms: r.get(2)?,
                    loss: r.get(3)?,
                    checks: n.unwrap_or(0),
                })
            },
        )
        .unwrap_or_default()
    }

    /// Últimos valores (para a mini-linha da lista).
    pub fn recent(&self, target: &str, n: i64) -> Vec<Option<f64>> {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut st =
            c.prepare("SELECT ms, ok FROM samples WHERE target = ?1 ORDER BY ts DESC LIMIT ?2").unwrap();
        let mut v: Vec<Option<f64>> = st
            .query_map(params![target, n], |r| {
                let ok: i64 = r.get(1)?;
                Ok(if ok == 1 { r.get::<_, Option<f64>>(0)?.or(Some(0.0)) } else { None })
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default();
        v.reverse();
        v
    }

    /// Última amostra completa.
    pub fn last_extra(&self, target: &str) -> Option<serde_json::Value> {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        c.query_row(
            "SELECT extra FROM samples WHERE target = ?1 ORDER BY ts DESC LIMIT 1",
            params![target],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// Apaga o que passou do prazo e dados de alvos removidos.
    pub fn prune(&self, now: i64, retention_days: u32, keep: &[String]) {
        let c = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = c.execute("DELETE FROM samples WHERE ts < ?1", params![now - RAW_HOURS * 3600]);
        let cut = now - retention_days as i64 * 86_400;
        let _ = c.execute("DELETE FROM hourly WHERE hour < ?1", params![cut]);
        let _ = c.execute("DELETE FROM events WHERE ts < ?1", params![cut]);
        if !keep.is_empty() {
            let list =
                keep.iter().map(|k| format!("'{}'", k.replace('\'', ""))).collect::<Vec<_>>().join(",");
            for t in ["samples", "hourly", "events"] {
                let _ = c.execute(&format!("DELETE FROM {t} WHERE target NOT IN ({list})"), []);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(ok: bool, ms: f64) -> Outcome {
        Outcome {
            ok,
            level: if ok { Level::Ok } else { Level::Critical },
            ms: ok.then_some(ms),
            loss: Some(if ok { 0.0 } else { 100.0 }),
            ..Default::default()
        }
    }

    #[test]
    fn stores_and_summarizes() {
        let s = Store::memory();
        let now = 1_800_000_000;
        for i in 0..120 {
            s.add_sample("a", now - 3600 + i * 30, &o(i % 10 != 0, 20.0 + i as f64 % 5.0));
        }
        let sum = s.summary("a", now - 86_400);
        assert_eq!(sum.checks, 120);
        assert!((sum.uptime.unwrap() - 90.0).abs() < 0.01);
        let pts = s.series("a", now - 3600, now, 60);
        assert!(pts.len() >= 55 && pts.len() <= 61, "{}", pts.len());
        assert!(pts.iter().any(|p| p.fail > 0.0));
        assert_eq!(s.recent("a", 10).len(), 10);
        // período longo usa o resumo por hora
        let long = s.series("a", now - 7 * 86_400, now, 120);
        assert!(!long.is_empty());
        let e = s.add_event("a", now, Level::Critical, "down", "Caiu", "sem resposta");
        assert_eq!(s.events(None, Some(e.id - 1), 10).len(), 1);
        assert_eq!(s.events(Some("a"), None, 10)[0].title, "Caiu");
        s.prune(now + 3 * 86_400, 30, &["b".into()]);
        assert!(s.events(None, None, 10).is_empty());
    }
}
