<script lang="ts">
  import { api, isTauri } from "../lib/api";
  import { t } from "../lib/i18n";
  import { lockedBirthdayLine } from "../lib/reminderText";
  import DevicesSection from "./DevicesSection.svelte";
  import { LOCKED_LEVELS, type AppConfig, type ApiError, type LockedLevel, type SettingValue } from "../lib/types";

  // Settings here apply everywhere and save as soon as they change.
  let values = $state<Record<string, SettingValue>>({});
  let config = $state<AppConfig | null>(null);
  let saved = $state("");
  let error = $state("");

  api.settingsGet({ kind: "global" }).then((list) => {
    values = Object.fromEntries(list.map((s) => [s.key, s.effective.value]));
  });
  // Tray and start-at-login only exist on desktop.
  if (isTauri) {
    api.platform().then((p) => {
      if (p === "desktop") api.appConfigGet().then((c) => (config = c));
    });
  }

  let savedTimer: ReturnType<typeof setTimeout>;
  function flash(key: string) {
    saved = key;
    clearTimeout(savedTimer);
    savedTimer = setTimeout(() => (saved = ""), 1600);
  }

  async function set(key: string, value: SettingValue) {
    error = "";
    try {
      await api.settingSet({ kind: "global" }, key, value);
      values[key] = value;
      flash(key);
    } catch (e) {
      error = (e as ApiError).message;
    }
  }

  const days = (text: string) =>
    text.split(/[,\s]+/).map(Number).filter((n) => Number.isInteger(n) && n >= 1 && n <= 60);
  const list = (v: SettingValue | undefined) => (Array.isArray(v) ? v.join(", ") : "");

  async function setConfig(patch: Partial<AppConfig>) {
    if (!config) return;
    const next = { ...config, ...patch };
    await api.appConfigSet(next);
    config = next;
    flash("app");
  }

  // Passphrase and recovery code.
  let oldPass = $state("");
  let newPass = $state("");
  let newPass2 = $state("");
  let passMsg = $state("");
  let passErr = $state("");
  async function changePassphrase(e: SubmitEvent) {
    e.preventDefault();
    passMsg = passErr = "";
    if (newPass !== newPass2) {
      passErr = t("lock.mismatch");
      return;
    }
    try {
      await api.vaultChangePassphrase(oldPass, newPass);
      oldPass = newPass = newPass2 = "";
      passMsg = t("settings.passphrase_changed");
    } catch (err) {
      const ae = err as ApiError;
      passErr = ae.code === "wrong_secret" ? t("settings.wrong_current") : ae.message;
    }
  }

  let codePass = $state("");
  let newCode = $state("");
  let codeErr = $state("");
  async function replaceCode(e: SubmitEvent) {
    e.preventDefault();
    codeErr = "";
    try {
      newCode = await api.vaultNewRecoveryCode(codePass);
      codePass = "";
    } catch (err) {
      const ae = err as ApiError;
      codeErr = ae.code === "wrong_secret" ? t("settings.wrong_current") : ae.message;
    }
  }

  const sample = $derived(
    lockedBirthdayLine((values["notify.locked_level"] ?? "label") as LockedLevel, t("settings.preview_name"), "", 30) ??
      t("settings.preview_off"),
  );
</script>

