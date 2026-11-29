// WCAG contrast of the text colours against their backgrounds, per theme, read from src/styles.css.
//   node dev-tools/contrast.mjs
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const block = (sel) => {
  const i = css.indexOf(sel + " {");
  const body = css.slice(i, css.indexOf("}", i));
  return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)].map((m) => [m[1], m[2]]));
};
const themes = {
  bright: block(":root"),
  dark: { ...block(":root"), ...block(':root[data-theme="dark"]') },
  mix: { ...block(":root"), ...block(':root[data-theme="mix"]') },
};
const lum = (hex) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
// [text, background, what, needed]  4.5 for body text, 3 for large text and UI parts
const pairs = [
  ["ink", "bg", "body text on the page", 4.5],
  ["ink", "surface", "text in panels", 4.5],
  ["ink-2", "bg", "secondary text", 4.5],
  ["ink-2", "surface", "secondary text in panels", 4.5],
  ["ink-3", "bg", "hints and muted text", 4.5],
  ["ink-3", "surface", "hints in panels", 4.5],
  ["accent", "bg", "accent text and links", 4.5],
  ["accent", "surface", "accent text in panels", 4.5],
  ["accent-ink", "accent", "text on primary buttons", 4.5],
  ["danger", "surface", "error text", 4.5],
  ["warn", "surface", "warning text", 4.5],
  ["border-2", "bg", "borders of inputs", 3],
];
let bad = 0;
for (const [theme, v] of Object.entries(themes)) {
  console.log(`\n${theme}`);
  for (const [a, b, what, need] of pairs) {
    if (!v[a] || !v[b]) continue;
    const r = ratio(v[a], v[b]);
    const ok = r >= need;
    if (!ok) bad++;
    console.log(`  ${ok ? "ok  " : "LOW "} ${r.toFixed(2).padStart(5)}  (${need})  ${what}: ${a} ${v[a]} on ${b} ${v[b]}`);
  }
}
console.log(`\n${bad} below the target`);
