import { useEffect, useState, type ReactNode } from "react";
import { Moon, Search, Sun } from "lucide-react";
import { Sidebar, type Page } from "./components/Sidebar";
import { Inicio } from "./pages/Inicio";
import { EmBreve } from "./pages/EmBreve";
import { Rede } from "./pages/Rede";
import { Testes } from "./pages/Testes";
import { Voip } from "./pages/Voip";
import { Monitor } from "./pages/Monitor";
import { core } from "./lib/core";

type Theme = "escuro" | "claro";

function stored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function store(key: string, v: string) {
  try {
    localStorage.setItem(key, v);
  } catch {
    /* armazenamento indisponível: segue só na memória */
  }
}

export function App() {
  const [page, setPage] = useState<Page>("inicio");
  const [theme, setTheme] = useState<Theme>(stored("tema") === "claro" ? "claro" : "escuro");
  const [collapsed, setCollapsed] = useState(stored("menu") === "recolhido");
  const [version, setVersion] = useState<string | null>(null);
  // Páginas já abertas continuam montadas (escondidas): testes longos seguem rodando ao trocar de menu.
  const [visited, setVisited] = useState<Set<Page>>(() => new Set([page]));
  useEffect(() => setVisited((v) => (v.has(page) ? v : new Set(v).add(page))), [page]);
  const keep = (p: Page, el: ReactNode) => (visited.has(p) || page === p ? <div hidden={page !== p}>{el}</div> : null);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    store("tema", theme);
  }, [theme]);
  useEffect(() => store("menu", collapsed ? "recolhido" : "aberto"), [collapsed]);
  // Atalho da bandeja ("Ver o Monitor")
  useEffect(() => {
    const go = (e: Event) => setPage((e as CustomEvent<Page>).detail);
    window.addEventListener("comunic:navegar", go);
    return () => window.removeEventListener("comunic:navegar", go);
  }, []);
  useEffect(() => {
    core.engineVersion().then(setVersion).catch(() => setVersion(null));
  }, []);

  return (
    <div className="shell">
      <Sidebar page={page} onNavigate={setPage} collapsed={collapsed} onToggle={() => setCollapsed(!collapsed)} />
      <main className="content">
        <header className="topbar">
          <label className="search">
            <Search size={17} aria-hidden />
            <span className="sr-only">Rodar teste ou buscar</span>
            <input placeholder="Rodar teste ou buscar…  ex.: mtr 8.8.8.8" />
            <kbd>Ctrl K</kbd>
          </label>
          <div className="topbar__right">
            <span className="mono muted small">{version ? `v${version}` : "modo navegador"}</span>
            <button
              type="button"
              className="icon-btn"
              onClick={() => setTheme(theme === "escuro" ? "claro" : "escuro")}
              aria-label={theme === "escuro" ? "Usar tema claro" : "Usar tema escuro"}
              title={theme === "escuro" ? "Tema claro" : "Tema escuro"}
            >
              {theme === "escuro" ? <Sun size={17} aria-hidden /> : <Moon size={17} aria-hidden />}
            </button>
          </div>
        </header>
        {keep("inicio", <Inicio />)}
        {keep("monitor", <Monitor active={page === "monitor"} />)}
        {keep("rede", <Rede />)}
        {keep("testes", <Testes />)}
        {keep("voip", <Voip />)}
        {page === "sessoes" && <EmBreve titulo="Sessões" fase="Fase 2" itens={["Atendimentos por cliente e chamado", "Relatório HTML/PDF"]} />}
      </main>
    </div>
  );
}
