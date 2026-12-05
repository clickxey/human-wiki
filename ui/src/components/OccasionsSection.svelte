<script lang="ts">
  import { api } from "../lib/api";
  import { formatIso, monthNames, relativeDays, weekdayNames } from "../lib/format";
  import { t } from "../lib/i18n";
  import type { DateRule, Importance, OccasionKind, OccasionView, Owner } from "../lib/types";

  let { owner, occasions, onChange }: { owner: Owner; occasions: OccasionView[]; onChange: () => void } = $props();

  const kinds: OccasionKind[] = ["anniversary", "name_day", "holiday", "memorial", "custom"];
  const months = monthNames();
  const weekdays = weekdayNames();

  let adding = $state(false);
  let kind = $state<OccasionKind>("anniversary");
  let title = $state("");
  let ruleType = $state<"fixed" | "nth_weekday">("fixed");
  let month = $state(1);
  let day = $state(1);
  let weekday = $state(6);
  let nth = $state(1);
  let startYear = $state<number | null>(null);
  let importance = $state<Importance>("normal");
  let error = $state("");

  function reset() {
    adding = false;
    title = "";
    error = "";
    startYear = null;
  }

  async function add(e: SubmitEvent) {
    e.preventDefault();
    const rule: DateRule =
      ruleType === "fixed" ? { type: "fixed", month, day } : { type: "nth_weekday", month, weekday, nth };
    try {
      await api.occasionAdd({
        owner,
        kind,
        title: title || t(`occasion.kind.${kind}`),
        rule,
        start_year: startYear || null,
        importance,
      });
      reset();
      onChange();
    } catch (err) {
      error = (err as { message: string }).message;
    }
  }

  async function remove(id: string) {
    await api.occasionDelete(id);
    onChange();
  }

  function describe(rule: DateRule): string {
    if (rule.type === "fixed") return formatIso(`2000-${String(rule.month).padStart(2, "0")}-${String(rule.day).padStart(2, "0")}`);
    return t("occasion.nth_rule", {
      nth: t(`occasion.nth.${rule.nth}`),
      weekday: weekdays[rule.weekday],
      month: months[rule.month - 1],
    });
  }
</script>

<section class="sec">
  <div class="sec-head">
    <h2>{t("occasion.title")}</h2>
    {#if !adding}<button class="btn quiet" onclick={() => (adding = true)}>{t("occasion.add")}</button>{/if}
  </div>

  {#if occasions.length}
    <ul class="rows">
      {#each occasions as o (o.id)}
        <li>
          <div>
            <strong>{o.title}</strong>
            <span class="muted">
              {describe(o.rule)}{#if o.start_year}, {t("occasion.since", { year: o.start_year })}{/if}
            </span>
          </div>
          <div class="right">
            {#if o.days_until !== null}<span class="when">{relativeDays(o.days_until)}</span>{/if}
            <button class="btn quiet" onclick={() => remove(o.id)} aria-label={t("common.delete_named", { name: o.title })}>{t("common.delete")}</button>
          </div>
        </li>
      {/each}
    </ul>
  {:else if !adding}
    <p class="muted empty">{t(owner.kind === "person" ? "occasion.empty_person" : "occasion.empty_group")}</p>
  {/if}

  {#if adding}
    <form class="add-form" onsubmit={add}>
      <div class="form-grid">
        <label class="field">
          <span>{t("occasion.kind_label")}</span>
          <select bind:value={kind}>
            {#each kinds as k}<option value={k}>{t(`occasion.kind.${k}`)}</option>{/each}
          </select>
        </label>
        <label class="field">
          <span>{t("occasion.title_label")}</span>
          <input type="text" bind:value={title} placeholder={t(`occasion.kind.${kind}`)} />
        </label>
        <label class="field">
          <span>{t("occasion.repeats")}</span>
          <select bind:value={ruleType}>
            <option value="fixed">{t("occasion.rule_fixed")}</option>
            <option value="nth_weekday">{t("occasion.rule_nth")}</option>
          </select>
        </label>
        {#if ruleType === "nth_weekday"}
          <label class="field">
            <span>{t("occasion.which")}</span>
            <select bind:value={nth}>
              {#each [1, 2, 3, 4, -1] as n}<option value={n}>{t(`occasion.nth.${n}`)}</option>{/each}
            </select>
          </label>
          <label class="field">
            <span>{t("occasion.weekday")}</span>
            <select bind:value={weekday}>
              {#each weekdays as w, i}<option value={i}>{w}</option>{/each}
            </select>
          </label>
        {/if}
        <label class="field">
          <span>{t("date.month")}</span>
          <select bind:value={month}>
            {#each months as m, i}<option value={i + 1}>{m}</option>{/each}
          </select>
        </label>
        {#if ruleType === "fixed"}
          <label class="field">
            <span>{t("date.day")}</span>
            <input type="number" min="1" max="31" bind:value={day} />
          </label>
        {/if}
        <label class="field">
          <span>{t("occasion.start_year")}</span>
          <input type="number" min="1" max="9999" bind:value={startYear} placeholder={t("common.optional")} />
        </label>
        <label class="field">
          <span>{t("occasion.importance")}</span>
          <select bind:value={importance}>
            <option value="high">{t("importance.high")}</option>
            <option value="normal">{t("importance.normal")}</option>
            <option value="low">{t("importance.low")}</option>
          </select>
        </label>
      </div>
      {#if error}<p class="error-text">{error}</p>{/if}
      <div class="actions">
        <button class="btn primary">{t("occasion.save")}</button>
        <button type="button" class="btn quiet" onclick={reset}>{t("common.cancel")}</button>
      </div>
    </form>
  {/if}
</section>

<style>
  .when {
    color: var(--spruce);
    font-size: var(--step--1);
    font-weight: 600;
    white-space: nowrap;
  }
</style>
