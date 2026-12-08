// Confere as traduções da interface: frases sem tradução, sobras e {variáveis} diferentes.
//   pnpm i18n:check            → relatório (sai com erro se faltar algo)
//   pnpm i18n:check --keys     → lista as frases em português encontradas no código (JSON)
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const files = [];
(function walk(d) {
  for (const f of readdirSync(d)) {
    const p = join(d, f);
    if (statSync(p).isDirectory()) walk(p);
    else if (/\.(ts|tsx)$/.test(f) && (!p.includes(join("src", "i18n")) || f === "backend.ts")) files.push(p);
  }
})(root);

const STR = String.raw`"((?:[^"\\]|\\.)*)"`;
const one = new RegExp(String.raw`\b(?:t|N_|rich)\(\s*` + STR, "g");
const two = new RegExp(String.raw`\btn\([^,]+,\s*` + STR + String.raw`\s*,\s*` + STR, "g");
const keys = new Set();
const unescape = (s) => JSON.parse(`"${s}"`);
for (const f of files) {
  const src = readFileSync(f, "utf8");
  for (const m of src.matchAll(one)) keys.add(unescape(m[1]));
  for (const m of src.matchAll(two)) { keys.add(unescape(m[1])); keys.add(unescape(m[2])); }
}

if (process.argv.includes("--keys")) {
  console.log(JSON.stringify([...keys].sort(), null, 1));
  process.exit(0);
}

const vars = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(",");
let bad = 0;
for (const lang of ["en", "zh"]) {
  const dict = JSON.parse(readFileSync(join(root, "i18n", `${lang}.json`), "utf8"));
  const missing = [...keys].filter((k) => !(k in dict));
  const extra = Object.keys(dict).filter((k) => !keys.has(k));
  const wrong = [...keys].filter((k) => k in dict && vars(k) !== vars(dict[k]));
  console.log(`${lang}: ${keys.size - missing.length}/${keys.size} traduzidas`);
  for (const k of missing) console.log(`  falta: ${JSON.stringify(k)}`);
  for (const k of wrong) console.log(`  variáveis diferentes: ${JSON.stringify(k)} → ${JSON.stringify(dict[k])}`);
  for (const k of extra) console.log(`  sobra (não usada): ${JSON.stringify(k)}`);
  bad += missing.length + wrong.length;
}
process.exit(bad ? 1 : 0);
