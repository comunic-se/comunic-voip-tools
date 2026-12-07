import { useEffect, useState } from "react";
import { Phone, PhoneIncoming, PhoneMissed, PhoneOutgoing, Trash2 } from "lucide-react";
import { br, errorText } from "../../../lib/core";
import { duration, notify, phone, resultText, who, type HistoryEntry } from "../../../lib/phone";
import { t, locale } from "../../../i18n";

function when(ms: number) {
  const d = new Date(ms);
  const today = new Date();
  const y = new Date();
  y.setDate(today.getDate() - 1);
  const hm = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === today.toDateString()) return hm;
  if (d.toDateString() === y.toDateString()) return `ontem ${hm}`;
  return `${d.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit" })} ${hm}`;
}

const missed = (h: HistoryEntry) => !h.outgoing && h.result !== "atendida" && h.result !== "transferida" && h.result !== "atendida_outro";

/** Histórico de chamadas (feitas, recebidas e perdidas). */
export function Recentes({ rev, onPick, onCall }: { rev: number; onPick: (n: string) => void; onCall: (n: string) => void }) {
  const [list, setList] = useState<HistoryEntry[]>([]);
  const [filter, setFilter] = useState<"todas" | "perdidas">("todas");
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    phone
      .history(300)
      .then((l) => {
        setList(l);
        setErr(null);
      })
      .catch((e) => setErr(errorText(e)));
  }, [rev]);

  const shown = filter === "perdidas" ? list.filter(missed) : list;
  return (
    <div className="plist">
      <div className="plist__bar">
        <div className="segmented" role="radiogroup" aria-label={t("Filtro")}>
          {(["todas", "perdidas"] as const).map((f) => (
            <button key={f} type="button" role="radio" aria-checked={filter === f} className="segmented__opt" onClick={() => setFilter(f)}>
              {f === "todas" ? t("Todas") : t("Perdidas ({length})", { length: list.filter(missed).length })}
            </button>
          ))}
        </div>
        {list.length > 0 && (
          <button
            type="button"
            className="icon-btn"
            title={t("Apagar o histórico")}
            aria-label={t("Apagar o histórico")}
            onClick={() => {
              if (window.confirm(t("Apagar todo o histórico de chamadas deste computador?"))) {
                phone.clearHistory().then(() => setList([])).catch((e) => notify("error", errorText(e)));
              }
            }}
          >
            <Trash2 size={15} aria-hidden />
          </button>
        )}
      </div>
      {err && <p className="muted small">{err}</p>}
      {!err && shown.length === 0 && <p className="muted small plist__empty">{filter === "todas" ? t("Nenhuma chamada ainda.") : t("Nenhuma chamada perdida.")}</p>}
      <ul className="plist__items">
        {shown.map((h) => {
          const icon = missed(h) ? <PhoneMissed size={15} /> : h.outgoing ? <PhoneOutgoing size={15} /> : <PhoneIncoming size={15} />;
          return (
            <li key={h.id} className={`prow${missed(h) ? " prow--missed" : ""}`}>
              <button type="button" className="prow__main" onClick={() => onPick(h.number)} title={h.reason ?? undefined}>
                <span className="prow__icon" aria-hidden>
                  {icon}
                </span>
                <span className="prow__text">
                  <span className="prow__name">{who(h)}</span>
                  <span className="muted small">
                    {who(h) !== h.number ? `${h.number} · ` : ""}
                    {when(h.started)} · {h.duration_s > 0 ? duration(h.duration_s) : resultText(h.result)}
                    {h.mos != null && ` · MOS ${br(h.mos, 1)}`}
                  </span>
                </span>
              </button>
              <button type="button" className="icon-btn" onClick={() => onCall(h.number)} aria-label={t("Ligar para {v0}", { v0: h.name || h.number })} title={t("Ligar")}>
                <Phone size={15} aria-hidden />
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
