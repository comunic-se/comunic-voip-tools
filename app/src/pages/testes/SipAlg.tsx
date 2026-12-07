import { useState } from "react";
import { Loader2, Play } from "lucide-react";
import { core, testes, br, errorText, type AlgResult, type HeuristicResult, type Level, type Metric } from "../../lib/core";
import { FindingList, InlineForm, Pill, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";
import { t } from "../../i18n";

const statusLevel = (alg: boolean | null, nat?: boolean | null): Level => (alg === true ? "critical" : alg === false || nat === false ? "ok" : "warning");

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
          { key: "alg", label: t("SIP ALG"), value: res.alg_detected == null ? null : res.alg_detected ? 1 : 0, unit: "", better: "lower" },
          ...res.tests.map((tst): Metric => ({ key: `rtt:${tst.transport}`, label: t("Resposta {transport}", { transport: tst.transport }), value: tst.rtt_ms, unit: "ms", better: "lower" })),
        ]
      : [];
  return (
    <Section
      id="t-alg"
      title={t("SIP ALG com o Servidor Comunic")}
      subtitle={t("Conclusivo: um INVITE com SDP vai por UDP e TCP na 5060 e o servidor devolve exatamente o que recebeu. Qualquer diferença foi reescrita no caminho.")}
      actions={
        <button type="button" className="btn btn--primary" onClick={run} disabled={busy}>
          {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />} {res ? t("Testar de novo") : t("Testar")}
        </button>
      }
    >
      {err && <p className="error">{err}</p>}
      {!res && !busy && !err && <p className="muted">{t("Leva até 8 segundos.")}</p>}
      {busy && !res && <p className="muted">{t("Enviando INVITE por UDP e TCP…")}</p>}
      {res && (
        <>
          <div className="tiles tiles--4">
            <Tile label={t("SIP ALG")} level={statusLevel(res.alg_detected)} value={res.status} sub={t(res.server)} />
            <Tile label={t("IP local")} mono value={res.local ?? "—"} level={res.local ? "ok" : "no_data"} />
            <Tile label={t("Visto pelo servidor")} mono value={res.public ?? "—"} level={res.public ? "ok" : "no_data"} sub={res.public && res.local && res.public !== res.local ? t("com NAT") : undefined} />
            <Tile
              label={t("Transportes")}
              level={res.tests.every((tst) => tst.ok) ? "ok" : res.tests.some((tst) => tst.ok) ? "warning" : "critical"}
              value={res.tests.map((tst) => `${tst.transport} ${tst.ok ? "✓" : "✕"}`).join("  ")}
            />
          </div>
          <FindingList findings={[res.finding]} />
          <div className="alg-tests">
            {res.tests.map((tst) => (
              <div key={tst.transport} className="card">
                <div className="card__head">
                  <div className="card__titles">
                    <h3 className="strong">{tst.transport}/{tst.port}</h3>
                    <span className="muted small">
                      {tst.ok ? t("resposta em {rtt_ms} ms{v1}", { rtt_ms: br(tst.rtt_ms, 0), v1: tst.seen_from ? t(" · visto como {seen_from}", { seen_from: tst.seen_from }) : "" }) : tst.error}
                    </span>
                  </div>
                  <Pill level={!tst.ok ? "warning" : tst.modified ? "critical" : "ok"}>{!tst.ok ? t("Sem resposta") : tst.modified ? (tst.sdp_modified ? t("SDP reescrito") : t("Cabeçalhos reescritos")) : t("Íntegro")}</Pill>
                </div>
                {tst.diff.length > 0 && (
                  <pre className="diff" aria-label={t("Diferenças")}>
                    {tst.diff.map((l, i) => (
                      <span key={i} className={l.startsWith("+") ? "diff__add" : "diff__del"}>{l + "\n"}</span>
                    ))}
                  </pre>
                )}
                {tst.ok && !tst.modified && <p className="muted small">{t("Cabeçalhos e SDP chegaram idênticos ao enviado.")}</p>}
              </div>
            ))}
          </div>
          <div className="toolbar">
            <SaveHistory kind="sipalg" title={t("SIP ALG · Servidor Comunic")} metrics={metrics} data={() => res} />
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
    if (!host.trim()) return setErr(t("Informe o endereço do PABX."));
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
          { key: "alg", label: t("SIP ALG"), value: res.alg_detected == null ? null : res.alg_detected ? 1 : 0, unit: "", better: "lower" },
          ...res.tests.map((tst): Metric => ({ key: `rtt:${tst.transport}`, label: t("Resposta {transport}", { transport: tst.transport }), value: tst.rtt_ms, unit: "ms", better: "lower" })),
        ]
      : [];
  return (
    <Section
      id="t-alg-pabx"
      title={t("SIP ALG até o seu PABX")}
      subtitle={t("Heurístico: envia OPTIONS ao PABX por UDP e TCP e confere se o Via e o Call-ID voltaram iguais. Útil quando a saída para o Servidor Comunic está bloqueada.")}
    >
      <InlineForm onSubmit={run}>
        <label className="field grow-2">
          <span>{t("PABX ou servidor SIP")}</span>
          <input className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder={t("pabx.cliente.com.br ou 200.0.0.10")} />
        </label>
        <label className="field field--narrow">
          <span>{t("Porta")}</span>
          <input className="input mono" type="number" min={1} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value))} />
        </label>
        <button type="submit" className="btn btn--primary" disabled={busy}>
          {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />}{" "}{t("Testar")}
        </button>
      </InlineForm>
      {err && <p className="error">{err}</p>}
      {res && (
        <>
          <div className="tiles tiles--4">
            <Tile label={t("SIP ALG")} level={statusLevel(res.alg_detected, res.nat)} value={res.status} sub={res.target} />
            <Tile label={t("IP local")} mono value={res.local ?? "—"} level={res.local ? "ok" : "no_data"} />
            <Tile label={t("Visto pelo PABX")} mono value={res.public ?? "—"} level={res.public ? "ok" : "no_data"} sub={res.nat == null ? t("o PABX não informou") : res.nat ? t("com NAT") : t("sem NAT")} />
            <Tile label={t("Equipamento")} value={res.tests.find((tst) => tst.agent)?.agent ?? "—"} level={res.tests.some((tst) => tst.ok) ? "ok" : "warning"} />
          </div>
          <FindingList findings={[res.finding]} />
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>{t("Transporte")}</th>
                  <th>{t("Resposta")}</th>
                  <th>{t("Via enviado → recebido")}</th>
                  <th>{t("Call-ID")}</th>
                  <th className="num">{t("Tempo")}</th>
                </tr>
              </thead>
              <tbody>
                {res.tests.map((tst) => (
                  <tr key={tst.transport}>
                    <td className="strong">{tst.transport}</td>
                    <td>{tst.ok ? tst.status : <span className="muted">{tst.error}</span>}</td>
                    <td>
                      {tst.ok ? (
                        <div className="cell-main">
                          <span className="mono">{tst.sent_via}</span>
                          <span className={`mono ${tst.via_rewritten ? "txt--crit" : "muted"}`}>{tst.via_rewritten ? `→ ${tst.recv_via}` : t("→ igual")}</span>
                        </div>
                      ) : (
                        "—"
                      )}
                    </td>
                    <td>{tst.ok ? <Pill level={tst.call_id_rewritten ? "critical" : "ok"}>{tst.call_id_rewritten ? t("Reescrito") : t("Igual")}</Pill> : "—"}</td>
                    <td className="num mono">{tst.rtt_ms != null ? `${br(tst.rtt_ms, 0)} ms` : "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="toolbar">
            <SaveHistory kind="sipalg" title={t("SIP ALG · {target}", { target: res.target })} metrics={metrics} data={() => res} />
          </div>
        </>
      )}
    </Section>
  );
}
