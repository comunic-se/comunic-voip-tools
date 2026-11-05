import { useState } from "react";
import { Eye, EyeOff, Loader2, Play } from "lucide-react";
import { voip, br, errorText, loadPref, savePref, type Metric, type RegisterResult, type SipAccount, type SipTransport } from "../../lib/core";
import { FindingList, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";

const KEY = "voip.registro";
const empty: SipAccount = { server: "", domain: "", user: "", auth_user: "", password: "", transport: "udp", display_name: "" };

export function TransportPicker({ value, onChange, disabled }: { value: SipTransport; onChange: (t: SipTransport) => void; disabled?: boolean }) {
  return (
    <div className="segmented" role="radiogroup" aria-label="Transporte">
      {(["udp", "tcp", "tls"] as SipTransport[]).map((t) => (
        <button key={t} type="button" role="radio" aria-checked={value === t} disabled={disabled} className="segmented__opt" onClick={() => onChange(t)}>
          {t.toUpperCase()}
        </button>
      ))}
    </div>
  );
}

/** Teste de registro: REGISTER como um telefone, com a troca de mensagens explicada. */
export function Registro() {
  const [acc, setAcc] = useState<SipAccount>(() => ({ ...loadPref(KEY, empty), password: "" }));
  const [show, setShow] = useState(false);
  const [expires, setExpires] = useState(() => loadPref(KEY + ".opts", { expires: 120 }).expires);
  const [unregister, setUnregister] = useState(true);
  const [busy, setBusy] = useState(false);
  const [res, setRes] = useState<RegisterResult | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const edit = (p: Partial<SipAccount>) => setAcc((a) => ({ ...a, ...p }));

  async function run() {
    if (!acc.server.trim() || !acc.user.trim()) return setErr("Informe o PABX e o ramal.");
    setErr(null);
    setBusy(true);
    const { password: _p, ...keep } = acc;
    savePref(KEY, keep);
    savePref(KEY + ".opts", { expires });
    try {
      setRes(await voip.register(acc, expires, unregister));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const metrics = (): Metric[] =>
    res
      ? [
          { key: "registered", label: "Registrado", value: res.ok ? 1 : 0, unit: "bool", better: "higher" },
          { key: "time", label: "Tempo do registro", value: res.total_ms, unit: "ms", better: "lower" },
          { key: "code", label: "Código SIP", value: res.code, unit: "", better: "lower" },
        ]
      : [];

  return (
    <div className="page">
      <Section id="v-reg" title="Teste de registro" subtitle="Registra o ramal como um telefone faria e explica a resposta do PABX. A senha não fica salva.">
        <form
          className="form-grid"
          onSubmit={(e) => {
            e.preventDefault();
            void run();
          }}
        >
          <label className="field form-grid__wide">
            <span>PABX ou servidor SIP</span>
            <input className="input mono" value={acc.server} onChange={(e) => edit({ server: e.target.value })} placeholder="cliente.ras.yeastar.com ou 200.0.0.10:5060" autoComplete="off" />
          </label>
          <div className="field">
            <span>Transporte</span>
            <TransportPicker value={acc.transport} onChange={(t) => edit({ transport: t })} />
          </div>
          <label className="field">
            <span>Ramal</span>
            <input className="input mono" value={acc.user} onChange={(e) => edit({ user: e.target.value })} placeholder="1001" autoComplete="off" />
          </label>
          <label className="field">
            <span>Senha</span>
            <span className="input-group">
              <input className="input mono" type={show ? "text" : "password"} value={acc.password} onChange={(e) => edit({ password: e.target.value })} autoComplete="new-password" />
              <button type="button" className="icon-btn" onClick={() => setShow(!show)} aria-label={show ? "Ocultar senha" : "Mostrar senha"}>
                {show ? <EyeOff size={15} aria-hidden /> : <Eye size={15} aria-hidden />}
              </button>
            </span>
          </label>
          <div className="form-grid__actions">
            <button type="submit" className="btn btn--primary" disabled={busy}>
              {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />} Registrar
            </button>
          </div>
          <details className="form-grid__more">
            <summary className="muted small">Opções avançadas</summary>
            <div className="form-grid">
              <label className="field">
                <span>Domínio SIP</span>
                <input className="input mono" value={acc.domain} onChange={(e) => edit({ domain: e.target.value })} placeholder="igual ao servidor" />
              </label>
              <label className="field">
                <span>Usuário de autenticação</span>
                <input className="input mono" value={acc.auth_user} onChange={(e) => edit({ auth_user: e.target.value })} placeholder="igual ao ramal" />
              </label>
              <label className="field">
                <span>Validade (s)</span>
                <input className="input mono" type="number" min={30} max={7200} value={expires} onChange={(e) => setExpires(Number(e.target.value) || 120)} />
              </label>
              <label className="check check--field">
                <input type="checkbox" checked={unregister} onChange={(e) => setUnregister(e.target.checked)} />
                Cancelar o registro no fim (não "rouba" chamadas do ramal)
              </label>
            </div>
          </details>
        </form>
        {err && <p className="error">{err}</p>}
      </Section>
      {res && (
        <Section
          id="v-reg-res"
          title={res.ok ? "Registrado" : "Não registrou"}
          subtitle={`${res.transport.toUpperCase()} · ${res.target ?? acc.server}${res.srv ? " (via SRV)" : ""}${res.unregistered ? " · registro cancelado no fim" : ""}`}
          actions={<SaveHistory kind="register" title={`Registro ${acc.user}@${acc.server}`} metrics={metrics} data={() => res} />}
        >
          <div className="tiles tiles--4">
            <Tile label="Resposta" level={res.ok ? "ok" : res.code ? "critical" : "warning"} value={res.status ?? "Sem resposta"} sub={res.auth_algorithm ? `autenticação ${res.auth_algorithm}` : undefined} />
            <Tile label="Tempo" level={res.total_ms == null ? "no_data" : res.total_ms < 300 ? "ok" : "warning"} value={res.total_ms != null ? `${br(res.total_ms, 0)} ms` : "—"} sub={res.expires ? `validade ${res.expires} s` : undefined} />
            <Tile label="PABX" level={res.agent ? "ok" : "no_data"} value={res.agent ?? "—"} />
            <Tile label="Visto pelo PABX" mono level={res.public ? "ok" : "no_data"} value={res.public ?? "—"} sub={res.nat == null ? `local ${res.local ?? "—"}` : res.nat ? `com NAT · local ${res.local}` : "sem NAT"} />
          </div>
          <FindingList findings={res.findings} />
          <Ladder lines={res.ladder} />
        </Section>
      )}
    </div>
  );
}

/** Troca de mensagens SIP entre o computador e o PABX, com o texto completo ao clicar. */
/** `base` (epoch em ms) mostra a hora de cada mensagem em vez do tempo desde a primeira. */
export function Ladder({ lines, base }: { lines: RegisterResult["ladder"]; base?: number }) {
  const time = (t: number) =>
    base != null ? new Date(base + t).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit", second: "2-digit" }) : `${br(t, 0)} ms`;
  if (!lines.length) return null;
  return (
    <div className="ladder" aria-label="Troca de mensagens SIP">
      <div className="ladder__head">
        <span>Este computador</span>
        <span>PABX</span>
      </div>
      {lines.map((l, i) =>
        l.dir === "note" ? (
          <p key={i} className="ladder__note muted small">
            <span className="mono">{time(l.t_ms)}</span> {l.summary}
          </p>
        ) : (
          <details key={i} className={`ladder__msg ladder__msg--${l.dir}`}>
            <summary>
              <span className="ladder__time mono">{time(l.t_ms)}</span>
              <span className="ladder__arrow">
                <span className="ladder__label">{l.summary}</span>
              </span>
            </summary>
            <pre className="ladder__raw">{l.raw}</pre>
          </details>
        ),
      )}
    </div>
  );
}
