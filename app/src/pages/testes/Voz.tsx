import { useState } from "react";
import { Play, Square } from "lucide-react";
import { core, servidor, br, errorText, newJob, type EchoDirection, type EchoResult, type Level, type Metric } from "../../lib/core";
import { t } from "../../i18n";
import { FindingList, Progress, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

const durations = [
  { s: 15, label: "15 s" },
  { s: 30, label: "30 s" },
  { s: 60, label: "1 min" },
];

const lossLevel = (p: number): Level => (p >= 3 ? "critical" : p >= 1 ? "warning" : "ok");

function DirectionTile({ label, d }: { label: string; d: EchoDirection | null }) {
  if (!d) return <Tile label={label} level="no_data" value="—" />;
  return (
    <Tile
      label={label}
      level={d.quality.finding.level === "ok" ? lossLevel(d.loss_pct) : d.quality.finding.level}
      value={t("MOS {mos}", { mos: br(d.quality.mos, 1) })}
      sub={t("perda {loss}% · jitter {jitter} ms", { loss: br(d.loss_pct, 1), jitter: br(d.jitter_ms, 1) })}
    />
  );
}

/** Voz simulada até o Servidor Comunic e de volta: qualidade de envio e de recebimento separadas, e DSCP. */
export function Voz() {
  const [secs, setSecs] = useState(15);
  const [job, setJob] = useState<string | null>(null);
  const [sent, setSent] = useState(0);
  const [res, setRes] = useState<EchoResult | null>(null);
  const [err, setErr] = useState<string | null>(null);

  async function start() {
    const id = newJob("rtp");
    setJob(id);
    setErr(null);
    setRes(null);
    setSent(0);
    try {
      setRes(await servidor.startRtpEcho(secs, true, id, (e) => setSent(e.sent)));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
    }
  }

  const running = job != null;
  const total = secs * 50;
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "mos_up", label: t("MOS envio"), value: res.up?.quality.mos ?? null, unit: "", better: "higher" },
          { key: "mos_down", label: t("MOS recebimento"), value: res.down?.quality.mos ?? null, unit: "", better: "higher" },
          { key: "loss_up", label: t("Perda envio"), value: res.up?.loss_pct ?? null, unit: "%", better: "lower" },
          { key: "loss_down", label: t("Perda recebimento"), value: res.down?.loss_pct ?? null, unit: "%", better: "lower" },
          { key: "jitter_up", label: t("Jitter envio"), value: res.up?.jitter_ms ?? null, unit: "ms", better: "lower" },
          { key: "jitter_down", label: t("Jitter recebimento"), value: res.down?.jitter_ms ?? null, unit: "ms", better: "lower" },
          { key: "rtt", label: t("Ida e volta"), value: res.rtt_avg_ms, unit: "ms", better: "lower" },
          ...(res.dscp_sent != null && res.dscp_at_server != null
            ? [{ key: "dscp", label: t("DSCP EF"), value: res.dscp_at_server === 46 ? 1 : 0, unit: "", better: "higher" } as Metric]
            : []),
        ]
      : [];

  const dscp = (): { value: string; level: Level; sub?: string } => {
    if (!res) return { value: "—", level: "no_data" };
    if (res.dscp_sent == null) return { value: t("Não testado"), level: "no_data", sub: t("o sistema não marca sem política de QoS") };
    if (res.dscp_at_server == null) return { value: "—", level: "no_data" };
    return res.dscp_at_server === 46
      ? { value: t("EF preservado"), level: "ok", sub: t("saiu e chegou com 46") }
      : { value: t("Chegou {dscp}", { dscp: res.dscp_at_server }), level: "warning", sub: t("saiu com 46 (EF)") };
  };
  const d = dscp();

  return (
    <div className="page">
      <Section
        id="t-voz"
        title={t("Voz com o Servidor Comunic")}
        subtitle={t("Simula uma chamada G.711 (50 pacotes por segundo) até o Servidor Comunic e de volta. Separa a qualidade do envio (computador → internet) da do recebimento, e confere se a marcação de voz (DSCP EF) sobrevive ao caminho.")}
        actions={
          <>
            <div className="segmented" role="radiogroup" aria-label={t("Duração")}>
              {durations.map((o) => (
                <button key={o.s} type="button" role="radio" aria-checked={secs === o.s} disabled={running} className="segmented__opt" onClick={() => setSecs(o.s)}>
                  {o.label}
                </button>
              ))}
            </div>
            {running ? (
              <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
                <Square size={14} aria-hidden />{" "}{t("Parar")}
              </button>
            ) : (
              <button type="button" className="btn btn--primary" onClick={start}>
                <Play size={15} aria-hidden /> {res ? t("Testar de novo") : t("Iniciar")}
              </button>
            )}
          </>
        }
      >
        {!running && !res && !err && (
          <p className="muted">{t("Usa as portas UDP 7000 e 16384 do Servidor Comunic. Leva o tempo escolhido e mais 2 segundos.")}</p>
        )}
        {running && <Progress value={sent / total} label={sent ? t("Enviando voz… {done} de {secs} s", { done: Math.floor(sent / 50), secs }) : t("Conectando ao Servidor Comunic…")} />}
        {err && <p className="error">{err}</p>}
        {res && (
          <>
            <div className="tiles tiles--4">
              <DirectionTile label={t("Envio")} d={res.up} />
              <DirectionTile label={t("Recebimento")} d={res.down} />
              <Tile
                label={t("Ida e volta")}
                level={res.rtt_avg_ms == null ? "no_data" : res.rtt_avg_ms >= 300 ? "warning" : "ok"}
                value={res.rtt_avg_ms == null ? "—" : `${br(res.rtt_avg_ms, 0)} ms`}
                sub={res.rtt_max_ms == null ? undefined : t("máx. {ms} ms", { ms: br(res.rtt_max_ms, 0) })}
              />
              <Tile label="DSCP" level={d.level} value={d.value} sub={d.sub} />
            </div>
            <p className="muted small">
              {t("{sent} pacotes enviados · {received} chegaram ao servidor · {echoed} voltaram", { sent: res.sent, received: res.server_received, echoed: res.echoed })}
              {res.reordered_up ? t(" · {n} fora de ordem", { n: res.reordered_up }) : ""}
              {res.public ? t(" · visto pelo servidor como {addr}", { addr: res.public }) : ""}
            </p>
            <FindingList findings={res.findings} />
            <div className="toolbar">
              <SaveHistory kind="rtp" title={t("Voz (RTP) · Servidor Comunic")} metrics={metrics} data={() => res} />
            </div>
          </>
        )}
      </Section>
    </div>
  );
}
