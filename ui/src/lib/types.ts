// Mirrors the serde shapes in crates/hw-core/src/model.rs.

export type Uuid = string;
/** ISO date, e.g. "2026-11-30". */
export type IsoDate = string;

export interface PartialDate {
  year: number | null;
  month: number;
  day: number;
}

export interface PersonFields {
  given_name: string;
  middle_name: string;
  family_name: string;
  native_name: string;
  nicknames: string[];
  notify_label: string;
  gender: string;
  pronouns: string;
  birth_date: PartialDate | null;
  death_date: PartialDate | null;
  is_deceased: boolean;
  closeness: number;
  body: string;
}

export interface Person extends PersonFields {
  id: Uuid;
  is_me: boolean;
  created_at: number;
  updated_at: number;
}

export interface PersonSummary {
  id: Uuid;
  is_me: boolean;
  display_name: string;
  nicknames: string[];
  closeness: number;
  birth_date: PartialDate | null;
  is_deceased: boolean;
  group_ids: Uuid[];
}

export interface GroupFields {
  name: string;
  color: string;
  icon: string;
  parent_id: Uuid | null;
  closeness_default: number;
  priority: number;
  body: string;
}

export interface Group extends GroupFields {
  id: Uuid;
  created_at: number;
  updated_at: number;
}

export interface GroupSummary {
  id: Uuid;
  name: string;
  color: string;
  icon: string;
  parent_id: Uuid | null;
  member_count: number;
}

export type RelationKind =
  | "parent_of"
  | "sibling"
  | "partner"
  | "spouse"
  | "friend"
  | "colleague"
  | "classmate"
  | "other";

export interface RelationInput {
  person_a: Uuid;
  person_b: Uuid;
  kind: RelationKind;
  label: string;
  since: PartialDate | null;
  until: PartialDate | null;
}

export type Owner = { kind: "person"; id: Uuid } | { kind: "group"; id: Uuid };

export type OccasionKind = "anniversary" | "name_day" | "holiday" | "memorial" | "custom";
export type Importance = "high" | "normal" | "low";

export type DateRule =
  | { type: "fixed"; month: number; day: number }
  | { type: "nth_weekday"; month: number; weekday: number; nth: number };

export interface OccasionInput {
  owner: Owner;
  kind: OccasionKind;
  title: string;
  rule: DateRule;
  start_year: number | null;
  importance: Importance;
}

export interface OccasionView extends OccasionInput {
  id: Uuid;
  next_date: IsoDate | null;
  days_until: number | null;
  count: number | null;
}

export type GiftStatus = "idea" | "bought" | "given";

export interface GiftInput {
  person_id: Uuid;
  text: string;
  link: string;
  status: GiftStatus;
  year: number | null;
}

export interface Gift extends GiftInput {
  id: Uuid;
  given_before: boolean;
}

export interface InfoboxField {
  id: Uuid;
  owner: Owner;
  key: string;
  value: string;
  position: number;
}

export interface PersonRef {
  id: Uuid;
  display_name: string;
}

export interface GroupRef {
  id: Uuid;
  name: string;
  color: string;
  role: string;
}

export interface RelationView {
  id: Uuid;
  other: PersonRef;
  kind: RelationKind;
  role: "parent" | "child" | "mutual";
  label: string;
  since: PartialDate | null;
  until: PartialDate | null;
}

export type Zodiac =
  | "aries" | "taurus" | "gemini" | "cancer" | "leo" | "virgo"
  | "libra" | "scorpio" | "sagittarius" | "capricorn" | "aquarius" | "pisces";

export interface PersonPage {
  person: Person;
  /** Photo used as their portrait. */
  avatar: Uuid | null;
  display_name: string;
  age: number | null;
  age_at_death: number | null;
  zodiac: Zodiac | null;
  next_birthday: { date: IsoDate; days_until: number; turning: number | null } | null;
  groups: GroupRef[];
  relations: RelationView[];
  occasions: OccasionView[];
  gifts: Gift[];
  fields: InfoboxField[];
  backlinks: PersonRef[];
}

export interface MemberView {
  membership_id: Uuid;
  person: PersonRef;
  role: string;
  is_deceased: boolean;
}

export interface GroupPage {
  group: Group;
  avatar: Uuid | null;
  parent: GroupSummary | null;
  subgroups: GroupSummary[];
  members: MemberView[];
  occasions: OccasionView[];
  fields: InfoboxField[];
}

export type UpcomingKind = "birthday" | OccasionKind;

export interface UpcomingItem {
  date: IsoDate;
  days_until: number;
  kind: UpcomingKind;
  title: string;
  owner: Owner;
  owner_name: string;
  count: number | null;
  importance: Importance;
  occasion_id: Uuid | null;
}

export interface GraphNode {
  id: Uuid;
  name: string;
  is_me: boolean;
  is_deceased: boolean;
  closeness: number;
  color: string | null;
  degree: number;
}

export interface GraphLink {
  source: Uuid;
  target: Uuid;
  kind: string;
  ended: boolean;
}

export interface GraphData {
  nodes: GraphNode[];
  links: GraphLink[];
}

export interface VaultStatus {
  exists: boolean;
  unlocked: boolean;
  /** A new vault still waiting to receive a wiki from another device. */
  joining: boolean;
}

export interface SyncReport {
  peer: string;
  peer_name: string;
  sent: number;
  received: number;
  photos_sent: number;
  photos_received: number;
}

export interface SyncOutcome {
  at: number;
  ok: boolean;
  error: string | null;
  error_code: string | null;
  report: SyncReport | null;
}

export interface PeerView {
  device_id: string;
  name: string;
  last_sync: number | null;
  nearby: boolean;
  syncing: boolean;
  /** Changed fields not yet sent to this device. */
  pending: number;
  last: SyncOutcome | null;
}

export interface SyncStatus {
  device_id: string;
  device_name: string;
  listening: boolean;
  port: number | null;
  addresses: string[];
  peers: PeerView[];
  pairing_code: string | null;
  pairing_seconds_left: number | null;
  joinable: { device_id: string; address: string }[];
}

export interface ApiError {
  code: string;
  message: string;
}

export function emptyPerson(): PersonFields {
  return {
    given_name: "", middle_name: "", family_name: "", native_name: "", nicknames: [],
    notify_label: "", gender: "", pronouns: "", birth_date: null, death_date: null,
    is_deceased: false, closeness: 20, body: "",
  };
}

export function emptyGroup(): GroupFields {
  return { name: "", color: "", icon: "", parent_id: null, closeness_default: 20, priority: 0, body: "" };
}

export type Scope = { kind: "global" } | { kind: "group"; id: Uuid } | { kind: "person"; id: Uuid };

export type Source =
  | { kind: "default" }
  | { kind: "global" }
  | { kind: "group"; id: Uuid; name: string }
  | { kind: "person" };

export type SettingValue = string | number | boolean | number[];

export interface ScopeSetting {
  key: string;
  own: SettingValue | null;
  effective: { value: SettingValue; source: Source };
  /** What applies if `own` is cleared. */
  inherited: { value: SettingValue; source: Source };
}

export interface AppConfig {
  keep_in_tray: boolean;
  start_at_login: boolean;
}

export const LOCKED_LEVELS = ["full", "label", "initials", "generic", "off"] as const;
export type LockedLevel = (typeof LOCKED_LEVELS)[number];

export interface Media {
  id: Uuid;
  owner: Owner;
  mime: string;
  width: number;
  height: number;
  bytes: number;
  caption: string;
  created_at: number;
}
