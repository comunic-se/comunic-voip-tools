import { useEffect, useRef, useState } from "react";
import { ClipboardCopy, FileSpreadsheet, Play, Plus, Square, X } from "lucide-react";
import {
  core,
  testes,
  br,
  copyText,
  dateTime,
  errorText,
  newJob,
  type Metric,
  type MtrSnapshot,
  type PingOptions,
  type PingUpdate,
} from "../../lib/core";
import { FindingList, InlineForm, LiveChart, Section } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

/** Milissegundos: uma casa decimal abaixo de 10 ms (rede local), inteiro acima. */
const ms = (v: number | null | undefined) => br(v, v != null && v < 10 ? 1 : 0);

type Kind = "ping" | "mtr";
interface Session {
  id: number;
  kind: Kind;
  target: string;
  ping: PingOptions;
  mtrInterval: number;
}

const intervals = [200, 500, 1000, 2000, 5000];
const quick = ["8.8.8.8", "1.1.1.1", "google.com"];

/** Ping e MTR livres: vários destinos ao mesmo tempo, com opções e cópia no formato WinMTR. */
export function PingMtr() {
  const [kind, setKind] = useState<Kind>("ping");
  const [target, setTarget] = useState("");
  const [interval, setInterval] = useState(1000);
  const [payload, setPayload] = useState(32);
  const [ttl, setTtl] = useState(64);
  const [df, setDf] = useState(false);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const seq = useRef(0);

  function add(t = target) {
    const host = t.trim();
    if (!host) return setErr("Informe o destino (IP ou nome).");
    if (sessions.length >= 8) return setErr("Até 8 testes ao mesmo tempo. Feche um para abrir outro.");
    setErr(null);
    const s: Session = {
      id: ++seq.current,
      kind,
      target: host,
      ping: { interval_ms: interval, payload: Math.max(0, Math.min(65000, payload || 0)), ttl: Math.max(1, Math.min(255, ttl || 64)), dont_fragment: df, count: null },
      mtrInterval: interval,
    };
    setSessions((ss) => [s, ...ss]);
  }

  return (
    <div className="page">
      <Section id="t-ping" title="Ping e MTR" subtitle="Vários destinos ao mesmo tempo, com gráfico ao vivo. Copie o resultado para abrir chamado na operadora.">
        <InlineForm onSubmit={() => add()}>
          <div className="field">
            <span>Teste</span>
            <div className="segmented" role="radiogroup" aria-label="Tipo de teste">
              {(["ping", "mtr"] as Kind[]).map((k) => (
                <button key={k} type="button" role="radio" aria-checked={kind === k} className="segmented__opt" onClick={() => setKind(k)}>
                  {k === "ping" ? "Ping" : "MTR"}
                </button>
              ))}
            </div>
          </div>
          <label className="field grow">
            <span>Destino</span>
            <input className="input mono" value={target} onChange={(e) => setTarget(e.target.value)} placeholder="8.8.8.8, pabx.cliente.com.br" />
          </label>
          <label className="field field--narrow">
            <span>Intervalo</span>
            <select className="input" value={interval} onChange={(e) => setInterval(Number(e.target.value))}>
              {intervals.map((i) => (
                <option key={i} value={i}>{i < 1000 ? `${i} ms` : `${i / 1000} s`}</option>
              ))}
            </select>
          </label>
          {kind === "ping" && (
            <>
              <label className="field field--narrow">
                <span>Tamanho (bytes)</span>
                <input className="input mono" type="number" min={0} max={65000} value={payload} onChange={(e) => setPayload(Number(e.target.value))} />
              </label>
              <label className="field field--narrow">
                <span>TTL</span>
                <input className="input mono" type="number" min={1} max={255} value={ttl} onChange={(e) => setTtl(Number(e.target.value))} />
              </label>
              <label className="check check--field">
                <input type="checkbox" checked={df} onChange={(e) => setDf(e.target.checked)} />
                Não fragmentar
              </label>
            </>
          )}
          <button type="submit" className="btn btn--primary">
            <Plus size={15} aria-hidden /> Iniciar
          </button>
        </InlineForm>
        <div className="chips chips--presets">
          <span className="muted small">Rápido:</span>
          {quick.map((q) => (
            <button key={q} type="button" className="chip chip--button mono" onClick={() => add(q)}>
              {q}
            </button>
          ))}
        </div>
        {err && <p className="error">{err}</p>}
        {!sessions.length && <p className="muted">Cada destino abre um cartão. Os testes continuam rodando enquanto você navega pelas outras abas.</p>}
      </Section>
      <div className="sessions">
        {sessions.map((s) => (
          <SessionCard key={s.id} s={s} onClose={() => setSessions((ss) => ss.filter((x) => x.id !== s.id))} />
        ))}
      </div>
    </div>
  );
}

