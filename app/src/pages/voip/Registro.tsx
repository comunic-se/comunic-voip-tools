import { useState } from "react";
import { Eye, EyeOff, Loader2, Play } from "lucide-react";
import { voip, br, errorText, loadPref, savePref, type Metric, type RegisterResult, type SipAccount, type SipTransport } from "../../lib/core";
import { FindingList, Section, Tile } from "../../components/ui";
import { SaveHistory } from "../../components/SaveHistory";
import { ServerPort } from "../../components/ServerPort";
import { t, locale } from "../../i18n";

const KEY = "voip.registro";
const empty: SipAccount = { server: "", domain: "", user: "", auth_user: "", password: "", transport: "udp", display_name: "" };

export function TransportPicker({ value, onChange, disabled }: { value: SipTransport; onChange: (t: SipTransport) => void; disabled?: boolean }) {
  return (
    <div className="segmented" role="radiogroup" aria-label={t("Transporte")}>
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
    if (!acc.server.trim() || !acc.user.trim()) return setErr(t("Informe o PABX e o ramal."));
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
          { key: "registered", label: t("Registrado"), value: res.ok ? 1 : 0, unit: "bool", better: "higher" },
          { key: "time", label: t("Tempo do registro"), value: res.total_ms, unit: "ms", better: "lower" },
          { key: "code", label: t("Código SIP"), value: res.code, unit: "", better: "lower" },
        ]
      : [];

  return (
    <div className="page">
      <Section id="v-reg" title={t("Teste de registro")} subtitle={t("Registra o ramal como um telefone faria e explica a resposta do PABX. A senha não fica salva.")}>
        <form
          className="form-grid"
          onSubmit={(e) => {
            e.preventDefault();
            void run();
          }}
        >
          <ServerPort
            value={acc.server}
            transport={acc.transport}
            onChange={(server) => edit({ server })}
            hostPlaceholder={t("cliente.ras.yeastar.com ou 200.0.0.10")}
          />
          <div className="field">
            <span>{t("Transporte")}</span>
            <TransportPicker value={acc.transport} onChange={(t) => edit({ transport: t })} />
          </div>
          <label className="field">
            <span>{t("Ramal")}</span>
            <input className="input mono" value={acc.user} onChange={(e) => edit({ user: e.target.value })} placeholder="1001" autoComplete="off" />
          </label>
          <label className="field">
            <span>{t("Senha")}</span>
            <span className="input-group">
              <input className="input mono" type={show ? "text" : "password"} value={acc.password} onChange={(e) => edit({ password: e.target.value })} autoComplete="new-password" />
              <button type="button" className="icon-btn" onClick={() => setShow(!show)} aria-label={show ? t("Ocultar senha") : t("Mostrar senha")}>
                {show ? <EyeOff size={15} aria-hidden /> : <Eye size={15} aria-hidden />}
              </button>
            </span>
          </label>
          <div className="form-grid__actions">
            <button type="submit" className="btn btn--primary" disabled={busy}>
              {busy ? <Loader2 size={15} className="spin" aria-hidden /> : <Play size={15} aria-hidden />}{" "}{t("Registrar")}
            </button>
          </div>
          <details className="form-grid__more">
            <summary className="muted small">{t("Opções avançadas")}</summary>
            <div className="form-grid">
              <label className="field">
                <span>{t("Domínio SIP")}</span>
                <input className="input mono" value={acc.domain} onChange={(e) => edit({ domain: e.target.value })} placeholder={t("igual ao servidor")} />
              </label>
              <label className="field">
                <span>{t("Usuário de autenticação")}</span>
                <input className="input mono" value={acc.auth_user} onChange={(e) => edit({ auth_user: e.target.value })} placeholder={t("igual ao ramal")} />
              </label>
              <label className="field">
                <span>{t("Validade (s)")}</span>
                <input className="input mono" type="number" min={30} max={7200} value={expires} onChange={(e) => setExpires(Number(e.target.value) || 120)} />
              </label>
              <label className="check check--field">
                <input type="checkbox" checked={unregister} onChange={(e) => setUnregister(e.target.checked)} />
                {t("Cancelar o registro no fim (não \"rouba\" chamadas do ramal)")}
              </label>
            </div>
          </details>
        </form>
        {err && <p className="error">{err}</p>}
      </Section>
      {res && (
        <Section
          id="v-reg-res"
          title={res.ok ? t("Registrado") : t("Não registrou")}
          subtitle={`${res.transport.toUpperCase()} · ${res.target ?? acc.server}${res.srv ? t(" (via SRV)") : ""}${res.unregistered ? t(" · registro cancelado no fim") : ""}`}
          actions={<SaveHistory kind="register" title={t("Registro {user}@{server}", { user: acc.user, server: acc.server })} metrics={metrics} data={() => res} />}
        >
          <div className="tiles tiles--4">
            <Tile label={t("Resposta")} level={res.ok ? "ok" : res.code ? "critical" : "warning"} value={res.status ?? t("Sem resposta")} sub={res.auth_algorithm ? t("autenticação {auth_algorithm}", { auth_algorithm: res.auth_algorithm }) : undefined} />
            <Tile label={t("Tempo")} level={res.total_ms == null ? "no_data" : res.total_ms < 300 ? "ok" : "warning"} value={res.total_ms != null ? `${br(res.total_ms, 0)} ms` : "—"} sub={res.expires ? t("validade {s} s", { s: res.expires }) : undefined} />
            <Tile label="PABX" level={res.agent ? "ok" : "no_data"} value={res.agent ?? "—"} />
            <Tile label={t("Visto pelo PABX")} mono level={res.public ? "ok" : "no_data"} value={res.public ?? "—"} sub={res.nat == null ? t("local {local}", { local: res.local ?? "—" }) : res.nat ? t("com NAT · local {local}", { local: res.local }) : t("sem NAT")} />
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
    base != null ? new Date(base + t).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit", second: "2-digit" }) : `${br(t, 0)} ms`;
  if (!lines.length) return null;
  return (
    <div className="ladder" aria-label={t("Troca de mensagens SIP")}>
      <div className="ladder__head">
        <span>{t("Este computador")}</span>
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
