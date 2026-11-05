import { useEffect, useMemo, useState } from "react";
import { Pencil, Phone, Search, Star, Trash2, UserPlus, X } from "lucide-react";
import { errorText } from "../../../lib/core";
import { notify, phone, type Contact, type DirectoryEntry } from "../../../lib/phone";

const empty: Contact = { id: "", name: "", number: "", company: "", note: "", favorite: false };

const norm = (s: string) =>
  s
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "");

/** Contatos deste computador + ramais da Yeastar (com presença), quando o PABX está no Monitor. */
export function Contatos({ onPick, onCall }: { onPick: (n: string) => void; onCall: (n: string) => void }) {
  const [list, setList] = useState<Contact[]>([]);
  const [dir, setDir] = useState<DirectoryEntry[]>([]);
  const [q, setQ] = useState("");
  const [edit, setEdit] = useState<Contact | null>(null);

  const load = () => {
    phone.contacts().then(setList).catch(() => setList([]));
    phone.directory().then(setDir).catch(() => setDir([]));
  };
  useEffect(load, []);
  useEffect(() => {
    // presença da Yeastar muda: atualiza a cada 30 s
    const t = setInterval(() => phone.directory().then(setDir).catch(() => undefined), 30000);
    return () => clearInterval(t);
  }, []);

  const match = (s: string) => !q.trim() || norm(s).includes(norm(q.trim()));
  const mine = list.filter((c) => match(`${c.name} ${c.number} ${c.company}`));
  const ext = useMemo(() => dir.filter((d) => match(`${d.name} ${d.number} ${d.pbx}`)), [dir, q]); // eslint-disable-line react-hooks/exhaustive-deps

  const save = async (c: Contact) => {
    try {
      await phone.saveContact(c);
      setEdit(null);
      load();
    } catch (e) {
      notify("error", errorText(e));
    }
  };

  return (
    <div className="plist">
      <div className="plist__bar">
        <label className="search search--sm">
          <Search size={15} aria-hidden />
          <span className="sr-only">Buscar contato</span>
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar nome ou número" />
        </label>
        <button type="button" className="icon-btn" onClick={() => setEdit({ ...empty })} aria-label="Novo contato" title="Novo contato">
          <UserPlus size={15} aria-hidden />
        </button>
      </div>

      {edit && <ContactForm c={edit} onSave={save} onCancel={() => setEdit(null)} />}

      {mine.length === 0 && ext.length === 0 && (
        <p className="muted small plist__empty">
          {q ? "Nada encontrado." : "Nenhum contato ainda. Com uma Yeastar no Monitor, os ramais dela aparecem aqui com a presença."}
        </p>
      )}
      <ul className="plist__items">
        {mine.map((c) => (
          <li key={c.id} className="prow">
            <button type="button" className="prow__main" onClick={() => onPick(c.number)}>
              <span className="prow__icon prow__icon--initial" aria-hidden>
                {c.favorite ? <Star size={14} /> : c.name.slice(0, 1).toUpperCase()}
              </span>
              <span className="prow__text">
                <span className="prow__name">{c.name}</span>
                <span className="muted small">
                  {c.number}
                  {c.company && ` · ${c.company}`}
                </span>
              </span>
            </button>
            <button type="button" className="icon-btn" onClick={() => setEdit(c)} aria-label={`Editar ${c.name}`} title="Editar">
              <Pencil size={14} aria-hidden />
            </button>
            <button type="button" className="icon-btn" onClick={() => onCall(c.number)} aria-label={`Ligar para ${c.name}`} title="Ligar">
              <Phone size={15} aria-hidden />
            </button>
          </li>
        ))}
      </ul>
      {ext.length > 0 && (
        <>
          <p className="plist__group">Ramais da Yeastar</p>
          <ul className="plist__items">
            {ext.map((d) => (
              <li key={`${d.pbx_id}-${d.number}`} className="prow">
                <button type="button" className="prow__main" onClick={() => onPick(d.number)}>
                  <span className={`presence presence--${d.online ? "on" : "off"}`} title={d.online ? "Conectado" : "Desconectado"} aria-hidden />
                  <span className="prow__text">
                    <span className="prow__name">
                      {d.name || d.number}
                    </span>
                    <span className="muted small">
                      {d.number} · {presenceLabel(d.presence)}
                      {dirsMany(dir) && ` · ${d.pbx}`}
                    </span>
                  </span>
                </button>
                <button type="button" className="icon-btn" onClick={() => onCall(d.number)} aria-label={`Ligar para ${d.name || d.number}`} title="Ligar">
                  <Phone size={15} aria-hidden />
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

const dirsMany = (d: DirectoryEntry[]) => new Set(d.map((x) => x.pbx_id)).size > 1;

function presenceLabel(p: string) {
  const m: Record<string, string> = {
    available: "disponível",
    away: "ausente",
    business_trip: "em viagem",
    do_not_disturb: "não perturbe",
    lunch_break: "almoço",
    off_work: "fora do expediente",
  };
  return m[p] ?? (p || "—");
}

function ContactForm({ c, onSave, onCancel }: { c: Contact; onSave: (c: Contact) => void; onCancel: () => void }) {
  const [v, setV] = useState(c);
  const set = (p: Partial<Contact>) => setV((x) => ({ ...x, ...p }));
  return (
    <form
      className="contact-form"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(v);
      }}
    >
      <div className="contact-form__head">
        <span className="strong">{c.id ? "Editar contato" : "Novo contato"}</span>
        <button type="button" className="icon-btn" onClick={onCancel} aria-label="Fechar">
          <X size={15} aria-hidden />
        </button>
      </div>
      <input className="input input--sm" value={v.name} onChange={(e) => set({ name: e.target.value })} placeholder="Nome" aria-label="Nome" autoFocus />
      <input className="input input--sm mono" value={v.number} onChange={(e) => set({ number: e.target.value })} placeholder="Número ou ramal" aria-label="Número" />
      <input className="input input--sm" value={v.company} onChange={(e) => set({ company: e.target.value })} placeholder="Empresa (opcional)" aria-label="Empresa" />
      <label className="check">
        <input type="checkbox" checked={v.favorite} onChange={(e) => set({ favorite: e.target.checked })} /> Favorito (aparece primeiro)
      </label>
      <div className="contact-form__actions">
        {c.id && (
          <button
            type="button"
            className="btn"
            onClick={() =>
              phone
                .deleteContact(c.id)
                .then(onCancel)
                .catch((e) => notify("error", errorText(e)))
            }
          >
            <Trash2 size={14} aria-hidden /> Excluir
          </button>
        )}
        <button type="submit" className="btn btn--primary" disabled={!v.name.trim() || !v.number.trim()}>
          Salvar
        </button>
      </div>
    </form>
  );
}
