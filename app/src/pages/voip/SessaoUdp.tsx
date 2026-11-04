import { useState } from "react";
import { Check, Play, Square, X } from "lucide-react";
import { core, voip, duration, errorText, newJob, type Metric, type NatResult, type SessionEvent, type UdpSessionResult } from "../../lib/core";
import { FindingList, Progress, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

const limits = [
  { s: 60, label: "Até 1 min", total: 105 },
  { s: 120, label: "Até 2 min", total: 315 },
  { s: 300, label: "Até 5 min", total: 795 },
];

/** Tipo de NAT e por quanto tempo o roteador mantém a sessão UDP sem tráfego. */
export function SessaoUdp() {
  const [max, setMax] = useState(120);
  const [job, setJob] = useState<string | null>(null);
  const [wait, setWait] = useState<Extract<SessionEvent, { event: "waiting" }> | null>(null);
  const [probes, setProbes] = useState<[number, boolean][]>([]);
  const [res, setRes] = useState<UdpSessionResult | null>(null);
  const [nat, setNat] = useState<NatResult | null>(null);
  const [err, setErr] = useState<string | null>(null);

  async function start() {
    const id = newJob("sessao");
    setJob(id);
    setErr(null);
    setRes(null);
    setProbes([]);
    setWait(null);
    voip.natType().then(setNat).catch(() => setNat(null));
    try {
      setRes(
        await voip.startUdpSession(max, id, (e) => {
          if (e.event === "waiting") setWait(e);
          else setProbes((p) => [...p, [e.idle_s, e.kept]]);
        }),
      );
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
      setWait(null);
    }
  }

  const running = job != null;
  const total = limits.find((l) => l.s === max)?.total ?? 1;
  const done = probes.reduce((a, [s]) => a + s, 0) + (wait ? wait.idle_s - wait.left_s : 0);
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "kept", label: "Sessão mantida", value: res.kept_s, unit: "s", better: "higher" },
          { key: "expired", label: "Sessão caiu em", value: res.expired_s, unit: "s", better: "higher" },
        ]
      : [];

  return (
    <div className="page">
      <Section
        id="v-nat"
        title="NAT e sessão UDP"
        subtitle="Mede por quanto tempo o roteador mantém a porta UDP aberta sem tráfego. Se fechar antes do keep-alive do telefone, as chamadas param de chegar no ramal."
        actions={
          <>
            <div className="segmented" role="radiogroup" aria-label="Espera máxima">
              {limits.map((l) => (
                <button key={l.s} type="button" role="radio" aria-checked={max === l.s} disabled={running} className="segmented__opt" onClick={() => setMax(l.s)}>
                  {l.label}
                </button>
              ))}
            </div>
            {running ? (
              <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
                <Square size={14} aria-hidden /> Parar
              </button>
            ) : (
              <button type="button" className="btn btn--primary" onClick={start}>
                <Play size={15} aria-hidden /> {res ? "Testar de novo" : "Iniciar"}
              </button>
            )}
          </>
        }
      >
        {!running && !res && !err && (
          <p className="muted">
            Fica em silêncio por 15 s, 30 s, 60 s… e confere com um servidor STUN se o IP:porta público continua o mesmo. Leva até {duration(total)}; o computador pode ser usado normalmente.
          </p>
        )}
        {running && (
          <Progress
            value={Math.min(1, done / total)}
            label={wait ? `Silêncio de ${wait.idle_s} s — faltam ${wait.left_s} s (etapa ${wait.step} de ${wait.steps})` : "Descobrindo o IP:porta público…"}
          />
        )}
        {(probes.length > 0 || res) && (
          <ol className="probes" aria-label="Esperas testadas">
            {(res?.probes ?? probes).map(([s, kept]) => (
              <li key={s} className={`probe probe--${kept ? "ok" : "crit"}`}>
                {kept ? <Check size={13} aria-hidden /> : <X size={13} aria-hidden />} {duration(s)}
                <span className="sr-only">{kept ? "mantida" : "caiu"}</span>
              </li>
            ))}
          </ol>
        )}
        {err && <p className="error">{err}</p>}
        {res && (
          <>
            <div className="tiles tiles--4">
              <Tile
                label="Sessão UDP"
                level={res.expired_s ? "warning" : res.kept_s ? "ok" : "no_data"}
                value={res.expired_s ? `cai em ≤ ${res.expired_s} s` : res.kept_s ? `≥ ${res.kept_s} s` : "—"}
                sub={res.expired_s && res.kept_s ? `mantida por ${res.kept_s} s` : undefined}
              />
              <Tile label="Tipo de NAT" level={nat?.finding.level ?? "no_data"} value={nat?.endpoint_independent == null ? "—" : nat.endpoint_independent ? "Cone" : "Simétrico"} sub={nat?.finding.title} />
              <Tile label="IP local" mono level={res.local ? "ok" : "no_data"} value={res.local ?? "—"} />
              <Tile label="IP público" mono level={res.public ? "ok" : "no_data"} value={res.public ?? "—"} sub={res.port_preserved ? "mantém a porta de origem" : undefined} />
            </div>
            <FindingList findings={[res.finding, ...(nat ? [nat.finding] : [])]} />
            <div className="toolbar">
              <SaveHistory kind="udp_session" title="Sessão UDP" metrics={metrics} data={() => ({ res, nat })} />
            </div>
          </>
        )}
      </Section>
    </div>
  );
}
