// Проверяет, что тексты есть на обоих языках и для каждого ключа, который использует интерфейс.
import fs from "node:fs";

const read = (lang) => JSON.parse(fs.readFileSync(`src/i18n/locales/${lang}.json`, "utf8"));
const flat = (o, prefix = "") =>
  Object.entries(o).flatMap(([k, v]) => (typeof v === "object" ? flat(v, `${prefix}${k}.`) : [prefix + k]));
const ru = new Set(flat(read("ru")));
const en = new Set(flat(read("en")));

const source = fs
  .readdirSync("src", { recursive: true })
  .filter((f) => /\.tsx?$/.test(f))
  .map((f) => fs.readFileSync(`src/${f}`, "utf8"))
  .join("\n");
const used = new Set([...source.matchAll(/["'](\w+(?:\.\w+)+)["']/g)].map((m) => m[1]).filter((k) => k.split(".")[0] in read("ru")));

const { SETTINGS } = await import("../src/components/settings/settingsSchema.ts");
for (const [tab, { fields }] of Object.entries(SETTINGS)) {
  used.add(`settings.tabs.${tab}`);
  for (const f of fields) {
    used.add(`settings.fields.${f.s}.${f.k}.title`);
    for (const v of f.options ?? []) used.add(`settings.options.${f.k}.${v}`);
  }
}

const problems = [
  ...[...ru].filter((k) => !en.has(k)).map((k) => `нет в en: ${k}`),
  ...[...en].filter((k) => !ru.has(k)).map((k) => `нет в ru: ${k}`),
  ...[...used].filter((k) => !ru.has(k)).map((k) => `нет текста: ${k}`),
];
console.log(problems.join("\n") || `Тексты в порядке: ${ru.size} ключей.`);
process.exit(problems.length ? 1 : 0);
