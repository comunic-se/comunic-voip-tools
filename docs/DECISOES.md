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
