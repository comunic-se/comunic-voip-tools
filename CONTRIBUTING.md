# Como contribuir

Todo o trabalho acontece pelo GitHub. Ninguém faz commit direto na `main`.

## Fluxo

1. Atualize a `main`: `git checkout main && git pull`
2. Crie uma branch: `git checkout -b tipo/descricao-curta` — ex.: `feat/mtr-jitter-por-salto`, `fix/scanner-arp-linux`
3. Faça commits pequenos e com mensagem clara (padrão abaixo).
4. Envie: `git push -u origin nome-da-branch`
5. Abra um Pull Request: `gh pr create` (ou pelo site). Peça revisão de pelo menos uma pessoa.
6. Depois de aprovado e com o CI verde, faça **Squash and merge**.

## Mensagens de commit (em português)

`tipo(área): o que mudou`

| tipo | quando |
| --- | --- |
| `feat` | funcionalidade nova |
| `fix` | correção de bug |
| `docs` | só documentação |
| `refactor` | muda o código sem mudar o comportamento |
| `test` | testes |
| `chore` | build, dependências, configuração |

Exemplos: `feat(core): REGISTER com digest`, `fix(app): gráfico do ping travando no tema claro`.

## Antes de abrir o PR

- Rust: `cargo fmt` e `cargo clippy -- -D warnings` sem erros; `cargo test` passando.
- Interface: `pnpm lint` e `pnpm test` passando.
- Python: `ruff check` e `ruff format`.
- Testou no Windows? Se mexeu em algo de rede, diga no PR se testou também no Linux.

## Regras

- Nomes no código (tipos, funções, variáveis) em inglês; comentários, documentação, commits e textos para o usuário em português.
- Números para o usuário no formato brasileiro (3,9 · 1.500), nunca com ponto decimal.
- Textos para o usuário em português do Brasil, claros e com termos técnicos corretos.
- Nada de senhas, tokens ou endereços internos no código — use variáveis de ambiente / `.env` (que não vai para o Git).
- O endereço do servidor de testes nunca aparece na interface, nos logs ou nos relatórios.
