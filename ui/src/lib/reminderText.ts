// Mirrors src-tauri/src/agent.rs so settings screens can preview what a locked
// reminder will say. Both use the same catalog keys.
import { initials } from "./format";
import { t } from "./i18n";
import type { LockedLevel } from "./types";

const cap = (s: string) => s.charAt(0).toLocaleUpperCase() + s.slice(1);

/** One digest line at a given locked-reminder level, or null when the level is "off". */
export function lockedLine(level: LockedLevel, name: string, label: string, what: string, fullWhat = what): string | null {
  if (level === "off") return null;
  const who = level === "full" ? name
    : level === "label" ? label.trim() || null
    : level === "initials" ? initials(name).split("").join(".") + "."
    : null;
  const shown = level === "full" ? fullWhat : what;
  return who ? t("notify.line", { who, what: shown }) : t("notify.line_generic", { what: cap(shown) });
}

export function lockedBirthdayLine(level: LockedLevel, name: string, label: string, turns: number | null): string | null {
  const what = t("notify.what.birthday");
  const full = turns !== null ? t("notify.what.birthday_turns", { count: turns }) : what;
  return lockedLine(level, name, label, what, full);
}
