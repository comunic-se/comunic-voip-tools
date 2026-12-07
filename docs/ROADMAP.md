# Comunic - Voip Tools 3.0 — Roadmap

Atualizado em 04/11/2026. Versão viva (com o diagrama): documento "Comunic VoIP Tools 3.0 — Roadmap" no Claude.

A 3.0 reescreve o Comunic - Voip Tools com núcleo nativo e interface moderna, para Windows e Linux.
A v1 entrega diagnóstico de rede e VoIP genérico muito bem feito; o módulo Yeastar entra depois, sobre essa base.

## Objetivo

Um único aplicativo em que o técnico de VoIP descobre, em poucos minutos, **em qual camada está o problema** —
PC/rede local, roteador/NAT, link/operadora ou servidor SIP — e sai com um relatório pronto para o chamado.
Substitui as 9 ferramentas usadas hoje e acrescenta o veredito em português claro, com a ação recomendada.

**Para quem:** técnicos da Comunic e parceiros (liberação da v1); clientes finais depois.

| Meta da v1 | Alvo |
| --- | --- |
| Tempo do clique até o veredito do diagnóstico completo | ≤ 90 s |
| Abertura do aplicativo | ≤ 1 s |
| Interface com gráficos ao vivo | 60 fps, sem travar durante testes |
| Tamanho do instalador | ≤ 30 MB |
| Alertas | Zero de antivírus; SmartScreen esperado enquanto não houver assinatura |
| Ferramentas antigas ainda necessárias no chamado | Nenhuma |

## Escopo

**Dentro da v1**

- Windows 10/11 64 bits e Linux 64 bits (Ubuntu 22.04+, Debian 12+, Fedora/RHEL recentes).
- Três formas de uso sobre o mesmo motor: app desktop, linha de comando e serviço em segundo plano.
- Instalador oficial (MSI/EXE; .deb, .rpm, AppImage). O serviço executa o que exige privilégio; o app abre sem "Executar como administrador".
- Paridade com a 2.0 + VoIP profundo: RTP nos dois sentidos, REGISTER com usuário e senha, DSCP/QoS, expiração do NAT, análise de chamada.
- Servidor de testes da Comunic: SIP ALG, eco RTP, DSCP e NAT.
- Relatório HTML/PDF, histórico local, atualização automática, licenciamento.

**Fora da v1:** console central/agente remoto, macOS e celular. (O módulo Yeastar e o softphone completo entraram antes do previsto.)

## Tecnologias

| Camada | Escolha |
| --- | --- |
| Motor de rede | Rust + tokio, socket2/pnet, rustls, hickory-dns |
| Captura | libpcap (Linux); Npcap gratuito instalado pelo técnico no Windows, pktmon quando não houver Npcap |
| Interface | Tauri 2 + React + TypeScript + Vite |
| Gráficos / tabelas | uPlot + ECharts / TanStack Table virtualizada |
| Estilo | Tailwind CSS + tokens de design, Motion, ícones Lucide |
| Estado | Zustand + TanStack Query |
| Dados locais | SQLite (rusqlite) |
| Relatórios | Templates HTML (Tera) + PDF pela webview |
| Serviço | Windows Service / systemd + API local (REST + eventos) |
| Integrações | Python (FastAPI) — n8n, chamados, e-mail |
| Distribuição | Bundler do Tauri, atualização automática via GitHub Releases, **sem assinatura de código por enquanto** |
| Licença | Arquivo de licença assinado (Ed25519) com validade e nome |
| Qualidade | GitHub Actions (Windows + Linux a cada commit) |
| Servidor de testes | Rust, VPS Linux na Magalu Cloud |

## Arquitetura

1. `comunic-core` (Rust): todos os testes, MOS/R-factor, regras de diagnóstico, histórico.
2. `comunic-service`: serviço com privilégio; captura, ICMP bruto, DSCP, monitoramento 24/7, API local.
3. `comunic-app` (Tauri): interface; recebe resultados em fluxo contínuo.
4. `comunic-cli`: mesmos comandos da 2.0, saída em texto ou JSON.
5. `comunic-probe`: contraparte dos testes de SIP ALG, RTP, DSCP e NAT (Magalu Cloud).
6. `integrations` (Python): consome a API local do serviço.

