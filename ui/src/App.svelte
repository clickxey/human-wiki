<script lang="ts">
  import { onMount } from "svelte";
  import { api, onBackendEvent } from "./lib/api";
  import { t } from "./lib/i18n";
  import { router } from "./lib/router.svelte";
  import { clearDirectory, refreshDirectory } from "./lib/state.svelte";
  import LockScreen from "./components/LockScreen.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import Home from "./components/Home.svelte";
  import PersonView from "./components/PersonView.svelte";
  import PersonEdit from "./components/PersonEdit.svelte";
  import GroupView from "./components/GroupView.svelte";
  import GroupEdit from "./components/GroupEdit.svelte";
  import Graph from "./components/Graph.svelte";
  import Settings from "./components/Settings.svelte";
  import JoinScreen from "./components/JoinScreen.svelte";

  let status = $state<"loading" | "locked" | "joining" | "unlocked">("loading");
  /** Bumped when another device's changes arrive, so the open page reloads. */
  let dataVersion = $state(0);
  let vaultExists = $state(true);
  let menuOpen = $state(false);

  async function loadStatus() {
    const s = await api.vaultStatus();
    vaultExists = s.exists;
    status = !s.unlocked ? "locked" : s.joining ? "joining" : "unlocked";
    if (status === "unlocked") await refreshDirectory();
  }

  async function onUnlocked() {
    await loadStatus();
  }

  async function lock() {
    await api.vaultLock();
    clearDirectory();
    status = "locked";
    vaultExists = true;
  }

  // Report activity at most once a minute so the backend can auto-lock when idle.
  let lastTouch = 0;
  function activity() {
    if (status !== "unlocked") return;
    const now = Date.now();
    if (now - lastTouch > 60_000) {
      lastTouch = now;
      api.vaultTouch().catch(() => {});
    }
  }

  onMount(() => {
    loadStatus();
    const offs = [
      onBackendEvent("vault-locked", () => {
        clearDirectory();
        status = "locked";
      }),
      onBackendEvent("sync-changed", async () => {
        if (status !== "unlocked") return;
        await refreshDirectory();
        // Reload what's on screen, except a form being edited: that would lose typing.
        if (!router.route.name.endsWith("-edit") && !router.route.name.endsWith("-new")) dataVersion++;
      }),
    ];
    return () => offs.forEach((off) => off());
  });

  $effect(() => {
    // Close the mobile menu whenever the page changes.
    router.route;
    menuOpen = false;
  });
</script>

<svelte:window onkeydown={activity} onpointerdown={activity} />

{#if status === "loading"}
  <div class="splash" aria-busy="true"></div>
{:else if status === "locked"}
  <LockScreen exists={vaultExists} {onUnlocked} />
{:else if status === "joining"}
  <JoinScreen onJoined={onUnlocked} onLock={lock} />
{:else}
  <div class="shell" class:menu-open={menuOpen}>
    <header class="topbar">
      <button class="btn quiet" onclick={() => (menuOpen = !menuOpen)} aria-expanded={menuOpen}>
        {menuOpen ? t("nav.close_menu") : t("nav.menu")}
      </button>
      <span class="topbar-title">Human Wiki</span>
    </header>
    <Sidebar onLock={lock} />
    <main class="content">
      {#key `${JSON.stringify(router.route)}#${dataVersion}`}
        {#if router.route.name === "home"}
          <Home />
        {:else if router.route.name === "graph"}
          <Graph />
        {:else if router.route.name === "person"}
          <PersonView id={router.route.id} />
        {:else if router.route.name === "person-edit"}
          <PersonEdit id={router.route.id} />
        {:else if router.route.name === "person-new"}
          <PersonEdit />
        {:else if router.route.name === "group"}
          <GroupView id={router.route.id} />
        {:else if router.route.name === "group-edit"}
          <GroupEdit id={router.route.id} />
        {:else if router.route.name === "group-new"}
          <GroupEdit />
        {:else if router.route.name === "settings"}
          <Settings />
        {/if}
      {/key}
    </main>
  </div>
{/if}

<style>
  .splash {
    height: 100%;
  }
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar) 1fr;
    height: 100%;
  }
  .topbar {
    display: none;
  }
  .content {
    overflow-y: auto;
    min-width: 0;
  }
  @media (max-width: 760px) {
    .shell {
      grid-template-columns: 1fr;
      grid-template-rows: auto 1fr;
    }
    .topbar {
      display: flex;
      align-items: center;
      gap: 8px;
      padding: 8px 12px;
      padding-top: max(8px, env(safe-area-inset-top));
      border-bottom: 1px solid var(--line);
      background: var(--surface);
    }
    .topbar-title {
      font-family: var(--serif);
      font-weight: 600;
    }
    .shell > :global(.sidebar) {
      display: none;
    }
    .shell.menu-open > :global(.sidebar) {
      display: flex;
      position: fixed;
      inset: 49px 0 0 0;
      z-index: 10;
    }
  }
</style>
