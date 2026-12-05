<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n";
  import type { ApiError } from "../lib/types";

  let { exists, onUnlocked }: { exists: boolean; onUnlocked: () => void } = $props();

  let mode = $state<"unlock" | "create" | "recover" | "show-code">(untrack(() => exists) ? "unlock" : "create");
  let passphrase = $state("");
  let confirm = $state("");
  let code = $state("");
  let recoveryCode = $state("");
  let savedIt = $state(false);
  /** Creating a vault that will be filled from another device. */
  let joining = $state(false);
  let busy = $state(false);
  let error = $state("");

  function message(e: unknown) {
    const err = e as ApiError;
    return t(`error.${err.code}`) === `error.${err.code}` ? err.message : t(`error.${err.code}`);
  }

  async function run(fn: () => Promise<void>) {
    error = "";
    busy = true;
    try {
      await fn();
    } catch (e) {
      error = message(e);
    } finally {
      busy = false;
    }
  }

  const unlock = () =>
    run(async () => {
      await api.vaultUnlock(passphrase);
      passphrase = "";
      onUnlocked();
    });

  const create = () =>
    run(async () => {
      if (passphrase !== confirm) throw { code: "mismatch", message: t("lock.mismatch") };
      recoveryCode = joining ? await api.vaultCreateJoining(passphrase) : await api.vaultCreate(passphrase);
      passphrase = confirm = "";
      mode = "show-code";
    });

  const recover = () =>
    run(async () => {
      if (passphrase !== confirm) throw { code: "mismatch", message: t("lock.mismatch") };
      await api.vaultRecover(code, passphrase);
      passphrase = confirm = code = "";
      onUnlocked();
    });

  function finishSetup() {
    recoveryCode = "";
    onUnlocked();
  }
</script>

<div class="lock">
  <div class="panel">
    <h1>Human Wiki</h1>

    {#if mode === "unlock"}
      <p class="lede">{t("lock.unlock_lede")}</p>
      <form onsubmit={(e) => { e.preventDefault(); unlock(); }}>
        <label class="field">
          <span>{t("lock.passphrase")}</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="password" bind:value={passphrase} autocomplete="current-password" autofocus required />
        </label>
        {#if error}<p class="error-text" role="alert">{error}</p>{/if}
        <button class="btn primary" disabled={busy || !passphrase}>
          {busy ? t("lock.unlocking") : t("lock.unlock")}
        </button>
      </form>
      <button class="link" onclick={() => { mode = "recover"; error = ""; }}>{t("lock.forgot")}</button>
    {:else if mode === "create"}
      {#if joining}<h2>{t("join.title")}</h2>{/if}
      <p class="lede">{joining ? t("lock.join_lede") : t("lock.create_lede")}</p>
      <form onsubmit={(e) => { e.preventDefault(); create(); }}>
        <label class="field">
          <span>{t("lock.new_passphrase")}</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="password" bind:value={passphrase} autocomplete="new-password" minlength="8" autofocus required />
          <small>{t("lock.passphrase_hint")}</small>
        </label>
        <label class="field">
          <span>{t("lock.repeat_passphrase")}</span>
          <input type="password" bind:value={confirm} autocomplete="new-password" required />
        </label>
        {#if error}<p class="error-text" role="alert">{error}</p>{/if}
        <button class="btn primary" disabled={busy || passphrase.length < 8}>
          {busy ? t("lock.creating") : joining ? t("lock.join_create") : t("lock.create")}
        </button>
      </form>
      <button class="link" onclick={() => { joining = !joining; error = ""; }}>
        {joining ? t("lock.new_instead") : t("lock.join_instead")}
      </button>
    {:else if mode === "show-code"}
      <p class="lede">{t("lock.code_lede")}</p>
      <p class="code" aria-label={t("lock.code_label")}>{recoveryCode}</p>
      <p class="muted small">{t("lock.code_warning")}</p>
      <label class="check">
        <input type="checkbox" bind:checked={savedIt} />
        {t("lock.code_saved")}
      </label>
      <button class="btn primary" disabled={!savedIt} onclick={finishSetup}>{t("lock.code_continue")}</button>
    {:else if mode === "recover"}
      <p class="lede">{t("lock.recover_lede")}</p>
      <form onsubmit={(e) => { e.preventDefault(); recover(); }}>
        <label class="field">
          <span>{t("lock.code_label")}</span>
          <input type="text" bind:value={code} autocomplete="off" spellcheck="false" required />
        </label>
        <label class="field">
          <span>{t("lock.new_passphrase")}</span>
          <input type="password" bind:value={passphrase} autocomplete="new-password" minlength="8" required />
        </label>
        <label class="field">
          <span>{t("lock.repeat_passphrase")}</span>
          <input type="password" bind:value={confirm} autocomplete="new-password" required />
        </label>
        {#if error}<p class="error-text" role="alert">{error}</p>{/if}
        <button class="btn primary" disabled={busy || !code || passphrase.length < 8}>
          {busy ? t("lock.unlocking") : t("lock.recover")}
        </button>
      </form>
      <button class="link" onclick={() => { mode = "unlock"; error = ""; }}>{t("lock.back")}</button>
    {/if}
  </div>
</div>

<style>
  .lock {
    min-height: 100%;
    display: grid;
    place-items: center;
    padding: 24px 16px;
    background:
      radial-gradient(circle at 50% 42%, transparent 0 140px, var(--line) 141px 142px, transparent 143px),
      radial-gradient(circle at 50% 42%, transparent 0 260px, var(--line) 261px 262px, transparent 263px),
      radial-gradient(circle at 50% 42%, transparent 0 400px, var(--line) 401px 402px, transparent 403px),
      var(--bg);
  }
  .panel {
    width: min(380px, 100%);
    display: grid;
    gap: 16px;
    padding: 32px 28px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  h1 {
    font-size: var(--step-3);
  }
  h2 {
    font-size: var(--step-1);
    margin-bottom: -8px;
  }
  .lede {
    margin: 0;
    color: var(--muted);
  }
  form {
    display: grid;
    gap: 14px;
  }
  form .btn {
    justify-content: center;
    padding: 9px 14px;
    font-size: var(--step-0);
  }
  .link {
    justify-self: start;
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent);
    font-size: var(--step--1);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .code {
    margin: 0;
    padding: 14px;
    border-radius: var(--radius);
    background: var(--sunken);
    font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
    font-size: var(--step-1);
    letter-spacing: 0.04em;
    word-break: break-all;
    user-select: all;
  }
  .small {
    font-size: var(--step--1);
    margin: 0;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
  }
</style>
