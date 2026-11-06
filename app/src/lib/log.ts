// Log de erros da interface: vai para o mesmo arquivo do app (comando app_log), em lotes.
import { invoke } from "@tauri-apps/api/core";

const inApp = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export type LogLevel = "error" | "warn" | "info";
export interface LogEntry {
  t: number;
  lvl: LogLevel;
  src: string;
  msg: string;
  detail?: string | null;
}

let queue: { lvl: LogLevel; src: string; msg: string; detail: string | null }[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;
const recent = new Map<string, number>();

const text = (e: unknown) => (e instanceof Error ? e.message : typeof e === "string" ? e : JSON.stringify(e));

/** Registra no log do app (repetições iguais em menos de 10 s viram uma só). */
export function appLog(lvl: LogLevel, src: string, msg: unknown, detail?: unknown) {
  const m = text(msg).slice(0, 2000);
  const key = `${lvl}|${src}|${m}`;
  const now = Date.now();
  if ((recent.get(key) ?? 0) > now - 10_000) return;
  recent.set(key, now);
  if (recent.size > 200) recent.clear();
  const d = detail instanceof Error ? detail.stack ?? detail.message : detail == null ? null : text(detail);
  queue.push({ lvl, src, msg: m, detail: d ? d.slice(0, 8000) : null });
  if (!timer) timer = setTimeout(flush, 800);
}

function flush() {
  timer = null;
  const entries = queue;
  queue = [];
  if (!entries.length || !inApp()) return;
  invoke("app_log", { entries }).catch(() => undefined);
}

let installed = false;

/** Erros não tratados da interface (exceções e promessas rejeitadas) vão para o log. */
export function installErrorLogging() {
  if (installed) return;
  installed = true;
  window.addEventListener("error", (e) => {
    appLog("error", "ui", e.message || "erro de script", e.error ?? `${e.filename}:${e.lineno}:${e.colno}`);
  });
  window.addEventListener("unhandledrejection", (e) => {
    appLog("error", "ui", `promessa rejeitada: ${text(e.reason)}`, e.reason);
  });
  window.addEventListener("beforeunload", flush);
}

/** Chamada ao app com o erro registrado (como aviso: muitos são mensagens para o técnico). */
export function invokeLogged<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return invoke<T>(cmd, args).catch((e) => {
    appLog("warn", `comando:${cmd}`, e);
    throw e;
  });
}

export const logs = {
  list: (level: LogLevel = "info", days = 3, limit = 800) => invoke<LogEntry[]>("app_logs", { level, days, limit }),
  dir: () => invoke<string>("app_logs_dir"),
  open: () => invoke<void>("app_open_logs"),
  clear: () => invoke<void>("app_clear_logs"),
  report: () => invoke<string>("app_log_report"),
};
