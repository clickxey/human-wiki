<script lang="ts">
  // Per-person or per-group reminder settings. Changes are collected in `pending`
  // and saved by the surrounding form, so Cancel really cancels.
  import { untrack } from "svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n";
  import { lockedBirthdayLine, lockedLine } from "../lib/reminderText";
  import { LOCKED_LEVELS, type LockedLevel, type Scope, type ScopeSetting, type SettingValue, type Source } from "../lib/types";

  let {
    scope,
    kind,
    name,
    label = "",
    turns = null,
    close = false,
    pending = $bindable({}),
  }: {
    scope: Scope | null;
    kind: "person" | "group";
    name: string;
    label?: string;
    turns?: number | null;
    /** Closeness 3 or more: inherits the "close people" advance reminders. */
    close?: boolean;
    pending: Record<string, SettingValue | null>;
  } = $props();

  let rows = $state<Record<string, ScopeSetting>>({});
  let closeDays = $state<number[]>([]);

  // A new person or group has nothing of its own yet: show the global values.
  // The edit form is re-created per page, so the scope it opened with is fixed.
  const initialScope = untrack(() => scope);
  api.settingsGet({ kind: "global" }).then((list) => {
    const v = list.find((s) => s.key === "notify.advance_days_close")?.effective.value;
    closeDays = Array.isArray(v) ? v : [];
  });
  api.settingsGet(initialScope ?? { kind: "global" }).then((list) => {
    rows = Object.fromEntries(
      list.map((s) => [s.key, initialScope ? s : { ...s, own: null, inherited: s.effective }]),
    );
  });

  const K = {
    level: "notify.locked_level",
    importance: "notify.birthday_importance",
    muted: "notify.muted",
    advance: "notify.advance_days",
  } as const;

  /** The value chosen here, or undefined when inheriting. */
  function chosen(key: string): SettingValue | undefined {
    if (key in pending) return pending[key] ?? undefined;
    return rows[key]?.own ?? undefined;
  }

  function choose(key: string, value: SettingValue | undefined) {
    pending = { ...pending, [key]: value === undefined ? null : value };
  }

  function sourceText(s: Source): string {
    if (s.kind === "group") return t("settings.from_group", { name: s.name });
    if (s.kind === "global") return t("settings.from_global");
    return t("settings.from_default");
  }

  function valueText(key: string, v: SettingValue): string {
    if (key === K.level) return t(`settings.level.${v}`);
    if (key === K.importance) return t(`settings.importance_short.${v}`);
    if (key === K.muted) return v ? t("settings.muted_yes") : t("settings.muted_no");
    if (key === K.advance) return (v as number[]).length ? t("settings.days_list", { days: (v as number[]).join(", ") }) : t("settings.none");
    return String(v);
  }

  /** Advance days that apply without a group or person list: everyone's plus, for close people, theirs. */
  function inheritedAdvance(): number[] {
    const r = rows[K.advance]?.inherited;
    const base = Array.isArray(r?.value) ? r.value : [];
    if (r?.source.kind === "group" || kind !== "person" || !close) return base;
    return [...new Set([...base, ...closeDays])].sort((a, b) => a - b);
  }

  function inheritText(key: string): string {
    const r = rows[key]?.inherited;
    if (!r) return t("common.loading");
    if (key === K.advance && r.source.kind !== "group" && kind === "person" && close) {
      return t("settings.inherit", { value: valueText(key, inheritedAdvance()), source: t("settings.from_close") });
    }
    return t("settings.inherit", { value: valueText(key, r.value), source: sourceText(r.source) });
  }

  function current(key: string): SettingValue | undefined {
    return chosen(key) ?? rows[key]?.inherited.value;
  }

  let advanceText = $state("");
  $effect(() => {
    const own = rows[K.advance]?.own;
    advanceText = Array.isArray(own) ? own.join(", ") : "";
  });

  function onAdvance() {
    const days = advanceText.split(/[,\s]+/).map(Number).filter((n) => Number.isInteger(n) && n >= 1 && n <= 60);
    choose(K.advance, advanceText.trim() ? days : undefined);
  }

  const preview = $derived.by(() => {
    if (current(K.muted) === true) return t("settings.preview_muted");
    if (current(K.importance) === "low" && kind === "person") return t("settings.preview_low");
    const level = (current(K.level) ?? "label") as LockedLevel;
    const who = name || t("settings.preview_name");
    // Groups have no separate label: their name is what you chose to call them.
    const line = kind === "person"
      ? lockedBirthdayLine(level, who, label, turns)
      : lockedLine(level, who, who, t("notify.kind.holiday"));
    return line ?? t("settings.preview_off");
  });
</script>

<div class="overrides">
  <label class="field">
    <span>{t("settings.locked_level")}</span>
    <select
      value={chosen(K.level) ?? ""}
      onchange={(e) => choose(K.level, (e.currentTarget as HTMLSelectElement).value || undefined)}
    >
      <option value="">{inheritText(K.level)}</option>
      {#each LOCKED_LEVELS as l}<option value={l}>{t(`settings.level.${l}`)}</option>{/each}
    </select>
  </label>

  <label class="field">
    <span>{t("settings.birthday_importance")}</span>
    <select
      value={chosen(K.importance) ?? ""}
      onchange={(e) => choose(K.importance, (e.currentTarget as HTMLSelectElement).value || undefined)}
    >
      <option value="">{inheritText(K.importance)}</option>
      {#each ["high", "normal", "low"] as l}<option value={l}>{t(`settings.importance.${l}`)}</option>{/each}
    </select>
  </label>

  <label class="field">
    <span>{t("settings.advance_days")}</span>
    <input type="text" bind:value={advanceText} onchange={onAdvance} placeholder={inheritText(K.advance)} inputmode="numeric" />
    <small>{t("settings.advance_hint")}</small>
  </label>

  <label class="field">
    <span>{t("settings.mute")}</span>
    <select
      value={chosen(K.muted) === undefined ? "" : String(chosen(K.muted))}
      onchange={(e) => {
        const v = (e.currentTarget as HTMLSelectElement).value;
        choose(K.muted, v === "" ? undefined : v === "true");
      }}
    >
      <option value="">{inheritText(K.muted)}</option>
      <option value="false">{t("settings.muted_no")}</option>
      <option value="true">{t("settings.muted_yes")}</option>
    </select>
  </label>

  <div class="preview" aria-live="polite">
    <span class="muted">{t(kind === "person" ? "settings.preview_label" : "settings.preview_label_group")}</span>
    <p>{preview}</p>
  </div>
</div>

<style>
  .overrides {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 12px;
    align-items: start;
  }
  .preview {
    grid-column: 1 / -1;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--sunken);
    font-size: var(--step--1);
  }
  .preview p {
    margin: 2px 0 0;
    font-weight: 550;
  }
</style>
