<script lang="ts">
  import { api } from "../lib/api";
  import { formatIso, relativeDays } from "../lib/format";
  import { t } from "../lib/i18n";
  import { directory } from "../lib/state.svelte";
  import type { UpcomingItem } from "../lib/types";

  let windowDays = $state(60);
  let items = $state<UpcomingItem[] | null>(null);
  let error = $state("");

  api.settingsGet({ kind: "global" }).then((list) => {
    const w = list.find((s) => s.key === "upcoming.window_days")?.effective.value;
    if (typeof w === "number") windowDays = w;
  });
  api.upcoming().then((x) => (items = x)).catch((e) => (error = e.message));

  // Group by date so a busy day reads as one block.
  const days = $derived.by(() => {
    const map = new Map<string, UpcomingItem[]>();
    for (const i of items ?? []) map.set(i.date, [...(map.get(i.date) ?? []), i]);
    return [...map.entries()];
  });

  function line(i: UpcomingItem): string {
    if (i.kind === "birthday") return i.count !== null ? t("upcoming.birthday_turns", { count: i.count }) : t("upcoming.birthday");
    if (i.count !== null && i.count > 0) return t("upcoming.with_years", { title: i.title, count: i.count });
    return i.title;
  }

  const onlyMe = $derived(directory.people.length <= 1);
</script>

<div class="page">
  <h1>{t("upcoming.title")}</h1>
  <p class="muted sub">{t("upcoming.sub", { count: windowDays })}</p>

  {#if error}
    <p class="error-text">{error}</p>
  {:else if items === null}
    <p class="muted">{t("common.loading")}</p>
  {:else if items.length === 0}
    <div class="empty">
      {#if onlyMe}
        <p>{t("upcoming.empty_new")}</p>
        <a class="btn primary" href="#/person/new">{t("person.add")}</a>
      {:else}
        <p>{t("upcoming.empty")}</p>
      {/if}
    </div>
  {:else}
    <ol class="days">
      {#each days as [date, list] (date)}
        <li class="day" class:today={list[0].days_until === 0}>
          <div class="when">
            <span class="rel">{relativeDays(list[0].days_until)}</span>
            <span class="date">{formatIso(date, true)}</span>
          </div>
          <ul>
            {#each list as i (i.owner.id + i.kind + (i.occasion_id ?? ""))}
              <li class:high={i.importance === "high"} class:low={i.importance === "low"}>
                <a href="#/{i.owner.kind}/{i.owner.id}" class="who">{i.owner_name}</a>
                <span class="what kind-{i.kind}">{line(i)}</span>
              </li>
            {/each}
          </ul>
        </li>
      {/each}
    </ol>
  {/if}
</div>

<style>
  .page {
    padding: 40px 48px;
    max-width: 820px;
  }
  h1 {
    font-size: var(--step-4);
  }
  .sub {
    margin: 4px 0 32px;
  }
  .days {
    list-style: none;
    padding: 0;
    margin: 0;
    border-top: 1px solid var(--line);
  }
  .day {
    display: grid;
    grid-template-columns: 180px 1fr;
    gap: 16px;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .when {
    display: grid;
  }
  .rel {
    font-weight: 600;
  }
  .today .rel {
    color: var(--spruce);
  }
  .date {
    color: var(--muted);
    font-size: var(--step--1);
  }
  .day ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 6px;
  }
  .day li {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    align-items: baseline;
  }
  .who {
    font-family: var(--serif);
    font-size: var(--step-1);
    font-weight: 600;
    color: var(--ink);
    text-decoration: none;
  }
  .who:hover {
    color: var(--accent);
    text-decoration: underline;
  }
  .what {
    color: var(--muted);
  }
  .high .what {
    color: var(--spruce);
    font-weight: 600;
  }
  .low .who {
    font-weight: 450;
  }
  .kind-memorial {
    font-style: italic;
  }
  .empty {
    display: grid;
    gap: 12px;
    justify-items: start;
    padding: 24px 0;
  }
  .empty p {
    margin: 0;
    max-width: 52ch;
  }
  @media (max-width: 760px) {
    .page {
      padding: 24px 16px;
    }
    h1 {
      font-size: var(--step-3);
    }
    .day {
      grid-template-columns: 1fr;
      gap: 6px;
    }
  }
</style>
