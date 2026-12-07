import { useEffect, useMemo, useState } from "react";
import { Play, RefreshCw, Search, Square } from "lucide-react";
import { core, rede, br, errorText, newJob, type Connection, type PortEvent, type PortResult } from "../../lib/core";
import { InlineForm, Pill, Progress, Section } from "../../components/ui";
import { t } from "../../i18n";

/** Teste de portas TCP/UDP/TLS (nc/nmap) e conexões ativas por programa (netstat). */
export function Portas() {
  return (
    <div className="page">
      <TestePortas />
      <Conexoes />
    </div>
  );
}

function TestePortas() {
  const [host, setHost] = useState("");
  const [spec, setSpec] = useState("5060/udp, 5060/tcp, 5061/tls, 3478/udp, 443/tls");
  const [presets, setPresets] = useState<{ name: string; ports: string }[]>([]);
  const [job, setJob] = useState<string | null>(null);
  const [results, setResults] = useState<PortResult[]>([]);
  const [prog, setProg] = useState<{ done: number; total: number } | null>(null);
  const [summary, setSummary] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    rede.portPresets().then(setPresets).catch(() => {});
  }, []);

  async function run() {
    if (!host.trim()) return setErr(t("Informe o host (IP ou nome)."));
    const id = newJob("portas");
    setJob(id);
    setErr(null);
    setSummary(null);
    setResults([]);
    let done = 0;
    const on = (e: PortEvent) => {
      if (e.event === "started") setProg({ done: 0, total: e.total });
      else if (e.event === "result") {
        const { event: _e, ...r } = e;
        done++;
        setProg((p) => (p ? { ...p, done } : p));
        setResults((rs) => [...rs, r].sort((a, b) => a.port - b.port || a.proto.localeCompare(b.proto)));
      } else if (e.event === "finished") setSummary(t("{open} de {total} respondendo · {seconds} s", { open: e.open, total: e.total, seconds: br(e.seconds, 1) }));
      else if (e.event === "failed") setErr(e.message);
    };
    try {
      await rede.testPorts(host, spec, id, on);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setJob(null);
      setProg(null);
    }
  }

  return (
    <Section id="t-portas" title={t("Teste de portas")} subtitle={t("TCP, UDP com resposta real (SIP, STUN, DNS) e TLS com o certificado.")}>
      <InlineForm onSubmit={run}>
        <label className="field grow">
          <span>{t("Host")}</span>
          <input className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder={t("pabx.cliente.com.br ou 200.0.0.10")} />
        </label>
        <label className="field grow-2">
          <span>{t("Portas")}</span>
          <input className="input mono" value={spec} onChange={(e) => setSpec(e.target.value)} placeholder="5060/udp, 5061/tls, 443, 10000-10010/udp" />
        </label>
        {job ? (
          <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
            <Square size={14} aria-hidden />{" "}{t("Parar")}
          </button>
        ) : (
          <button type="submit" className="btn btn--primary">
            <Play size={15} aria-hidden />{" "}{t("Testar")}
          </button>
        )}
      </InlineForm>
      <div className="chips chips--presets">
        <span className="muted small">{t("Prontos:")}</span>
        {presets.map((p) => (
          <button key={p.name} type="button" className="chip chip--button" onClick={() => setSpec(p.ports)} title={p.ports}>
            {t(p.name)}
          </button>
        ))}
      </div>
      {prog && <Progress value={prog.total ? prog.done / prog.total : 0} label={t("Testando · {done} de {total}", { done: prog.done, total: prog.total })} />}
      {err && <p className="error">{err}</p>}
      {results.length > 0 && (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th className="num">{t("Porta")}</th>
                <th>{t("Protocolo")}</th>
                <th>{t("Estado")}</th>
                <th>{t("O que respondeu")}</th>
                <th className="num">{t("Tempo")}</th>
              </tr>
            </thead>
            <tbody>
              {results.map((r) => (
                <tr key={`${r.port}/${r.proto}`}>
                  <td className="num mono">{r.port}</td>
                  <td>{r.proto.toUpperCase()}</td>
                  <td><Pill level={r.level}>{r.state_label}</Pill></td>
                  <td>
                    <div className="cell-main">
                      <span>{r.detail ?? "—"}</span>
                      {r.cert && (
                        <span className="muted">
                          {t("Emissor {issuer} · expira {expires}", { issuer: r.cert.issuer ?? "—", expires: r.cert.expires?.split("-").reverse().join("/") ?? "—" })}
                        </span>
                      )}
                    </div>
                  </td>
                  <td className="num mono">{r.rtt_ms != null ? `${br(r.rtt_ms, 1)} ms` : "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {summary && <p className="muted">{summary}. {t("UDP sem resposta aparece como \"aberta ou filtrada\": o protocolo não confirma.")}</p>}
    </Section>
  );
}

function Conexoes() {
  const [list, setList] = useState<Connection[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [onlyVoip, setOnlyVoip] = useState(false);
  const [auto, setAuto] = useState(false);
  const [q, setQ] = useState("");

  const load = () => {
    setLoading(true);
    rede
      .connections()
      .then((l) => (setList(l), setErr(null)))
      .catch((e) => setErr(errorText(e)))
      .finally(() => setLoading(false));
  };
  useEffect(load, []);
  useEffect(() => {
    if (!auto) return;
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [auto]);

  const shown = useMemo(() => {
    const s = q.trim().toLowerCase();
    return (list ?? []).filter(
      (c) =>
        (!onlyVoip || c.voip) &&
        (!s || [c.local, String(c.local_port), c.remote, String(c.remote_port ?? ""), c.process, c.state].some((v) => v?.toLowerCase().includes(s))),
    );
  }, [list, onlyVoip, q]);
  const voipCount = list?.filter((c) => c.voip).length ?? 0;

  return (
    <Section
      id="t-conexoes"
      title={t("Conexões ativas")}
      subtitle={t("Quem está usando a rede neste computador, por programa (equivale ao netstat).")}
      actions={
        <>
          <label className="check">
            <input type="checkbox" checked={auto} onChange={(e) => setAuto(e.target.checked)} />
            {t("Atualizar a cada 3 s")}
          </label>
          <button type="button" className="btn" onClick={load} disabled={loading}>
            <RefreshCw size={15} className={loading ? "spin" : undefined} aria-hidden />{" "}{t("Atualizar")}
          </button>
        </>
      }
    >
      {err && <p className="error">{err}</p>}
      {list && (
        <div className="toolbar">
          <label className="search search--sm">
            <Search size={15} aria-hidden />
            <span className="sr-only">{t("Filtrar conexões")}</span>
            <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Filtrar por programa, porta ou endereço…")} />
          </label>
          <label className="check">
            <input type="checkbox" checked={onlyVoip} onChange={(e) => setOnlyVoip(e.target.checked)} />
            {t("Só SIP/RTP ({voipCount})", { voipCount })}
          </label>
          <span className="muted">{t("{shown} de {total}", { shown: shown.length, total: list.length })}</span>
        </div>
      )}
      {shown.length > 0 && (
        <div className="table-wrap table-wrap--tall">
          <table className="table table--dense">
            <thead>
              <tr>
                <th>{t("Prot.")}</th>
                <th>{t("Local")}</th>
                <th>{t("Remoto")}</th>
                <th>{t("Estado")}</th>
                <th>{t("Programa")}</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((c, i) => (
                <tr key={i} className={c.voip ? "row--voip" : undefined}>
                  <td>{c.proto}</td>
                  <td className="mono">{c.local}:{c.local_port}</td>
                  <td className="mono">{c.remote ? `${c.remote}:${c.remote_port}` : "—"}</td>
                  <td>{c.state ?? "—"}</td>
                  <td>
                    {c.process ?? "—"}
                    {c.pid != null && <span className="muted small">{" "}{t("· PID {pid}", { pid: c.pid })}</span>}
                    {c.voip && <span className="badge badge--accent">VoIP</span>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Section>
  );
}
