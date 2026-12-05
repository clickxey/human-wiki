// Typed wrappers around the Tauri commands in src-tauri/src/lib.rs.
// Outside Tauri (plain `npm run dev` in a browser) calls go to an in-memory
// demo backend instead, so the UI can be previewed without building Rust.

import type {
  ApiError, AppConfig, GiftInput, Media, Gift, GraphData, Group, GroupFields, GroupPage, GroupSummary,
  OccasionInput, Owner, Person, PersonFields, PersonPage, PersonSummary, RelationInput,
  Scope, ScopeSetting, SettingValue, SyncReport, SyncStatus, UpcomingItem, Uuid, VaultStatus,
} from "./types";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      return await invoke<T>(cmd, args);
    } catch (e) {
      throw normalizeError(e);
    }
  }
  const { mockCall } = await import("./mock");
  try {
    return (await mockCall(cmd, args)) as T;
  } catch (e) {
    throw normalizeError(e);
  }
}

function normalizeError(e: unknown): ApiError {
  if (e && typeof e === "object" && "code" in e && "message" in e) return e as ApiError;
  return { code: "unknown", message: String(e) };
}

/** Where an <img> can load a photo. In Tauri a custom scheme decrypts it in memory. */
let mediaBase: string | null = null;
export async function mediaUrl(id: Uuid, thumb = false): Promise<string> {
  if (!isTauri) {
    const { mockMediaUrl } = await import("./mock");
    return mockMediaUrl(id);
  }
  if (mediaBase === null) {
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    // e.g. "hwmedia://localhost/" on macOS/Linux, "http://hwmedia.localhost/" on Windows/Android.
    mediaBase = convertFileSrc("", "hwmedia");
  }
  return `${mediaBase}${id}${thumb ? "?thumb" : ""}`;
}

/** Sends the file's bytes as the raw request body: much faster than JSON for photos. */
async function uploadMedia(owner: Owner, file: Blob): Promise<Media> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (!isTauri) {
    const { mockAddMedia } = await import("./mock");
    return mockAddMedia(owner, file);
  }
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<Media>("media_add", bytes, {
      headers: { "x-owner-kind": owner.kind, "x-owner-id": owner.id },
    });
  } catch (e) {
    throw normalizeError(e);
  }
}

