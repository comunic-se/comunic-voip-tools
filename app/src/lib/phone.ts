// Discador (softphone): tipos, comandos e o estado ao vivo vindo do motor (evento "phone").
import { useSyncExternalStore } from "react";
import { invokeLogged } from "./log";
import { listen } from "@tauri-apps/api/event";
import { inApp, type SipTransport } from "./core";
import { t, N_ } from "../i18n";

export type CodecId = "pcmu" | "pcma" | "g722";
export type SrtpMode = "off" | "optional" | "required";
export type DtmfMode = "auto" | "rfc2833" | "info";
export type CallState = "dialing" | "ringing" | "early" | "incoming" | "connected" | "ended";

export interface AccountConfig {
  id: string;
  label: string;
  enabled: boolean;
  server: string;
  /** Porta SIP do PABX; null = padrão do transporte (5060/5061) ou SRV do DNS. */
  port: number | null;
  domain: string;
  user: string;
  auth_user: string;
  password: string;
  transport: SipTransport;
  display_name: string;
  srtp: SrtpMode;
  codecs: CodecId[];
  register: boolean;
  expires: number;
  dtmf: DtmfMode;
  voicemail: string;
  auto_answer: boolean;
  dnd: boolean;
  pbx_id: string | null;
}

export interface PhoneConfig {
  accounts: AccountConfig[];
  default_account: string | null;
  input: string | null;
  output: string | null;
  mic_gain: number;
  speaker_gain: number;
  rtp_ports: [number, number];
  call_waiting: boolean;
  ring: boolean;
}

export interface AccountView {
  id: string;
  label: string;
  user: string;
  server: string;
  transport: string;
  state: "connecting" | "registering" | "registered" | "failed" | "no_register" | "disabled";
  detail: string;
  public: string | null;
  tls_verified: boolean | null;
  mwi_new: number;
  mwi_old: number;
  voicemail: string;
  is_default: boolean;
  dnd: boolean;
  /** Para onde a conta conecta de fato: "200.1.2.3:5060 UDP (DNS SRV)". */
  address: string | null;
  /** O PABX não responde na porta configurada, mas respondeu nesta. */
  suggestion: FoundPort | null;
}

export interface FoundPort {
  transport: SipTransport;
  port: number;
  ms: number;
  status: string;
  agent: string | null;
}

export interface CallView {
  id: string;
  account: string;
  account_label: string;
  outgoing: boolean;
  number: string;
  name: string | null;
  uri: string;
  state: CallState;
  held: boolean;
  remote_held: boolean;
  muted: boolean;
  conference: boolean;
  codec: string | null;
  srtp: boolean;
  tls: boolean;
  started: number;
  connected: number | null;
  reason: string | null;
  result: string;
  transfer: string | null;
  voicemail: string;
}

export interface MediaStats {
  codec: string;
  pt: number;
  srtp: boolean;
  local: string;
  remote: string;
  rx_packets: number;
  rx_lost: number;
  rx_loss_pct: number;
  rx_loss_total_pct: number;
  rx_jitter_ms: number;
  buffer_ms: number;
  buffer_target_ms: number;
  plc: number;
  late: number;
  tx_packets: number;
  tx_kbps: number;
  rx_kbps: number;
  remote_loss_pct: number | null;
  remote_jitter_ms: number | null;
  rtt_ms: number | null;
  mos: number | null;
  mos_label: string | null;
  no_rtp_s: number | null;
  srtp_fail: number;
  direction: "sendrecv" | "sendonly" | "recvonly" | "inactive";
}

export interface HistoryEntry {
  id: string;
  account: string;
  account_label: string;
  outgoing: boolean;
  number: string;
  name: string | null;
  started: number;
  connected: number | null;
  ended: number;
  duration_s: number;
  result: string;
  reason: string | null;
  codec: string | null;
  mos: number | null;
  srtp: boolean;
}

export interface Contact {
  id: string;
  name: string;
  number: string;
  company: string;
  note: string;
  favorite: boolean;
}

export interface DirectoryEntry {
  pbx: string;
  pbx_id: string;
  number: string;
  name: string;
  presence: string;
  online: boolean;
}

export interface TraceLine {
  t: number;
  dir: "in" | "out";
  summary: string;
  raw: string;
}

