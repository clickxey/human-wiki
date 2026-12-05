// In-memory stand-in for the Rust backend, used only when the UI runs in a plain
// browser (`npm run dev`). It keeps a fictional demo vault so screens can be
// previewed without compiling Rust. Real data never goes through this file.

import type {
  DateRule, Gift, GiftInput, GraphData, Group, GroupFields, GroupPage, GroupSummary,
  Media, OccasionInput, OccasionView, Owner, PartialDate, Person, PersonFields, PersonPage,
  PersonSummary, RelationInput, RelationKind, UpcomingItem, Uuid, Zodiac,
} from "./types";
import { emptyGroup, emptyPerson } from "./types";

interface Rel extends RelationInput { id: Uuid }
interface Occ extends OccasionInput { id: Uuid }
interface Mem { person_id: Uuid; group_id: Uuid; role: string }
interface Field { owner: Owner; key: string; value: string }

const media: (Media & { url: string })[] = [];
const avatars = new Map<string, string | null>();

export function mockMediaUrl(id: string): string {
  return media.find((m) => m.id === id)?.url ?? "";
}

export async function mockAddMedia(owner: Owner, file: Blob): Promise<Media> {
  const url = await new Promise<string>((resolve) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.readAsDataURL(file);
  });
  const dims = await new Promise<[number, number]>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve([img.naturalWidth, img.naturalHeight]);
    img.onerror = () => reject({ code: "invalid", message: "not a supported image" });
    img.src = url;
  });
  const m = { id: id(), owner, mime: file.type, width: dims[0], height: dims[1], bytes: file.size,
    caption: "", created_at: Date.now(), url };
  media.push(m);
  return m;
}

const db = {
  // ?fresh in the URL previews first-run setup.
  exists: !(typeof location !== "undefined" && location.search.includes("fresh")),
  unlocked: false,
  people: [] as Person[],
  groups: [] as Group[],
  members: [] as Mem[],
  relations: [] as Rel[],
  occasions: [] as Occ[],
  gifts: [] as Gift[],
  fields: [] as Field[],
};

const id = () => crypto.randomUUID();
const now = () => Date.now();
const err = (code: string, message: string) => ({ code, message });

function today(): Date {
  const d = new Date();
  return new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
}
const iso = (d: Date) => d.toISOString().slice(0, 10);
const dayDiff = (a: Date, b: Date) => Math.round((b.getTime() - a.getTime()) / 86_400_000);
const isLeap = (y: number) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;

function inYear(rule: DateRule, year: number): Date | null {
  if (rule.type === "fixed") {
    if (rule.month === 2 && rule.day === 29 && !isLeap(year)) return new Date(Date.UTC(year, 1, 28));
    return new Date(Date.UTC(year, rule.month - 1, rule.day));
  }
  const days: Date[] = [];
  for (let d = 1; d <= 31; d++) {
    const x = new Date(Date.UTC(year, rule.month - 1, d));
    if (x.getUTCMonth() !== rule.month - 1) break;
    if ((x.getUTCDay() + 6) % 7 === rule.weekday) days.push(x);
  }
  return (rule.nth > 0 ? days[rule.nth - 1] : days[days.length + rule.nth]) ?? null;
}

function nextOnOrAfter(rule: DateRule, from: Date): Date | null {
  for (let y = from.getUTCFullYear(); y < from.getUTCFullYear() + 29; y++) {
    const d = inYear(rule, y);
    if (d && d >= from) return d;
  }
  return null;
}

function ageOn(b: PartialDate, on: Date): number | null {
  if (!b.year) return null;
  const anniv = inYear({ type: "fixed", month: b.month, day: b.day }, on.getUTCFullYear())!;
  const age = on.getUTCFullYear() - b.year - (on < anniv ? 1 : 0);
  return age >= 0 ? age : null;
}

function zodiac(m: number, d: number): Zodiac {
  const starts: [number, Zodiac, Zodiac][] = [
    [20, "capricorn", "aquarius"], [19, "aquarius", "pisces"], [21, "pisces", "aries"],
    [20, "aries", "taurus"], [21, "taurus", "gemini"], [21, "gemini", "cancer"],
    [23, "cancer", "leo"], [23, "leo", "virgo"], [23, "virgo", "libra"],
    [23, "libra", "scorpio"], [22, "scorpio", "sagittarius"], [22, "sagittarius", "capricorn"],
  ];
  const [start, before, after] = starts[m - 1];
  return d >= start ? after : before;
}