/** Roda um teste contínuo enquanto `running`; para ao desmontar. */
function useStream<T>(start: (job: string, on: (e: T) => void) => Promise<void>) {
  const [running, setRunning] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const [startedAt, setStartedAt] = useState(Date.now());
  const job = useRef<string | null>(null);
  const on = useRef<(e: T) => void>(() => {});
  useEffect(() => {
    if (!running) return;
    const id = newJob("livre");
    job.current = id;
    setErr(null);
    setStartedAt(Date.now());
    start(id, (e) => on.current(e))
      .catch((e) => setErr(errorText(e)))
      .finally(() => {
        if (job.current === id) setRunning(false);
      });
    return () => void core.cancelJob(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running]);
  return { running, setRunning, err, startedAt, on };
}

function CardHead(props: { s: Session; running: boolean; onToggle: () => void; onClose: () => void; sub: string; children?: React.ReactNode }) {
  return (
    <header className="session__head">
      <span className={`badge ${props.s.kind === "ping" ? "badge--accent" : "badge--alt"}`}>{props.s.kind === "ping" ? "PING" : "MTR"}</span>
      <div className="session__title">
        <h3 className="display-23 mono">{props.s.target}</h3>
        <span className="muted small">{props.sub}</span>
      </div>
      <span className={`live${props.running ? " live--on" : ""}`}>{props.running ? "Ao vivo" : "Parado"}</span>
      <button type="button" className="icon-btn" onClick={props.onToggle} aria-label={props.running ? "Parar" : "Recomeçar"} title={props.running ? "Parar" : "Recomeçar (zera os números)"}>
        {props.running ? <Square size={14} aria-hidden /> : <Play size={15} aria-hidden />}
      </button>
      {props.children}
      <button type="button" className="icon-btn" onClick={props.onClose} aria-label="Fechar" title="Fechar">
        <X size={16} aria-hidden />
      </button>
    </header>
  );
}

function CopyButtons({ text, csv }: { text: () => string; csv: () => string }) {
  const [done, setDone] = useState<string | null>(null);
  const copy = async (what: string, f: () => string) => {
    setDone((await copyText(f())) ? what : "Não foi possível copiar");
    setTimeout(() => setDone(null), 1800);
  };
  return (
    <>
      <button type="button" className="icon-btn" onClick={() => copy("Texto copiado", text)} aria-label="Copiar como texto" title="Copiar como texto (formato WinMTR)">
        <ClipboardCopy size={15} aria-hidden />
      </button>
      <button type="button" className="icon-btn" onClick={() => copy("CSV copiado", csv)} aria-label="Copiar como CSV" title="Copiar como CSV (Excel)">
        <FileSpreadsheet size={15} aria-hidden />
      </button>
      <span className="copied" role="status">{done}</span>
    </>
  );
}

function SessionCard({ s, onClose }: { s: Session; onClose: () => void }) {
  return s.kind === "ping" ? <PingCard s={s} onClose={onClose} /> : <MtrCard s={s} onClose={onClose} />;
}

const lvl = (ok: boolean, warn: boolean) => (ok ? "ok" : warn ? "warning" : "critical");

function PingCard({ s, onClose }: { s: Session; onClose: () => void }) {
  const [last, setLast] = useState<PingUpdate | null>(null);
  const [series, setSeries] = useState<(number | null)[]>([]);
  const all = useRef<(number | null)[]>([]);
  const st = useStream<PingUpdate>((job, on) => testes.startPing(s.target, s.ping, job, on));
  st.on.current = (u) => {
    if (u.seq === 1) all.current = [];
    all.current.push(u.rtt_ms);
    if (all.current.length > 86_400) all.current.shift();
    setLast(u);
    setSeries((v) => [...(u.seq === 1 ? [] : v.slice(-59)), u.rtt_ms]);
  };
  const o = s.ping;
  const sub = `a cada ${o.interval_ms < 1000 ? `${o.interval_ms} ms` : `${o.interval_ms / 1000} s`} · ${o.payload} bytes · TTL ${o.ttl}${o.dont_fragment ? " · DF" : ""}`;
  const text = () =>
    last
      ? [
          `Ping ${s.target} — ${dateTime(st.startedAt)} (${sub})`,
          `Enviados ${last.sent} · Recebidos ${last.received} · Perda ${br(last.loss_pct, 1)}%`,
          `Latência mín ${ms(last.best_ms)} · média ${ms(last.avg_ms)} · máx ${ms(last.worst_ms)} ms · Jitter ${br(last.jitter_ms, 1)} ms · MOS ${br(last.mos, 1)}`,
          "Comunic - Voip Tools",
        ].join("\n")
      : "";
  const csv = () => ["sequencia;latencia_ms", ...all.current.map((v, i) => `${i + 1};${v == null ? "perdido" : br(v, 2)}`)].join("\n");
  const metrics = (): Metric[] =>
    last
      ? [
          { key: "loss", label: "Perda", value: last.loss_pct, unit: "%", better: "lower" },
          { key: "avg", label: "Latência média", value: last.avg_ms, unit: "ms", better: "lower" },
          { key: "worst", label: "Latência máxima", value: last.worst_ms, unit: "ms", better: "lower" },
          { key: "jitter", label: "Jitter", value: last.jitter_ms, unit: "ms", better: "lower" },
          { key: "mos", label: "MOS G.711", value: last.mos, unit: "", better: "higher" },
        ]
      : [];
  return (
    <article className="session panel">
      <CardHead s={s} sub={sub} running={st.running} onToggle={() => st.setRunning(!st.running)} onClose={onClose}>
        <CopyButtons text={text} csv={csv} />
      </CardHead>
      {st.err && <p className="error">{st.err}</p>}
      <LiveChart values={series} floor={10} />
      {last ? (
        <div className="stats">
          <Stat label="Última" value={last.rtt_ms != null ? `${ms(last.rtt_ms)} ms` : "Perdido"} level={last.rtt_ms != null ? "ok" : "critical"} />
          <Stat label="Média" value={`${ms(last.avg_ms)} ms`} sub={`${ms(last.best_ms)}–${ms(last.worst_ms)}`} level={lvl((last.avg_ms ?? 0) < 100, (last.avg_ms ?? 0) < 150)} />
          <Stat label="Perda" value={`${br(last.loss_pct, 1)}%`} sub={`${last.received}/${last.sent}`} level={lvl(last.loss_pct < 1, last.loss_pct < 2)} />
          <Stat label="Jitter" value={`${br(last.jitter_ms, 1)} ms`} level={lvl(last.jitter_ms < 20, last.jitter_ms < 30)} />
          <Stat label="MOS" value={br(last.mos, 1)} sub={last.mos_label ?? undefined} level={last.mos == null ? "no_data" : lvl(last.mos >= 4, last.mos >= 3.6)} />
        </div>
      ) : (
        !st.err && <p className="muted">Enviando pacotes…</p>
      )}
      <footer className="session__foot">
        <SaveHistory kind="ping" title={`Ping ${s.target}`} metrics={metrics} data={() => ({ options: s.ping, last, samples: all.current.slice(-3600) })} disabled={!last} />
      </footer>
    </article>
  );
}

function Stat(props: { label: string; value: string; sub?: string; level: string }) {
  return (
    <div className={`stat stat--${props.level}`}>
      <span className="stat__label">{props.label}</span>
      <span className="stat__value">{props.value}</span>
      {props.sub && <span className="stat__sub">{props.sub}</span>}
    </div>
  );
}

/** Tabela no formato do WinMTR, para colar em chamados. */
function winMtr(m: MtrSnapshot) {
  const W = 46;
  const line = "|" + "-".repeat(W + 50) + "|";
  const cell = (v: string, n = 6) => v.padStart(n);
  const rows = m.hops.map((h) => {
    const name = (h.host ? `${h.host} (${h.addr})` : h.addr ?? "Sem resposta do salto").slice(0, W);
    return `|${name.padStart(W)} -${cell(br(h.loss_pct, 0), 4)} |${cell(String(h.sent))}|${cell(String(h.received))}|${cell(ms(h.best_ms))}|${cell(ms(h.avg_ms))}|${cell(ms(h.worst_ms))}|${cell(ms(h.last_ms))}|`;
  });
  return [
    line,
    "|" + "MTR · Comunic - Voip Tools".padStart(W + 12).padEnd(W + 50) + "|",
    "|" + "Host".padStart(W) + " -   % |  Sent |  Recv |  Best |  Avrg |  Wrst |  Last |",
    line,
    ...rows,
    "|" + "_".repeat(W + 50) + "|",
  ].join("\n");
}

function MtrCard({ s, onClose }: { s: Session; onClose: () => void }) {
  const [last, setLast] = useState<MtrSnapshot | null>(null);
  const st = useStream<MtrSnapshot>((job, on) => testes.startMtr(s.target, s.mtrInterval, job, on));
  st.on.current = setLast;
  const sub = `rodada a cada ${s.mtrInterval < 1000 ? `${s.mtrInterval} ms` : `${s.mtrInterval / 1000} s`}${last ? ` · ${last.round} rodadas` : ""}`;
  const text = () => (last ? `MTR ${s.target} — ${dateTime(st.startedAt)}\n${winMtr(last)}` : "");
  const csv = () =>
    last
      ? [
          "salto;endereco;nome;perda_pct;enviados;recebidos;melhor_ms;media_ms;pior_ms;ultimo_ms;jitter_ms",
          ...last.hops.map((h) =>
            [h.ttl, h.addr ?? "", h.host ?? "", br(h.loss_pct, 1), h.sent, h.received, br(h.best_ms, 1), br(h.avg_ms, 1), br(h.worst_ms, 1), br(h.last_ms, 1), br(h.jitter_ms, 1)].join(";"),
          ),
        ].join("\n")
      : "";
  const dest = last?.hops.at(-1);
  const metrics = (): Metric[] =>
    dest
      ? [
          { key: "loss", label: "Perda no destino", value: dest.loss_pct, unit: "%", better: "lower" },
          { key: "avg", label: "Latência média", value: dest.avg_ms, unit: "ms", better: "lower" },
          { key: "worst", label: "Latência máxima", value: dest.worst_ms, unit: "ms", better: "lower" },
          { key: "jitter", label: "Jitter", value: dest.jitter_ms, unit: "ms", better: "lower" },
          { key: "hops", label: "Saltos", value: last!.hops.length, unit: "", better: "lower" },
        ]
      : [];
  return (
    <article className="session session--wide panel">
      <CardHead s={s} sub={sub} running={st.running} onToggle={() => st.setRunning(!st.running)} onClose={onClose}>
        <CopyButtons text={text} csv={csv} />
      </CardHead>
      {st.err && <p className="error">{st.err}</p>}
      {!last && !st.err && <p className="muted">Descobrindo o caminho…</p>}
      {last && (
        <>
          <div className="table-wrap">
            <table className="table table--dense">
              <thead>
                <tr>
                  <th className="num">#</th>
                  <th>Salto</th>
                  <th className="num">Perda</th>
                  <th className="num">Env.</th>
                  <th className="num">Últ.</th>
                  <th className="num">Méd.</th>
                  <th className="num">Mín.</th>
                  <th className="num">Máx.</th>
                  <th className="num">Jitter</th>
                  <th className="bar-col" aria-label="Latência média" />
                </tr>
              </thead>
              <tbody>
                {last.hops.map((h) => {
                  const max = Math.max(1, ...last.hops.map((x) => x.worst_ms ?? 0));
                  return (
                    <tr key={h.ttl} className={h.loss_pct >= 10 && h.received > 0 ? "row--warn" : undefined}>
                      <td className="num">{h.ttl}</td>
                      <td>
                        <div className="cell-main">
                          <span className="mono">{h.addr ?? "???"}</span>
                          {h.host && <span className="muted">{h.host}</span>}
                        </div>
                      </td>
                      <td className="num">{br(h.loss_pct, 0)}%</td>
                      <td className="num">{h.sent}</td>
                      <td className="num mono">{ms(h.last_ms)}</td>
                      <td className="num mono">{ms(h.avg_ms)}</td>
                      <td className="num mono">{ms(h.best_ms)}</td>
                      <td className="num mono">{ms(h.worst_ms)}</td>
                      <td className="num mono">{br(h.jitter_ms, 1)}</td>
                      <td className="bar-col">
                        {h.avg_ms != null && (
                          <span className="hop-bar" title={`${ms(h.best_ms)}–${ms(h.worst_ms)} ms`}>
                            <span className="hop-bar__range" style={{ left: `${((h.best_ms ?? 0) / max) * 100}%`, width: `${Math.max(1, (((h.worst_ms ?? 0) - (h.best_ms ?? 0)) / max) * 100)}%` }} />
                            <span className="hop-bar__avg" style={{ left: `${(h.avg_ms / max) * 100}%` }} />
                          </span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <FindingList findings={last.findings} />
        </>
      )}
      <footer className="session__foot">
        <SaveHistory kind="mtr" title={`MTR ${s.target}`} metrics={metrics} data={() => last} disabled={!dest} />
        <span className="muted small">Perda só no meio do caminho que some no destino é limitação do roteador, não problema.</span>
      </footer>
    </article>
  );
}
