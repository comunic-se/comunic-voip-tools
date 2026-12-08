import { useState } from "react";
import { Play, Square } from "lucide-react";
import { core, br, errorText, newJob, type Codec, type HealthEvent, type HealthResult, type Level } from "../../lib/core";
import { FindingList, Progress, Section, Tile } from "../../components/ui";
import { t, N_, locale } from "../../i18n";

const codecs: { id: Codec; label: string }[] = [
  { id: "g711", label: "G.711" },
  { id: "g722", label: "G.722" },
  { id: "g729", label: "G.729" },
  { id: "opus", label: N_("Opus") },
];

function phase(e: HealthEvent): { label: string; value: number; mbps?: number } {
  if (e.step === "ping") return { label: t("Medindo latência e jitter — {target}", { target: e.target }), value: (e.done / e.total) * 0.25 };
  if (e.phase === "latency") return { label: t("Conectando ao servidor de velocidade"), value: 0.25 + ((e.done ?? 0) / (e.total ?? 1)) * 0.05 };
  if (e.phase === "download") return { label: t("Medindo download"), value: 0.3 + (e.progress ?? 0) * 0.35, mbps: e.mbps };
  return { label: t("Medindo upload"), value: 0.65 + (e.progress ?? 0) * 0.35, mbps: e.mbps };
}

const mosLevel = (m: number | null): Level => (m == null ? "no_data" : m >= 4 ? "ok" : m >= 3.6 ? "warning" : "critical");

/** Saúde da Rede: velocidade, jitter, MOS, buffer recomendado e chamadas simultâneas por codec. */
export function SaudeRede() {
  const [job, setJob] = useState<string | null>(null);
  const [prog, setProg] = useState<{ label: string; value: number; mbps?: number } | null>(null);
  const [res, setRes] = useState<HealthResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [codec, setCodec] = useState<Codec>("g711");

  async function start() {
    const id = newJob("saude");
    setJob(id);
    setErr(null);
    setProg({ label: t("Iniciando"), value: 0 });
    try {
      setRes(await core.runHealth(id, (e) => setProg(phase(e))));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
      setProg(null);
    }
  }

  const c = res?.codecs.find((x) => x.codec === codec);
  const lat = res?.internet.latency_ms ?? null;
  return (
    <Section
      id="t-saude"
      title={t("Saúde da Rede")}
      subtitle={t("Velocidade, qualidade de voz e quantas chamadas simultâneas o link aguenta.")}
      actions={
        <>
          <label className="field field--inline">
            <span>{t("Codec")}</span>
            <select className="input input--sm" value={codec} onChange={(e) => setCodec(e.target.value as Codec)}>
              {codecs.map((c) => (
                <option key={c.id} value={c.id}>{t(c.label)}</option>
              ))}
            </select>
          </label>
          {job ? (
            <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
              <Square size={14} aria-hidden />{" "}{t("Parar")}
            </button>
          ) : (
            <button type="button" className="btn btn--primary" onClick={start}>
              <Play size={15} aria-hidden /> {res ? t("Testar de novo") : t("Testar saúde da rede")}
            </button>
          )}
        </>
      }
    >
      {prog && <Progress value={prog.value} label={prog.mbps != null ? `${prog.label} · ${br(prog.mbps, 1)} Mbps` : prog.label} />}
      {err && <p className="error">{err}</p>}
      {!res && !prog && !err && <p className="muted">{t("Leva cerca de 30 segundos. Durante o teste, evite downloads no computador.")}</p>}
      {res && (
        <>
          <div className="tiles tiles--4">
            <Tile label={t("Download")} level={res.download_mbps ? "ok" : "warning"} value={res.download_mbps ? `${br(res.download_mbps, 1)} Mbps` : t("Falhou")} sub={res.speed_server ? t("Servidor Cloudflare {speed_server}", { speed_server: res.speed_server }) : undefined} />
            <Tile label={t("Upload")} level={res.upload_mbps ? (res.upload_mbps < 1 ? "warning" : "ok") : "warning"} value={res.upload_mbps ? `${br(res.upload_mbps, 1)} Mbps` : t("Falhou")} />
            <Tile label={t("Latência")} level={lat == null ? "no_data" : lat < 100 ? "ok" : lat < 150 ? "warning" : "critical"} value={lat != null ? `${br(lat, 0)} ms` : "—"} sub={t("até {target}", { target: res.internet.target })} />
            <Tile label={t("Jitter")} level={lat == null ? "no_data" : res.internet.jitter_ms < 20 ? "ok" : res.internet.jitter_ms < 30 ? "warning" : "critical"} value={lat == null ? "—" : `${br(res.internet.jitter_ms, 1)} ms`}
              sub={res.gateway ? t("rede local {jitter_ms} ms", { jitter_ms: br(res.gateway.jitter_ms, 1) }) : undefined} />
            <Tile label={t("Perda")} level={res.internet.loss_pct < 1 ? "ok" : res.internet.loss_pct < 2 ? "warning" : "critical"} value={`${br(res.internet.loss_pct, 1)}%`} sub={lat == null ? t("a internet não respondeu ao ping") : undefined} />
            <Tile label={`MOS · ${c?.label}`} level={mosLevel(c?.mos ?? null)} value={c?.mos != null ? br(c.mos, 1) : "—"} sub={c?.mos_label ?? undefined} />
            <Tile label={t("Buffer de jitter")} level={lat == null ? "no_data" : "ok"} value={lat == null ? "—" : `${res.jitter_buffer_ms} ms`} sub={t("Configure no telefone / PABX")} />
            <Tile label={t("Chamadas · {label}", { label: c?.label })} level={c?.calls == null ? "no_data" : c.calls >= 2 ? "ok" : "warning"}
              value={c?.calls != null ? t("{v0} simultâneas", { v0: c.calls.toLocaleString(locale()) }) : "—"} sub={c ? t("{kbps} kbps por chamada", { kbps: br(c.kbps, 1) }) : undefined} />
          </div>
          <FindingList findings={res.findings} />
          {res.errors.length > 0 && !res.download_mbps && <p className="muted">{t("Teste de velocidade: {v1}", { v1: res.errors[0] })}</p>}
        </>
      )}
    </Section>
  );
}
