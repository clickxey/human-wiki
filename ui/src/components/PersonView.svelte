<script lang="ts">
  import { api } from "../lib/api";
  import { formatIso, formatPartial, initials, relativeDays, toLevel } from "../lib/format";
  import { t } from "../lib/i18n";
  import { renderMarkdown } from "../lib/markdown";
  import { directory, linkTargets, refreshDirectory } from "../lib/state.svelte";
  import type { PersonPage } from "../lib/types";
  import GallerySection from "./GallerySection.svelte";
  import GiftsSection from "./GiftsSection.svelte";
  import MediaImg from "./MediaImg.svelte";
  import OccasionsSection from "./OccasionsSection.svelte";
  import RelationsSection from "./RelationsSection.svelte";

  let { id }: { id: string } = $props();

  let page = $state<PersonPage | null>(null);
  let error = $state("");
  let addGroup = $state("");

  async function load() {
    try {
      page = await api.personPage(id);
    } catch (e) {
      error = (e as { message: string }).message;
    }
  }
  load();

  async function changed() {
    await Promise.all([load(), refreshDirectory()]);
  }

  const p = $derived(page?.person);
  const meId = $derived(directory.people.find((x) => x.is_me)?.id);
  const toYou = $derived(page?.relations.filter((r) => r.other.id === meId) ?? []);
  const bandColor = $derived(
    page?.groups.find((g) => g.color)?.color ?? (p?.is_me ? "var(--accent)" : "var(--faint)"),
  );
  const html = $derived(p?.body ? renderMarkdown(p.body, linkTargets()) : "");
  const otherGroups = $derived(directory.groups.filter((g) => !page?.groups.some((x) => x.id === g.id)));
  const level = $derived(p ? toLevel(p.closeness) : 0);

  function relationToYou(): string {
    return toYou
      .map((r) =>
        r.kind === "parent_of"
          ? t(r.role === "parent" ? "relation.your_child" : "relation.your_parent")
          : r.label || t(`relation.kind.${r.kind}`),
      )
      .join(", ");
  }

  async function joinGroup() {
    if (!addGroup) return;
    await api.membershipSet(id, addGroup, "");
    addGroup = "";
    changed();
  }

  async function leaveGroup(groupId: string) {
    await api.membershipRemove(id, groupId);
    changed();
  }
</script>

