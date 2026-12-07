# comunic-probe

Servidor de testes da Comunic, rodando em Docker na VPS da Magalu Cloud ao lado do UniFi. O app usa
o servidor para:

- **SIP ALG:** espelho SIP em UDP/TCP 5060. Para cada INVITE, devolve o que recebeu (cabeçalhos no
  `180`, SDP no `500`, em base64), no mesmo formato que o teste de SIP ALG do app já entende.
  OPTIONS recebe `200 OK`.
- **Eco RTP:** recebe voz simulada (RTP G.711, 20 ms) e devolve cada pacote do mesmo tamanho. Junto
  vão a contagem e a hora de chegada no servidor, o que permite separar perda e jitter de **envio** e
  de **recebimento**. As estatísticas do lado do servidor (perda, ordem, jitter RFC 3550) vêm sob
  pedido.
- **DSCP/QoS:** informa com que DSCP cada pacote chegou e devolve o eco com a mesma marcação.
- **NAT:** informa o IP:porta público visto e, depois de N segundos de silêncio (até 900 s), manda um
  pacote de volta pela mesma porta ou pela alternativa. Isso mede a expiração real da sessão UDP no
  roteador, detecta NAT simétrico e mostra o tipo de filtragem.

O endereço do servidor nunca aparece no app, nos logs nem nos relatórios. O app só mostra "Servidor
Comunic".

## Protocolo

O protocolo está em `src/wire.rs`. É UDP binário e começa com `CVT1`. Para não servir de refletor,
segue estas regras:

- todo pedido tem no mínimo 64 bytes e nenhuma resposta passa disso;
- o eco tem exatamente o tamanho recebido;
- eco, estatísticas e NAT exigem um cookie (HMAC do IP, válido por 5 a 10 minutos), que só é
  entregue ao endereço que pediu.

A crate também é uma biblioteca. Com `default-features = false` fica só o protocolo, que é o que o
`comunic-core` usa no cliente (`net::probe`).

## Rodar

```bash
cargo run -p comunic-probe                     # portas padrão (5060 exige root ou CAP_NET_BIND_SERVICE)
COMUNIC_PROBE_SIP_PORT=15060 cargo run -p comunic-probe
cargo run -p comunic-cli -- rtp --servidor 127.0.0.1
cargo run -p comunic-cli -- nat-servidor --max 60 --servidor 127.0.0.1
```

As variáveis de configuração estão em `src/main.rs`. A instalação na VPS está descrita em
[`deploy/probe/README.md`](../../deploy/probe/README.md).