## Módulos

| Módulo | O que faz | Versão |
| --- | --- | --- |
| Diagnóstico guiado | Testa as 4 camadas em paralelo, veredito + ação recomendada | 1.0 |
| Monitor | Ping, SIP OPTIONS, registro, portas TCP/TLS, HTTP e link; limites, eventos, histórico, notificação, webhook e e-mail; roda na bandeja do sistema | 1.0 |
| Rede local | Adaptadores, Wi-Fi, gateway, DNS, IP público, CGNAT, MTU, jitter, buffer recomendado | 1.0 |
| Scanner | Hosts, MAC, fabricante, modelo do telefone, portas, latência | 1.0 |
| Ping e MTR | Gráfico ao vivo, perda, jitter, MOS; jitter por salto e interpretação | 1.0 |
| SIP | OPTIONS, REGISTER com digest, DNS SRV/NAPTR, certificado TLS da 5061 | 1.0 |
| SIP ALG | Conclusivo (servidor Comunic) e heurístico | 1.0 |
| NAT | Tipo de NAT, preservação de porta, expiração da sessão UDP (real, com o Servidor Comunic desde a 1.1) | 1.0 |
| Portas e conexões | TCP/UDP/TLS, faixas, conexões por processo | 1.0 |
| Velocidade | Download, upload, latência sob carga, chamadas suportadas | 1.0 |
| Yeastar | P-Series pela API: troncos, ramais e alertas ao vivo (substitui o menu Sessões) | 1.0 |
| Relatórios | HTML/PDF dos testes e do Monitor | 1.x |
| Teste RTP | Voz simulada ida e volta: perda, jitter, ordem, MOS por sentido | 1.1 ✓ |
| DSCP/QoS | Marcação EF (46) chega ao servidor? | 1.1 ✓ |
| Captura e análise | Diagrama de chamada, qualidade por fluxo RTP, ouvir G.711 | 1.1 |
| Chamada de teste | INVITE real com análise do áudio | 1.2 |
| Módulo Yeastar | Perfis P-Series/S-Series, checklist, API | 2.0 |

## Design — "Sinal"

A interface como uma linha de voz viva: ondas, pulsos e conexões. Fundo azul-noite com tema claro equivalente;
gradiente ciano → azul do logo só no que é ação ou sinal ativo; estados verde/âmbar/coral/cinza sempre com ícone
e texto; sans geométrica nos títulos e números, Inter no texto, JetBrains Mono em IPs e logs; "caminho da chamada"
PC → roteador → operadora → servidor SIP como elemento central; movimento de 150–250 ms com função; ícones Lucide.

## UI e UX

Princípios: veredito antes do dado · um clique para começar · nada bloqueia · tudo ao vivo · paleta de comandos
(Ctrl+K) · cada atendimento é uma sessão · linguagem do técnico.

Navegação: Início · Monitor · Rede · Testes · VoIP · Yeastar.

Fluxos: diagnóstico guiado · problema intermitente (monitor 24/7) · investigar uma chamada (captura) · primeiro uso.

## Fases

| Fase | Duração (estimada) | Entregas | Critério para passar |
| --- | --- | --- | --- |
| 0 — Fundação | 2 semanas | Repositório, CI, esqueleto Tauri + motor; telas do design "Sinal" | Telas e stack aprovadas |
| 1 — Núcleo | 5 semanas | Motor Rust com tudo da 2.0 + REGISTER e expiração de NAT; CLI completa | CLI faz tudo o que a 2.0 faz, em Windows e Linux |
| 2 — Interface | 5 semanas | Início, Monitor, Rede, Testes, VoIP, Yeastar; serviço; relatórios | Beta interna aprovada pelos técnicos |
| 3 — Lançamento v1.0 | 2 semanas | Instaladores, atualização automática, licenças, servidor de testes, documentação | v1.0 em uso no suporte |
| 4 — VoIP profundo (v1.1/v1.2) | 4–6 semanas | RTP, DSCP, captura com diagrama, chamada de teste | Base genérica estável |
| 5 — Módulo Yeastar (v2) | a definir | Perfis, checklist, integração por API | — |

Veja as decisões tomadas em [DECISOES.md](DECISOES.md).
