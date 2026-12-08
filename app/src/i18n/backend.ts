// Nomes que chegam prontos do motor (Rust) e são traduzidos na tela com t(nome).
// Ficam listados aqui para o `pnpm i18n:check` cobrar a tradução.
import { N_ } from ".";

export const BACKEND_NAMES = [
  N_("Servidor Comunic"), // SIP ALG: servidor de teste padrão
  N_("Acesso remoto"), // presets do teste de portas
  N_("Compartilhamento"), // serviços do scanner
  N_("Câmera RTSP"),
  N_("Área de trabalho remota"),
  N_("Impressora"),
  N_("2,4 GHz"), // banda do Wi-Fi
];
