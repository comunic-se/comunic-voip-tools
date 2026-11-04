import { useState } from "react";
import { Loader2, Play } from "lucide-react";
import { core, testes, br, errorText, type AlgResult, type HeuristicResult, type Level, type Metric } from "../../lib/core";
import { FindingList, InlineForm, Pill, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

const statusLevel = (alg: boolean | null, status: string): Level => (alg === true ? "critical" : alg === false || status === "Sem NAT" ? "ok" : "warning");

/** SIP ALG: conclusivo com o Servidor Comunic e heurístico contra o PABX do cliente. */
export function SipAlg() {
  return (
    <div className="page">
      <Conclusivo />
      <Heuristico />
    </div>
  );
}

function Conclusivo() {
  const [busy, setBusy] = useState(false);
  const [res, setRes] = useState<AlgResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    setBusy(true);
    setErr(null);
    try {
      setRes(await core.sipAlgStatus());
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "alg", label: "SIP ALG", value: res.alg_detected == null ? null : res.alg_detected ? 1 : 0, unit: "", better: "lower" },
          ...res.tests.map((t): Metric => ({ key: `rtt:${t.transport}`, label: `Resposta ${t.transport}`, value: t.rtt_ms, unit: "ms", better: "lower" })),
        ]
      : [];
  return (
    <Section
      id="t-alg"
      title="SIP ALG com o Servidor Comunic"
      subtitle="Conclusivo: um INVITE com SDP vai por UDP e TCP na 5060 e o servidor devolve exatamente o que recebeu. Qualquer diferença foi reescrita no caminho."
      actions={
        <button type="button" className="btn btn--primary" onClick={run} disabled={busy}>
          {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />} {res ? "Testar de novo" : "Testar"}
        </button>
      }
    >
      {err && <p className="error">{err}</p>}
      {!res && !busy && !err && <p className="muted">Leva até 8 segundos.</p>}
      {busy && !res && <p className="muted">Enviando INVITE por UDP e TCP…</p>}
      {res && (
        <>
          <div className="tiles tiles--4">
            <Tile label="SIP ALG" level={statusLevel(res.alg_detected, res.status)} value={res.status} sub={res.server} />
            <Tile label="IP local" mono value={res.local ?? "—"} level={res.local ? "ok" : "no_data"} />
            <Tile label="Visto pelo servidor" mono value={res.public ?? "—"} level={res.public ? "ok" : "no_data"} sub={res.public && res.local && res.public !== res.local ? "com NAT" : undefined} />
            <Tile
              label="Transportes"
              level={res.tests.every((t) => t.ok) ? "ok" : res.tests.some((t) => t.ok) ? "warning" : "critical"}
              value={res.tests.map((t) => `${t.transport} ${t.ok ? "✓" : "✕"}`).join("  ")}
            />
          </div>
          <FindingList findings={[res.finding]} />
          <div className="alg-tests">
            {res.tests.map((t) => (
              <div key={t.transport} className="card">
                <div className="card__head">
                  <div className="card__titles">
                    <h3 className="strong">{t.transport}/{t.port}</h3>
                    <span className="muted small">
                      {t.ok ? `resposta em ${br(t.rtt_ms, 0)} ms${t.seen_from ? ` · visto como ${t.seen_from}` : ""}` : t.error}
                    </span>
                  </div>
                  <Pill level={!t.ok ? "warning" : t.modified ? "critical" : "ok"}>{!t.ok ? "Sem resposta" : t.modified ? (t.sdp_modified ? "SDP reescrito" : "Cabeçalhos reescritos") : "Íntegro"}</Pill>
                </div>
                {t.diff.length > 0 && (
                  <pre className="diff" aria-label="Diferenças">
                    {t.diff.map((l, i) => (
                      <span key={i} className={l.startsWith("+") ? "diff__add" : "diff__del"}>{l + "\n"}</span>
                    ))}
                  </pre>
                )}
                {t.ok && !t.modified && <p className="muted small">Cabeçalhos e SDP chegaram idênticos ao enviado.</p>}
              </div>
            ))}
          </div>
          <div className="toolbar">
            <SaveHistory kind="sipalg" title="SIP ALG · Servidor Comunic" metrics={metrics} data={() => res} />
          </div>
        </>
      )}
    </Section>
  );
}

