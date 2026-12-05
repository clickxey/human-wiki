<script lang="ts">
  import { monthNames } from "../lib/format";
  import { t } from "../lib/i18n";
  import type { PartialDate } from "../lib/types";

  let { value = $bindable(), label }: { value: PartialDate | null; label: string } = $props();

  const months = monthNames();
  let day = $state<number | null>(value?.day ?? null);
  let month = $state<number | null>(value?.month ?? null);
  let year = $state<number | null>(value?.year ?? null);

  // Only a full day + month counts as a date; the year stays optional.
  $effect(() => {
    value = day && month ? { day, month, year: year || null } : null;
  });

  function clear() {
    day = month = year = null;
  }
</script>

<fieldset class="pd">
  <legend>{label}</legend>
  <div class="row">
    <input type="number" min="1" max="31" bind:value={day} placeholder={t("date.day")} aria-label={t("date.day")} />
    <select bind:value={month} aria-label={t("date.month")}>
      <option value={null}>{t("date.month")}</option>
      {#each months as m, i}<option value={i + 1}>{m}</option>{/each}
    </select>
    <input type="number" min="1" max="9999" bind:value={year} placeholder={t("date.year_optional")} aria-label={t("date.year")} />
    {#if day || month || year}
      <button type="button" class="btn quiet" onclick={clear}>{t("common.clear")}</button>
    {/if}
  </div>
</fieldset>

<style>
  .pd {
    border: 0;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  legend {
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
    padding: 0;
    margin-bottom: 4px;
  }
  .row {
    display: grid;
    grid-template-columns: 72px 1fr 96px auto;
    gap: 6px;
  }
</style>
