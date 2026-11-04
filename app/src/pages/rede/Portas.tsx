import { useEffect, useMemo, useState } from "react";
import { Play, RefreshCw, Search, Square } from "lucide-react";
import { core, rede, br, errorText, newJob, type Connection, type PortEvent, type PortResult } from "../../lib/core";
import { InlineForm, Pill, Progress, Section } from "../../components/ui";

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
    if (!host.trim()) return setErr("Informe o host (IP ou nome).");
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
      } else if (e.event === "finished") setSummary(`${e.open} de ${e.total} respondendo · ${br(e.seconds, 1)} s`);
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
    <Section id="t-portas" title="Teste de portas" subtitle="TCP, UDP com resposta real (SIP, STUN, DNS) e TLS com o certificado.">
      <InlineForm onSubmit={run}>
        <label className="field grow">
          <span>Host</span>
          <input className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="pabx.cliente.com.br ou 200.0.0.10" />
        </label>
        <label className="field grow-2">
          <span>Portas</span>
          <input className="input mono" value={spec} onChange={(e) => setSpec(e.target.value)} placeholder="5060/udp, 5061/tls, 443, 10000-10010/udp" />
        </label>
        {job ? (
          <button type="button" className="btn" onClick={() => core.cancelJob(job)}>
            <Square size={14} aria-hidden /> Parar
          </button>
        ) : (
          <button type="submit" className="btn btn--primary">
            <Play size={15} aria-hidden /> Testar
          </button>
        )}
      </InlineForm>
      <div className="chips chips--presets">
        <span className="muted small">Prontos:</span>
        {presets.map((p) => (
          <button key={p.name} type="button" className="chip chip--button" onClick={() => setSpec(p.ports)} title={p.ports}>
            {p.name}
          </button>
        ))}
      </div>
      {prog && <Progress value={prog.total ? prog.done / prog.total : 0} label={`Testando · ${prog.done} de ${prog.total}`} />}
      {err && <p className="error">{err}</p>}
      {results.length > 0 && (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th className="num">Porta</th>
                <th>Protocolo</th>
                <th>Estado</th>
                <th>O que respondeu</th>
                <th className="num">Tempo</th>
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
                          Emissor {r.cert.issuer ?? "—"} · expira {r.cert.expires?.split("-").reverse().join("/") ?? "—"}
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
      {summary && <p className="muted">{summary}. UDP sem resposta aparece como "aberta ou filtrada": o protocolo não confirma.</p>}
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
      title="Conexões ativas"
      subtitle="Quem está usando a rede neste computador, por programa (equivale ao netstat)."
      actions={
        <>
          <label className="check">
            <input type="checkbox" checked={auto} onChange={(e) => setAuto(e.target.checked)} />
            Atualizar a cada 3 s
          </label>
          <button type="button" className="btn" onClick={load} disabled={loading}>
            <RefreshCw size={15} className={loading ? "spin" : undefined} aria-hidden /> Atualizar
          </button>
        </>
      }
    >
      {err && <p className="error">{err}</p>}
      {list && (
        <div className="toolbar">
          <label className="search search--sm">
            <Search size={15} aria-hidden />
            <span className="sr-only">Filtrar conexões</span>
            <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filtrar por programa, porta ou endereço…" />
          </label>
          <label className="check">
            <input type="checkbox" checked={onlyVoip} onChange={(e) => setOnlyVoip(e.target.checked)} />
            Só SIP/RTP ({voipCount})
          </label>
          <span className="muted">{shown.length} de {list.length}</span>
        </div>
      )}
      {shown.length > 0 && (
        <div className="table-wrap table-wrap--tall">
          <table className="table table--dense">
            <thead>
              <tr>
                <th>Prot.</th>
                <th>Local</th>
                <th>Remoto</th>
                <th>Estado</th>
                <th>Programa</th>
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
                    {c.pid != null && <span className="muted small"> · PID {c.pid}</span>}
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
