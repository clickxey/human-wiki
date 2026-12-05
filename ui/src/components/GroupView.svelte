<script lang="ts">
  import { api } from "../lib/api";
  import { initials } from "../lib/format";
  import { t } from "../lib/i18n";
  import { renderMarkdown } from "../lib/markdown";
  import { directory, linkTargets, refreshDirectory } from "../lib/state.svelte";
  import type { GroupPage } from "../lib/types";
  import GallerySection from "./GallerySection.svelte";
  import MediaImg from "./MediaImg.svelte";
  import OccasionsSection from "./OccasionsSection.svelte";

  let { id }: { id: string } = $props();

  let page = $state<GroupPage | null>(null);
  let error = $state("");
  let newMember = $state("");
  let newRole = $state("");

  async function load() {
    try {
      page = await api.groupPage(id);
    } catch (e) {
      error = (e as { message: string }).message;
    }
  }
  load();

  async function changed() {
    await Promise.all([load(), refreshDirectory()]);
  }

  const g = $derived(page?.group);
  const html = $derived(g?.body ? renderMarkdown(g.body, linkTargets()) : "");
  const nonMembers = $derived(directory.people.filter((p) => !page?.members.some((m) => m.person.id === p.id)));

  async function addMember(e: SubmitEvent) {
    e.preventDefault();
    if (!newMember) return;
    await api.membershipSet(newMember, id, newRole);
    newMember = newRole = "";
    changed();
  }

  async function removeMember(personId: string) {
    await api.membershipRemove(personId, id);
    changed();
  }
</script>

{#if error}
  <div class="page"><p class="error-text">{error}</p></div>
{:else if page && g}
  <article class="page">
    <header class="title">
      <h1>{g.name}</h1>
      <a class="btn" href="#/group/{id}/edit">{t("common.edit")}</a>
    </header>

    <div class="layout">
      <aside class="infobox" style:--band={g.color || "var(--faint)"} aria-label={t("infobox.label")}>
        <div class="badge" aria-hidden="true">
          {#if page.avatar}{#key page.avatar}<MediaImg id={page.avatar} thumb alt="" />{/key}{:else}{g.icon || initials(g.name)}{/if}
        </div>
        <dl>
          <dt>{t("group.members")}</dt>
          <dd>{t("group.member_count", { count: page.members.length })}</dd>
          {#if page.parent}
            <dt>{t("group.part_of")}</dt>
            <dd><a href="#/group/{page.parent.id}">{page.parent.name}</a></dd>
          {/if}
          {#if page.subgroups.length}
            <dt>{t("group.subgroups")}</dt>
            <dd>
              {#each page.subgroups as s, i (s.id)}<a href="#/group/{s.id}">{s.name}</a>{#if i < page.subgroups.length - 1}, {/if}{/each}
            </dd>
          {/if}
          {#each page.fields as f (f.id)}
            <dt>{f.key}</dt>
            <dd>{f.value}</dd>
          {/each}
        </dl>
      </aside>

      <div class="main">
        {#if html}
          <div class="prose">{@html html}</div>
        {:else}
          <p class="muted placeholder">{t("group.empty_body")} <a href="#/group/{id}/edit">{t("person.start_writing")}</a></p>
        {/if}

        <section class="sec">
          <div class="sec-head"><h2>{t("group.members")}</h2></div>
          {#if page.members.length}
            <ul class="rows">
              {#each page.members as m (m.membership_id)}
                <li>
                  <div>
                    <a class="person" class:deceased={m.is_deceased} href="#/person/{m.person.id}"><strong>{m.person.display_name}</strong></a>
                    {#if m.role}<span class="muted">{m.role}</span>{/if}
                  </div>
                  <button class="btn quiet" onclick={() => removeMember(m.person.id)}>{t("group.remove")}</button>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="muted empty">{t("group.no_members")}</p>
          {/if}
          {#if nonMembers.length}
            <form class="quick" onsubmit={addMember}>
              <select bind:value={newMember} aria-label={t("group.add_member")}>
                <option value="">{t("group.add_member")}</option>
                {#each nonMembers as p (p.id)}<option value={p.id}>{p.is_me ? t("nav.me", { name: p.display_name }) : p.display_name}</option>{/each}
              </select>
              <input type="text" bind:value={newRole} placeholder={t("group.role_optional")} aria-label={t("group.role")} />
              <button class="btn" disabled={!newMember}>{t("common.add")}</button>
            </form>
          {/if}
        </section>

        <OccasionsSection owner={{ kind: "group", id }} occasions={page.occasions} onChange={changed} />
        <GallerySection owner={{ kind: "group", id }} avatar={page.avatar} onChange={changed} />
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
  }
  .badge {
    width: 72px;
    height: 72px;
    border-radius: 14px;
    justify-self: center;
    display: grid;
    place-items: center;
    font-family: var(--serif);
    font-size: 28px;
    font-weight: 600;
    color: var(--band);
    background: color-mix(in srgb, var(--band) 14%, var(--surface));
    overflow: hidden;
  }
  .badge :global(img) {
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
  }
  .person {
    color: var(--ink);
    text-decoration: none;
    font-family: var(--serif);
  }
  .person:hover {
    color: var(--accent);
    text-decoration: underline;
  }
  .person.deceased strong {
    color: var(--muted);
    font-weight: 500;
  }
  .quick {
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    gap: 8px;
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
    .quick {
      grid-template-columns: 1fr;
    }
  }
</style>
