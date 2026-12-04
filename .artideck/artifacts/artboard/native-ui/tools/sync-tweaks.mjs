#!/usr/bin/env node
// Stamps the shared board parameters (pages/kit/tweaks.json) into every board under pages/.
// Artideck reads the declaration from each board's own HTML, so each board carries a copy;
// this keeps the copies identical. Boards opt in with an (initially empty) block:
//   <script type="application/json" data-ryugi-tweaks></script>
// A board that needs extra controls adds them under "extraControls" in a
// data-kit-tweaks-extra attribute: <script type="application/json" data-ryugi-tweaks
// data-kit-tweaks-extra='{"state":{...}}'>.
//
// Usage: node tools/sync-tweaks.mjs   (from anywhere; paths are resolved from this file)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const pages = path.resolve(here, "../pages");
const shared = JSON.parse(fs.readFileSync(path.join(pages, "kit/tweaks.json"), "utf8"));

const block = /(<script type="application\/json" data-ryugi-tweaks(?:\s+data-kit-tweaks-extra='([^']*)')?>)[\s\S]*?(<\/script>)/;
let changed = 0;
function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "kit") walk(file);
      continue;
    }
    if (!entry.name.endsWith(".html")) continue;
    const html = fs.readFileSync(file, "utf8");
    const m = html.match(block);
    if (!m) continue;
    const extra = m[2] ? JSON.parse(m[2]) : {};
    const decl = { version: 1, controls: { ...shared.controls, ...extra } };
    const next = html.replace(block, (_, open, __, close) => `${open}\n${JSON.stringify(decl)}\n${close}`);
    if (next !== html) {
      fs.writeFileSync(file, next);
      changed++;
    }
  }
}
walk(pages);
console.log(`sync-tweaks: ${changed} board(s) updated`);
