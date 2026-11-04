// Menu lateral: fixo na tela (não rola com o conteúdo), só recolhe/expande e mostra os menus.
// Regra do projeto — ver docs/design/SINAL.md.
import { Activity, ChevronsLeft, ChevronsRight, Folder, Gauge, House, Network, Phone, type LucideIcon } from "lucide-react";
import { Logo } from "./Logo";

export type Page = "inicio" | "monitor" | "rede" | "testes" | "voip" | "sessoes";

const items: { id: Page; label: string; icon: LucideIcon }[] = [
  { id: "inicio", label: "Início", icon: House },
  { id: "monitor", label: "Monitor", icon: Activity },
  { id: "rede", label: "Rede", icon: Network },
  { id: "testes", label: "Testes", icon: Gauge },
  { id: "voip", label: "VoIP", icon: Phone },
  { id: "sessoes", label: "Sessões", icon: Folder },
];

interface Props {
  page: Page;
  onNavigate: (p: Page) => void;
  collapsed: boolean;
  onToggle: () => void;
}

export function Sidebar({ page, onNavigate, collapsed, onToggle }: Props) {
  return (
    <nav className={`sidebar${collapsed ? " sidebar--collapsed" : ""}`} aria-label="Menu principal">
      <div className="sidebar__logo">
        <Logo height={34} compact={collapsed} />
      </div>
      <ul className="nav">
        {items.map(({ id, label, icon: Icon }) => (
          <li key={id}>
            <button
              type="button"
              className="nav__item"
              aria-current={page === id ? "page" : undefined}
              onClick={() => onNavigate(id)}
              title={collapsed ? label : undefined}
            >
              <Icon size={19} strokeWidth={1.8} aria-hidden />
              <span className="nav__label">{label}</span>
            </button>
          </li>
        ))}
      </ul>
      <button
        type="button"
        className="nav__item sidebar__toggle"
        onClick={onToggle}
        aria-label={collapsed ? "Expandir menu" : "Recolher menu"}
        title={collapsed ? "Expandir menu" : "Recolher menu"}
      >
        {collapsed ? <ChevronsRight size={19} aria-hidden /> : <ChevronsLeft size={19} aria-hidden />}
        <span className="nav__label">Recolher</span>
      </button>
    </nav>
  );
}