function displayName(p: PersonFields, isMe: boolean) {
  const full = [p.given_name, p.family_name].map((s) => s.trim()).filter(Boolean).join(" ");
  return full || p.nicknames[0] || p.native_name || (isMe ? "Me" : "Unnamed");
}

const person = (pid: Uuid) => {
  const p = db.people.find((x) => x.id === pid);
  if (!p) throw err("not_found", "person not found");
  return p;
};
const group = (gid: Uuid) => {
  const g = db.groups.find((x) => x.id === gid);
  if (!g) throw err("not_found", "group not found");
  return g;
};

function addPerson(f: Partial<PersonFields>, isMe = false): Person {
  const p: Person = { ...emptyPerson(), ...f, id: id(), is_me: isMe, created_at: now(), updated_at: now() };
  db.people.push(p);
  return p;
}
function addGroup(f: Partial<GroupFields>): Group {
  const g: Group = { ...emptyGroup(), ...f, id: id(), created_at: now(), updated_at: now() };
  db.groups.push(g);
  return g;
}
function relate(a: Uuid, b: Uuid, kind: RelationKind, until: PartialDate | null = null) {
  db.relations.push({ id: id(), person_a: a, person_b: b, kind, label: "", since: null, until });
}

function occView(o: Occ): OccasionView {
  const next = nextOnOrAfter(o.rule, today());
  return {
    ...o,
    next_date: next ? iso(next) : null,
    days_until: next ? dayDiff(today(), next) : null,
    count: next && o.start_year ? next.getUTCFullYear() - o.start_year : null,
  };
}

