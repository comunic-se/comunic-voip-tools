# Servidor de testes da Comunic na VPS (Docker, ao lado do UniFi)

O `comunic-probe` roda na VPS da Magalu Cloud (`unifi-magalu`) num projeto do Docker Compose separado
do UniFi (`/opt/unifi`). O UniFi não é parado nem alterado.

| Porta | Protocolo | Uso |
| --- | --- | --- |
| 5060 | UDP e TCP | Espelho SIP ALG (o app compara o INVITE enviado com o que chegou) e OPTIONS |
| 7000 | UDP | Controle: cookie, IP público visto, agendamento do teste de NAT |
| 7001 | UDP | Porta alternativa: NAT simétrico e filtragem |
| 16384 | UDP | Eco RTP (voz simulada) e leitura do DSCP |

O UniFi usa 3478/udp, 6789, 8080, 8443, 8843 e 8880, então nenhuma porta coincide.

## 1. Liberar as portas na Magalu Cloud

No painel da Magalu Cloud, abra **Rede → Grupos de segurança** e edite o grupo da VPS. Adicione regras
de **entrada** vindas de `0.0.0.0/0`:

- UDP 5060
- TCP 5060
- UDP 7000–7001
- UDP 16384

Se o `ufw` estiver ativo na VPS (`sudo ufw status`), libere as mesmas portas nele também:

```bash
sudo ufw allow 5060/udp
sudo ufw allow 5060/tcp
sudo ufw allow 7000:7001/udp
sudo ufw allow 16384/udp
```

## 2. Baixar o código na VPS

O repositório é privado. Para clonar, use um token do GitHub com permissão só de leitura neste
repositório. Crie em **GitHub → Settings → Developer settings → Fine-grained tokens**, com
**Contents: Read-only**. O Git pede o token no lugar da senha.

```bash
sudo mkdir -p /opt/comunic-probe
sudo chown ubuntu: /opt/comunic-probe
git clone https://github.com/comunic-se/comunic-voip-tools /opt/comunic-probe/src
```

## 3. Levar o binário para a VPS

A VPS não compila nada, porque não tem disco nem memória sobrando ao lado do UniFi e do MongoDB.
O binário estático (cerca de 1,4 MB, sem dependências) é gerado numa máquina de desenvolvimento
Linux ou WSL:

```bash
deploy/probe/compilar-binario.sh      # cria deploy/probe/comunic-probe e mostra o SHA-256
```

Depois, copie o binário para a VPS. No Windows, rode no PowerShell, na pasta onde está o arquivo:

```powershell
scp .\comunic-probe ubuntu@IP-DA-VPS:/opt/comunic-probe/src/deploy/probe/comunic-probe
```

## 4. Configurar e subir

```bash
cd /opt/comunic-probe/src/deploy/probe
sha256sum comunic-probe               # confira com o SHA-256 que foi mostrado na compilação
chmod +x comunic-probe
cp .env.example .env
sed -i "s/^COMUNIC_PROBE_SECRET=.*/COMUNIC_PROBE_SECRET=$(openssl rand -hex 32)/" .env
sudo docker compose up -d --build
```

A imagem é montada a partir do zero (`FROM scratch`): tem cerca de 2 MB e não baixa nada da
internet. O container sobe sozinho com a VPS (`restart: unless-stopped`).

## 5. Conferir

```bash
sudo docker compose ps          # STATUS deve mostrar "healthy"
sudo docker compose logs -f     # "comunic-probe ... no ar — SIP 5060/udp+tcp, ..."
```

Teste de fora da VPS, de qualquer computador com a CLI:

```powershell
$env:COMUNIC_PROBE_SERVER = "IP-DA-VPS"
comunic-voip-tools rtp
comunic-voip-tools nat-servidor --max 120
```

## Atualizar

Gere o binário novo (passo 3), copie com `scp` e rode:

```bash
cd /opt/comunic-probe/src
git pull
cd deploy/probe
sudo docker compose up -d --build
```

## Segurança e recursos

- **Uso público com limites.** O eco e o teste de NAT exigem um cookie que só chega a quem pediu, o
  que impede o servidor de refletir tráfego para IP forjado. Nenhuma resposta de controle é maior que
  o pedido. Há limite por IP (600 pacotes/s; SIP 2 mensagens/s) e de fluxos simultâneos.
- **Container restrito.** Roda com `cap_drop: ALL` (só `NET_BIND_SERVICE` para abrir a 5060),
  sistema de arquivos somente leitura e `no-new-privileges`. Está limitado a 64 MB de memória e
  meia CPU, para não disputar recursos com o UniFi e o MongoDB. Em repouso usa cerca de 3 MB.
- **Rede do host** (`network_mode: host`). Assim o servidor vê o IP:porta real do cliente, sem o NAT
  do Docker no meio, o que é essencial no teste de NAT, e recebe o DSCP intacto.
- **Log.** Mostra só um resumo a cada 5 minutos (quantidade de testes, descartes por limite e cookies
  inválidos), sem guardar IPs. Varreduras de SIP na 5060 são normais na internet e aparecem como
  descartes por limite.