export const api = {
  vaultStatus: () => call<VaultStatus>("vault_status"),
  vaultCreate: (passphrase: string) => call<string>("vault_create", { passphrase }),
  /** An empty vault that will receive its wiki from a paired device. */
  vaultCreateJoining: (passphrase: string) => call<string>("vault_create_joining", { passphrase }),
  /** Gives up on joining and starts a wiki here. */
  vaultStartOwn: () => call<void>("vault_start_own"),
  vaultUnlock: (passphrase: string) => call<void>("vault_unlock", { passphrase }),
  vaultRecover: (code: string, passphrase: string) => call<void>("vault_recover", { code, passphrase }),
  vaultLock: () => call<void>("vault_lock"),
  /** Tells the backend the user is active, which postpones auto-lock. */
  vaultTouch: () => call<void>("vault_touch"),
  vaultChangePassphrase: (old: string, next: string) =>
    call<void>("vault_change_passphrase", { old, new: next }),
  vaultNewRecoveryCode: (passphrase: string) => call<string>("vault_new_recovery_code", { passphrase }),

  settingsGet: (scope: Scope) => call<ScopeSetting[]>("settings_get", { scope }),
  /** `null` clears the value at this scope so it is inherited again. */
  settingSet: (scope: Scope, key: string, value: SettingValue | null) =>
    call<void>("setting_set", { scope, key, value }),
  platform: () => call<"desktop" | "mobile">("platform"),
  appConfigGet: () => call<AppConfig>("app_config_get"),
  appConfigSet: (config: AppConfig) => call<void>("app_config_set", { config }),

  me: () => call<Person>("me"),
  peopleList: () => call<PersonSummary[]>("people_list"),
  personPage: (id: Uuid) => call<PersonPage>("person_page", { id }),
  personCreate: (fields: PersonFields) => call<Person>("person_create", { fields }),
  personUpdate: (id: Uuid, fields: PersonFields) => call<Person>("person_update", { id, fields }),
  personDelete: (id: Uuid) => call<void>("person_delete", { id }),

  groupsList: () => call<GroupSummary[]>("groups_list"),
  groupPage: (id: Uuid) => call<GroupPage>("group_page", { id }),
  groupCreate: (fields: GroupFields) => call<Group>("group_create", { fields }),
  groupUpdate: (id: Uuid, fields: GroupFields) => call<Group>("group_update", { id, fields }),
  groupDelete: (id: Uuid) => call<void>("group_delete", { id }),

  membershipSet: (personId: Uuid, groupId: Uuid, role: string) =>
    call<void>("membership_set", { personId, groupId, role }),
  membershipRemove: (personId: Uuid, groupId: Uuid) =>
    call<void>("membership_remove", { personId, groupId }),

  relationAdd: (input: RelationInput) => call<void>("relation_add", { input }),
  relationDelete: (id: Uuid) => call<void>("relation_delete", { id }),

  occasionAdd: (input: OccasionInput) => call<void>("occasion_add", { input }),
  occasionUpdate: (id: Uuid, input: OccasionInput) => call<void>("occasion_update", { id, input }),
  occasionDelete: (id: Uuid) => call<void>("occasion_delete", { id }),

  giftAdd: (input: GiftInput) => call<Gift>("gift_add", { input }),
  giftUpdate: (id: Uuid, input: GiftInput) => call<Gift>("gift_update", { id, input }),
  giftDelete: (id: Uuid) => call<void>("gift_delete", { id }),

  fieldsSet: (owner: Owner, fields: [string, string][]) => call<void>("fields_set", { owner, fields }),

  /** Without `days`, uses the "upcoming window" setting. */
  mediaAdd: uploadMedia,
  mediaList: (owner: Owner) => call<Media[]>("media_list", { owner }),
  mediaCaption: (id: Uuid, caption: string) => call<Media>("media_caption", { id, caption }),
  mediaDelete: (id: Uuid) => call<void>("media_delete", { id }),
  avatarSet: (owner: Owner, media: Uuid | null) => call<void>("avatar_set", { owner, media }),

  syncStatus: () => call<SyncStatus>("sync_status"),
  syncDeviceName: (name: string) => call<void>("sync_device_name", { name }),
  syncPairOpen: () => call<string>("sync_pair_open"),
  syncPairClose: () => call<void>("sync_pair_close"),
  /** `target`: a nearby device's id, or an address typed by the user. */
  syncPairJoin: (target: string, code: string) => call<SyncReport>("sync_pair_join", { target, code }),
  syncNow: (deviceId: string) => call<SyncReport>("sync_now", { deviceId }),
  syncForget: (deviceId: string) => call<void>("sync_forget", { deviceId }),

  upcoming: (days?: number) => call<UpcomingItem[]>("upcoming", { days: days ?? null }),
  graph: () => call<GraphData>("graph"),
};

/** Listens to a backend event (Tauri only; a no-op in the browser preview). */
export function onBackendEvent(name: string, handler: (payload: unknown) => void): () => void {
  if (!isTauri) {
    const listener = (e: Event) => handler((e as CustomEvent).detail);
    window.addEventListener(`hw:${name}`, listener);
    return () => window.removeEventListener(`hw:${name}`, listener);
  }
  let stop: (() => void) | undefined;
  let cancelled = false;
  import("@tauri-apps/api/event").then(({ listen }) =>
    listen(name, (e) => handler(e.payload)).then((u) => {
      if (cancelled) u();
      else stop = u;
    }),
  );
  return () => {
    cancelled = true;
    stop?.();
  };
}
