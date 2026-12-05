<script lang="ts">
  import { onMount } from "svelte";
  import { api, onBackendEvent } from "../lib/api";
  import { timeAgo } from "../lib/format";
  import { t } from "../lib/i18n";
  import type { ApiError, SyncStatus } from "../lib/types";

  let status = $state<SyncStatus | null>(null);
  let name = $state("");
  let nameSaved = $state(false);
  let error = $state("");
  let notice = $state("");
  let working = $state<Record<string, boolean>>({});
  let results = $state<Record<string, string>>({});
  // Ticks once a second while a code is shown, for the countdown.
  let now = $state(Date.now());
  let codeShownAt = 0;
  let codeSeconds = 0;

  function message(e: unknown) {
    const err = e as ApiError;
    const key = `error.${err.code}`;
    return t(key) === key ? err.message : t(key);
  }

  async function load() {
    try {
      const s = await api.syncStatus();
      if (s.pairing_code !== status?.pairing_code) {
        codeShownAt = Date.now();
        codeSeconds = s.pairing_seconds_left ?? 0;
      }
      if (!status) name = s.device_name;
      status = s;
    } catch (e) {
      error = message(e);
    }
  }

  onMount(() => {
    load();
    const poll = setInterval(load, 5000);
    const tick = setInterval(() => (now = Date.now()), 1000);
    const offs = [
      onBackendEvent("sync-status", () => load()),
      onBackendEvent("sync-paired", (p) => {
        notice = t("devices.paired_ok", { name: (p as { name: string }).name || "?" });
        load();
      }),
      onBackendEvent("sync-pair-failed", (code) => {
        if (code === "wrong_code") notice = t("devices.wrong_try");
        load();
      }),
    ];
    return () => {
      clearInterval(poll);
      clearInterval(tick);
      offs.forEach((off) => off());
    };
  });

  async function saveName() {
    const next = name.trim();
    if (!status || next === status.device_name) return;
    await api.syncDeviceName(next);
    status.device_name = next;
    nameSaved = true;
    setTimeout(() => (nameSaved = false), 1600);
  }

  async function addDevice() {
    error = notice = "";
    try {
      await api.syncPairOpen();
      await load();
    } catch (e) {
      error = message(e);
    }
  }

  async function cancelAdd() {
    await api.syncPairClose();
    notice = "";
    await load();
  }

  async function syncNow(id: string) {
    working[id] = true;
    results[id] = "";
    try {
      const r = await api.syncNow(id);
      results[id] = t("devices.synced", { sent: r.sent, received: r.received });
    } catch (e) {
      results[id] = message(e);
    } finally {
      working[id] = false;
      load();
    }
  }

  async function forget(id: string, peerName: string) {
    if (!confirm(t("devices.forget_confirm", { name: peerName }))) return;
    await api.syncForget(id);
    load();
  }

  const secondsLeft = $derived(Math.max(0, codeSeconds - Math.floor((now - codeShownAt) / 1000)));
  const countdown = $derived(`${Math.floor(secondsLeft / 60)}:${String(secondsLeft % 60).padStart(2, "0")}`);
</script>

