# Novidades

## 1.2.0 — 08/12/2026

### Idiomas: português, inglês e chinês
- **Instalador (.exe):** ao abrir, pergunta o idioma — **English**, **Português (Brasil)** ou **中文 (简体)** — e o app já abre nele.
- **No app:** seletor de idioma na barra superior, ao lado do tema; troca na hora, sem reiniciar.
- Tudo traduzido: telas, diagnósticos e recomendações dos testes, mensagens do discador, menu da bandeja, notificações e e-mails/webhooks do Monitor (assunto, texto e relatório diário).
- Números e datas seguem o idioma (3,9 em português · 3.9 em inglês e chinês).
- Instalação pelo MSI (GPO): o app começa no idioma do Windows (inglês quando não é português nem chinês) e dá para trocar no seletor.

## 1.1.0 — 07/12/2026

### Servidor Comunic: testes de verdade até a internet
- **Testes → Voz (RTP):** simula uma chamada G.711 até o Servidor Comunic e de volta e mostra perda, jitter e MOS **separados para envio e recebimento**, ida e volta e se a marcação de voz **DSCP EF** sobrevive ao caminho. Salva no histórico "antes × depois".
- **VoIP → NAT e sessão UDP:** agora com o Servidor Comunic — mede o tempo **real** que o roteador mantém a porta UDP aberta (o servidor responde depois de 15 s, 30 s, 60 s… de silêncio, todas as esperas em paralelo), além de NAT simétrico, filtragem e porta preservada. O teste por STUN continua como alternativa quando a saída para o servidor está bloqueada.
- **Testes → SIP ALG:** o teste conclusivo usa o espelho do próprio Servidor Comunic (antes, um servidor de terceiros).
- **CLI:** comandos `rtp` e `nat-servidor`.
- **Servidor (`comunic-probe`):** Rust, em Docker na VPS da Magalu ao lado do UniFi (`deploy/probe`), imagem de ~2 MB, protegido contra uso como refletor e com limites por IP.

## 1.0.1 — 09/11/2026

### Porta SIP em todo lugar
- **Discador:** campo **Porta SIP** em cada conta (vazio = 5060/5061 ou o SRV do DNS). Digitar `pabx:5080` no endereço separa a porta sozinho.
- **Procurar a porta no PABX:** botão na conta que manda um OPTIONS nas portas SIP mais usadas (UDP, TCP e TLS) e mostra onde o PABX responde, com o tempo e o modelo — "Usar" aplica.
- **A porta mudou no PABX? O discador percebe:** quando nada responde onde a conta aponta (porta fechada, recusa ou registro sem resposta duas vezes seguidas), ele procura sozinho, avisa e mostra o botão **Usar porta X** na conta. Sem resposta via UDP agora é detectada na hora (porta inalcançável), não depois de 32 s.
- A conta mostra para onde conecta de fato (IP:porta, transporte e se veio do SRV do DNS), e a cada falha de registro o endereço é resolvido de novo (pega mudança de IP/porta no DNS).
- **Monitor:** os itens "Serviço SIP" e "Registro de ramal" têm campo de porta separado e, quando o PABX para de responder, o alerta diz se ele está respondendo em outra porta ("a porta pode ter mudado").
- **VoIP → Registro:** campo de porta separado.


## 1.0.0 — 06/11/2026

Primeira versão completa do Comunic - Voip Tools.

### O que tem
- **Início:** status da rede, saúde em um clique, placas, scanner da rede local, ping e MTR.
- **Rede:** portas, conexões, DNS (SRV do SIP e comparação de servidores), rotas, MTU e Wi-Fi.
- **Testes:** ping/MTR livres, estabilidade, velocidade com bufferbloat, SIP ALG e histórico "antes × depois".
- **VoIP:** teste de registro, qualify, NAT e sessão UDP, e o **discador** completo — vários ramais (UDP/TCP/TLS), SRTP, G.722/G.711, espera, DTMF, transferência cega e assistida, conferência a 3, histórico, contatos e qualidade ao vivo (MOS, jitter, perda, RTT).
- **Monitor 24/7:** ping, SIP, registro, portas, TLS, páginas web, rota e internet, com notificação, webhook (n8n), e-mail e relatório diário; continua na bandeja com a janela fechada.
- **Yeastar (P-Series):** troncos, ramais e eventos ao vivo pela API, com monitoramento escolhido item a item (VM, rota, portal/API, serviço SIP).
- **Log de erros** do app com relatório pronto para o suporte (clique na versão, no topo).

### Correções da revisão final
- Arquivo de configuração corrompido não é mais sobrescrito em silêncio: vira cópia `.corrompido-<data>` e entra no log.
- Senhas do Monitor no Windows: o app não troca mais as permissões do arquivo (podia deixá-lo ilegível depois de abrir o app como administrador, e piscava uma janela de console).
- Um item antigo com problema não impede mais salvar, adicionar ou remover outros (Monitor e Yeastar).
- Monitor: vários endereços de uma vez no mesmo cadastro.
- Discador: desligar logo depois de discar funciona; resposta atrasada a uma chamada já cancelada é confirmada e desligada (o outro lado não fica "na linha"); chamada recebida sem CANCEL para de tocar após 3 min; mudar servidor/senha durante uma chamada aplica quando ela acaba; fechar o app por qualquer caminho cancela os registros SIP.
- Uma falha numa parte do app não derruba as outras (travas internas tolerantes a falha).
- Testes contínuos: reiniciar um teste com o mesmo nome não perde mais o botão de parar; teste de estabilidade limitado a 24 h.
- Webhook com erro mostra a causa real (conexão recusada, DNS, certificado) em vez de só "error sending request".
- CI (Windows e Linux) volta a passar: dependência de áudio do Linux, certificado de teste do discador versionado e teste de porta fechada ajustado ao Windows.
- Créditos da equipe no README e no app (painel de diagnóstico, ao clicar na versão).
- Log: a versão do Windows sai legível; o log não esconde mais frases como "senha recusada" (só o valor de senhas e tokens); reinícios do modo de desenvolvimento não contam como queda.