{#if error}
  <div class="page"><p class="error-text">{error}</p></div>
{:else if page && p}
  <article class="page">
    <header class="title">
      <div>
        <h1>{page.display_name}</h1>
        {#if p.nicknames.length || p.native_name}
          <p class="aka muted">
            {[p.native_name, ...p.nicknames].filter(Boolean).join(", ")}
          </p>
        {/if}
      </div>
      <a class="btn" href="#/person/{id}/edit">{t("common.edit")}</a>
    </header>

    <div class="layout">
      <aside class="infobox" style:--band={bandColor} aria-label={t("infobox.label")}>
        <div class="portrait" aria-hidden="true">
          {#if page.avatar}{#key page.avatar}<MediaImg id={page.avatar} thumb alt="" />{/key}{:else}{initials(page.display_name)}{/if}
        </div>
        <dl>
          {#if p.given_name || p.family_name}
            <dt>{t("infobox.full_name")}</dt>
            <dd>{[p.given_name, p.middle_name, p.family_name].filter(Boolean).join(" ")}</dd>
          {/if}
          {#if p.birth_date}
            <dt>{t("infobox.born")}</dt>
            <dd>
              {formatPartial(p.birth_date)}
              {#if page.age !== null}<span class="muted">({t("infobox.age", { count: page.age })})</span>{/if}
            </dd>
          {/if}
          {#if p.is_deceased}
            <dt>{t("infobox.died")}</dt>
            <dd>
              {p.death_date ? formatPartial(p.death_date) : t("infobox.date_unknown")}
              {#if page.age_at_death !== null}<span class="muted">({t("infobox.aged", { count: page.age_at_death })})</span>{/if}
            </dd>
          {/if}
          {#if page.zodiac}
            <dt>{t("infobox.zodiac")}</dt>
            <dd>{t(`zodiac.${page.zodiac}`)}</dd>
          {/if}
          {#if p.gender}
            <dt>{t("infobox.gender")}</dt>
            <dd>{p.gender}</dd>
          {/if}
          {#if p.pronouns}
            <dt>{t("infobox.pronouns")}</dt>
            <dd>{p.pronouns}</dd>
          {/if}
          {#if toYou.length}
            <dt>{t("infobox.to_you")}</dt>
            <dd>{relationToYou()}</dd>
          {/if}
          {#if !p.is_me}
            <dt>{t("infobox.closeness")}</dt>
            <dd class="closeness">
              <span class="meter" aria-hidden="true">
                {#each [1, 2, 3, 4, 5] as i}<span class:on={i <= level}></span>{/each}
              </span>
              {t(`closeness.${level}`)}
            </dd>
          {/if}
          {#each page.fields as f (f.id)}
            <dt>{f.key}</dt>
            <dd>{f.value}</dd>
          {/each}
          {#if page.next_birthday}
            <dt>{t("infobox.next_birthday")}</dt>
            <dd>
              <span class="soon">{relativeDays(page.next_birthday.days_until)}</span>
              <span class="muted">
                {formatIso(page.next_birthday.date)}{#if page.next_birthday.turning !== null}, {t("infobox.turns", { count: page.next_birthday.turning })}{/if}
              </span>
            </dd>
          {/if}
        </dl>

        <div class="groups">
          <h3>{t("infobox.groups")}</h3>
          {#if page.groups.length}
            <ul class="chips">
              {#each page.groups as g (g.id)}
                <li style:--c={g.color || "var(--faint)"}>
                  <a href="#/group/{g.id}">{g.name}</a>{#if g.role}<span class="role">{g.role}</span>{/if}
                  <button onclick={() => leaveGroup(g.id)} aria-label={t("group.remove_from", { name: g.name })}>×</button>
                </li>
              {/each}
            </ul>
          {/if}
          {#if otherGroups.length}
            <div class="join">
              <select bind:value={addGroup} aria-label={t("group.add_to")}>
                <option value="">{t("group.add_to")}</option>
                {#each otherGroups as g (g.id)}<option value={g.id}>{g.name}</option>{/each}
              </select>
              <button class="btn" disabled={!addGroup} onclick={joinGroup}>{t("common.add")}</button>
            </div>
          {:else if !directory.groups.length}
            <a class="muted small" href="#/group/new">{t("group.create_first")}</a>
          {/if}
        </div>
      </aside>

      <div class="main">
        {#if html}
          <div class="prose">{@html html}</div>
        {:else}
          <p class="muted placeholder">
            {t("person.empty_body")} <a href="#/person/{id}/edit">{t("person.start_writing")}</a>
          </p>
        {/if}

        {#if !p.is_me}
          <RelationsSection personId={id} relations={page.relations} onChange={changed} />
        {/if}
        <OccasionsSection owner={{ kind: "person", id }} occasions={page.occasions} onChange={changed} />
        {#if !p.is_me && !p.is_deceased}
          <GiftsSection personId={id} gifts={page.gifts} onChange={changed} />
        {/if}

        <GallerySection owner={{ kind: "person", id }} avatar={page.avatar} onChange={changed} />

        {#if page.backlinks.length}
          <section class="sec">
            <div class="sec-head"><h2>{t("person.mentioned_on")}</h2></div>
            <p class="links">
              {#each page.backlinks as b, i (b.id)}<a href="#/person/{b.id}">{b.display_name}</a>{#if i < page.backlinks.length - 1}, {/if}{/each}
            </p>
          </section>
        {/if}
      </div>
    </div>
  </article>
{/if}

<style>
  .page {
    padding: 40px 48px 64px;
    max-width: 1120px;
  }
  .title {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 16px;
    margin-bottom: 28px;
  }
  h1 {
    font-size: var(--step-4);
    letter-spacing: -0.01em;
  }
  .aka {
    margin: 4px 0 0;
    font-family: var(--serif);
    font-style: italic;
  }
  .layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    gap: 40px;
    align-items: start;
  }
  .main {
    display: grid;
    gap: 36px;
    grid-row: 1;
  }
  .placeholder {
    margin: 0;
    font-family: var(--serif);
    font-size: var(--step-1);
  }

  /* The infobox: an index card whose top edge takes the person's main group colour. */
  .infobox {
    grid-column: 2;
    position: sticky;
    top: 24px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-top: 6px solid var(--band);
    border-radius: 10px;
    padding: 20px 18px 18px;
    display: grid;
    gap: 16px;
    box-shadow: 0 1px 0 var(--line), 0 12px 32px -24px rgb(30 38 51 / 0.45);
  }
  .portrait {
    width: 88px;
    height: 88px;
    border-radius: 50%;
    justify-self: center;
    display: grid;
    place-items: center;
    font-family: var(--serif);
    font-size: 34px;
    font-weight: 600;
    color: var(--band);
    background: color-mix(in srgb, var(--band) 14%, var(--surface));
    border: 1px solid color-mix(in srgb, var(--band) 35%, var(--surface));
    overflow: hidden;
  }
  .portrait :global(img) {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  dl {
    margin: 0;
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 8px 14px;
    font-size: var(--step--1);
  }
  dt {
    color: var(--muted);
    font-weight: 550;
  }
  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .soon {
    color: var(--spruce);
    font-weight: 600;
    display: block;
  }
  .closeness {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .meter {
    display: inline-flex;
    gap: 2px;
  }
  .meter span {
    width: 6px;
    height: 12px;
    border-radius: 1px;
    background: var(--line);
  }
  .meter span.on {
    background: var(--accent);
  }
  .groups {
    border-top: 1px solid var(--line);
    padding-top: 12px;
    display: grid;
    gap: 8px;
  }
  .groups h3 {
    font-family: var(--sans);
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
  }
  .chips {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chips li {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 4px 2px 9px;
    border-radius: 999px;
    font-size: var(--step--1);
    background: color-mix(in srgb, var(--c) 14%, var(--surface));
    border: 1px solid color-mix(in srgb, var(--c) 40%, var(--surface));
  }
  .chips a {
    color: var(--ink);
    text-decoration: none;
  }
  .chips .role {
    color: var(--muted);
  }
  .chips button {
    border: 0;
    background: none;
    color: var(--muted);
    padding: 0 4px;
    border-radius: 50%;
    line-height: 1.2;
  }
  .chips button:hover {
    color: var(--danger);
  }
  .join {
    display: flex;
    gap: 6px;
  }
  .join select {
    font-size: var(--step--1);
    padding: 4px 6px;
  }
  .small {
    font-size: var(--step--1);
  }
  .links {
    margin: 0;
    font-family: var(--serif);
  }
  @media (max-width: 960px) {
    .layout {
      grid-template-columns: 1fr;
    }
    .infobox {
      grid-column: 1;
      grid-row: 1;
      position: static;
    }
    .main {
      grid-row: 2;
    }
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
