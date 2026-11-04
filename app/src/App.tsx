import { useEffect, useState } from "react";
import { Moon, Search, Sun } from "lucide-react";
import { Sidebar, type Page } from "./components/Sidebar";
import { Inicio } from "./pages/Inicio";
import { EmBreve } from "./pages/EmBreve";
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

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    store("tema", theme);
  }, [theme]);
  useEffect(() => store("menu", collapsed ? "recolhido" : "aberto"), [collapsed]);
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
        {page === "inicio" && <Inicio />}
        {page === "monitor" && (
          <EmBreve titulo="Monitor" fase="Fase 2" itens={["Servidores com ping e portas SIP", "Alertas e histórico", "Relatório por e-mail"]} />
        )}
        {page === "rede" && <EmBreve titulo="Rede" fase="Fase 1" itens={["Tabela de rotas e conexões ativas", "Teste de portas TCP/UDP/TLS"]} />}
        {page === "testes" && <EmBreve titulo="Testes" fase="Fase 1" itens={["Ping e MTR para qualquer destino", "Teste de MTU"]} />}
        {page === "voip" && <EmBreve titulo="VoIP" fase="Fase 1" itens={["SIP OPTIONS e REGISTER", "Tipo de NAT e expiração da sessão UDP"]} />}
        {page === "sessoes" && <EmBreve titulo="Sessões" fase="Fase 2" itens={["Atendimentos por cliente e chamado", "Relatório HTML/PDF"]} />}
      </main>
    </div>
  );
}