<div class="page">
  <h1>{t("settings.title")}</h1>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}

  <DevicesSection />

  <section>
    <h2>{t("settings.reminders")}</h2>
    <div class="row">
      <label class="field">
        <span>{t("settings.digest_time")}{#if saved === "notify.digest_time"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <input
          type="time"
          value={values["notify.digest_time"] ?? "09:00"}
          onchange={(e) => set("notify.digest_time", (e.currentTarget as HTMLInputElement).value)}
        />
        <small>{t("settings.digest_hint")}</small>
      </label>
    </div>
    <div class="row two">
      <label class="field">
        <span>{t("settings.advance_close")}{#if saved === "notify.advance_days_close"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <input
          type="text"
          inputmode="numeric"
          value={list(values["notify.advance_days_close"])}
          onchange={(e) => set("notify.advance_days_close", days((e.currentTarget as HTMLInputElement).value))}
        />
        <small>{t("settings.advance_close_hint")}</small>
      </label>
      <label class="field">
        <span>{t("settings.advance_everyone")}{#if saved === "notify.advance_days"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <input
          type="text"
          inputmode="numeric"
          value={list(values["notify.advance_days"])}
          placeholder={t("settings.none")}
          onchange={(e) => set("notify.advance_days", days((e.currentTarget as HTMLInputElement).value))}
        />
        <small>{t("settings.advance_hint")}</small>
      </label>
    </div>
    <div class="row two">
      <label class="field">
        <span>{t("settings.birthday_importance")}{#if saved === "notify.birthday_importance"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <select
          value={values["notify.birthday_importance"] ?? "normal"}
          onchange={(e) => set("notify.birthday_importance", (e.currentTarget as HTMLSelectElement).value)}
        >
          {#each ["high", "normal", "low"] as l}<option value={l}>{t(`settings.importance.${l}`)}</option>{/each}
        </select>
      </label>
    </div>

    <fieldset class="levels">
      <legend>{t("settings.locked_level")}{#if saved === "notify.locked_level"} <em class="ok">{t("settings.saved")}</em>{/if}</legend>
      <p class="muted small">{t("settings.locked_intro")}</p>
      {#each LOCKED_LEVELS as l}
        <label class="choice">
          <input
            type="radio"
            name="level"
            value={l}
            checked={values["notify.locked_level"] === l}
            onchange={() => set("notify.locked_level", l)}
          />
          <span>
            <strong>{t(`settings.level.${l}`)}</strong>
            <span class="muted">{t(`settings.level_desc.${l}`)}</span>
          </span>
        </label>
      {/each}
      <div class="sample">
        <span class="muted">{t("settings.preview_label_generic")}</span>
        <p>{sample}</p>
      </div>
      <p class="muted small">{t("settings.locked_overrides")}</p>
    </fieldset>
  </section>

  {#if config}
    <section>
      <h2>{t("settings.app")}{#if saved === "app"} <em class="ok">{t("settings.saved")}</em>{/if}</h2>
      <label class="check">
        <input type="checkbox" checked={config.keep_in_tray} onchange={(e) => setConfig({ keep_in_tray: (e.currentTarget as HTMLInputElement).checked })} />
        <span>{t("settings.keep_in_tray")}<small class="muted">{t("settings.keep_in_tray_hint")}</small></span>
      </label>
      <label class="check">
        <input type="checkbox" checked={config.start_at_login} onchange={(e) => setConfig({ start_at_login: (e.currentTarget as HTMLInputElement).checked })} />
        <span>{t("settings.start_at_login")}<small class="muted">{t("settings.start_at_login_hint")}</small></span>
      </label>
    </section>
  {/if}

  <section>
    <h2>{t("settings.security")}</h2>
    <div class="row">
      <label class="field">
        <span>{t("settings.auto_lock")}{#if saved === "security.auto_lock_minutes"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <select
          value={values["security.auto_lock_minutes"] ?? 10}
          onchange={(e) => set("security.auto_lock_minutes", Number((e.currentTarget as HTMLSelectElement).value))}
        >
          {#each [1, 5, 10, 15, 30, 60, 120] as m}<option value={m}>{t("settings.minutes", { count: m })}</option>{/each}
        </select>
      </label>
    </div>

    <form class="box" onsubmit={changePassphrase}>
      <h3>{t("settings.change_passphrase")}</h3>
      <div class="form-grid">
        <label class="field"><span>{t("settings.current_passphrase")}</span><input type="password" bind:value={oldPass} autocomplete="current-password" required /></label>
        <label class="field"><span>{t("lock.new_passphrase")}</span><input type="password" bind:value={newPass} minlength="8" autocomplete="new-password" required /></label>
        <label class="field"><span>{t("lock.repeat_passphrase")}</span><input type="password" bind:value={newPass2} autocomplete="new-password" required /></label>
      </div>
      {#if passErr}<p class="error-text" role="alert">{passErr}</p>{/if}
      {#if passMsg}<p class="ok-text">{passMsg}</p>{/if}
      <div><button class="btn" disabled={newPass.length < 8 || !oldPass}>{t("settings.change_passphrase")}</button></div>
    </form>

    <form class="box" onsubmit={replaceCode}>
      <h3>{t("settings.new_code")}</h3>
      <p class="muted small">{t("settings.new_code_hint")}</p>
      {#if newCode}
        <p class="code">{newCode}</p>
        <p class="muted small">{t("lock.code_warning")}</p>
      {:else}
        <div class="form-grid">
          <label class="field"><span>{t("settings.current_passphrase")}</span><input type="password" bind:value={codePass} autocomplete="current-password" required /></label>
        </div>
        {#if codeErr}<p class="error-text" role="alert">{codeErr}</p>{/if}
        <div><button class="btn" disabled={!codePass}>{t("settings.new_code_button")}</button></div>
      {/if}
    </form>
  </section>

  <section>
    <h2>{t("settings.dates")}</h2>
    <div class="row two">
      <label class="field">
        <span>{t("settings.leap_day")}{#if saved === "dates.leap_day"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <select value={values["dates.leap_day"] ?? "feb28"} onchange={(e) => set("dates.leap_day", (e.currentTarget as HTMLSelectElement).value)}>
          <option value="feb28">{t("settings.leap_feb28")}</option>
          <option value="mar1">{t("settings.leap_mar1")}</option>
        </select>
      </label>
      <label class="field">
        <span>{t("settings.upcoming_days")}{#if saved === "upcoming.window_days"} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <select value={values["upcoming.window_days"] ?? 60} onchange={(e) => set("upcoming.window_days", Number((e.currentTarget as HTMLSelectElement).value))}>
          {#each [14, 30, 60, 90, 180, 366] as d}<option value={d}>{t("settings.days", { count: d })}</option>{/each}
        </select>
      </label>
    </div>
  </section>
</div>

<style>
  .page {
    padding: 40px 48px 64px;
    max-width: 820px;
    display: grid;
    gap: 36px;
  }
  h1 {
    font-size: var(--step-4);
  }
  section {
    display: grid;
    gap: 16px;
  }
  h2 {
    font-size: var(--step-2);
    border-bottom: 1px solid var(--line);
    padding-bottom: 6px;
  }
  h3 {
    font-size: var(--step-1);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 320px);
    gap: 16px;
  }
  .row.two {
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    align-items: start;
  }
  .ok {
    color: var(--spruce);
    font-style: normal;
    font-weight: 600;
    font-size: var(--step--1);
    margin-left: 6px;
  }
  .ok-text {
    color: var(--spruce);
    margin: 0;
    font-size: var(--step--1);
  }
  .small {
    font-size: var(--step--1);
    margin: 0;
  }
  .levels {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 6px;
  }
  .levels legend {
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
    padding: 0;
    margin-bottom: 4px;
  }
  .choice {
    display: flex;
    gap: 10px;
    align-items: baseline;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
    cursor: pointer;
  }
  .choice:has(input:checked) {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .choice > span {
    display: grid;
  }
  .choice .muted {
    font-size: var(--step--1);
  }
  .sample {
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--sunken);
    font-size: var(--step--1);
  }
  .sample p {
    margin: 2px 0 0;
    font-weight: 550;
  }
  .check {
    display: flex;
    gap: 10px;
    align-items: baseline;
  }
  .check > span {
    display: grid;
  }
  .check small {
    font-size: var(--step--1);
  }
  .box {
    display: grid;
    gap: 10px;
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
  }
  .code {
    margin: 0;
    padding: 12px;
    border-radius: var(--radius);
    background: var(--sunken);
    font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
    letter-spacing: 0.04em;
    user-select: all;
    word-break: break-all;
  }
  input[type="time"] {
    width: 100%;
    padding: 7px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
  }
  @media (max-width: 760px) {
    .page {
      padding: 24px 16px 48px;
    }
    h1 {
      font-size: var(--step-3);
    }
  }
</style>
