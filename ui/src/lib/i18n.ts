// Every user-facing string goes through t(). Adding a language = adding a JSON file
// in src/locales with the same keys. Plural entries are objects keyed by
// Intl.PluralRules categories ("one", "few", "many", "other", ...).

import en from "../locales/en.json";

type Entry = string | Partial<Record<Intl.LDMLPluralRule, string>>;
type Catalog = Record<string, Entry>;

const catalogs: Record<string, Catalog> = { en };
let locale = "en";
let plural = new Intl.PluralRules(locale);

export function setLocale(next: string) {
  if (catalogs[next]) {
    locale = next;
    plural = new Intl.PluralRules(locale);
  }
}

export function getLocale() {
  return locale;
}

export function t(key: string, vars: Record<string, string | number> = {}): string {
  const entry = catalogs[locale][key] ?? catalogs.en[key];
  if (entry === undefined) {
    if (import.meta.env.DEV) console.warn(`missing translation: ${key}`);
    return key;
  }
  let text: string;
  if (typeof entry === "string") {
    text = entry;
  } else {
    const n = Number(vars.count ?? 0);
    text = entry[plural.select(n)] ?? entry.other ?? key;
  }
  return text.replace(/\{(\w+)\}/g, (_, name) =>
    vars[name] === undefined ? `{${name}}` : formatVar(vars[name]),
  );
}

function formatVar(v: string | number): string {
  return typeof v === "number" ? new Intl.NumberFormat(locale).format(v) : v;
}
