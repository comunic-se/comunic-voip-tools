// Ponte com o motor em Rust (comandos Tauri). Fora do app (navegador em `pnpm dev`)
// as chamadas retornam null, para a interface continuar navegável.
import { invoke } from "@tauri-apps/api/core";

export type Level = "no_data" | "ok" | "warning" | "critical";
export type Codec = "g711" | "g729";

export interface Finding {
  level: Level;
  title: string;
  detail: string;
  action: string | null;
}

export interface VoiceQuality {
  codec: Codec;
  r_factor: number;
  mos: number;
  label: string;
  finding: Finding;
}

export const inApp = () => "__TAURI_INTERNALS__" in window;

export async function engineVersion(): Promise<string | null> {
  return inApp() ? invoke<string>("engine_version") : null;
}

export async function estimateMos(
  rttMs: number,
  jitterMs: number,
  lossPct: number,
  codec: Codec,
): Promise<VoiceQuality | null> {
  return inApp() ? invoke<VoiceQuality>("estimate_mos", { rttMs, jitterMs, lossPct, codec }) : null;
}

export const levelLabel: Record<Level, string> = {
  no_data: "Sem dados",
  ok: "OK",
  warning: "Atenção",
  critical: "Crítico",
};

/** Número no formato brasileiro: 3,9 */
export const br = (n: number, digits = 1) =>
  n.toLocaleString("pt-BR", { minimumFractionDigits: digits, maximumFractionDigits: digits });
