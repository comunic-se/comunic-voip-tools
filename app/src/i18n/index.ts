// Idiomas da interface: Português (Brasil), English e 中文 (简体).
//
// O texto em português continua no código e serve de chave: `t("Status da Rede")`.
// As traduções ficam em `en.json` e `zh.json` (chave em português → texto traduzido).
// Texto sem tradução aparece em português — nunca some da tela.
//
// Variáveis: `t("responde em {ms} ms", { ms: br(x, 1) })`.
// Textos definidos fora de componentes (listas de abas, menus) usam `N_("...")`
// para marcar a frase e `t(label)` na hora de desenhar.
//
// O idioma vem, nesta ordem: escolha feita no app → escolha feita no instalador
// (lida pelo motor em Rust) → idioma do Windows. `pnpm i18n:check` lista as frases sem tradução.

import { createElement, Fragment, useSyncExternalStore, type ReactNode } from "react";
import en from "./en.json";
import zh from "./zh.json";

export type Lang = "pt-BR" | "en" | "zh-CN";

export const LANGS: { id: Lang; label: string; short: string }[] = [
  { id: "en", label: "English", short: "EN" },
  { id: "pt-BR", label: "Português (Brasil)", short: "PT" },
  { id: "zh-CN", label: "中文 (简体)", short: "中文" },
];

const dicts: Record<Lang, Record<string, string> | null> = { "pt-BR": null, en: en as Record<string, string>, "zh-CN": zh as Record<string, string> };

const KEY = "idioma";

export function normalizeLang(s: string | null | undefined): Lang | null {
  if (!s) return null;
  const l = s.toLowerCase();
  if (l.startsWith("pt")) return "pt-BR";
  if (l.startsWith("zh")) return "zh-CN";
  if (l.startsWith("en")) return "en";
  return null;
}

function stored(): Lang | null {
  try {
    return normalizeLang(localStorage.getItem(KEY));
  } catch {
    return null;
  }
}

/** Idioma do sistema; inglês quando não é nenhum dos três. */
export function systemLang(): Lang {
  for (const l of navigator.languages ?? [navigator.language]) {
    const n = normalizeLang(l);
    if (n) return n;
  }
  return "en";
}

let current: Lang = stored() ?? systemLang();
const listeners = new Set<() => void>();
document.documentElement.lang = current;

export const getLang = () => current;

/** Já existe uma escolha gravada neste computador (no app). */
export const hasStoredLang = () => stored() !== null;

export function setLang(l: Lang) {
  try {
    localStorage.setItem(KEY, l);
  } catch {
    /* armazenamento indisponível: vale só nesta sessão */
  }
  if (l === current) return;
  current = l;
  document.documentElement.lang = l;
  listeners.forEach((f) => f());
}

function subscribe(f: () => void) {
  listeners.add(f);
  return () => listeners.delete(f);
}

/** Idioma atual; o componente redesenha quando ele muda. */
export function useLang(): Lang {
  return useSyncExternalStore(subscribe, getLang);
}

/** Locale para números e datas (`toLocaleString`). */
export function locale(): string {
  return current === "en" ? "en-US" : current;
}

type Vars = Record<string, string | number | null | undefined>;

/** Traduz uma frase escrita em português. */
export function t(pt: string, vars?: Vars): string {
  const d = dicts[current];
  let s = (d && d[pt]) || pt;
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k] ?? "") : m));
  return s;
}

/** Marca uma frase para tradução sem traduzir agora (use `t(x)` ao exibir). */
export const N_ = (pt: string) => pt;

/** Singular/plural: `tn(n, "{n} teste", "{n} testes")`. */
export function tn(n: number, one: string, many: string, vars?: Vars): string {
  return t(n === 1 ? one : many, { n, ...vars });
}

/**
 * Frase com trechos em negrito ou código, traduzida inteira (a ordem das palavras muda entre idiomas):
 * `rich("No PABX, abra <b>Integrações → API</b> e ative a API.")`.
 */
export function rich(pt: string, vars?: Vars): ReactNode {
  const parts = t(pt, vars).split(/(<b>.*?<\/b>|<code>.*?<\/code>)/g);
  return createElement(
    Fragment,
    null,
    ...parts.map((p, i) => {
      const m = /^<(b|code)>(.*)<\/\1>$/.exec(p);
      return m ? createElement(m[1], { key: i }, m[2]) : p;
    }),
  );
}
