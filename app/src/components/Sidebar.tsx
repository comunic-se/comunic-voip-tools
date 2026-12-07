// Menu lateral: fixo na tela (não rola com o conteúdo), só recolhe/expande e mostra os menus.
// Regra do projeto — ver docs/design/SINAL.md.
import { Activity, ChevronsLeft, ChevronsRight, Gauge, House, Network, Phone, Server, type LucideIcon } from "lucide-react";
import { Logo } from "./Logo";
import { t, N_ } from "../i18n";

export type Page = "inicio" | "monitor" | "rede" | "testes" | "voip" | "yeastar";

const items: { id: Page; label: string; icon: LucideIcon }[] = [
  { id: "inicio", label: N_("Início"), icon: House },
  { id: "monitor", label: N_("Monitor"), icon: Activity },
  { id: "rede", label: N_("Rede"), icon: Network },
  { id: "testes", label: N_("Testes"), icon: Gauge },
  { id: "voip", label: "VoIP", icon: Phone },
  { id: "yeastar", label: N_("Yeastar"), icon: Server },
];

interface Props {
  page: Page;
  onNavigate: (p: Page) => void;
  collapsed: boolean;
  onToggle: () => void;
}

export function Sidebar({ page, onNavigate, collapsed, onToggle }: Props) {
  return (
    <nav className={`sidebar${collapsed ? " sidebar--collapsed" : ""}`} aria-label={t("Menu principal")}>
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
              title={collapsed ? t(label) : undefined}
            >
              <Icon size={19} strokeWidth={1.8} aria-hidden />
              <span className="nav__label">{t(label)}</span>
            </button>
          </li>
        ))}
      </ul>
      <button
        type="button"
        className="nav__item sidebar__toggle"
        onClick={onToggle}
        aria-label={collapsed ? t("Expandir menu") : t("Recolher menu")}
        title={collapsed ? t("Expandir menu") : t("Recolher menu")}
      >
        {collapsed ? <ChevronsRight size={19} aria-hidden /> : <ChevronsLeft size={19} aria-hidden />}
        <span className="nav__label">{t("Recolher")}</span>
      </button>
    </nav>
  );
}