function seed() {
  const t = today();
  const soon = (days: number) => {
    const d = new Date(t.getTime() + days * 86_400_000);
    return { month: d.getUTCMonth() + 1, day: d.getUTCDate() };
  };
  const me = addPerson({ given_name: "Sam", family_name: "Rivera", closeness: 100, pronouns: "they/them" }, true);
  const family = addGroup({ name: "Family", color: "#b4507d", priority: 10, closeness_default: 80,
    body: "Sunday calls with Mom. The summer reunion rotates between the three households." });
  const uni = addGroup({ name: "University friends", color: "#3f7f9c", priority: 5, closeness_default: 60 });
  const work = addGroup({ name: "Studio team", color: "#6b8f3a", closeness_default: 40 });
  const climbing = addGroup({ name: "Climbing gym", color: "#c08a2e", closeness_default: 30 });

  const mom = addPerson({ given_name: "Elena", family_name: "Rivera", nicknames: ["Mom"], closeness: 100,
    birth_date: { year: 1968, ...soon(3) }, gender: "Woman", notify_label: "Mom",
    body: "## About\nRetired chemistry teacher. Gardens obsessively; the tomatoes are a competition with [[Theo Rivera|Theo]].\n\n## Likes\n- Crime novels, especially old paperbacks\n- Earl Grey, no sugar\n\n## Allergies and diet\n> Allergic to penicillin. Avoid lilies in bouquets (pollen).\n" });
  const theo = addPerson({ given_name: "Theo", family_name: "Rivera", closeness: 80,
    birth_date: { year: 1997, month: 6, day: 14 }, pronouns: "he/him",
    body: "Younger brother. Lives two streets from [[Mom]]. Into bouldering, which is how I ended up at the gym." });
  const grandpa = addPerson({ given_name: "Arturo", family_name: "Rivera", closeness: 80,
    birth_date: { year: 1939, ...soon(9) }, death_date: { year: 2024, month: 3, day: 2 }, is_deceased: true,
    body: "Taught me chess and how to fix a bicycle chain." });
  const maya = addPerson({ given_name: "Maya", family_name: "Okafor", closeness: 80,
    birth_date: { year: null, ...soon(12) }, pronouns: "she/her",
    body: "## How we met\nShared a lab bench in second year; we failed the same titration twice.\n\n## Likes\n- Board games, the longer the better\n- Anything with cardamom\n" });
  const jun = addPerson({ given_name: "Jun", family_name: "Park", closeness: 60, birth_date: { year: 1999, month: 2, day: 29 } });
  const priya = addPerson({ given_name: "Priya", family_name: "Nair", closeness: 40, birth_date: { year: 1994, ...soon(0) } });
  const lena = addPerson({ given_name: "Lena", family_name: "Vogt", closeness: 40 });
  const omar = addPerson({ given_name: "Omar", family_name: "Haddad", closeness: 20, birth_date: { year: null, month: 9, day: 3 } });
  const kai = addPerson({ given_name: "Kai", closeness: 20, nicknames: ["Kai from the gym"] });
  const alex = addPerson({ given_name: "Alex", family_name: "Moreau", closeness: 20 });

  for (const p of [mom, theo, grandpa]) db.members.push({ person_id: p.id, group_id: family.id, role: "" });
  db.members.push({ person_id: me.id, group_id: family.id, role: "" });
  for (const p of [maya, jun]) db.members.push({ person_id: p.id, group_id: uni.id, role: "" });
  db.members.push({ person_id: priya.id, group_id: work.id, role: "Lead designer" });
  db.members.push({ person_id: lena.id, group_id: work.id, role: "" });
  db.members.push({ person_id: omar.id, group_id: work.id, role: "" });
  for (const p of [kai, theo]) db.members.push({ person_id: p.id, group_id: climbing.id, role: "" });

  relate(mom.id, me.id, "parent_of");
  relate(mom.id, theo.id, "parent_of");
  relate(grandpa.id, mom.id, "parent_of");
  relate(me.id, theo.id, "sibling");
  relate(maya.id, jun.id, "partner");
  relate(theo.id, kai.id, "friend");
  relate(me.id, alex.id, "partner", { year: 2023, month: 8, day: 1 });
  relate(priya.id, lena.id, "colleague");

  db.occasions.push({ id: id(), owner: { kind: "group", id: family.id }, kind: "holiday", title: "Summer reunion",
    rule: { type: "nth_weekday", month: 7, weekday: 5, nth: 2 }, start_year: 2012, importance: "high" });
  db.occasions.push({ id: id(), owner: { kind: "person", id: maya.id }, kind: "name_day", title: "Name day",
    rule: { type: "fixed", ...soon(5) }, start_year: null, importance: "low" });
  db.occasions.push({ id: id(), owner: { kind: "person", id: grandpa.id }, kind: "memorial", title: "Remembrance",
    rule: { type: "fixed", month: 3, day: 2 }, start_year: 2024, importance: "normal" });

  db.gifts.push({ id: id(), person_id: mom.id, text: "First edition paperback, any Christie", link: "", status: "idea", year: null, given_before: false });
  db.gifts.push({ id: id(), person_id: mom.id, text: "Heirloom tomato seeds", link: "", status: "given", year: 2025, given_before: false });
  db.fields.push({ owner: { kind: "person", id: mom.id }, key: "Hometown", value: "Valparaíso" });
  db.fields.push({ owner: { kind: "person", id: maya.id }, key: "Coffee order", value: "Cardamom latte" });
}
seed();

const ownerFields = (o: Owner) =>
  db.fields.filter((f) => f.owner.kind === o.kind && f.owner.id === o.id)
    .map((f, i) => ({ id: `${o.id}-${i}`, owner: o, key: f.key, value: f.value, position: i }));

function groupSummary(g: Group): GroupSummary {
  return { id: g.id, name: g.name, color: g.color, icon: g.icon, parent_id: g.parent_id,
    member_count: db.members.filter((m) => m.group_id === g.id).length };
}

