import { useEffect, useMemo, useState } from "react";
import { Check, Pencil, RefreshCw, Trash2, X } from "lucide-react";
import { historico, br, dateTime, errorText, inApp, type HistoryKind, type HistorySummary, type Metric } from "../../lib/core";
import { Section } from "../../components/ui";

const kinds: { id: HistoryKind | "todos"; label: string }[] = [
  { id: "todos", label: "Todos" },
  { id: "ping", label: "Ping" },
  { id: "mtr", label: "MTR" },
  { id: "stability", label: "Estabilidade" },
  { id: "speed", label: "Velocidade" },
  { id: "sipalg", label: "SIP ALG" },
  { id: "rtp", label: "Voz (RTP)" },
  { id: "register", label: "Registro" },
  { id: "qualify", label: "Qualify" },
  { id: "udp_session", label: "Sessão UDP" },
];
const kindLabel = (k: HistoryKind) => kinds.find((x) => x.id === k)?.label ?? k;

const fmt = (m: Metric, v: number | null) => {
  if (v == null) return "—";
  if (m.key === "alg") return v ? "Ativo" : "Inativo";
  if (m.key === "dscp") return v ? "Preservado" : "Removido";
  if (m.unit === "bool") return v ? "Sim" : "Não";
  const d = m.unit === "%" || m.unit === "Mbps" || m.key.startsWith("mos") || (m.unit === "ms" && Math.abs(v) < 10) ? 1 : 0;
  return `${br(v, d)}${m.unit ? (m.unit === "%" ? "%" : ` ${m.unit}`) : ""}`;
};

