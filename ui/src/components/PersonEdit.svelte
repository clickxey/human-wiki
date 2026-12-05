<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api";
  import { fromLevel, toLevel } from "../lib/format";
  import { t } from "../lib/i18n";
  import { renderMarkdown } from "../lib/markdown";
  import { go } from "../lib/router.svelte";
  import { linkTargets, refreshDirectory } from "../lib/state.svelte";
  import { emptyPerson, type PersonFields } from "../lib/types";
  import PartialDateInput from "./PartialDateInput.svelte";
  import ReminderOverrides from "./ReminderOverrides.svelte";
  import type { SettingValue } from "../lib/types";

  let { id }: { id?: string } = $props();
  // The route remounts this form, so the id it was opened with never changes.
  const editId = untrack(() => id);

  const TEMPLATE = "## About\n\n\n## How we met\n\n\n## Likes\n\n\n## Dislikes\n\n\n## Allergies and diet\n\n";

  let fields = $state<PersonFields>({ ...emptyPerson(), body: editId ? "" : TEMPLATE });
  let isMe = $state(false);
  let nicknames = $state("");
  let custom = $state<{ key: string; value: string }[]>([]);
  let level = $state(1);
  let preview = $state(false);
  let ready = $state(!editId);
  let saving = $state(false);
  let pendingSettings = $state<Record<string, SettingValue | null>>({});
  let error = $state("");

  if (editId) {
    api.personPage(editId).then((page) => {
      const { id: _id, is_me, created_at, updated_at, ...rest } = page.person;
      fields = rest;
      isMe = is_me;
      nicknames = rest.nicknames.join(", ");
      level = toLevel(rest.closeness);
      custom = page.fields.map((f) => ({ key: f.key, value: f.value }));
      ready = true;
    });
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    error = "";
    const payload: PersonFields = {
      ...fields,
      nicknames: nicknames.split(",").map((s) => s.trim()).filter(Boolean),
      closeness: fromLevel(level),
      // Unticking "has died" also drops the death date.
      death_date: fields.is_deceased ? fields.death_date : null,
    };
    try {
      const saved = editId ? await api.personUpdate(editId, payload) : await api.personCreate(payload);
      await api.fieldsSet({ kind: "person", id: saved.id }, custom.map((c) => [c.key, c.value]));
      for (const [key, value] of Object.entries(pendingSettings)) {
        await api.settingSet({ kind: "person", id: saved.id }, key, value);
      }
      await refreshDirectory();
      go(`/person/${saved.id}`);
    } catch (err) {
      error = (err as { message: string }).message;
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (!editId || !confirm(t("person.delete_confirm"))) return;
    await api.personDelete(editId);
    await refreshDirectory();
    go("/home");
  }

  const previewHtml = $derived(preview ? renderMarkdown(fields.body, linkTargets()) : "");
</script>

<div class="page">
  <h1>{id ? t("person.edit_title") : t("person.new_title")}</h1>

  {#if ready}
    <form onsubmit={save}>
      <section class="block">
        <h2>{t("person.names")}</h2>
        <div class="form-grid">
          <label class="field"><span>{t("person.given_name")}</span><input type="text" bind:value={fields.given_name} /></label>
          <label class="field"><span>{t("person.middle_name")}</span><input type="text" bind:value={fields.middle_name} /></label>
          <label class="field"><span>{t("person.family_name")}</span><input type="text" bind:value={fields.family_name} /></label>
          <label class="field"><span>{t("person.native_name")}</span><input type="text" bind:value={fields.native_name} /><small>{t("person.native_name_hint")}</small></label>
          <label class="field wide"><span>{t("person.nicknames")}</span><input type="text" bind:value={nicknames} /><small>{t("person.nicknames_hint")}</small></label>
        </div>
      </section>

      <section class="block">
        <h2>{t("person.about")}</h2>
        <div class="form-grid">
          <label class="field"><span>{t("infobox.gender")}</span><input type="text" bind:value={fields.gender} /></label>
          <label class="field"><span>{t("infobox.pronouns")}</span><input type="text" bind:value={fields.pronouns} /></label>
        </div>
        <PartialDateInput bind:value={fields.birth_date} label={t("person.birthday")} />
        {#if !isMe}
          <fieldset class="closeness">
            <legend>{t("infobox.closeness")}</legend>
            <div class="levels" role="radiogroup">
              {#each [0, 1, 2, 3, 4, 5] as l}
                <label class:on={level === l}>
                  <input type="radio" name="closeness" value={l} bind:group={level} class="visually-hidden" />
                  <span class="n">{l}</span>
                  <span class="lbl">{t(`closeness.${l}`)}</span>
                </label>
              {/each}
            </div>
          </fieldset>
          <label class="check"><input type="checkbox" bind:checked={fields.is_deceased} /> {t("person.deceased")}</label>
          {#if fields.is_deceased}
            <PartialDateInput bind:value={fields.death_date} label={t("person.death_date")} />
            <p class="muted small">{t("person.deceased_hint")}</p>
          {/if}
        {/if}
      </section>

      <section class="block">
        <h2>{t("person.page")}</h2>
        <div class="tabs" role="tablist">
          <button type="button" role="tab" aria-selected={!preview} class:on={!preview} onclick={() => (preview = false)}>{t("person.write")}</button>
          <button type="button" role="tab" aria-selected={preview} class:on={preview} onclick={() => (preview = true)}>{t("person.preview")}</button>
        </div>
        {#if preview}
          <div class="prose preview">{@html previewHtml}</div>
        {:else}
          <textarea bind:value={fields.body} rows="16" aria-label={t("person.page")}></textarea>
          <small class="muted">{t("person.markdown_hint")}</small>
        {/if}
      </section>

      <section class="block">
        <h2>{t("person.custom_fields")}</h2>
        {#each custom as c, i}
          <div class="kv">
            <input type="text" bind:value={c.key} placeholder={t("person.field_name")} aria-label={t("person.field_name")} />
            <input type="text" bind:value={c.value} placeholder={t("person.field_value")} aria-label={t("person.field_value")} />
            <button type="button" class="btn quiet" onclick={() => custom.splice(i, 1)}>{t("common.delete")}</button>
          </div>
        {/each}
        <button type="button" class="btn" onclick={() => custom.push({ key: "", value: "" })}>{t("person.add_field")}</button>
      </section>

      <section class="block">
        <h2>{t("person.notifications")}</h2>
        <label class="field">
          <span>{t("person.notify_label")}</span>
          <input type="text" bind:value={fields.notify_label} />
          <small>{t("person.notify_label_hint")}</small>
        </label>
        {#if !isMe}
          <ReminderOverrides
            scope={editId ? { kind: "person", id: editId } : null}
            kind="person"
            name={[fields.given_name, fields.family_name].filter(Boolean).join(" ") || nicknames.split(",")[0]?.trim() || ""}
            label={fields.notify_label}
            close={level >= 3}
            turns={fields.birth_date?.year ? new Date().getFullYear() - fields.birth_date.year : null}
            bind:pending={pendingSettings}
          />
        {/if}
      </section>

      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions bar">
        <button class="btn primary" disabled={saving}>{saving ? t("common.saving") : t("common.save")}</button>
        <a class="btn quiet" href={id ? `#/person/${id}` : "#/home"}>{t("common.cancel")}</a>
        {#if id && !isMe}<button type="button" class="btn quiet danger push" onclick={remove}>{t("person.delete")}</button>{/if}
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
  form {
    display: grid;
    gap: 28px;
  }
  .block {
    display: grid;
    gap: 14px;
  }
  .block h2 {
    font-size: var(--step-1);
    border-bottom: 1px solid var(--line);
    padding-bottom: 6px;
  }
  .wide {
    grid-column: 1 / -1;
  }
  .closeness {
    border: 0;
    padding: 0;
    margin: 0;
  }
  .closeness legend {
    font-size: var(--step--1);
    color: var(--muted);
    font-weight: 550;
    margin-bottom: 6px;
    padding: 0;
  }
  .levels {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .levels label {
    display: grid;
    justify-items: center;
    gap: 2px;
    padding: 8px 4px;
    cursor: pointer;
    background: var(--surface);
    border-left: 1px solid var(--line);
    text-align: center;
  }
  .levels label:first-child {
    border-left: 0;
  }
  .levels label.on {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .levels label:has(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .n {
    font-family: var(--serif);
    font-weight: 600;
    font-size: var(--step-1);
  }
  .lbl {
    font-size: 11px;
    line-height: 1.2;
    color: var(--muted);
  }
  .on .lbl {
    color: inherit;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .small {
    font-size: var(--step--1);
    margin: 0;
  }
  textarea {
    font-family: var(--serif);
    font-size: var(--step-0);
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
    min-height: 120px;
    max-width: none;
  }
  .kv {
    display: grid;
    grid-template-columns: 1fr 2fr auto;
    gap: 8px;
  }
  .bar {
    position: sticky;
    bottom: 0;
    padding: 12px 0;
    background: var(--bg);
    border-top: 1px solid var(--line);
  }
  .push {
    margin-left: auto;
  }
  @media (max-width: 760px) {
    .page {
      padding: 24px 16px 48px;
    }
    .levels {
      grid-template-columns: repeat(3, 1fr);
    }
    .levels label:nth-child(4) {
      border-left: 0;
    }
    .levels label:nth-child(n + 4) {
      border-top: 1px solid var(--line);
    }
  }
</style>