function Heuristico() {
  const [host, setHost] = useState("");
  const [port, setPort] = useState(5060);
  const [busy, setBusy] = useState(false);
  const [res, setRes] = useState<HeuristicResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    if (!host.trim()) return setErr("Informe o endereço do PABX.");
    setBusy(true);
    setErr(null);
    try {
      setRes(await testes.sipAlgHeuristic(host.trim(), port || 5060));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const metrics = (): Metric[] =>
    res
      ? [
          { key: "alg", label: "SIP ALG", value: res.alg_detected == null ? null : res.alg_detected ? 1 : 0, unit: "", better: "lower" },
          ...res.tests.map((t): Metric => ({ key: `rtt:${t.transport}`, label: `Resposta ${t.transport}`, value: t.rtt_ms, unit: "ms", better: "lower" })),
        ]
      : [];
  return (
    <Section
      id="t-alg-pabx"
      title="SIP ALG até o seu PABX"
      subtitle="Heurístico: envia OPTIONS ao PABX por UDP e TCP e confere se o Via e o Call-ID voltaram iguais. Útil quando a saída para o Servidor Comunic está bloqueada."
    >
      <InlineForm onSubmit={run}>
        <label className="field grow-2">
          <span>PABX ou servidor SIP</span>
          <input className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="pabx.cliente.com.br ou 200.0.0.10" />
        </label>
        <label className="field field--narrow">
          <span>Porta</span>
          <input className="input mono" type="number" min={1} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value))} />
        </label>
        <button type="submit" className="btn btn--primary" disabled={busy}>
          {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />} Testar
        </button>
      </InlineForm>
      {err && <p className="error">{err}</p>}
      {res && (
        <>
          <div className="tiles tiles--4">
            <Tile label="SIP ALG" level={statusLevel(res.alg_detected, res.status)} value={res.status} sub={res.target} />
            <Tile label="IP local" mono value={res.local ?? "—"} level={res.local ? "ok" : "no_data"} />
            <Tile label="Visto pelo PABX" mono value={res.public ?? "—"} level={res.public ? "ok" : "no_data"} sub={res.nat == null ? "o PABX não informou" : res.nat ? "com NAT" : "sem NAT"} />
            <Tile label="Equipamento" value={res.tests.find((t) => t.agent)?.agent ?? "—"} level={res.tests.some((t) => t.ok) ? "ok" : "warning"} />
          </div>
          <FindingList findings={[res.finding]} />
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Transporte</th>
                  <th>Resposta</th>
                  <th>Via enviado → recebido</th>
                  <th>Call-ID</th>
                  <th className="num">Tempo</th>
                </tr>
              </thead>
              <tbody>
                {res.tests.map((t) => (
                  <tr key={t.transport}>
                    <td className="strong">{t.transport}</td>
                    <td>{t.ok ? t.status : <span className="muted">{t.error}</span>}</td>
                    <td>
                      {t.ok ? (
                        <div className="cell-main">
                          <span className="mono">{t.sent_via}</span>
                          <span className={`mono ${t.via_rewritten ? "txt--crit" : "muted"}`}>{t.via_rewritten ? `→ ${t.recv_via}` : "→ igual"}</span>
                        </div>
                      ) : (
                        "—"
                      )}
                    </td>
                    <td>{t.ok ? <Pill level={t.call_id_rewritten ? "critical" : "ok"}>{t.call_id_rewritten ? "Reescrito" : "Igual"}</Pill> : "—"}</td>
                    <td className="num mono">{t.rtt_ms != null ? `${br(t.rtt_ms, 0)} ms` : "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="toolbar">
            <SaveHistory kind="sipalg" title={`SIP ALG · ${res.target}`} metrics={metrics} data={() => res} />
          </div>
        </>
      )}
    </Section>
  );
}
