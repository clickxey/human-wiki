<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n";
  import { renderMarkdown } from "../lib/markdown";
  import { go } from "../lib/router.svelte";
  import { directory, linkTargets, refreshDirectory } from "../lib/state.svelte";
  import { emptyGroup, type GroupFields, type SettingValue } from "../lib/types";
  import ReminderOverrides from "./ReminderOverrides.svelte";

  let { id }: { id?: string } = $props();
  // The route remounts this form, so the id it was opened with never changes.
  const editId = untrack(() => id);

  const SWATCHES = ["#b4507d", "#3f7f9c", "#6b8f3a", "#c08a2e", "#7a5cc2", "#c4553f", "#2f8a7c", "#6f7782"];
  const TEMPLATE = "## History\n\n\n## Traditions\n\n";

  let fields = $state<GroupFields>({ ...emptyGroup(), color: SWATCHES[0], body: editId ? "" : TEMPLATE });
  let custom = $state<{ key: string; value: string }[]>([]);
  let preview = $state(false);
  let ready = $state(!editId);
  let saving = $state(false);
  let pendingSettings = $state<Record<string, SettingValue | null>>({});
  let error = $state("");

  if (editId) {
    api.groupPage(editId).then((page) => {
      const { id: _id, created_at, updated_at, ...rest } = page.group;
      fields = rest;
      custom = page.fields.map((f) => ({ key: f.key, value: f.value }));
      ready = true;
    });
  }

  const parents = $derived(directory.groups.filter((g) => g.id !== editId));

  async function save(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    error = "";
    try {
      const saved = editId ? await api.groupUpdate(editId, fields) : await api.groupCreate(fields);
      await api.fieldsSet({ kind: "group", id: saved.id }, custom.map((c) => [c.key, c.value]));
      for (const [key, value] of Object.entries(pendingSettings)) {
        await api.settingSet({ kind: "group", id: saved.id }, key, value);
      }
      await refreshDirectory();
      go(`/group/${saved.id}`);
    } catch (err) {
      error = (err as { message: string }).message;
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (!editId || !confirm(t("group.delete_confirm"))) return;
    await api.groupDelete(editId);
    await refreshDirectory();
    go("/home");
  }

  const previewHtml = $derived(preview ? renderMarkdown(fields.body, linkTargets()) : "");
</script>

<div class="page">
  <h1>{id ? t("group.edit_title") : t("group.new_title")}</h1>
  {#if ready}
    <form onsubmit={save}>
      <div class="form-grid">
        <label class="field"><span>{t("group.name")}</span><input type="text" bind:value={fields.name} required /></label>
        <label class="field">
          <span>{t("group.part_of")}</span>
          <select bind:value={fields.parent_id}>
            <option value={null}>{t("group.no_parent")}</option>
            {#each parents as g (g.id)}<option value={g.id}>{g.name}</option>{/each}
          </select>
        </label>
        <label class="field">
          <span>{t("group.icon")}</span>
          <input type="text" bind:value={fields.icon} maxlength="2" />
          <small>{t("group.icon_hint")}</small>
        </label>
        <label class="field">
          <span>{t("group.priority")}</span>
          <input type="number" bind:value={fields.priority} />
          <small>{t("group.priority_hint")}</small>
        </label>
      </div>

      <fieldset class="colors">
        <legend>{t("group.color")}</legend>
        <div class="swatches">
          {#each SWATCHES as c}
            <label class="swatch" style:--c={c} class:on={fields.color === c}>
              <input type="radio" name="color" value={c} bind:group={fields.color} class="visually-hidden" />
              <span class="visually-hidden">{c}</span>
            </label>
          {/each}
          <input type="color" bind:value={fields.color} aria-label={t("group.custom_color")} />
        </div>
      </fieldset>

      <div class="block">
        <div class="tabs" role="tablist">
          <button type="button" role="tab" aria-selected={!preview} class:on={!preview} onclick={() => (preview = false)}>{t("person.write")}</button>
          <button type="button" role="tab" aria-selected={preview} class:on={preview} onclick={() => (preview = true)}>{t("person.preview")}</button>
        </div>
        {#if preview}
          <div class="prose preview">{@html previewHtml}</div>
        {:else}
          <textarea bind:value={fields.body} rows="12" aria-label={t("person.page")}></textarea>
        {/if}
      </div>

      <div class="block">
        <h2>{t("person.custom_fields")}</h2>
        {#each custom as c, i}
          <div class="kv">
            <input type="text" bind:value={c.key} placeholder={t("person.field_name")} aria-label={t("person.field_name")} />
            <input type="text" bind:value={c.value} placeholder={t("person.field_value")} aria-label={t("person.field_value")} />
            <button type="button" class="btn quiet" onclick={() => custom.splice(i, 1)}>{t("common.delete")}</button>
          </div>
        {/each}
        <button type="button" class="btn" onclick={() => custom.push({ key: "", value: "" })}>{t("person.add_field")}</button>
      </div>

      <div class="block">
        <h2>{t("group.reminders")}</h2>
        <p class="muted small">{t("group.reminders_hint")}</p>
        <ReminderOverrides
          scope={editId ? { kind: "group", id: editId } : null}
          kind="group"
          name={fields.name}
          bind:pending={pendingSettings}
        />
      </div>

      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="btn primary" disabled={saving}>{saving ? t("common.saving") : t("common.save")}</button>
        <a class="btn quiet" href={id ? `#/group/${id}` : "#/home"}>{t("common.cancel")}</a>
        {#if id}<button type="button" class="btn quiet danger push" onclick={remove}>{t("group.delete")}</button>{/if}
      </div>
    </form>
  {/if}
</div>

<style>
  .page {
    padding: 40px 48px 64px;
    max-width: 860px;
  }
  h1 {
    font-size: var(--step-3);
    margin-bottom: 24px;
  }
  form,
  .block {
    display: grid;
    gap: 20px;
  }
  .block {
    gap: 10px;
  }
  .block h2 {
    font-size: var(--step-1);
  }
  .colors {
    border: 0;
    padding: 0;
    margin: 0;
  }
  .colors legend {
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
    margin-bottom: 6px;
    padding: 0;
  }
  .swatches {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .swatch {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--c);
    cursor: pointer;
    border: 2px solid var(--surface);
    box-shadow: 0 0 0 1px var(--line);
  }
  .swatch.on {
    box-shadow: 0 0 0 2px var(--ink);
  }
  .swatch:has(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .swatches input[type="color"] {
    width: 44px;
    height: 30px;
  }
  textarea {
    font-family: var(--serif);
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .tabs button {
    border: 1px solid transparent;
    background: none;
    padding: 4px 10px;
    border-radius: var(--radius);
    color: var(--muted);
    font-size: var(--step--1);
    font-weight: 550;
  }
  .tabs button.on {
    border-color: var(--line);
    background: var(--surface);
    color: var(--ink);
  }
  .preview {
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
    min-height: 100px;
    max-width: none;
  }
  .kv {
    display: grid;
    grid-template-columns: 1fr 2fr auto;
    gap: 8px;
  }
  .push {
    margin-left: auto;
  }
  .small {
    font-size: var(--step--1);
    margin: 0;
  }
  @media (max-width: 760px) {
    .page {
      padding: 24px 16px 48px;
    }
  }
</style>
