import { useEffect, useState } from "react";
import { Copy, Trash2, X } from "lucide-react";
import { errorText } from "../../../lib/core";
import { notify, phone, type AccountView, type TraceLine } from "../../../lib/phone";
import { Ladder } from "../Registro";
import { t } from "../../../i18n";

/** Troca de mensagens SIP de uma conta (as últimas 500), atualizada ao vivo. */
export function LogSip({ account, accounts, onClose }: { account: string; accounts: AccountView[]; onClose: () => void }) {
  const [acc, setAcc] = useState(account);
  const [lines, setLines] = useState<TraceLine[]>([]);
  const [paused, setPaused] = useState(false);

  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);

  useEffect(() => {
    if (paused) return;
    let alive = true;
    const load = () =>
      phone
        .trace(acc)
        .then((l) => alive && setLines(l))
        .catch(() => undefined);
    load();
    const t = setInterval(load, 1500);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [acc, paused]);

  const t0 = lines[0]?.t ?? 0;
  const ladder = lines.map((l) => ({ t_ms: l.t - t0, dir: l.dir, summary: l.summary, raw: l.raw }));
  const label = accounts.find((a) => a.id === acc)?.label ?? acc;

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <aside className="drawer" role="dialog" aria-modal="true" aria-label={t("Log SIP de {label}", { label })} onClick={(e) => e.stopPropagation()}>
        <header className="drawer__head">
          <div>
            <span className="muted">{t("Log SIP — o que o discador e o PABX trocaram")}</span>
            <h2 className="display-23">{label}</h2>
          </div>
          <button type="button" className="icon-btn" onClick={onClose} aria-label={t("Fechar")}>
            <X size={18} aria-hidden />
          </button>
        </header>
        <div className="toolbar">
          {accounts.length > 1 && (
            <select className="input input--sm" value={acc} onChange={(e) => setAcc(e.target.value)} aria-label={t("Conta")}>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label}
                </option>
              ))}
            </select>
          )}
          <label className="check">
            <input type="checkbox" checked={paused} onChange={(e) => setPaused(e.target.checked)} />{" "}{t("Pausar")}
          </label>
          <button
            type="button"
            className="btn"
            onClick={() =>
              navigator.clipboard
                .writeText(lines.map((l) => `--- ${new Date(l.t).toISOString()} ${l.dir === "out" ? "ENVIADO" : "RECEBIDO"}\n${l.raw}`).join("\n"))
                .then(() => notify("info", t("Log copiado.")))
                .catch((e) => notify("error", errorText(e)))
            }
            disabled={!lines.length}
          >
            <Copy size={15} aria-hidden />{" "}{t("Copiar tudo")}
          </button>
          <button type="button" className="btn" onClick={() => phone.clearTrace(acc).then(() => setLines([]))} disabled={!lines.length}>
            <Trash2 size={15} aria-hidden />{" "}{t("Limpar")}
          </button>
        </div>
        {lines.length === 0 ? <p className="muted">{t("Nenhuma mensagem ainda.")}</p> : <Ladder lines={ladder} base={t0} />}
      </aside>
    </div>
  );
}
