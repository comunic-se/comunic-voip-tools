# Decisões do projeto

| Data | Tema | Decisão |
| --- | --- | --- |
| 04/11/2026 | Stack | Rust (motor) + Tauri 2/React (interface) + Python (integrações com n8n, APIs e afins) |
| 04/11/2026 | Equipe | Pedro Lucena, Guilherme, Rafael e Poliana, colaborando somente via GitHub (`comunic-se`) |
| 04/11/2026 | Captura no Windows | Npcap gratuito instalado pelo técnico; pktmon quando o Npcap não estiver presente |
| 04/11/2026 | Servidor de testes | VPS na Magalu Cloud |
| 04/11/2026 | Nome | Mantém "Comunic - Voip Tools" |
| 04/11/2026 | Distribuição da v1 | Interna e para parceiros |
| 04/11/2026 | Design | Direção "Sinal" aprovada |
| 04/11/2026 | Assinatura de código (Windows) | **Não será feita por enquanto.** README e cada Release avisam do SmartScreen. Quando retomada: certificado OV com assinatura em nuvem (~US$ 150–300/ano); o Azure Artifact Signing não atende empresas no Brasil e o EV não traz mais vantagem no SmartScreen. |
| 04/11/2026 | Marca | Logo Comunic.se reconstruído com proporção áurea (H/φ, H/φ³, H/φ⁴); ícone versão B (com pulso) aprovado. Ver [design/SINAL.md](design/SINAL.md) |
| 04/11/2026 | Menu lateral | Fixo (não rola), só mostra os menus e recolhe/expande — regra permanente. Tema e versão ficam na barra superior |
| 04/11/2026 | Tela Início | Quatro blocos: Status da Rede, Saúde da Rede (codec escolhido pelo técnico), Placas de rede e Scanner com Ping, MTR e acesso web |
| 04/11/2026 | Menu Rede | Abas: Portas e conexões · DNS · Rotas e MTU · Wi-Fi. Abas ficam dentro da página (o menu lateral só leva às páginas) |
| 04/11/2026 | Menu Testes | Abas: Ping e MTR · Estabilidade · Velocidade · SIP ALG · Histórico. Testes seguem rodando ao trocar de aba ou de menu (páginas visitadas ficam montadas) |
| 04/11/2026 | Bufferbloat | Ping ICMP a 1.1.1.1 durante download e upload; nota pelo maior aumento: A+ < 5 ms, A < 30, B < 60, C < 200, D < 400, F acima |
| 04/11/2026 | Estabilidade | 1 ping/s por destino; queda = 3+ perdas seguidas; pico = mais que o dobro da mediana e +30 ms; gráfico com ~120 barras qualquer que seja a duração |
| 04/11/2026 | Histórico | Um arquivo JSON por resultado na pasta de dados do app (`historico/`); comparação só entre resultados do mesmo tipo, ignorando diferenças dentro do ruído de medição |
| 04/11/2026 | Menu VoIP | Abas: Discador · Registro · Qualify · NAT e sessão UDP. Pilha SIP própria em Rust (`crates/core/src/voip`), base comum dos testes e do discador |
| 04/11/2026 | Discador | Softphone completo, em etapas: 1) base SIP (feita); 2) chamadas com áudio, G.711, DTMF, mudo/espera e qualidade ao vivo; 3) transferência, conferência, vários ramais, histórico/contatos; 4) TLS+SRTP, G.722, Opus; 5) teste de RTP com eco na VPS (Magalu) |
| 04/11/2026 | Senhas SIP | Nunca gravadas no histórico nem nas preferências do formulário. No discador ficam em `discador/segredos.json`, separado da configuração (como no Monitor) e voltam mascaradas para a interface; o cofre do sistema (Credential Manager / Secret Service) fica para depois |
| 04/11/2026 | Sessão UDP | Medida por STUN (silêncio de 15 s a 5 min e nova consulta); roteadores que preservam a porta podem esconder a expiração — versão definitiva virá com o servidor de eco na VPS |
| 05/11/2026 | Monitor | Vigia ping, SIP OPTIONS, registro de ramal, portas TCP/TLS, HTTP e link de internet. Roda dentro do app e continua na **bandeja do sistema** ao fechar a janela (opção de iniciar com o sistema, minimizado). Serviço do Windows fica para depois, se for preciso monitorar sem usuário logado |
| 05/11/2026 | Alertas do Monitor | Notificação do sistema, webhook (n8n) e e-mail SMTP. Cai após 3 falhas seguidas e normaliza após 2 boas (ajustável); eventos que chegam em até 20 s viram um e-mail só; relatório diário opcional na hora escolhida |
| 05/11/2026 | Histórico do Monitor | SQLite (`monitor.db`): medições brutas por 48 h, resumo por hora e eventos por 30 dias (ajustável até 365). Senhas de ramal e do SMTP em `secrets.json` separado, com acesso só do usuário |
| 05/11/2026 | Menu Sessões | Removido. No lugar entra o menu **Yeastar** |
| 05/11/2026 | Yeastar | P-Series (Software Edition, plano Ultimate) pela OpenAPI v1.0: token de 30 min reaproveitado e renovado (limite de 8 tokens por aplicação), consulta a cada minuto e WebSocket de eventos 30007/30010 para avisar na hora. Credencial recusada espera 15 min antes de tentar de novo (o PABX bloqueia o IP após várias falhas). Alertas pelo motor do Monitor |
| 05/11/2026 | Yeastar — monitoramento por PABX | Cada PABX tem seu "O que monitorar": troncos (todos ou selecionados), ramais vigiados (SIP ou qualquer aparelho) e verificações da VM — ping, rota (MTR a cada 5 min, evento quando o caminho muda), portal web/API + certificado e SIP OPTIONS. As verificações da VM rodam no agendador do Monitor (mesmo histórico, histerese e alertas) e aparecem também no Monitor, só para leitura. Mudar só a seleção não reconecta à API |
| 05/11/2026 | Discador | Crate `comunic-phone`: uma thread por conta dona da conexão SIP (UDP/TCP/TLS) e um motor de mídia com relógio de 20 ms que mistura microfone, fone, tons e conferência (16 kHz mono interno). Codecs G.722, G.711 A/µ; SRTP SDES AES_CM_128_HMAC_SHA1_80 (vetores da RFC 3711 e conferência com a libsrtp nos testes); DTMF RFC 4733 com SIP INFO de reserva; RTCP SR/RR para RTT e perda na subida |
| 05/11/2026 | Discador — comportamento | Atender ou ligar põe a chamada atual em espera; conferência a 3 mixada no computador; transferência assistida por REFER com Replaces; senha recusada no registro para de tentar (evita o bloqueio de IP da Yeastar); áudio só abre durante chamada ou toque. Sem cancelamento de eco: recomendar fone de ouvido |
| 05/11/2026 | Opus | Fica para a próxima entrega: exige a libopus nativa (CMake no Windows) e relógio RTP de 48 kHz; entra depois de validado no build de Windows |
| 18/11/2026 | Idiomas | Português (Brasil), inglês e chinês simplificado. Texto em português continua no código e serve de chave: `t()` na interface (traduções em `app/src/i18n/*.json`, conferidas por `pnpm i18n:check`) e `tr!`/`trf!` no motor, com as três versões lado a lado. Instalador NSIS com seletor de idioma; a escolha vai para `idioma.txt` na pasta do app e vale na primeira abertura após cada instalação; depois manda o seletor da barra superior (guardado em `preferencias.json`). MSI segue só em en-US e o app usa o idioma do Windows. Logs e o relatório para o suporte ficam em português; eventos já gravados no histórico do Monitor ficam no idioma em que aconteceram |
| 07/12/2026 | Servidor de testes — hospedagem | `comunic-probe` em Docker na mesma VPS do UniFi (Magalu Cloud, `unifi-magalu`), em projeto do Compose separado (`/opt/comunic-probe`), rede do host e portas 5060 udp/tcp, 7000–7001/udp e 16384/udp — nenhuma em comum com o UniFi. Limites de CPU/memória para não disputar com o controlador |
| 07/12/2026 | Servidor de testes — protocolo | UDP próprio (`CVT1`) com cookie por IP contra reflexão; o espelho SIP ALG mantém o formato do servidor usado hoje, para trocar sem mudar o app |