export interface Devices {
  inputs: string[];
  outputs: string[];
  default_input: string | null;
  default_output: string | null;
}

type PhoneEvent =
  | { type: "accounts"; accounts: AccountView[] }
  | { type: "call"; call: CallView }
  | { type: "dtmf"; call: string; key: string }
  | { type: "stats"; call: string; stats: MediaStats; level: number }
  | { type: "history" }
  | { type: "notice"; level: "info" | "warning" | "error"; text: string };

/** Nome pelo número (contatos e ramais da Yeastar), para chamadas sem nome. */
const names: Record<string, string> = {};

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inApp()) return Promise.reject(new Error(t("Abra pelo aplicativo para usar o discador.")));
  return invokeLogged<T>(cmd, args);
}

export const phone = {
  config: () => call<PhoneConfig>("phone_config"),
  saveConfig: (config: PhoneConfig) => call<PhoneConfig>("phone_save_config", { config }),
  dial: (target: string, account?: string | null) => call<string>("phone_dial", { account: account ?? null, target }),
  answer: (id: string) => call<void>("phone_answer", { id }),
  reject: (id: string, busy = true) => call<void>("phone_reject", { id, busy }),
  hangup: (id: string) => call<void>("phone_hangup", { id }),
  hold: (id: string, on: boolean) => call<void>("phone_hold", { id, on }),
  mute: (id: string, on: boolean) => call<void>("phone_mute", { id, on }),
  dtmf: (id: string, keys: string) => call<void>("phone_dtmf", { id, keys }),
  transfer: (id: string, target: string) => call<void>("phone_transfer", { id, target }),
  attended: (id: string, withId: string) => call<void>("phone_attended", { id, with: withId }),
  conference: (ids: string[]) => call<void>("phone_conference", { ids }),
  split: (id: string) => call<void>("phone_split", { id }),
  reregister: (account: string) => call<void>("phone_reregister", { account }),
  history: (limit = 500) => call<HistoryEntry[]>("phone_history", { limit }),
  clearHistory: () => call<void>("phone_clear_history"),
  contacts: () =>
    call<Contact[]>("phone_contacts").then((l) => {
      l.forEach((c) => (names[c.number] = c.name));
      return l;
    }),
  saveContact: (contact: Contact) => call<Contact>("phone_save_contact", { contact }),
  deleteContact: (id: string) => call<void>("phone_delete_contact", { id }),
  trace: (account: string) => call<TraceLine[]>("phone_trace", { account }),
  clearTrace: (account: string) => call<void>("phone_clear_trace", { account }),
  devices: () => call<Devices>("phone_devices"),
  findPorts: (server: string) => call<FoundPort[]>("phone_find_ports", { server }),
  /** Troca a porta/transporte de uma conta e salva. */
  async usePort(account: string, f: Pick<FoundPort, "transport" | "port">) {
    const cfg = await phone.config();
    const accounts = cfg.accounts.map((a) => (a.id === account ? { ...a, port: f.port, transport: f.transport } : a));
    return phone.saveConfig({ ...cfg, accounts });
  },
  testSpeaker: () => call<void>("phone_test_speaker"),
  directory: () =>
    call<DirectoryEntry[]>("phone_directory").then((l) => {
      l.forEach((d) => d.name && !names[d.number] && (names[d.number] = d.name));
      return l;
    }),
};

// ───────────────────────────────────────── estado ao vivo

export interface Notice {
  id: number;
  level: "info" | "warning" | "error";
  text: string;
}

export interface PhoneStore {
  ready: boolean;
  accounts: AccountView[];
  /** Chamadas ativas (e as que acabaram de encerrar, por alguns segundos). */
  calls: CallView[];
  stats: Record<string, MediaStats>;
  level: number;
  historyRev: number;
  notices: Notice[];
  lastDtmf: { call: string; key: string; at: number } | null;
}

let store: PhoneStore = {
  ready: false,
  accounts: [],
  calls: [],
  stats: {},
  level: 0,
  historyRev: 0,
  notices: [],
  lastDtmf: null,
};
const subs = new Set<() => void>();
const set = (p: Partial<PhoneStore>) => {
  store = { ...store, ...p };
  subs.forEach((f) => f());
};
let started = false;
let noticeSeq = 0;

