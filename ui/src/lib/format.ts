import { getLocale, t } from "./i18n";
import type { IsoDate, PartialDate } from "./types";

function utcDate(y: number, m: number, d: number) {
  return new Date(Date.UTC(y, m - 1, d));
}

/** "12 March 2001" or "12 March" when the year is unknown, in the user's locale. */
export function formatPartial(p: PartialDate | null): string {
  if (!p) return "";
  const opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "long", timeZone: "UTC" };
  if (p.year) opts.year = "numeric";
  return new Intl.DateTimeFormat(getLocale(), opts).format(utcDate(p.year ?? 2000, p.month, p.day));
}

export function formatIso(iso: IsoDate, withWeekday = false): string {
  const [y, m, d] = iso.split("-").map(Number);
  const opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "long", timeZone: "UTC" };
  if (withWeekday) opts.weekday = "long";
  return new Intl.DateTimeFormat(getLocale(), opts).format(utcDate(y, m, d));
}

export function relativeDays(n: number): string {
  if (n === 0) return t("when.today");
  if (n === 1) return t("when.tomorrow");
  return t("when.in_days", { count: n });
}

export function monthNames(): string[] {
  const f = new Intl.DateTimeFormat(getLocale(), { month: "long", timeZone: "UTC" });
  return Array.from({ length: 12 }, (_, i) => f.format(utcDate(2000, i + 1, 1)));
}

/** Monday-first weekday names. */
export function weekdayNames(): string[] {
  const f = new Intl.DateTimeFormat(getLocale(), { weekday: "long", timeZone: "UTC" });
  // 2024-01-01 was a Monday.
  return Array.from({ length: 7 }, (_, i) => f.format(utcDate(2024, 1, 1 + i)));
}

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  const letters = parts.length > 1 ? [parts[0], parts[parts.length - 1]] : parts;
  return letters.map((p) => Array.from(p)[0]?.toUpperCase() ?? "").join("") || "?";
}

/** Closeness is stored 0–100; the MVP shows six levels, 0–5. */
export const toLevel = (c: number) => Math.round(Math.min(100, Math.max(0, c)) / 20);
export const fromLevel = (l: number) => l * 20;

/** "just now", "5 minutes ago", "yesterday", ... for a millisecond timestamp. */
export function timeAgo(ms: number, now = Date.now()): string {
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return t("time.just_now");
  if (minutes < 60) return t("time.minutes_ago", { count: minutes });
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return t("time.hours_ago", { count: hours });
  return t("time.days_ago", { count: Math.floor(hours / 24) });
}