<section aria-labelledby="devices-title">
  <h2 id="devices-title">{t("devices.title")}</h2>
  <p class="muted intro">{t("devices.intro")}</p>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}

  {#if status}
    <div class="row">
      <label class="field">
        <span>{t("devices.this_name")}{#if nameSaved} <em class="ok">{t("settings.saved")}</em>{/if}</span>
        <input type="text" bind:value={name} maxlength="60" onchange={saveName} />
        <small>{t("devices.this_name_hint")}</small>
      </label>
    </div>

    <div class="peers">
      <h3>{t("devices.paired")}</h3>
      {#if status.peers.length}
        <ul>
          {#each status.peers as p (p.device_id)}
            <li>
              <div class="who">
                <strong>{p.name || p.device_id.slice(0, 8)}</strong>
                <span class="where" class:here={p.nearby}>{p.syncing || working[p.device_id] ? t("devices.syncing") : p.nearby ? t("devices.nearby") : t("devices.away")}</span>
              </div>
              <div class="when muted">
                {p.last_sync ? t("devices.last_sync", { when: timeAgo(p.last_sync, now) }) : t("devices.never")}
                {#if p.pending > 0}<br />{t("devices.pending", { count: p.pending })}{/if}
              </div>
              {#if results[p.device_id]}
                <p class="result" role="status">{results[p.device_id]}</p>
              {:else if p.last && !p.last.ok && p.last.error}
                <p class="result error-text">{p.last.error_code && t(`error.${p.last.error_code}`) !== `error.${p.last.error_code}` ? t(`error.${p.last.error_code}`) : p.last.error}</p>
              {/if}
              <div class="actions">
                <button class="btn" disabled={working[p.device_id] || p.syncing} onclick={() => syncNow(p.device_id)}>{t("devices.sync_now")}</button>
                <button class="btn quiet" onclick={() => forget(p.device_id, p.name)}>{t("devices.forget")}</button>
              </div>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="muted empty">{t("devices.none")}</p>
      {/if}
    </div>

    {#if status.pairing_code}
      <div class="pairing" role="region" aria-live="polite">
        <p>{t("devices.add_steps")}</p>
        <p class="code" aria-label={t("join.code")}>{status.pairing_code}</p>
        <p class="muted small">{t("devices.expires", { time: countdown })}</p>
        {#if status.addresses.length}
          <p class="muted small">
            {t("devices.address_fallback")}
            {#each status.addresses as a, i}<strong class="addr">{a}</strong>{#if i < status.addresses.length - 1}, {/if}{/each}
          </p>
        {/if}
        {#if notice}<p class="notice">{notice}</p>{:else}<p class="muted small waiting">{t("devices.waiting")}</p>{/if}
        <div><button class="btn quiet" onclick={cancelAdd}>{t("common.cancel")}</button></div>
      </div>
    {:else}
      {#if notice}<p class="notice">{notice}</p>{/if}
      {#if status.listening}
        <div><button class="btn" onclick={addDevice}>{t("devices.add")}</button></div>
      {:else}
        <p class="muted small">{t("devices.not_listening")}</p>
      {/if}
    {/if}
  {/if}
</section>

<style>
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
    margin-bottom: 8px;
  }
  .intro {
    margin: 0;
    max-width: 62ch;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 320px);
  }
  .ok {
    color: var(--spruce);
    font-style: normal;
    font-weight: 600;
    font-size: var(--step--1);
    margin-left: 6px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 4px 16px;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
  }
  .who {
    display: flex;
    gap: 10px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .who strong {
    font-family: var(--serif);
    font-size: var(--step-1);
    font-weight: 600;
  }
  .where {
    font-size: var(--step--1);
    color: var(--muted);
  }
  .where.here {
    color: var(--spruce);
    font-weight: 550;
  }
  .when {
    grid-column: 1;
    font-size: var(--step--1);
  }
  .result {
    grid-column: 1;
    margin: 0;
    font-size: var(--step--1);
  }
  .actions {
    grid-column: 2;
    grid-row: 1 / span 3;
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .empty {
    margin: 0;
  }
  .pairing {
    display: grid;
    gap: 8px;
    padding: 18px;
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    background: var(--accent-soft);
  }
  .pairing p {
    margin: 0;
  }
  /* The code is the one thing to read across a room: large, spaced, tabular. */
  .code {
    font-family: var(--serif);
    font-size: clamp(2rem, 7vw, 3rem);
    font-weight: 600;
    letter-spacing: 0.12em;
    font-variant-numeric: tabular-nums lining-nums;
    color: var(--accent);
    user-select: all;
  }
  .addr {
    color: var(--ink);
    user-select: all;
  }
  .notice {
    margin: 0;
    color: var(--spruce);
    font-weight: 550;
  }
  .small {
    font-size: var(--step--1);
  }
  @media (max-width: 560px) {
    li {
      grid-template-columns: 1fr;
    }
    .actions {
      grid-column: 1;
      grid-row: auto;
    }
  }
</style>
