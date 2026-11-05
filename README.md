<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-escuro.svg">
    <img src="assets/brand/logo-claro.svg" alt="Comunic.se voip tools" width="420">
  </picture>
</p>

# Comunic - Voip Tools

Ferramenta única de diagnóstico de rede e VoIP da [Comunic.se](https://comunic.se), para Windows e Linux.
Em poucos minutos mostra **em qual camada está o problema** — PC/rede local, roteador/NAT, link/operadora
ou servidor SIP — e gera o relatório para anexar no chamado.

> **Status:** versão 3.0 em desenvolvimento (Fase 1 — Núcleo). Já funcionam: Início (status, saúde, placas, scanner, ping, MTR), Rede (portas, conexões, DNS, rotas, MTU, Wi-Fi) e Testes (ping/MTR livres, estabilidade, velocidade com bufferbloat, SIP ALG e histórico antes × depois) e VoIP (teste de registro, qualify, NAT e sessão UDP; discador em construção). Veja o [roadmap](docs/ROADMAP.md).

---

## ⚠️ Aviso: o Windows vai mostrar um alerta ao abrir o instalador

O executável do Comunic - Voip Tools **ainda não tem assinatura digital de código**. Por isso, ao abrir o
instalador, o Windows SmartScreen exibe a mensagem **"O Windows protegeu o computador"**. Isso é esperado
e não indica vírus.

**Para instalar:**

1. Baixe o instalador **somente** pela página de [Releases](../../releases) deste repositório.
2. Na tela azul do SmartScreen, clique em **Mais informações**.
3. Confira se o arquivo é o que você baixou daqui e clique em **Executar assim mesmo**.

Se o arquivo veio de qualquer outro lugar (e-mail, WhatsApp, pendrive), **não execute** — baixe de novo pelo
GitHub. A assinatura de código está prevista para uma versão futura; até lá este aviso continua valendo.

---

## O que ele faz

**Já funcionando — Início:**

- **Status da Rede:** IP interno e externo, gateway, roteador (fabricante e modelo), link (cabo/Wi-Fi, velocidade, sinal), acesso à internet, CGNAT e SIP ALG.
- **Saúde da Rede:** download, upload, latência, jitter, perda, MOS, buffer de jitter recomendado e chamadas simultâneas por codec (G.711, G.722, G.729, Opus).
- **Placas de rede:** todas as placas com MAC, fabricante, IPs, gateway, DNS, MTU, velocidade, Wi-Fi e alertas (duas placas na mesma rede, VPN com rota padrão, sinal fraco, DHCP falhando).
- **Scanner de rede:** dispositivos, fabricante pelo MAC (destaca telefonia IP: Yeastar, Yealink, Grandstream, Intelbras…), modelo pela página web ou SIP, portas abertas — com Ping, MTR e acesso web em um clique.
- **Ping e MTR ao vivo**, com interpretação automática do caminho.

**Já funcionando — Rede:**

- **Portas:** TCP, UDP com resposta real (SIP OPTIONS, STUN, DNS) e TLS com o certificado (vencido, perto de vencer, não confiável). Conjuntos prontos: VoIP, Yeastar, Web, Acesso remoto.
- **Conexões ativas** por programa (netstat), com filtro SIP/RTP.
- **DNS:** registros SIP do domínio (NAPTR, SRV de UDP/TCP/TLS, A) e comparação do DNS do computador com Cloudflare, Google, Quad9 e OpenDNS. Detecta DNS interceptado.
- **Rotas e MTU:** por onde sai o tráfego para um destino, tabela de rotas e MTU do caminho (PPPoE, túnel/VPN).
- **Wi-Fi:** redes próximas, ocupação dos canais e o melhor canal para o roteador.

**Já funcionando — VoIP:**

- **Teste de registro:** REGISTER como um telefone, por UDP, TCP ou TLS (SRV automático), com autenticação digest MD5/SHA-256. Explica a resposta em português (senha errada, 403, 404, PABX sem resposta, certificado TLS não confiável, NAT) e mostra a troca de mensagens SIP. Cancela o registro no fim para não "roubar" chamadas do ramal.
- **Qualify:** SIP OPTIONS contínuo para vários PABX e troncos, com tempo de resposta, perda, jitter e modelo do servidor.
- **NAT e sessão UDP:** tipo de NAT e por quanto tempo o roteador mantém a porta UDP aberta sem tráfego, com o keep-alive recomendado.
- **Discador (softphone):** em construção por etapas — chamadas com áudio, recursos de PABX, TLS+SRTP e codecs, teste de mídia.

**Já funcionando — Testes:**

- **Ping e MTR livres:** vários destinos ao mesmo tempo, com intervalo, tamanho, TTL e "não fragmentar"; copia em texto (formato WinMTR) ou CSV.
- **Estabilidade:** gateway, DNS, internet e PABX pingados juntos por 5 min a 4 h (ou até parar), com linha do tempo, quedas e picos — e diz em qual camada está o problema (rede local, operadora ou caminho até o PABX).
- **Velocidade + bufferbloat:** quanto a latência sobe com o link cheio, nota de A+ a F e o que fazer (SQM/QoS).
- **SIP ALG:** conclusivo com o Servidor Comunic (mostra o que foi reescrito) e heurístico contra o PABX do cliente.
- **Histórico antes × depois:** salve resultados com um nome e compare dois do mesmo tipo, com o que melhorou e o que piorou.

**Já funcionando — Monitor:**

- **O que vigia:** hosts por ping (latência, perda, jitter, MOS), PABX e troncos por SIP OPTIONS, registro de um ramal de teste, portas TCP/TLS (com validade do certificado), sites e APIs (HTTP) e o link de internet (troca de IP público, velocidade e bufferbloat agendados).
- **Sem alarme falso:** só avisa depois de N falhas seguidas (padrão 3) e só normaliza depois de N verificações boas.
- **Alertas:** notificação do Windows/Linux, webhook em JSON para o n8n (texto pronto para WhatsApp/Telegram) e e-mail por SMTP — vários eventos ao mesmo tempo viram um e-mail só — com relatório diário opcional.
- **Histórico:** 48 h de medições detalhadas e 30 dias de resumo por hora e eventos (SQLite), com gráfico e disponibilidade por item. Importa lista colada do Excel.
- **Bandeja do sistema:** ao fechar a janela o app continua perto do relógio, com um ponto verde/amarelo/vermelho no ícone; pode iniciar junto com o Windows.

**Já funcionando — Yeastar (P-Series pela API):**

- Vários PABX de clientes (Software, Appliance e Cloud Edition), com Client ID/Secret guardados só no computador.
- Troncos e ramais ao vivo pelo WebSocket de eventos da Yeastar (registro de ramal 30007 e de tronco 30010), com consulta completa a cada minuto: estado de cada tronco, telefone SIP registrado (IP), Linkus desktop/celular/web e presença.
- Alertas pelos mesmos canais do Monitor: tronco caiu/normalizou, ramal vigiado (★) desregistrou, API sem resposta ou credencial recusada.
- **Você escolhe o que monitorar em cada PABX:** quais troncos (todos ou só os marcados), quais ramais (★, telefone SIP ou qualquer aparelho), e a infraestrutura da VM — ping (latência, perda, jitter, MOS), rota até a VM (MTR a cada 5 min, avisa quando o caminho muda), portal web/API com o certificado e o serviço SIP (OPTIONS em UDP/TCP/TLS), com limites próprios.
- Aba **Saúde** com tudo num lugar: API, VM, rota (saltos), portal, SIP, troncos e ramais vigiados, com disponibilidade de 24 h.
- MTR em um clique até o servidor de cada tronco ou até a VM.

**Já funcionando — Discador (menu VoIP):**

- **Softphone completo** com pilha SIP própria: vários ramais ao mesmo tempo (UDP, TCP ou TLS), registro com digest MD5/SHA-256, NAT tratado pelo rport e RTP simétrico.
- **Chamadas:** ligar, atender, recusar, mudo, espera, DTMF (RFC 2833/4733 ou SIP INFO), chamada em espera, rediscar, caixa postal com aviso de recado (MWI), não perturbe e atendimento automático (inclusive interfone/paging da Yeastar).
- **Transferência cega e assistida** (REFER com Replaces), receber transferências e **conferência a 3** mixada no próprio computador.
- **Áudio:** G.722 (HD), G.711 A-law e µ-law, microfone e fone escolhidos, buffer de jitter adaptativo e disfarce de perda; **SRTP** (AES_CM_128_HMAC_SHA1_80, conferido com a libsrtp) obrigatório ou opcional.
- **Qualidade ao vivo de cada chamada:** MOS, jitter, perda na descida e na subida (RTCP), RTT e buffer — e o aviso de "áudio mudo" quando o RTP não chega (NAT, firewall ou SIP ALG).
- **Histórico** de chamadas (com MOS médio), **contatos** do computador e os **ramais da Yeastar** do Monitor com presença; **log SIP** de cada conta para o técnico.
- Chamada recebida aparece em qualquer tela e na bandeja, com a janela fechada.

**A caminho:** Opus, teste de RTP com eco no Servidor Comunic, captura SIP/RTP e relatórios — ver o [roadmap](docs/ROADMAP.md).

Substitui: Advanced IP Scanner, WinMTR, SIP ALG Detector, ping, ipconfig, netstat, nc/nmap, Wireshark/tcpdump e speedtest.

## Estrutura do repositório

```
crates/
  core/         motor de diagnóstico (Rust) — todos os testes, pilha SIP e regras
  monitor/      monitor 24/7: agendamento, histórico (SQLite) e alertas
  phone/        discador: agente SIP, RTP/SRTP, codecs, áudio, histórico e contatos
  cli/          linha de comando
  probe/        servidor de testes da Comunic (VPS Magalu Cloud)
app/            interface desktop (Tauri 2 + React + TypeScript)
integrations/   integrações em Python (n8n, chamados, e-mail)
docs/           roadmap, decisões e documentação técnica
scripts/        configuração do ambiente e utilitários
```

## Para desenvolvedores

1. Configure o ambiente (Windows): `powershell -ExecutionPolicy Bypass -File .\scripts\setup-ambiente.ps1`
2. Leia o [guia de contribuição](CONTRIBUTING.md).

```
# app desktop (abre a janela com recarga automática)
cd app
pnpm install
pnpm tauri dev

# linha de comando (status, adapters, ping, mtr, scan, alg, cgnat, nat, speed, health, ports, conns, dns, routes, mtu, wifi, mos)
cargo run -p comunic-cli -- status
cargo run -p comunic-cli -- scan 192.168.0.0/24
cargo run -p comunic-cli -- mtr 8.8.8.8 -c 20 --json

# testes e verificações (o CI roda os mesmos no Windows e no Linux)
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Requisitos: Rust estável (MSVC no Windows), Node.js LTS + pnpm, Python 3.12+, Git e GitHub CLI.
No Linux, as dependências do Tauri e do áudio: `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libasound2-dev`.
Na primeira chamada o Firewall do Windows pergunta se o app pode usar a rede: permita em redes privadas (é o áudio RTP).

Laboratório do discador sem PABX: `cargo run -p comunic-phone --example lab` sobe um PABX de mentira em `127.0.0.1:5090` e dois ramais-robô (1002 e 1003) que atendem sozinhos; cadastre no app o ramal 1001, senha `SenhaForte1`.
Para captura de pacotes no Windows: [Npcap](https://npcap.com) gratuito (o pktmon nativo é usado quando o Npcap não está instalado).

## Equipe

Pedro Lucena, Guilherme, Rafael e Poliana — Comunic.se.

## Suporte

suporte@comunic.se

© Comunic.se — todos os direitos reservados. Uso interno e por parceiros autorizados. Veja [LICENSE](LICENSE).
