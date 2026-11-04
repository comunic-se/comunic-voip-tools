# Design "Sinal"

Direção visual da 3.0: a interface como uma linha de voz viva — ondas, pulsos e o caminho da chamada
(PC → roteador → operadora → servidor SIP). Protótipo navegável: canvas "Comunic - Voip Tools 3.0 — Telas Sinal" no Claude.

## Regras permanentes da interface

Valem até o fim do projeto; qualquer mudança passa por decisão registrada em `docs/DECISOES.md`.

1. **Menu lateral fixo.** O painel da esquerda não rola com o conteúdo: fica sempre visível na altura da janela.
2. **O menu só faz três coisas:** mostrar os menus, recolher e expandir. Nada de status, versão, tema ou atalhos
   dentro dele — isso fica na barra superior. Recolhido, mostra só a marca (triângulos) e os ícones, com o nome
   do menu ao passar o mouse; a escolha fica salva.

## Marca

Os dois triângulos equiláteros do logo Comunic.se foram mantidos; todas as medidas saem da altura **H** da marca:

| Medida | Valor | Uso |
| --- | --- | --- |
| H/φ | 0,618 H | altura das maiúsculas de COMUNIC.SE (Barlow Condensed 800) |
| H/φ³ | 0,236 H | altura de "voip tools" (Barlow 300), justificado na largura do nome |
| H/φ⁴ | 0,146 H | respiro entre as linhas, deslocamento entre os triângulos, espaço até o nome |

1/φ + 1/φ³ + 1/φ⁴ = 1 — as duas linhas fecham exatamente a altura dos triângulos.

**Ícone (versão B, aprovada em 04/11/2026):** quadrado de 144, marca com 144/φ² = 55 de altura, cantos de 144/φ³ = 34,
pulso branco cujo traço descendente corre pelo vão entre os triângulos. Até 64 px usa-se a versão sem pulso (`icone-pequeno.svg`),
porque o traço some em tamanhos pequenos.

Arquivos em [`assets/brand/`](../../assets/brand): logos claro/escuro (texto convertido em curvas), marca, ícones SVG/PNG/ICO e `tokens.css`.

## Cores

| Papel | Escuro | Claro |
| --- | --- | --- |
| Fundo | `#08111F` | `#F1F5F9` |
| Superfície 1 / 2 | `#0D1829` / `#12203A` | `#FFFFFF` / `#F6F9FC` |
| Texto / secundário | `#E7EEF7` / `#9DAFC6` | `#0F172A` / `#526075` |
| OK · Atenção · Crítico | `#34D399` · `#FBBF24` · `#FF6B81` | `#047857` · `#B45309` · `#C81E3A` |

Marca: ciano `#00C4E3`, azul `#00A0E1`, grafite `#1E1C1C`. O gradiente ciano → azul só aparece na ação principal.
Estado nunca é só cor: sempre ícone + texto.

## Tipografia

Barlow Condensed (títulos e números) · Inter (texto) · JetBrains Mono (IPs, portas, logs).
Escala em passos de √φ a partir de 14: **11 · 14 · 18 · 23 · 29 · 37 · 46**.

## Espaço, cantos e proporção

- Espaços em Fibonacci: 3 · 5 · 8 · 13 · 21 · 34 · 55. Menu lateral: 233 px.
- Cantos: 5 · 8 · 13 · 21 · pílula.
- Painéis lado a lado dividem a largura em φ : 1 (veredito e ação; lista e detalhe).
- Movimento: 150–250 ms, sempre com função; respeita "reduzir movimento".
- Ícones de interface: Lucide (traço fino).
