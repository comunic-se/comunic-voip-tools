import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { Sidebar, type Page } from "./components/Sidebar";
import { Inicio } from "./pages/Inicio";
import { EmBreve } from "./pages/EmBreve";
import { engineVersion } from "./lib/core";

type Theme = "escuro" | "claro";

function loadTheme(): Theme {
  try {
    return localStorage.getItem("tema") === "claro" ? "claro" : "escuro";
  } catch {
    return "escuro";
  }
}

export function App() {
  const [page, setPage] = useState<Page>("inicio");
  const [theme, setTheme] = useState<Theme>(loadTheme);
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("tema", theme);
    } catch {
      /* armazenamento indisponível: segue só na memória */
    }
  }, [theme]);

  useEffect(() => {
    engineVersion().then(setVersion).catch(() => setVersion(null));
  }, []);

  return (
    <div className="shell">
      <Sidebar
        page={page}
        onNavigate={setPage}
        theme={theme}
        onToggleTheme={() => setTheme(theme === "escuro" ? "claro" : "escuro")}
        version={version}
      />
      <main className="content">
        <header className="topbar">
          <label className="search">
            <Search size={17} aria-hidden />
            <span className="sr-only">Rodar teste ou buscar</span>
            <input placeholder="Rodar teste ou buscar…  ex.: mtr 8.8.8.8" />
            <kbd>Ctrl K</kbd>
          </label>
        </header>
        {page === "inicio" && <Inicio />}
        {page === "monitor" && (
          <EmBreve titulo="Monitor" fase="Fase 2" itens={["Servidores com ping e portas SIP", "Alertas e histórico", "Relatório por e-mail"]} />
        )}
        {page === "rede" && (
          <EmBreve titulo="Rede" fase="Fase 1" itens={["Adaptadores, Wi-Fi, gateway e DNS", "CGNAT e MTU", "Scanner de telefones IP"]} />
        )}
        {page === "testes" && (
          <EmBreve titulo="Testes" fase="Fase 1" itens={["Ping e MTR ao vivo", "Portas TCP/UDP/TLS", "Velocidade"]} />
        )}
        {page === "voip" && (
          <EmBreve titulo="VoIP" fase="Fase 1" itens={["SIP OPTIONS e REGISTER", "SIP ALG", "Tipo de NAT e expiração"]} />
        )}
        {page === "sessoes" && (
          <EmBreve titulo="Sessões" fase="Fase 2" itens={["Atendimentos por cliente e chamado", "Relatório HTML/PDF"]} />
        )}
      </main>
    </div>
  );
}
