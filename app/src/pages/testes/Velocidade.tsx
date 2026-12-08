import { useState } from "react";
import { ArrowDown, ArrowUp, Play, Square } from "lucide-react";
import { core, testes, br, errorText, newJob, type Level, type Metric, type SpeedEvent, type SpeedResult } from "../../lib/core";
import { FindingList, Progress, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";
import { t } from "../../i18n";

const durations = [10, 15, 20];

interface Live {
  phase: SpeedEvent["phase"];
  progress: number;
  mbps: number | null;
  loaded: number | null;
}

const gradeLevel = (g: string): Level => (g.startsWith("A") || g === "B" ? "ok" : g === "C" ? "warning" : "critical");

/** Velocidade com bufferbloat: quanto a latência sobe com o link cheio (a voz picota quando alguém baixa arquivo). */
export function Velocidade() {
  const [dur, setDur] = useState(10);
  const [job, setJob] = useState<string | null>(null);
  const [live, setLive] = useState<Live | null>(null);
  const [res, setRes] = useState<SpeedResult | null>(null);
  const [err, setErr] = useState<string | null>(null);

  async function start() {
    const id = newJob("velocidade");
    setJob(id);
    setErr(null);
    setRes(null);
    setLive({ phase: "latency", progress: 0, mbps: null, loaded: null });
    try {
      const r = await testes.startSpeed(dur, id, (e) =>
        setLive({
          phase: e.phase,
          progress: e.phase === "latency" ? (e.done ?? 0) / (e.total ?? 1) : (e.progress ?? 0),
          mbps: e.mbps ?? null,
          loaded: e.loaded_ms ?? null,
        }),
      );
      setRes(r);
      if (!r.download_mbps && r.errors.length) setErr(r.errors[0]);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
      setLive(null);
    }
  }

  const bb = res?.bufferbloat ?? null;
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "down", label: t("Download"), value: res.download_mbps, unit: "Mbps", better: "higher" },
          { key: "up", label: t("Upload"), value: res.upload_mbps, unit: "Mbps", better: "higher" },
          { key: "lat", label: t("Latência"), value: res.latency_ms, unit: "ms", better: "lower" },
          { key: "jitter", label: t("Jitter"), value: res.jitter_ms, unit: "ms", better: "lower" },
          { key: "bloat", label: t("Aumento com carga"), value: bb?.increase_ms ?? null, unit: "ms", better: "lower" },
        ]
      : [];
  const phaseLabel = live?.phase === "latency" ? t("Medindo latência") : live?.phase === "download" ? t("Download") : t("Upload");
  const overall = live ? (live.phase === "latency" ? live.progress * 0.1 : live.phase === "download" ? 0.1 + live.progress * 0.45 : 0.55 + live.progress * 0.45) : 0;

  return (
    <Section
      id="t-vel"
      title={t("Velocidade e bufferbloat")}
      subtitle={t("Download, upload e o quanto a latência sobe quando o link está cheio — a causa nº 1 de voz picotando em horário de pico.")}
      actions={
        <>
          <div className="field field--inline">
            <span>{t("Duração")}</span>
            <div className="segmented" role="radiogroup" aria-label={t("Duração de cada fase")}>
              {durations.map((d) => (
                <button key={d} type="button" role="radio" aria-checked={dur === d} disabled={job != null} className="segmented__opt" onClick={() => setDur(d)}>
                  {d} s
                </button>
              ))}
            </div>
          </div>
          {job ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden />{" "}{t("Parar")}
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start}>
              <Play size={15} aria-hidden /> {res ? t("Testar de novo") : t("Iniciar teste")}
            </button>
          )}
        </>
      }
    >
      {live && (
        <div className="speed-live">
          <div className="speed-live__main">
            <span className="tile__label">
              {live.phase === "download" && <ArrowDown size={13} aria-hidden />}
              {live.phase === "upload" && <ArrowUp size={13} aria-hidden />} {phaseLabel}
            </span>
            <span className="display-46">{live.mbps != null ? br(live.mbps, 1) : "—"}<small> Mbps</small></span>
          </div>
          <div className="speed-live__side">
            <span className="tile__label">{t("Latência com o link cheio")}</span>
            <span className="display-23">{live.loaded != null ? `${br(live.loaded, 0)} ms` : "—"}</span>
          </div>
          <Progress value={overall} label={`${phaseLabel}${live.phase !== "latency" ? ` · ${Math.round(live.progress * 100)}%` : ""}`} />
        </div>
      )}
      {err && <p className="error">{err}</p>}
      {!res && !live && !err && <p className="muted">{t("Leva cerca de {v1} segundos e usa o link inteiro: rode quando ninguém estiver em ligação.", { v1: dur * 2 + 8 })}</p>}
      {res && res.download_mbps != null && (
        <>
          <div className="tiles tiles--4">
            <Tile label={t("Download")} level="ok" value={`${br(res.download_mbps, 1)} Mbps`} sub={res.server ? t("Servidor Cloudflare {server}", { server: res.server }) : undefined} />
            <Tile label={t("Upload")} level={res.upload_mbps ? (res.upload_mbps < 1 ? "warning" : "ok") : "warning"} value={res.upload_mbps ? `${br(res.upload_mbps, 1)} Mbps` : t("Falhou")} />
            <Tile label={t("Latência")} level={res.latency_ms == null ? "no_data" : res.latency_ms < 100 ? "ok" : res.latency_ms < 150 ? "warning" : "critical"} value={`${br(res.latency_ms, 0)} ms`} sub={t("ociosa, até o servidor")} />
            <Tile label={t("Jitter")} level={res.jitter_ms == null ? "no_data" : res.jitter_ms < 20 ? "ok" : res.jitter_ms < 30 ? "warning" : "critical"} value={`${br(res.jitter_ms, 1)} ms`} />
          </div>
          {bb ? (
            <div className="bloat">
              <div className={`bloat__grade bloat__grade--${gradeLevel(bb.grade)}`} aria-label={t("Nota {grade}", { grade: bb.grade })}>
                <span className="tile__label">{t("Bufferbloat")}</span>
                <span className="bloat__letter">{bb.grade}</span>
                <span className="muted small">{t("+{increase_ms} ms com carga", { increase_ms: br(bb.increase_ms, 0) })}</span>
              </div>
              <div className="bloat__bars">
                {[
                  { label: t("Ociosa"), v: bb.idle_ms },
                  { label: t("Baixando"), v: bb.download_ms },
                  { label: t("Enviando"), v: bb.upload_ms },
                ].map((x) => {
                  const top = Math.max(bb.idle_ms, bb.download_ms ?? 0, bb.upload_ms ?? 0, 1);
                  const inc = x.v != null ? x.v - bb.idle_ms : 0;
                  const lv = inc < 30 ? "ok" : inc < 200 ? "warn" : "crit";
                  return (
                    <div key={x.label} className="bloat__row">
                      <span className="muted">{x.label}</span>
                      <span className="bloat__track">
                        {x.v != null && <span className={`bloat__fill bloat__fill--${lv}`} style={{ width: `${Math.max(2, (x.v / top) * 100)}%` }} />}
                      </span>
                      <span className="mono">{x.v != null ? `${br(x.v, 0)} ms` : "—"}</span>
                    </div>
                  );
                })}
                <span className="muted small">{t("Ping a 1.1.1.1 durante cada fase. Nota de A+ (até 5 ms a mais) a F (400 ms ou mais).")}</span>
              </div>
            </div>
          ) : (
            <p className="muted">{t("Bufferbloat não medido: o ping (ICMP) até 1.1.1.1 não respondeu.")}</p>
          )}
          <FindingList findings={bb ? [bb.finding] : []} />
          <div className="toolbar">
            <SaveHistory kind="speed" title={t("Velocidade{v0}", { v0: res.server ? ` · ${res.server}` : "" })} metrics={metrics} data={() => res} />
          </div>
        </>
      )}
    </Section>
  );
}
