import { useEffect, useState, type ReactNode } from "react";
import { Languages, Moon, Search, Sun } from "lucide-react";
import { Sidebar, type Page } from "./components/Sidebar";
import { Inicio } from "./pages/Inicio";
import { Rede } from "./pages/Rede";
import { Testes } from "./pages/Testes";
import { Voip } from "./pages/Voip";
import { Yeastar } from "./pages/Yeastar";
import { Monitor } from "./pages/Monitor";
import { core } from "./lib/core";
import { startPhone } from "./lib/phone";
import { installErrorLogging } from "./lib/log";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { LogsDrawer } from "./components/LogsDrawer";
import { CallPill, PhoneOverlay } from "./components/PhoneOverlay";
import { LANGS, getLang, normalizeLang, setLang, t, useLang, type Lang } from "./i18n";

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
  const keep = (p: Page, el: ReactNode) =>
    visited.has(p) || page === p ? (
      <div hidden={page !== p}>
        <ErrorBoundary name={p}>{el}</ErrorBoundary>
      </div>
    ) : null;
  const [logsOpen, setLogsOpen] = useState(false);
  // Idioma: redesenha tudo ao trocar (textos são traduzidos na hora de desenhar).
  const lang = useLang();
  const chooseLang = (l: Lang) => {
    setLang(l);
    core.setAppLanguage(l).catch(() => undefined);
  };
  useEffect(() => {
    // O que vale é o que o app tem gravado (escolha no instalador ou na barra superior).
    // Sem escolha ainda: fica o idioma do Windows, e o motor passa a usá-lo também.
    core
      .appLanguage()
      .then((saved) => {
        const l = normalizeLang(saved);
        if (l) setLang(l);
        else return core.setAppLanguage(getLang());
      })
      .catch(() => undefined);
  }, []);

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
    installErrorLogging();
    core.engineVersion().then(setVersion).catch(() => setVersion(null));
    // o discador fica ligado o tempo todo: chamadas recebidas aparecem em qualquer tela
    startPhone();
  }, []);
  const [voipTab, setVoipTab] = useState<string>("");
  useEffect(() => {
    const t = (e: Event) => setVoipTab((e as CustomEvent<string>).detail);
    window.addEventListener("comunic:voip-aba", t);
    return () => window.removeEventListener("comunic:voip-aba", t);
  }, []);
  const onDialer = page === "voip" && voipTab === "discador";

  return (
    <div className="shell">
      <Sidebar page={page} onNavigate={setPage} collapsed={collapsed} onToggle={() => setCollapsed(!collapsed)} />
      <main className="content">
        <header className="topbar">
          <label className="search">
            <Search size={17} aria-hidden />
            <span className="sr-only">{t("Rodar teste ou buscar")}</span>
            <input placeholder={t("Rodar teste ou buscar…  ex.: mtr 8.8.8.8")} />
            <kbd>{t("Ctrl K")}</kbd>
          </label>
          <div className="topbar__right">
            <CallPill onDialer={onDialer} />
            <label className="lang-select" title={t("Idioma")}>
              <Languages size={16} aria-hidden />
              <select className="input input--sm" value={lang} onChange={(e) => chooseLang(e.target.value as Lang)} aria-label={t("Idioma")}>
                {LANGS.map((l) => (
                  <option key={l.id} value={l.id} lang={l.id}>
                    {l.label}
                  </option>
                ))}
              </select>
            </label>
            <button type="button" className="version-btn mono small" onClick={() => setLogsOpen(true)} title={t("Log de erros e diagnóstico do app")} disabled={!version}>
              {version ? `v${version}` : t("modo navegador")}
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={() => setTheme(theme === "escuro" ? "claro" : "escuro")}
              aria-label={theme === "escuro" ? t("Usar tema claro") : t("Usar tema escuro")}
              title={theme === "escuro" ? t("Tema claro") : t("Tema escuro")}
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
        {keep("yeastar", <Yeastar active={page === "yeastar"} />)}
      </main>
      <PhoneOverlay onDialer={onDialer} />
      {logsOpen && <LogsDrawer onClose={() => setLogsOpen(false)} />}
    </div>
  );
}
