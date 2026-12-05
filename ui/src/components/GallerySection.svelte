<script lang="ts">
  import { api } from "../lib/api";
  import { t } from "../lib/i18n";
  import type { ApiError, Media, Owner } from "../lib/types";
  import MediaImg from "./MediaImg.svelte";

  let { owner, avatar, onChange }: { owner: Owner; avatar: string | null; onChange: () => void } = $props();

  let items = $state<Media[]>([]);
  let uploading = $state(0);
  let error = $state("");
  let open = $state<number | null>(null);
  let caption = $state("");
  let dialog = $state<HTMLDialogElement>();
  let input = $state<HTMLInputElement>();

  async function load() {
    items = await api.mediaList(owner);
  }
  load();

  async function add(e: Event) {
    const files = [...((e.currentTarget as HTMLInputElement).files ?? [])];
    error = "";
    uploading += files.length;
    for (const f of files) {
      try {
        await api.mediaAdd(owner, f);
      } catch (err) {
        error = t("gallery.upload_failed", { name: f.name, reason: (err as ApiError).message });
      } finally {
        uploading -= 1;
      }
    }
    if (input) input.value = "";
    await load();
  }

  function show(i: number) {
    open = i;
    caption = items[i].caption;
    dialog?.showModal();
  }

  function step(delta: number) {
    if (open === null || !items.length) return;
    show((open + delta + items.length) % items.length);
  }

  async function saveCaption() {
    if (open === null || caption.trim() === items[open].caption) return;
    items[open] = await api.mediaCaption(items[open].id, caption);
  }

  async function togglePortrait() {
    if (open === null) return;
    const id = items[open].id;
    await api.avatarSet(owner, avatar === id ? null : id);
    onChange();
  }

  async function remove() {
    if (open === null || !confirm(t("gallery.delete_confirm"))) return;
    const id = items[open].id;
    await api.mediaDelete(id);
    dialog?.close();
    open = null;
    await load();
    if (avatar === id) onChange();
  }

  function keys(e: KeyboardEvent) {
    if (e.target instanceof HTMLInputElement) return;
    if (e.key === "ArrowRight") step(1);
    if (e.key === "ArrowLeft") step(-1);
  }
</script>

<section class="sec">
  <div class="sec-head">
    <h2>{t("gallery.title")}</h2>
    <label class="btn quiet add">
      {uploading ? t("gallery.adding", { count: uploading }) : t("gallery.add")}
      <input bind:this={input} type="file" accept="image/jpeg,image/png,image/webp,image/gif" multiple onchange={add} class="visually-hidden" />
    </label>
  </div>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}

  {#if items.length}
    <ul class="grid">
      {#each items as m, i (m.id)}
        <li>
          <button class="tile" onclick={() => show(i)} aria-label={m.caption || t("gallery.photo_n", { n: i + 1 })}>
            <MediaImg id={m.id} thumb alt="" />
            {#if m.id === avatar}<span class="badge">{t("gallery.portrait")}</span>{/if}
          </button>
          {#if m.caption}<span class="cap">{m.caption}</span>{/if}
        </li>
      {/each}
    </ul>
  {:else if !uploading}
    <p class="muted empty">{t("gallery.empty")}</p>
  {/if}
  <p class="muted note">{t("gallery.privacy_note")}</p>
</section>

<dialog bind:this={dialog} class="viewer" onclose={() => (open = null)} onkeydown={keys}>
  {#if open !== null && items[open]}
    {@const m = items[open]}
    <div class="stage">
      {#key m.id}<MediaImg id={m.id} alt={m.caption} class="full" />{/key}
    </div>
    <div class="bar">
      <input
        type="text"
        bind:value={caption}
        placeholder={t("gallery.caption")}
        aria-label={t("gallery.caption")}
        onchange={saveCaption}
        onkeydown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
      />
      <div class="actions">
        {#if items.length > 1}
          <button class="btn" onclick={() => step(-1)} aria-label={t("gallery.previous")}>‹</button>
          <span class="muted count">{open + 1} / {items.length}</span>
          <button class="btn" onclick={() => step(1)} aria-label={t("gallery.next")}>›</button>
        {/if}
        <button class="btn" onclick={togglePortrait}>{avatar === m.id ? t("gallery.unset_portrait") : t("gallery.set_portrait")}</button>
        <button class="btn quiet danger" onclick={remove}>{t("common.delete")}</button>
        <button class="btn primary" onclick={() => dialog?.close()}>{t("gallery.close")}</button>
      </div>
    </div>
  {/if}
</dialog>

<style>
  .add {
    cursor: pointer;
  }
  .grid {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(120px, 1fr));
    gap: 10px;
  }
  .grid li {
    display: grid;
    gap: 4px;
  }
  .tile {
    position: relative;
    aspect-ratio: 1;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--sunken);
  }
  .tile :global(img) {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .badge {
    position: absolute;
    left: 6px;
    bottom: 6px;
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    background: var(--surface);
    color: var(--accent);
  }
  .cap {
    font-size: var(--step--1);
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    font-size: var(--step--1);
    margin: 0;
  }
  .viewer {
    width: min(1100px, 96vw);
    max-height: 94vh;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--surface);
    color: var(--ink);
  }
  .viewer::backdrop {
    background: rgb(10 12 16 / 0.72);
  }
  .stage {
    display: grid;
    place-items: center;
    background: #0c0e12;
    min-height: 200px;
  }
  .stage :global(img.full) {
    max-width: 100%;
    max-height: calc(94vh - 120px);
    display: block;
  }
  .bar {
    display: grid;
    gap: 10px;
    padding: 12px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .actions .btn.primary {
    margin-left: auto;
  }
  .count {
    font-size: var(--step--1);
    font-variant-numeric: tabular-nums;
  }
</style>
