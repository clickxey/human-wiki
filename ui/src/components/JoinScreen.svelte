<script lang="ts">
  import { onMount } from "svelte";
  import { api, onBackendEvent } from "../lib/api";
  import { t } from "../lib/i18n";
  import type { ApiError, SyncStatus } from "../lib/types";

  let { onJoined, onLock }: { onJoined: () => void; onLock: () => void } = $props();

  let status = $state<SyncStatus | null>(null);
  let target = $state("");
  let address = $state("");
  let code = $state("");
  let busy = $state(false);
  let error = $state("");
  let done = $state("");

  async function load() {
    try {
      status = await api.syncStatus();
      // Pick the only device on offer, so the usual case is just "type the code".
      const offered = status.joinable;
      if (!target && offered.length === 1) target = offered[0].device_id;
      if (target && target !== "address" && !offered.some((d) => d.device_id === target)) target = "";
    } catch {
      /* the next poll retries */
    }
  }

  onMount(() => {
    load();
    const poll = setInterval(load, 2500);
    const off = onBackendEvent("sync-status", () => load());
    return () => {
      clearInterval(poll);
      off();
    };
  });

  function message(e: unknown) {
    const err = e as ApiError;
    const key = `error.${err.code}`;
    return t(key) === key ? err.message : t(key);
  }

  const digits = $derived(code.replace(/\D/g, ""));
  const where = $derived(target === "address" ? address.trim() : target);

  async function join(e: SubmitEvent) {
    e.preventDefault();
    error = "";
    if (!where) {
      error = t("join.need_target");
      return;
    }
    busy = true;
    try {
      const r = await api.syncPairJoin(where, digits);
      done = t("join.done", { count: r.received });
      setTimeout(onJoined, 900);
    } catch (err) {
      error = message(err);
    } finally {
      busy = false;
    }
  }

  async function startOwn() {
    await api.vaultStartOwn();
    onJoined();
  }

  /** "48217730" → "4821 7730" as it's typed, matching how the code is shown. */
  function formatCode(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const d = el.value.replace(/\D/g, "").slice(0, 8);
    code = d.length > 4 ? `${d.slice(0, 4)} ${d.slice(4)}` : d;
  }
</script>

<div class="screen">
  <div class="panel">
    <h1>{t("join.title")}</h1>
    <p class="lede" id="join-lede">{t("join.lede")}</p>

    <form onsubmit={join}>
      <fieldset>
        <legend>{t("join.nearby")}</legend>
        {#if status?.joinable.length}
          {#each status.joinable as d (d.device_id)}
            <label class="choice">
              <input type="radio" name="target" value={d.device_id} bind:group={target} />
              <span>{t("join.device_at", { address: d.address })}</span>
            </label>
          {/each}
        {:else}
          <p class="muted small searching">{t("join.searching")}</p>
        {/if}
        <label class="choice">
          <input type="radio" name="target" value="address" bind:group={target} />
          <span>{t("join.other_address")}</span>
        </label>
        {#if target === "address"}
          <label class="field">
            <span>{t("join.address")}</span>
            <input type="text" bind:value={address} inputmode="decimal" autocomplete="off" spellcheck="false" placeholder="192.168.1.20" />
            <small>{t("join.address_hint")}</small>
          </label>
        {/if}
      </fieldset>

      <label class="field">
        <span>{t("join.code")}</span>
        <input
          class="code"
          type="text"
          inputmode="numeric"
          autocomplete="one-time-code"
          value={code}
          oninput={formatCode}
          placeholder="0000 0000"
          aria-describedby="join-lede"
        />
      </label>

      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      {#if done}<p class="ok-text" role="status">{done}</p>{/if}
      <button class="btn primary" disabled={busy || digits.length !== 8 || !!done}>
        {busy ? t("join.joining") : t("join.join")}
      </button>
    </form>

    <div class="alt">
      <button class="link" onclick={startOwn} disabled={busy}>{t("join.start_own")}</button>
      <button class="link" onclick={onLock} disabled={busy}>{t("nav.lock")}</button>
    </div>
  </div>
</div>

<style>
  .screen {
    min-height: 100%;
    display: grid;
    place-items: center;
    padding: 24px 16px;
    background: var(--bg);
  }
  .panel {
    width: min(440px, 100%);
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
  .lede {
    margin: 0;
    color: var(--muted);
  }
  form {
    display: grid;
    gap: 16px;
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 6px;
  }
  legend {
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
    padding: 0;
    margin-bottom: 4px;
  }
  .choice {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .choice:has(input:checked) {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .searching {
    margin: 0 0 4px;
  }
  .small {
    font-size: var(--step--1);
  }
  .code {
    font-family: var(--serif);
    font-size: var(--step-2);
    letter-spacing: 0.12em;
    font-variant-numeric: tabular-nums lining-nums;
  }
  form .btn {
    justify-content: center;
    padding: 9px 14px;
    font-size: var(--step-0);
  }
  .ok-text {
    color: var(--spruce);
    margin: 0;
  }
  .alt {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent);
    font-size: var(--step--1);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
</style>