/** Histórico antes × depois: salve resultados com um nome e compare dois do mesmo tipo. */
export function Historico({ active }: { active: boolean }) {
  const [items, setItems] = useState<HistorySummary[]>([]);
  const [filter, setFilter] = useState<HistoryKind | "todos">("todos");
  const [sel, setSel] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ id: string; label: string } | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);

  const load = () =>
    historico
      .list()
      .then((l) => {
        setItems(l);
        setErr(null);
        setSel((s) => s.filter((id) => l.some((x) => x.id === id)));
      })
      .catch((e) => setErr(errorText(e)));
  useEffect(() => {
    if (active) void load();
  }, [active]);

  const shown = items.filter((i) => filter === "todos" || i.kind === filter);
  const picked = sel.map((id) => items.find((x) => x.id === id)).filter((x): x is HistorySummary => !!x);
  const lockKind = picked[0]?.kind;

  function toggle(it: HistorySummary) {
    setSel((s) => (s.includes(it.id) ? s.filter((x) => x !== it.id) : [...s.slice(-1), it.id].filter((id) => items.find((x) => x.id === id)?.kind === it.kind)));
  }
  async function rename() {
    if (!editing) return;
    try {
      await historico.rename(editing.id, editing.label);
      setEditing(null);
      await load();
    } catch (e) {
      setErr(errorText(e));
    }
  }
  async function remove(id: string) {
    try {
      await historico.remove(id);
      setConfirm(null);
      await load();
    } catch (e) {
      setErr(errorText(e));
    }
  }

  return (
    <div className="page">
      {picked.length === 2 && <Compare a={picked[0].created_ms <= picked[1].created_ms ? picked[0] : picked[1]} b={picked[0].created_ms <= picked[1].created_ms ? picked[1] : picked[0]} onClear={() => setSel([])} />}
      <Section
        id="t-hist"
        title="Histórico"
        subtitle="Salve um resultado antes e outro depois de uma mudança (roteador, operadora, SIP ALG) e marque os dois para comparar."
        actions={
          <button type="button" className="btn btn--sm" onClick={load}>
            <RefreshCw size={14} aria-hidden /> Atualizar
          </button>
        }
      >
        <div className="chips chips--presets" role="radiogroup" aria-label="Filtrar por tipo">
          {kinds.map((k) => (
            <button key={k.id} type="button" role="radio" aria-checked={filter === k.id} className="chip chip--button" onClick={() => setFilter(k.id)}>
              {k.label}
              {k.id !== "todos" && ` · ${items.filter((i) => i.kind === k.id).length}`}
            </button>
          ))}
        </div>
        {err && <p className="error">{err}</p>}
        {!err && !shown.length && (
          <p className="muted">{inApp() ? "Nada salvo ainda. Use “Salvar no histórico” nos resultados de Ping, MTR, Estabilidade, Velocidade e SIP ALG." : "Abra pelo aplicativo para ver o histórico."}</p>
        )}
        {picked.length === 1 && <p className="muted small">Marque outro resultado de {kindLabel(picked[0].kind)} para comparar.</p>}
        {shown.length > 0 && (
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th aria-label="Comparar" />
                  <th>Resultado</th>
                  <th>Tipo</th>
                  <th>Data</th>
                  <th>Principais números</th>
                  <th aria-label="Ações" />
                </tr>
              </thead>
              <tbody>
                {shown.map((it) => {
                  const off = lockKind != null && lockKind !== it.kind;
                  return (
                    <tr key={it.id} className={sel.includes(it.id) ? "row--selected" : undefined}>
                      <td>
                        <input type="checkbox" className="check__box" checked={sel.includes(it.id)} disabled={off} onChange={() => toggle(it)} aria-label={`Comparar ${it.label || it.title}`} title={off ? "Só compara resultados do mesmo tipo" : "Comparar"} />
                      </td>
                      <td>
                        {editing?.id === it.id ? (
                          <form
                            className="save-history save-history--open"
                            onSubmit={(e) => {
                              e.preventDefault();
                              void rename();
                            }}
                          >
                            <input className="input input--sm" autoFocus value={editing.label} maxLength={120} onChange={(e) => setEditing({ id: it.id, label: e.target.value })} onKeyDown={(e) => e.key === "Escape" && setEditing(null)} aria-label="Novo nome" />
                            <button type="submit" className="icon-btn" aria-label="Salvar nome"><Check size={15} aria-hidden /></button>
                          </form>
                        ) : (
                          <div className="cell-main">
                            <span className="strong">{it.label || it.title}</span>
                            {it.label && <span className="muted">{it.title}</span>}
                          </div>
                        )}
                      </td>
                      <td><span className="chip">{kindLabel(it.kind)}</span></td>
                      <td className="mono small">{dateTime(it.created_ms)}</td>
                      <td className="small muted">
                        {it.metrics.slice(0, 3).map((m) => `${m.label} ${fmt(m, m.value)}`).join(" · ")}
                      </td>
                      <td>
                        <div className="row-actions">
                          {confirm === it.id ? (
                            <>
                              <button type="button" className="btn btn--sm btn--danger" onClick={() => remove(it.id)}>Excluir</button>
                              <button type="button" className="icon-btn" onClick={() => setConfirm(null)} aria-label="Cancelar"><X size={15} aria-hidden /></button>
                            </>
                          ) : (
                            <>
                              <button type="button" className="icon-btn" onClick={() => setEditing({ id: it.id, label: it.label || it.title })} aria-label="Renomear" title="Renomear"><Pencil size={14} aria-hidden /></button>
                              <button type="button" className="icon-btn" onClick={() => setConfirm(it.id)} aria-label="Excluir" title="Excluir"><Trash2 size={14} aria-hidden /></button>
                            </>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Section>
    </div>
  );
}

function Compare({ a, b, onClear }: { a: HistorySummary; b: HistorySummary; onClear: () => void }) {
  const rows = useMemo(() => {
    const keys = [...new Set([...a.metrics, ...b.metrics].map((m) => m.key))];
    return keys.map((k) => {
      const ma = a.metrics.find((m) => m.key === k);
      const mb = b.metrics.find((m) => m.key === k);
      const m = (mb ?? ma)!;
      const va = ma?.value ?? null;
      const vb = mb?.value ?? null;
      let verdict: "better" | "worse" | "same" | null = null;
      let delta: number | null = null;
      if (va != null && vb != null) {
        delta = vb - va;
        // diferenças pequenas (ruído de medição) não contam
        const noise = Math.max(Math.abs(va) * (m.unit === "Mbps" ? 0.1 : 0.05), m.unit === "ms" ? 2 : m.unit === "%" ? 0.2 : 0.05);
        verdict = Math.abs(delta) <= noise ? "same" : (delta < 0) === (m.better === "lower") ? "better" : "worse";
      }
      return { m, va, vb, delta, verdict };
    });
  }, [a, b]);
  const better = rows.filter((r) => r.verdict === "better").length;
  const worse = rows.filter((r) => r.verdict === "worse").length;
  return (
    <Section
      id="t-compare"
      title="Antes × depois"
      subtitle={better || worse ? `${better} melhor(es) · ${worse} pior(es) · ${rows.length - better - worse} sem mudança relevante` : "Sem mudança relevante entre os dois resultados."}
      actions={
        <button type="button" className="btn btn--sm" onClick={onClear}>
          <X size={14} aria-hidden /> Fechar comparação
        </button>
      }
    >
      <div className="table-wrap">
        <table className="table compare">
          <thead>
            <tr>
              <th>Métrica</th>
              <th className="num">
                <span className="compare__who">Antes</span>
                <span className="compare__name">{a.label || a.title}</span>
                <span className="muted small">{dateTime(a.created_ms)}</span>
              </th>
              <th className="num">
                <span className="compare__who">Depois</span>
                <span className="compare__name">{b.label || b.title}</span>
                <span className="muted small">{dateTime(b.created_ms)}</span>
              </th>
              <th className="num">Diferença</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ m, va, vb, delta, verdict }) => (
              <tr key={m.key}>
                <td>{m.label}</td>
                <td className="num mono">{fmt(m, va)}</td>
                <td className="num mono">{fmt(m, vb)}</td>
                <td className={`num delta delta--${verdict ?? "none"}`}>
                  {delta == null ? "—" : m.key === "alg" ? (verdict === "same" ? "igual" : vb ? "passou a ativo" : "desativado") : `${delta > 0 ? "+" : delta < 0 ? "−" : ""}${fmt({ ...m }, Math.abs(delta))}`}
                  {(verdict === "better" || verdict === "worse") && <span className="delta__tag">{verdict === "better" ? "melhor" : "pior"}</span>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Section>
  );
}
