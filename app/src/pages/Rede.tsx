import { useState } from "react";
import { Cable, Globe2, Route, Wifi } from "lucide-react";
import { Tabs } from "../components/ui";
import { Portas } from "./rede/Portas";
import { Dns } from "./rede/Dns";
import { Rotas } from "./rede/Rotas";
import { WifiTab } from "./rede/Wifi";
import { t } from "../i18n";

type Tab = "portas" | "dns" | "rotas" | "wifi";
const KEY = "rede.aba";

function saved(): Tab {
  try {
    const v = localStorage.getItem(KEY);
    return v === "dns" || v === "rotas" || v === "wifi" ? v : "portas";
  } catch {
    return "portas";
  }
}

export function Rede() {
  const [tab, setTab] = useState<Tab>(saved);
  const change = (t: Tab) => {
    setTab(t);
    try {
      localStorage.setItem(KEY, t);
    } catch {
      /* sem armazenamento: só nesta sessão */
    }
  };
  return (
    <div className="page">
      <header className="page__head">
        <h1 className="display-37">{t("Rede")}</h1>
        <Tabs
          label={t("Ferramentas de rede")}
          value={tab}
          onChange={change}
          tabs={[
            { id: "portas", label: t("Portas e conexões"), icon: <Cable size={16} aria-hidden /> },
            { id: "dns", label: "DNS", icon: <Globe2 size={16} aria-hidden /> },
            { id: "rotas", label: t("Rotas e MTU"), icon: <Route size={16} aria-hidden /> },
            { id: "wifi", label: "Wi-Fi", icon: <Wifi size={16} aria-hidden /> },
          ]}
        />
      </header>
      {/* As abas ficam montadas para não perder resultados ao trocar */}
      <div hidden={tab !== "portas"}><Portas /></div>
      <div hidden={tab !== "dns"}><Dns /></div>
      <div hidden={tab !== "rotas"}><Rotas /></div>
      <div hidden={tab !== "wifi"}><WifiTab active={tab === "wifi"} /></div>
    </div>
  );
}