function personPage(pid: Uuid): PersonPage {
  const p = person(pid);
  const t = today();
  const alive = !p.is_deceased;
  const b = p.birth_date;
  let next_birthday: PersonPage["next_birthday"] = null;
  if (b && alive) {
    const d = nextOnOrAfter({ type: "fixed", month: b.month, day: b.day }, t)!;
    next_birthday = { date: iso(d), days_until: dayDiff(t, d), turning: b.year ? d.getUTCFullYear() - b.year : null };
  }
  const deathDate = p.death_date?.year ? new Date(Date.UTC(p.death_date.year, p.death_date.month - 1, p.death_date.day)) : null;
  const names = [displayName(p, p.is_me), ...p.nicknames].map((n) => n.toLowerCase());
  return {
    person: p,
    avatar: avatars.get(p.id) ?? null,
    display_name: displayName(p, p.is_me),
    age: b && alive ? ageOn(b, t) : null,
    age_at_death: b && deathDate && !alive ? ageOn(b, deathDate) : null,
    zodiac: b ? zodiac(b.month, b.day) : null,
    next_birthday,
    groups: db.members.filter((m) => m.person_id === pid).map((m) => {
      const g = group(m.group_id);
      return { id: g.id, name: g.name, color: g.color, role: m.role };
    }),
    relations: db.relations.filter((r) => r.person_a === pid || r.person_b === pid).map((r) => {
      const other = r.person_a === pid ? r.person_b : r.person_a;
      const o = person(other);
      return {
        id: r.id, other: { id: other, display_name: displayName(o, o.is_me) }, kind: r.kind,
        role: r.kind === "parent_of" ? (r.person_a === pid ? "child" : "parent") : "mutual",
        label: r.label, since: r.since, until: r.until,
      };
    }),
    occasions: db.occasions.filter((o) => o.owner.kind === "person" && o.owner.id === pid).map(occView),
    gifts: db.gifts.filter((g) => g.person_id === pid),
    fields: ownerFields({ kind: "person", id: pid }),
    backlinks: db.people
      .filter((x) => x.id !== pid && /\[\[([^\]|]+)/g.test(x.body) &&
        [...x.body.matchAll(/\[\[([^\]|\n]+)/g)].some((m) => names.includes(m[1].trim().toLowerCase())))
      .map((x) => ({ id: x.id, display_name: displayName(x, x.is_me) })),
  };
}

function groupPage(gid: Uuid): GroupPage {
  const g = group(gid);
  return {
    group: g,
    avatar: avatars.get(g.id) ?? null,
    parent: g.parent_id ? groupSummary(group(g.parent_id)) : null,
    subgroups: db.groups.filter((x) => x.parent_id === gid).map(groupSummary),
    members: db.members.filter((m) => m.group_id === gid).map((m) => {
      const p = person(m.person_id);
      return { membership_id: `${m.person_id}-${gid}`, person: { id: p.id, display_name: displayName(p, p.is_me) },
        role: m.role, is_deceased: p.is_deceased };
    }),
    occasions: db.occasions.filter((o) => o.owner.kind === "group" && o.owner.id === gid).map(occView),
    fields: ownerFields({ kind: "group", id: gid }),
  };
}

function upcoming(days: number): UpcomingItem[] {
  const t = today();
  const out: UpcomingItem[] = [];
  for (const p of db.people) {
    if (!p.birth_date || p.is_deceased) continue;
    const d = nextOnOrAfter({ type: "fixed", month: p.birth_date.month, day: p.birth_date.day }, t)!;
    const n = dayDiff(t, d);
    if (n <= days) out.push({ date: iso(d), days_until: n, kind: "birthday", title: "Birthday",
      owner: { kind: "person", id: p.id }, owner_name: displayName(p, p.is_me),
      count: p.birth_date.year ? d.getUTCFullYear() - p.birth_date.year : null, importance: "normal", occasion_id: null });
  }
  for (const o of db.occasions) {
    let name: string;
    if (o.owner.kind === "person") {
      const p = person(o.owner.id);
      if (p.is_deceased && o.kind !== "memorial") continue;
      name = displayName(p, p.is_me);
    } else name = group(o.owner.id).name;
    const d = nextOnOrAfter(o.rule, t);
    if (!d) continue;
    const n = dayDiff(t, d);
    if (n <= days) out.push({ date: iso(d), days_until: n, kind: o.kind, title: o.title, owner: o.owner,
      owner_name: name, count: o.start_year ? d.getUTCFullYear() - o.start_year : null, importance: o.importance, occasion_id: o.id });
  }
  return out.sort((a, b) => a.date.localeCompare(b.date) || a.owner_name.localeCompare(b.owner_name));
}

function graph(): GraphData {
  const me = db.people.find((p) => p.is_me)!;
  const links: GraphData["links"] = [];
  const mine = new Map<Uuid, { kind: string; ended: boolean }>();
  for (const r of db.relations) {
    if (r.person_a === me.id || r.person_b === me.id) {
      mine.set(r.person_a === me.id ? r.person_b : r.person_a, { kind: r.kind, ended: !!r.until });
    } else links.push({ source: r.person_a, target: r.person_b, kind: r.kind, ended: !!r.until });
  }
  for (const p of db.people) {
    if (p.is_me) continue;
    const m = mine.get(p.id) ?? { kind: "me", ended: false };
    links.push({ source: me.id, target: p.id, ...m });
  }
  const degree = new Map<Uuid, number>();
  for (const l of links) for (const x of [l.source, l.target]) degree.set(x, (degree.get(x) ?? 0) + 1);
  const colorOf = (pid: Uuid) =>
    db.members.filter((m) => m.person_id === pid).map((m) => group(m.group_id))
      .filter((g) => g.color).sort((a, b) => b.priority - a.priority)[0]?.color ?? null;
  return {
    nodes: db.people.map((p) => ({ id: p.id, name: displayName(p, p.is_me), is_me: p.is_me,
      is_deceased: p.is_deceased, closeness: p.closeness, color: colorOf(p.id), degree: degree.get(p.id) ?? 0 })),
    links,
  };
}

// ---- Settings (a simplified copy of crates/hw-core/src/settings.rs) ----
type Merge = "last" | "all_true" | "union";
const REG: Record<string, { def: unknown; scopes: string[]; merge: Merge; order?: string[] }> = {
  "notify.locked_level": { def: "label", scopes: ["global", "group", "person"], merge: "last", order: ["full", "label", "initials", "generic", "off"] },
  "notify.birthday_importance": { def: "normal", scopes: ["global", "group", "person"], merge: "last", order: ["low", "normal", "high"] },
  "notify.muted": { def: false, scopes: ["global", "group", "person"], merge: "all_true" },
  "notify.advance_days": { def: [], scopes: ["global", "group", "person"], merge: "union" },
  "notify.advance_days_close": { def: [7], scopes: ["global"], merge: "union" },
  "notify.digest_time": { def: "09:00", scopes: ["global"], merge: "union" },
  "security.auto_lock_minutes": { def: 10, scopes: ["global"], merge: "union" },
  "dates.leap_day": { def: "feb28", scopes: ["global"], merge: "last" },
  "upcoming.window_days": { def: 60, scopes: ["global"], merge: "union" },
};
const overrides = new Map<string, Record<string, unknown>>();
const scopeKey = (s: { kind: string; id?: string }) => `${s.kind}:${s.id ?? ""}`;
let appConfig = { keep_in_tray: true, start_at_login: true };

function resolveSetting(scope: { kind: string; id?: string }, key: string) {
  const r = REG[key];
  const own = overrides.get(scopeKey(scope))?.[key];
  if (scope.kind === "person" && own !== undefined) return { value: own, source: { kind: "person" } };
  const g = overrides.get("global:")?.[key];
  const fallback = g !== undefined ? { value: g, source: { kind: "global" } } : { value: r.def, source: { kind: "default" } };
  const groups = scope.kind === "person"
    ? db.members.filter((m) => m.person_id === scope.id).map((m) => group(m.group_id))
    : scope.kind === "group" ? [group(scope.id!)] : [];
  if (!groups.some((x) => overrides.get(`group:${x.id}`)?.[key] !== undefined)) return fallback;
  const cands = groups.map((x) => {
    const v = overrides.get(`group:${x.id}`)?.[key];
    return v !== undefined ? { value: v, source: { kind: "group", id: x.id, name: x.name } } : fallback;
  });
  if (r.merge === "last") return cands.reduce((a, b) => (r.order!.indexOf(b.value as string) > r.order!.indexOf(a.value as string) ? b : a));
  if (r.merge === "all_true") {
    const all = cands.every((c) => c.value === true);
    return cands.find((c) => c.value === all) ?? fallback;
  }
  const union = [...new Set(cands.flatMap((c) => c.value as number[]))].sort((a, b) => a - b);
  return { value: union, source: cands.find((c) => c.source.kind === "group")!.source };
}

// ---------- Sync (demo) ----------

const sync = {
  joining: false,
  name: "This computer",
  code: null as string | null,
  codeUntil: 0,
  peers: [
    { device_id: "a".repeat(32), name: "Pixel phone", last_sync: Date.now() - 26 * 60_000, pending: 3 },
  ] as { device_id: string; name: string; last_sync: number | null; pending: number }[],
};

function syncStatus() {
  if (sync.code && Date.now() > sync.codeUntil) sync.code = null;
  return {
    device_id: "c".repeat(32),
    device_name: sync.name,
    listening: true,
    port: 47381,
    addresses: ["192.168.1.20"],
    peers: sync.peers.map((p) => ({ ...p, nearby: true, syncing: false, last: null })),
    pairing_code: sync.code,
    pairing_seconds_left: sync.code ? Math.round((sync.codeUntil - Date.now()) / 1000) : null,
    joinable: sync.joining ? [{ device_id: "b".repeat(32), address: "192.168.1.31:47381" }] : [],
  };
}

function needUnlocked() {
  if (!db.unlocked) throw err("locked", "the vault is locked");
}

export async function mockCall(cmd: string, a: Record<string, any>): Promise<unknown> {
  await new Promise((r) => setTimeout(r, 30));
  if (cmd === "platform") return "desktop";
  if (cmd === "vault_status") return { exists: db.exists, unlocked: db.unlocked, joining: db.unlocked && sync.joining };
  if (cmd === "vault_create_joining") {
    if (String(a.passphrase).length < 8) throw err("weak_passphrase", "passphrase must be at least 8 characters");
    db.exists = db.unlocked = true;
    sync.joining = true;
    return "DEMO-0000-1111-2222-3333-4444-5555-6666";
  }
  if (cmd === "vault_create") {
    if (String(a.passphrase).length < 8) throw err("weak_passphrase", "passphrase must be at least 8 characters");
    db.exists = db.unlocked = true;
    return "DEMO-0000-1111-2222-3333-4444-5555-6666";
  }
  if (cmd === "vault_unlock" || cmd === "vault_recover") {
    db.unlocked = true;
    return;
  }
  if (cmd === "vault_lock") {
    db.unlocked = false;
    return;
  }
  needUnlocked();
  switch (cmd) {
    case "vault_change_passphrase": return;
    case "vault_touch": return;
    case "me": return db.people.find((p) => p.is_me);
    case "people_list":
      return db.people.map((p): PersonSummary => ({
        id: p.id, is_me: p.is_me, display_name: displayName(p, p.is_me), nicknames: p.nicknames, closeness: p.closeness,
        birth_date: p.birth_date, is_deceased: p.is_deceased,
        group_ids: db.members.filter((m) => m.person_id === p.id).map((m) => m.group_id),
      })).sort((x, y) => Number(y.is_me) - Number(x.is_me) || x.display_name.localeCompare(y.display_name));
    case "person_page": return personPage(a.id);
    case "person_create": {
      const f = a.fields as PersonFields;
      if (!f.given_name && !f.family_name && !f.nicknames.length && !f.native_name)
        throw err("invalid", "a person needs a name or a nickname");
      return addPerson({ ...f, is_deceased: f.is_deceased || !!f.death_date });
    }
    case "person_update": {
      const p = person(a.id);
      Object.assign(p, a.fields, { updated_at: now(), is_deceased: (a.fields.is_deceased || !!a.fields.death_date) && !p.is_me });
      return p;
    }
    case "person_delete":
      db.people = db.people.filter((p) => p.id !== a.id);
      db.members = db.members.filter((m) => m.person_id !== a.id);
      db.relations = db.relations.filter((r) => r.person_a !== a.id && r.person_b !== a.id);
      db.occasions = db.occasions.filter((o) => o.owner.id !== a.id);
      return;
    case "groups_list": return db.groups.map(groupSummary).sort((x, y) => x.name.localeCompare(y.name));
    case "group_page": return groupPage(a.id);
    case "group_create":
      if (!a.fields.name?.trim()) throw err("invalid", "a group needs a name");
      return addGroup(a.fields);
    case "group_update": return Object.assign(group(a.id), a.fields, { updated_at: now() });
    case "group_delete":
      db.groups = db.groups.filter((g) => g.id !== a.id);
      db.members = db.members.filter((m) => m.group_id !== a.id);
      return;
    case "membership_set": {
      const m = db.members.find((x) => x.person_id === a.personId && x.group_id === a.groupId);
      if (m) m.role = a.role;
      else db.members.push({ person_id: a.personId, group_id: a.groupId, role: a.role });
      return;
    }
    case "membership_remove":
      db.members = db.members.filter((x) => !(x.person_id === a.personId && x.group_id === a.groupId));
      return;
    case "relation_add":
      if (a.input.person_a === a.input.person_b) throw err("invalid", "a relation needs two different people");
      db.relations.push({ ...a.input, id: id() });
      return;
    case "relation_delete": db.relations = db.relations.filter((r) => r.id !== a.id); return;
    case "occasion_add":
      if (!a.input.title?.trim()) throw err("invalid", "an occasion needs a title");
      db.occasions.push({ ...a.input, id: id() });
      return;
    case "occasion_update": Object.assign(db.occasions.find((o) => o.id === a.id)!, a.input); return;
    case "occasion_delete": db.occasions = db.occasions.filter((o) => o.id !== a.id); return;
    case "gift_add": {
      const g: Gift = { ...(a.input as GiftInput), id: id(), given_before: false };
      db.gifts.unshift(g);
      return g;
    }
    case "gift_update": return Object.assign(db.gifts.find((g) => g.id === a.id)!, a.input);
    case "gift_delete": db.gifts = db.gifts.filter((g) => g.id !== a.id); return;
    case "fields_set":
      db.fields = db.fields.filter((f) => !(f.owner.kind === a.owner.kind && f.owner.id === a.owner.id));
      for (const [key, value] of a.fields as [string, string][]) if (key.trim()) db.fields.push({ owner: a.owner, key, value });
      return;
    case "media_list":
      return media.filter((m) => m.owner.kind === a.owner.kind && m.owner.id === a.owner.id);
    case "media_caption": return Object.assign(media.find((m) => m.id === a.id)!, { caption: a.caption });
    case "media_delete": {
      const i = media.findIndex((m) => m.id === a.id);
      if (i >= 0) media.splice(i, 1);
      for (const [k, v] of avatars) if (v === a.id) avatars.set(k, null);
      return;
    }
    case "avatar_set": avatars.set(a.owner.id, a.media); return;
    case "upcoming": return upcoming(a.days ?? (resolveSetting({ kind: "global" }, "upcoming.window_days").value as number));
    case "settings_get":
      return Object.keys(REG).filter((k) => REG[k].scopes.includes(a.scope.kind)).map((key) => ({
        key,
        own: overrides.get(scopeKey(a.scope))?.[key] ?? null,
        effective: resolveSetting(a.scope, key),
        inherited: (() => {
          const m = overrides.get(scopeKey(a.scope));
          const saved = m?.[key];
          if (m) delete m[key];
          const r = resolveSetting(a.scope, key);
          if (m && saved !== undefined) m[key] = saved;
          return r;
        })(),
      }));
    case "setting_set": {
      const m = overrides.get(scopeKey(a.scope)) ?? {};
      if (a.value === null) delete m[a.key];
      else m[a.key] = a.value;
      overrides.set(scopeKey(a.scope), m);
      return;
    }
    case "app_config_get": return appConfig;
    case "platform": return "desktop";
    case "app_config_set": appConfig = a.config; return;
    case "vault_new_recovery_code": return "DEMO-7777-8888-9999-AAAA-BBBB-CCCC-DDDD";
    case "graph": return graph();
    case "vault_start_own": sync.joining = false; return;
    case "sync_status": return syncStatus();
    case "sync_device_name": sync.name = a.name; return;
    case "sync_pair_open":
      sync.code = "4821 7730";
      sync.codeUntil = Date.now() + 5 * 60_000;
      return sync.code;
    case "sync_pair_close": sync.code = null; return;
    case "sync_pair_join": {
      await new Promise((r) => setTimeout(r, 900));
      if (a.code.replace(/\D/g, "") !== "48217730") throw err("wrong_code", "the pairing code didn't match");
      sync.joining = false;
      sync.peers.push({ device_id: "b".repeat(32), name: "Laptop", last_sync: Date.now(), pending: 0 });
      return { peer: "b".repeat(32), peer_name: "Laptop", sent: 0, received: 42, photos_sent: 0, photos_received: 3 };
    }
    case "sync_now": {
      await new Promise((r) => setTimeout(r, 700));
      const p = sync.peers.find((x) => x.device_id === a.deviceId)!;
      p.last_sync = Date.now();
      p.pending = 0;
      return { peer: p.device_id, peer_name: p.name, sent: 2, received: 1, photos_sent: 0, photos_received: 0 };
    }
    case "sync_forget": sync.peers = sync.peers.filter((p) => p.device_id !== a.deviceId); return;
  }
  throw err("unknown_command", cmd);
}