export function notify(level: Notice["level"], text: string) {
  const n = { id: ++noticeSeq, level, text };
  set({ notices: [...store.notices, n].slice(-4) });
  setTimeout(() => set({ notices: store.notices.filter((x) => x.id !== n.id) }), level === "error" ? 9000 : 6000);
}

export function dismissNotice(id: number) {
  set({ notices: store.notices.filter((x) => x.id !== id) });
}

function upsertCall(c: CallView) {
  const others = store.calls.filter((x) => x.id !== c.id);
  set({ calls: [...others, c].sort((a, b) => a.started - b.started) });
  if (c.state === "ended") {
    const { [c.id]: _gone, ...rest } = store.stats;
    set({ stats: rest });
    setTimeout(() => set({ calls: store.calls.filter((x) => !(x.id === c.id && x.state === "ended")) }), 4000);
  }
}

/** Liga o discador e passa a ouvir os eventos (uma vez, na abertura do app). */
export function startPhone() {
  if (started || !inApp()) return;
  started = true;
  listen<PhoneEvent>("phone", ({ payload: e }) => {
    switch (e.type) {
      case "accounts":
        set({ accounts: e.accounts, ready: true });
        break;
      case "call":
        upsertCall(e.call);
        break;
      case "stats":
        set({ stats: { ...store.stats, [e.call]: e.stats }, level: e.level });
        break;
      case "dtmf":
        set({ lastDtmf: { call: e.call, key: e.key, at: Date.now() } });
        break;
      case "history":
        set({ historyRev: store.historyRev + 1 });
        break;
      case "notice":
        notify(e.level, e.text);
        break;
    }
  }).catch(() => undefined);
  phone.contacts().catch(() => undefined);
  phone.directory().catch(() => undefined);
  call<{ accounts: AccountView[]; calls: CallView[] }>("phone_snapshot")
    .then((s) => {
      set({ accounts: s.accounts, ready: true });
      s.calls.forEach(upsertCall);
    })
    .catch(() => set({ ready: true }));
}

export function usePhone(): PhoneStore {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => subs.delete(f);
    },
    () => store,
  );
}

// ───────────────────────────────────────── textos

export const stateLabel: Record<CallState, string> = {
  dialing: N_("Chamando…"),
  ringing: N_("Tocando no destino"),
  early: N_("Áudio da operadora"),
  incoming: N_("Chamada recebida"),
  connected: N_("Em ligação"),
  ended: N_("Encerrada"),
};

export const resultLabel: Record<string, string> = {
  atendida: N_("Atendida"),
  perdida: N_("Perdida"),
  recusada: N_("Recusada"),
  ocupado: N_("Ocupado"),
  cancelada: N_("Cancelada"),
  falhou: N_("Falhou"),
  transferida: N_("Transferida"),
  nao_atendida: N_("Não atendida"),
  atendida_outro: N_("Atendida em outro aparelho"),
};

export const accountStateLabel: Record<AccountView["state"], string> = {
  connecting: N_("Conectando"),
  registering: N_("Registrando"),
  registered: N_("Registrado"),
  failed: N_("Com problema"),
  no_register: N_("Sem registro"),
  disabled: N_("Desativada"),
};

/** Textos já traduzidos para o idioma atual. */
export const stateText = (s: CallState) => t(stateLabel[s]);
export const resultText = (r: string) => (resultLabel[r] ? t(resultLabel[r]) : r);
export const accountStateText = (s: AccountView["state"]) => t(accountStateLabel[s]);

export const codecLabel: Record<CodecId, string> = { g722: "G.722 (HD)", pcma: "G.711 A-law", pcmu: "G.711 µ-law" };

export function duration(s: number) {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = Math.floor(s % 60);
  const p = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${p(m)}:${p(ss)}` : `${p(m)}:${p(ss)}`;
}

export const who = (c: { name: string | null; number: string }) => c.name || names[c.number] || c.number || t("Desconhecido");

export const newAccount = (): AccountConfig => ({
  id: "",
  label: "",
  enabled: true,
  server: "",
  port: null,
  domain: "",
  user: "",
  auth_user: "",
  password: "",
  transport: "udp",
  display_name: "",
  srtp: "off",
  codecs: ["g722", "pcma", "pcmu"],
  register: true,
  expires: 300,
  dtmf: "auto",
  voicemail: "*2",
  auto_answer: false,
  dnd: false,
  pbx_id: null,
});
