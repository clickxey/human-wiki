<script lang="ts">
  import { api } from "../lib/api";
  import { t } from "../lib/i18n";
  import type { Gift, GiftStatus } from "../lib/types";

  let { personId, gifts, onChange }: { personId: string; gifts: Gift[]; onChange: () => void } = $props();

  let text = $state("");
  let error = $state("");

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!text.trim()) return;
    try {
      await api.giftAdd({ person_id: personId, text, link: "", status: "idea", year: null });
      text = error = "";
      onChange();
    } catch (err) {
      error = (err as { message: string }).message;
    }
  }

  async function setStatus(g: Gift, status: GiftStatus) {
    const year = status === "given" ? (g.year ?? new Date().getFullYear()) : g.year;
    await api.giftUpdate(g.id, { person_id: g.person_id, text: g.text, link: g.link, status, year });
    onChange();
  }

  async function remove(id: string) {
    await api.giftDelete(id);
    onChange();
  }
</script>

<section class="sec">
  <div class="sec-head">
    <h2>{t("gift.title")}</h2>
  </div>

  {#if gifts.length}
    <ul class="rows">
      {#each gifts as g (g.id)}
        <li class="status-{g.status}">
          <div>
            <span class="text">{g.text}</span>
            {#if g.status === "given" && g.year}<span class="muted">{t("gift.given_in", { year: g.year })}</span>{/if}
            {#if g.given_before && g.status !== "given"}<span class="repeat">{t("gift.given_before")}</span>{/if}
          </div>
          <div class="right">
            <select
              value={g.status}
              onchange={(e) => setStatus(g, (e.currentTarget as HTMLSelectElement).value as GiftStatus)}
              aria-label={t("gift.status")}
            >
              <option value="idea">{t("gift.status.idea")}</option>
              <option value="bought">{t("gift.status.bought")}</option>
              <option value="given">{t("gift.status.given")}</option>
            </select>
            <button class="btn quiet" onclick={() => remove(g.id)} aria-label={t("common.delete_named", { name: g.text })}>{t("common.delete")}</button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  <form class="quick" onsubmit={add}>
    <input type="text" bind:value={text} placeholder={t("gift.placeholder")} aria-label={t("gift.placeholder")} />
    <button class="btn" disabled={!text.trim()}>{t("gift.add")}</button>
  </form>
  {#if error}<p class="error-text">{error}</p>{/if}
</section>

<style>
  .quick {
    display: flex;
    gap: 8px;
  }
  select {
    width: auto;
    padding: 3px 6px;
    font-size: var(--step--1);
  }
  .status-given .text {
    color: var(--muted);
    text-decoration: line-through;
    text-decoration-color: var(--faint);
  }
  .repeat {
    font-size: var(--step--1);
    color: var(--warn);
  }
</style>
