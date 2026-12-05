<script lang="ts">
  import { api } from "../lib/api";
  import { formatPartial } from "../lib/format";
  import { t } from "../lib/i18n";
  import { directory } from "../lib/state.svelte";
  import type { RelationKind, RelationView } from "../lib/types";

  let { personId, relations, onChange }: { personId: string; relations: RelationView[]; onChange: () => void } = $props();

  // "parent" and "child" are both stored as parent_of, in opposite directions.
  type Choice = RelationKind | "child_of";
  const choices: Choice[] = ["parent_of", "child_of", "sibling", "partner", "spouse", "friend", "colleague", "classmate", "other"];

  let adding = $state(false);
  let other = $state("");
  let kind = $state<Choice>("friend");
  let label = $state("");
  let ended = $state(false);
  let error = $state("");

  const candidates = $derived(directory.people.filter((p) => p.id !== personId));

  function roleLabel(r: RelationView): string {
    if (r.kind === "parent_of") return t(r.role === "parent" ? "relation.role.parent" : "relation.role.child");
    return r.label || t(`relation.kind.${r.kind}`);
  }

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!other) return;
    // The choice describes the chosen person: "parent_of" means they are this person's parent.
    const parent = kind === "parent_of" ? other : personId;
    const child = kind === "parent_of" ? personId : other;
    const isParent = kind === "parent_of" || kind === "child_of";
    const today = new Date();
    try {
      await api.relationAdd({
        person_a: isParent ? parent : personId,
        person_b: isParent ? child : other,
        kind: isParent ? "parent_of" : (kind as RelationKind),
        label: label.trim(),
        since: null,
        until: ended ? { year: today.getFullYear(), month: today.getMonth() + 1, day: today.getDate() } : null,
      });
      adding = false;
      other = label = error = "";
      ended = false;
      onChange();
    } catch (err) {
      error = (err as { message: string }).message;
    }
  }

  async function remove(id: string) {
    await api.relationDelete(id);
    onChange();
  }
</script>

<section class="sec">
  <div class="sec-head">
    <h2>{t("relation.title")}</h2>
    {#if !adding}<button class="btn quiet" onclick={() => (adding = true)}>{t("relation.add")}</button>{/if}
  </div>

  {#if relations.length}
    <ul class="rows">
      {#each relations as r (r.id)}
        <li class:ended={r.until}>
          <div>
            <a href="#/person/{r.other.id}"><strong>{r.other.display_name}</strong></a>
            <span class="muted">
              {roleLabel(r)}{#if r.until}, {t("relation.ended", { date: formatPartial(r.until) })}{/if}
            </span>
          </div>
          <button class="btn quiet" onclick={() => remove(r.id)} aria-label={t("common.delete_named", { name: r.other.display_name })}>{t("common.delete")}</button>
        </li>
      {/each}
    </ul>
  {:else if !adding}
    <p class="muted empty">{t("relation.empty")}</p>
  {/if}

  {#if adding}
    <form class="add-form" onsubmit={add}>
      <div class="form-grid">
        <label class="field">
          <span>{t("relation.person")}</span>
          <select bind:value={other} required>
            <option value="" disabled>{t("relation.choose")}</option>
            {#each candidates as p (p.id)}<option value={p.id}>{p.is_me ? t("nav.me", { name: p.display_name }) : p.display_name}</option>{/each}
          </select>
        </label>
        <label class="field">
          <span>{t("relation.they_are")}</span>
          <select bind:value={kind}>
            {#each choices as c}<option value={c}>{t(`relation.choice.${c}`)}</option>{/each}
          </select>
        </label>
        <label class="field">
          <span>{t("relation.label")}</span>
          <input type="text" bind:value={label} placeholder={t("relation.label_hint")} />
        </label>
      </div>
      <label class="check"><input type="checkbox" bind:checked={ended} /> {t("relation.has_ended")}</label>
      {#if error}<p class="error-text">{error}</p>{/if}
      <div class="actions">
        <button class="btn primary" disabled={!other}>{t("relation.save")}</button>
        <button type="button" class="btn quiet" onclick={() => (adding = false)}>{t("common.cancel")}</button>
      </div>
    </form>
  {/if}
</section>

<style>
  a {
    color: var(--ink);
    text-decoration: none;
    font-family: var(--serif);
  }
  a:hover {
    color: var(--accent);
    text-decoration: underline;
  }
  .ended strong {
    color: var(--muted);
    font-weight: 500;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: var(--step--1);
  }
</style>
