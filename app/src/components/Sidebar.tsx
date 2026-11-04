import { Activity, Folder, Gauge, House, Moon, Network, Phone, Sun, type LucideIcon } from "lucide-react";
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
  theme: "escuro" | "claro";
  onToggleTheme: () => void;
  version: string | null;
}

export function Sidebar({ page, onNavigate, theme, onToggleTheme, version }: Props) {
  return (
    <nav className="sidebar" aria-label="Menu principal">
      <div className="sidebar__logo">
        <Logo height={34} />
      </div>
      <ul className="nav">
        {items.map(({ id, label, icon: Icon }) => (
          <li key={id}>
            <button
              type="button"
              className="nav__item"
              aria-current={page === id ? "page" : undefined}
              onClick={() => onNavigate(id)}
            >
              <Icon size={19} strokeWidth={1.8} aria-hidden />
              {label}
            </button>
          </li>
        ))}
      </ul>
      <div className="sidebar__foot">
        <button type="button" className="theme-toggle" onClick={onToggleTheme}>
          {theme === "escuro" ? <Sun size={16} aria-hidden /> : <Moon size={16} aria-hidden />}
          {theme === "escuro" ? "Tema claro" : "Tema escuro"}
        </button>
        <span className="mono muted">{version ? `motor v${version}` : "modo navegador"}</span>
      </div>
    </nav>
  );
}
