import { useState } from "react";
import { Check, Play, Square, X } from "lucide-react";
import { core, servidor, voip, duration, errorText, newJob, type Level, type Metric, type NatEvent, type NatResult, type NatServerResult, type SessionEvent, type UdpSessionResult } from "../../lib/core";
import { t, N_ } from "../../i18n";
import { FindingList, Progress, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

const limits = [
  { s: 60, label: N_("Até 1 min"), total: 105 },
  { s: 120, label: N_("Até 2 min"), total: 315 },
  { s: 300, label: N_("Até 5 min"), total: 795 },
];

/** NAT e sessão UDP: com o Servidor Comunic (principal) e, se ele estiver bloqueado, por STUN. */
export function SessaoUdp() {
  return (
    <div className="page">
      <ComServidor />
      <PorStun />
    </div>
  );
}

const serverLimits = [
  { s: 60, label: N_("Até 1 min") },
  { s: 120, label: N_("Até 2 min") },
  { s: 300, label: N_("Até 5 min") },
];

/** O servidor responde depois de N s de silêncio, cada espera num socket próprio e todas em paralelo. */
function ComServidor() {
  const [max, setMax] = useState(120);
  const [job, setJob] = useState<string | null>(null);
  const [wait, setWait] = useState<Extract<NatEvent, { event: "waiting" }> | null>(null);
  const [probes, setProbes] = useState<{ wait_s: number; kept: boolean }[]>([]);
  const [res, setRes] = useState<NatServerResult | null>(null);
  const [err, setErr] = useState<string | null>(null);

  async function start() {
    const id = newJob("nat-servidor");
    setJob(id);
    setErr(null);
    setRes(null);
    setProbes([]);
    setWait(null);
    try {
      setRes(
        await servidor.startNat(max, id, (e) => {
          if (e.event === "waiting") setWait(e);
          else setProbes((p) => [...p, { wait_s: e.wait_s, kept: e.kept }]);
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
  const list = res?.probes ?? [...probes].sort((a, b) => a.wait_s - b.wait_s);
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "kept", label: t("Sessão mantida"), value: res.kept_up_to_s, unit: "s", better: "higher" },
          { key: "expired", label: t("Sessão caiu em"), value: res.dropped_at_s, unit: "s", better: "higher" },
        ]
      : [];
  const session: { value: string; level: Level; sub?: string } | null = !res
    ? null
    : res.dropped_at_s
      ? {
          value: t("cai em ≤ {expired_s} s", { expired_s: res.dropped_at_s }),
          level: res.dropped_at_s <= 60 ? "critical" : res.dropped_at_s <= 120 ? "warning" : "ok",
          sub: res.kept_up_to_s ? t("mantida por {kept_s} s", { kept_s: res.kept_up_to_s }) : undefined,
        }
      : res.kept_up_to_s
        ? { value: `≥ ${res.kept_up_to_s} s`, level: "ok" }
        : { value: "—", level: "no_data" };

  return (
    <Section
      id="v-nat-servidor"
      title={t("NAT e sessão UDP com o Servidor Comunic")}
      subtitle={t("Mede por quanto tempo o roteador mantém a porta UDP aberta sem tráfego: o Servidor Comunic responde depois de 15 s, 30 s, 60 s… de silêncio. Se a porta fechar antes do keep-alive do telefone, as chamadas param de chegar no ramal.")}
      actions={
        <>
          <div className="segmented" role="radiogroup" aria-label={t("Espera máxima")}>
            {serverLimits.map((l) => (
              <button key={l.s} type="button" role="radio" aria-checked={max === l.s} disabled={running} className="segmented__opt" onClick={() => setMax(l.s)}>
                {t(l.label)}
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
        <p className="muted">
          {t("Todas as esperas correm em paralelo: leva cerca de {total}, e o computador pode ser usado normalmente. Usa as portas UDP 7000 e 7001 do Servidor Comunic.", { total: duration(max + 3) })}
        </p>
      )}
      {running && (
        <Progress
          value={wait ? Math.min(1, wait.elapsed_s / Math.max(1, wait.total_s)) : 0}
          label={wait ? t("Aguardando o retorno do servidor — {elapsed_s} de {total_s} s", { elapsed_s: wait.elapsed_s, total_s: wait.total_s }) : t("Conectando ao Servidor Comunic…")}
        />
      )}
      {list.length > 0 && (
        <ol className="probes" aria-label={t("Esperas testadas")}>
          {list.map((p) => (
            <li key={p.wait_s} className={`probe probe--${p.kept ? "ok" : "crit"}`}>
              {p.kept ? <Check size={13} aria-hidden /> : <X size={13} aria-hidden />} {duration(p.wait_s)}
              <span className="sr-only">{p.kept ? t("mantida") : t("caiu")}</span>
            </li>
          ))}
        </ol>
      )}
      {err && <p className="error">{err}</p>}
      {res && session && (
        <>
          <div className="tiles tiles--4">
            <Tile label={t("Sessão UDP")} level={session.level} value={session.value} sub={session.sub} />
            <Tile
              label={t("Tipo de NAT")}
              level={res.symmetric == null ? "no_data" : res.symmetric ? "warning" : "ok"}
              value={res.symmetric == null ? "—" : res.symmetric ? t("Simétrico") : t("Cone")}
              sub={res.open_filtering == null ? undefined : res.open_filtering ? t("filtragem aberta") : t("restrito à porta de destino")}
            />
            <Tile label={t("IP local")} mono level={res.local ? "ok" : "no_data"} value={res.local ?? "—"} />
            <Tile label={t("IP público")} mono level={res.public ? "ok" : "no_data"} value={res.public ?? "—"} sub={res.port_preserved ? t("mantém a porta de origem") : res.port_preserved === false ? t("troca a porta de origem") : undefined} />
          </div>
          <FindingList findings={res.findings} />
          <div className="toolbar">
            <SaveHistory kind="udp_session" title={t("Sessão UDP · Servidor Comunic")} metrics={metrics} data={() => res} />
          </div>
        </>
      )}
    </Section>
  );
}

/** Alternativa por STUN, para quando a saída UDP até o Servidor Comunic estiver bloqueada. */
function PorStun() {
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
          { key: "kept", label: t("Sessão mantida"), value: res.kept_s, unit: "s", better: "higher" },
          { key: "expired", label: t("Sessão caiu em"), value: res.expired_s, unit: "s", better: "higher" },
        ]
      : [];

  return (
    <>
      <Section
        id="v-nat"
        title={t("Sessão UDP por STUN (alternativa)")}
        subtitle={t("Use quando a saída UDP até o Servidor Comunic estiver bloqueada. Menos preciso: roteadores que preservam a porta podem esconder a expiração.")}
        actions={
          <>
            <div className="segmented" role="radiogroup" aria-label={t("Espera máxima")}>
              {limits.map((l) => (
                <button key={l.s} type="button" role="radio" aria-checked={max === l.s} disabled={running} className="segmented__opt" onClick={() => setMax(l.s)}>
                  {t(l.label)}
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
          <p className="muted">
            {t("Fica em silêncio por 15 s, 30 s, 60 s… e confere com um servidor STUN se o IP:porta público continua o mesmo. Leva até {total}; o computador pode ser usado normalmente.", { total: duration(total) })}
          </p>
        )}
        {running && (
          <Progress
            value={Math.min(1, done / total)}
            label={wait ? t("Silêncio de {idle_s} s — faltam {left_s} s (etapa {step} de {steps})", { idle_s: wait.idle_s, left_s: wait.left_s, step: wait.step, steps: wait.steps }) : t("Descobrindo o IP:porta público…")}
          />
        )}
        {(probes.length > 0 || res) && (
          <ol className="probes" aria-label={t("Esperas testadas")}>
            {(res?.probes ?? probes).map(([s, kept]) => (
              <li key={s} className={`probe probe--${kept ? "ok" : "crit"}`}>
                {kept ? <Check size={13} aria-hidden /> : <X size={13} aria-hidden />} {duration(s)}
                <span className="sr-only">{kept ? t("mantida") : t("caiu")}</span>
              </li>
            ))}
          </ol>
        )}
        {err && <p className="error">{err}</p>}
        {res && (
          <>
            <div className="tiles tiles--4">
              <Tile
                label={t("Sessão UDP")}
                level={res.expired_s ? "warning" : res.kept_s ? "ok" : "no_data"}
                value={res.expired_s ? t("cai em ≤ {expired_s} s", { expired_s: res.expired_s }) : res.kept_s ? `≥ ${res.kept_s} s` : "—"}
                sub={res.expired_s && res.kept_s ? t("mantida por {kept_s} s", { kept_s: res.kept_s }) : undefined}
              />
              <Tile label={t("Tipo de NAT")} level={nat?.finding.level ?? "no_data"} value={nat?.endpoint_independent == null ? "—" : nat.endpoint_independent ? t("Cone") : t("Simétrico")} sub={nat?.finding.title} />
              <Tile label={t("IP local")} mono level={res.local ? "ok" : "no_data"} value={res.local ?? "—"} />
              <Tile label={t("IP público")} mono level={res.public ? "ok" : "no_data"} value={res.public ?? "—"} sub={res.port_preserved ? t("mantém a porta de origem") : undefined} />
            </div>
            <FindingList findings={[res.finding, ...(nat ? [nat.finding] : [])]} />
            <div className="toolbar">
              <SaveHistory kind="udp_session" title={t("Sessão UDP")} metrics={metrics} data={() => ({ res, nat })} />
            </div>
          </>
        )}
      </Section>
    </>
  );
}
