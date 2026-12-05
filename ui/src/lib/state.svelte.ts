import { api } from "./api";
import type { LinkTarget } from "./markdown";
import type { GroupSummary, PersonSummary } from "./types";

/** People and groups shown in the sidebar and used to resolve [[links]]. */
export const directory = $state({
  people: [] as PersonSummary[],
  groups: [] as GroupSummary[],
});

export async function refreshDirectory() {
  const [people, groups] = await Promise.all([api.peopleList(), api.groupsList()]);
  directory.people = people;
  directory.groups = groups;
}

export function clearDirectory() {
  directory.people = [];
  directory.groups = [];
}

/** Names (lower-cased) → page links, for [[wiki links]] in page bodies. */
export function linkTargets(): Map<string, LinkTarget> {
  const m = new Map<string, LinkTarget>();
  for (const g of directory.groups) m.set(g.name.toLowerCase(), { href: `#/group/${g.id}`, name: g.name });
  // Nicknames first, so a full display name wins if the two ever collide.
  for (const p of directory.people) {
    for (const n of p.nicknames) m.set(n.toLowerCase(), { href: `#/person/${p.id}`, name: p.display_name });
  }
  for (const p of directory.people) {
    m.set(p.display_name.toLowerCase(), { href: `#/person/${p.id}`, name: p.display_name });
  }
  return m;
}
