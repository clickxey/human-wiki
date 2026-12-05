<script lang="ts">
  import { t } from "../lib/i18n";
  import { router } from "../lib/router.svelte";
  import { directory } from "../lib/state.svelte";
  import { toLevel } from "../lib/format";

  let { onLock }: { onLock: () => void } = $props();
  let query = $state("");

  const q = $derived(query.trim().toLowerCase());
  const people = $derived(
    directory.people.filter(
      (p) => !q || p.display_name.toLowerCase().includes(q) || p.nicknames.some((n) => n.toLowerCase().includes(q)),
    ),
  );
  const groups = $derived(directory.groups.filter((g) => !q || g.name.toLowerCase().includes(q)));
  const groupColor = (ids: string[]) => directory.groups.find((g) => ids.includes(g.id) && g.color)?.color;

  const active = (name: string, id?: string) => {
    const r = router.route as { name: string; id?: string };
    return r.name.startsWith(name) && (id === undefined || r.id === id);
  };
</script>

<nav class="sidebar" aria-label={t("nav.label")}>
  <div class="brand">Human Wiki</div>

  <input type="search" placeholder={t("nav.search")} bind:value={query} aria-label={t("nav.search")} />

  <div class="links">
    <a href="#/home" class:active={active("home")}>{t("nav.upcoming")}</a>
    <a href="#/graph" class:active={active("graph")}>{t("nav.graph")}</a>
  </div>

  <div class="scroll">
    <section>
      <div class="section-head">
        <h2>{t("nav.people")}</h2>
        <a class="add" href="#/person/new" aria-label={t("nav.new_person")} title={t("nav.new_person")}>+</a>
      </div>
      <ul>
        {#each people as p (p.id)}
          <li>
            <a href="#/person/{p.id}" class:active={active("person", p.id)} class:deceased={p.is_deceased}>
              <span class="dot" style:--c={groupColor(p.group_ids) ?? "var(--faint)"} style:--o={0.35 + toLevel(p.closeness) * 0.13}></span>
              <span class="name">{p.is_me ? t("nav.me", { name: p.display_name }) : p.display_name}</span>
            </a>
          </li>
        {:else}
          <li class="empty">{t("nav.no_matches")}</li>
        {/each}
      </ul>
    </section>

    <section>
      <div class="section-head">
        <h2>{t("nav.groups")}</h2>
        <a class="add" href="#/group/new" aria-label={t("nav.new_group")} title={t("nav.new_group")}>+</a>
      </div>
      <ul>
        {#each groups as g (g.id)}
          <li>
            <a href="#/group/{g.id}" class:active={active("group", g.id)}>
              <span class="swatch" style:--c={g.color || "var(--faint)"}></span>
              <span class="name">{g.name}</span>
              <span class="count">{g.member_count}</span>
            </a>
          </li>
        {:else}
          {#if !q}<li class="empty">{t("nav.no_groups")}</li>{/if}
        {/each}
      </ul>
    </section>
  </div>

  <div class="foot">
    <a href="#/settings" class:active={active("settings")}>{t("nav.settings")}</a>
    <button class="btn quiet lock" onclick={onLock}>{t("nav.lock")}</button>
  </div>
</nav>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 12px 12px;
    border-right: 1px solid var(--line);
    background: var(--surface);
    min-height: 0;
  }
  .brand {
    font-family: var(--serif);
    font-weight: 650;
    font-size: var(--step-2);
    padding: 0 8px;
  }
  .links {
    display: grid;
  }
  .links a,
  li a {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 5px 8px;
    border-radius: var(--radius);
    color: var(--ink);
    text-decoration: none;
  }
  .links a:hover,
  li a:hover {
    background: var(--sunken);
  }
  a.active {
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
  }
  .scroll {
    overflow-y: auto;
    flex: 1;
    min-height: 0;
    display: grid;
    align-content: start;
    gap: 14px;
  }
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 8px;
    margin-bottom: 2px;
  }
  h2 {
    font-family: var(--sans);
    font-size: var(--step--1);
    font-weight: 600;
    color: var(--muted);
  }
  .add {
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    border-radius: var(--radius);
    color: var(--muted);
    text-decoration: none;
    font-size: 18px;
    line-height: 1;
  }
  .add:hover {
    background: var(--sunken);
    color: var(--ink);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .deceased .name {
    color: var(--muted);
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--c);
    opacity: var(--o);
    flex: none;
  }
  .swatch {
    width: 9px;
    height: 9px;
    border-radius: 2px;
    background: var(--c);
    flex: none;
  }
  .count {
    font-size: var(--step--1);
    color: var(--faint);
    font-variant-numeric: tabular-nums;
  }
  .empty {
    padding: 4px 8px;
    color: var(--faint);
    font-size: var(--step--1);
  }
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .foot a {
    padding: 5px 8px;
    border-radius: var(--radius);
    color: var(--ink);
    text-decoration: none;
    font-size: var(--step--1);
    font-weight: 550;
  }
  .foot a:hover {
    background: var(--sunken);
  }
</style>
