import { useEffect, useMemo, useState } from "react";
import { ClipboardCopy, FolderOpen, RefreshCw, Trash2, X } from "lucide-react";
import { logs, type LogEntry, type LogLevel } from "../lib/log";
import { notify } from "../lib/phone";
import { t, N_, locale } from "../i18n";

const levelLabel: Record<LogLevel, string> = { error: N_("Erro"), warn: N_("Aviso"), info: N_("Info") };

/** Log de erros do app: o que deu errado, onde, e o relatório pronto para o suporte. */
export function LogsDrawer({ onClose }: { onClose: () => void }) {
  const [level, setLevel] = useState<LogLevel>("warn");
  const [list, setList] = useState<LogEntry[]>([]);
  const [dir, setDir] = useState("");
  const [open, setOpen] = useState<number | null>(null);
  const [q, setQ] = useState("");

  const load = () =>
    logs
      .list(level, 7, 1000)
      .then(setList)
      .catch((e) => notify("error", String(e)));
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [level]);
  useEffect(() => {
    logs.dir().then(setDir).catch(() => undefined);
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);

  const shown = useMemo(() => {
    const s = q.trim().toLowerCase();
    return s ? list.filter((e) => `${e.src} ${e.msg} ${e.detail ?? ""}`.toLowerCase().includes(s)) : list;
  }, [list, q]);
  const errors = list.filter((e) => e.lvl === "error").length;

  async function copyReport() {
    try {
      await navigator.clipboard.writeText(await logs.report());
      notify("info", t("Relatório copiado. Cole na conversa com o suporte (ou com o Claude) para análise."));
    } catch (e) {
      notify("error", String(e));
    }
  }

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <aside className="drawer drawer--wide" role="dialog" aria-modal="true" aria-label={t("Log de erros do app")} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Diagnóstico do aplicativo · últimos 7 dias")}</span>
            <h2 className="display-23">{t("Log de erros")}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        <div className="toolbar">
          <div className="segmented" role="radiogroup" aria-label={t("Nível")}>
            {(["error", "warn", "info"] as LogLevel[]).map((l) => (
              <button key={l} type="button" role="radio" aria-checked={level === l} className="segmented__opt" onClick={() => setLevel(l)}>
                {l === "error" ? t("Só erros") : l === "warn" ? t("Erros e avisos") : t("Tudo")}
              </button>
            ))}
          </div>
          <input className="input input--sm" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Filtrar")} aria-label={t("Filtrar")} />
          <button type="button" className="icon-btn" onClick={load} aria-label={t("Atualizar")} title={t("Atualizar")}>
            <RefreshCw size={15} aria-hidden />
          </button>
        </div>
        <div className="toolbar">
          <button type="button" className="btn btn--primary" onClick={copyReport}>
            <ClipboardCopy size={15} aria-hidden />{" "}{t("Copiar relatório para o suporte")}
          </button>
          <button type="button" className="btn" onClick={() => logs.open().catch((e) => notify("error", String(e)))}>
            <FolderOpen size={15} aria-hidden />{" "}{t("Abrir pasta")}
          </button>
          <button
            type="button"
            className="btn btn--ghost push-right"
            onClick={() => window.confirm(t("Apagar todos os logs deste computador?")) && logs.clear().then(load)}
          >
            <Trash2 size={15} aria-hidden />{" "}{t("Apagar logs")}
          </button>
        </div>
        <p className="muted small">
          {t("{length} registro(s) · {errors} erro(s). Arquivos em", { length: list.length, errors })}{" "}<span className="mono">{dir}</span>. {t("Senhas e segredos nunca são gravados.")}
        </p>
        {shown.length === 0 ? (
          <p className="muted">{t("Nada registrado neste filtro. 🎉")}</p>
        ) : (
          <ul className="logs">
            {shown.map((e, i) => (
              <li key={`${e.t}-${i}`} className={`logs__row logs__row--${e.lvl}`}>
                <button type="button" className="logs__head" onClick={() => setOpen(open === i ? null : i)} aria-expanded={open === i}>
                  <span className="logs__time mono">{new Date(e.t).toLocaleString(locale())}</span>
                  <span className={`logs__lvl logs__lvl--${e.lvl}`}>{levelLabel[e.lvl] ? t(levelLabel[e.lvl]) : e.lvl}</span>
                  <span className="logs__src mono">{e.src}</span>
                  <span className="logs__msg">{e.msg}</span>
                </button>
                {open === i && e.detail && <pre className="logs__detail mono">{e.detail}</pre>}
              </li>
            ))}
          </ul>
        )}
        <footer className="credits muted small">
          <span className="strong">{t("Comunic - Voip Tools")}</span>{" "}{t("· Desenvolvimento: Pedro Lucena · Coparticipantes: Poliana Santos, Rafael Diniz e Guilherme Zullo · © Comunic.se")}
        </footer>
      </aside>
    </div>
  );
}
