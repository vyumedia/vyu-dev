<script lang="ts">
  import { onMount } from "svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { invokeDefaultAppStatus, type DefaultAppGroup } from "./api";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import { slide } from "svelte/transition";
  const t = locale.t;
  const labels: Record<string, string> = {
    "Vyu.Image": "dialogs.about.formats.images",
    "Vyu.Video": "dialogs.about.formats.videos",
    "Vyu.Audio": "dialogs.about.formats.audio",
    "Vyu.Document": "dialogs.dialog.properties.typeDocument",
    "Vyu.Comic": "dialogs.dialog.properties.typeComic",
  };
  let groups = $state<DefaultAppGroup[]>([]);
  let busy = $state(false);
  let failed = $state(false);
  async function refresh() {
    if (busy) return;
    busy = true;
    failed = false;
    try {
      groups = await invokeDefaultAppStatus();
    } catch (e) {
      failed = true;
      console.error("Failed to read Windows defaults", e);
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void refresh();
    // Only query the shell while this panel is expanded.
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  });
</script>

<div
  class="status"
  transition:slide={{ duration: appearance.reducedMotion ? 0 : 160 }}
>
  <div class="top">
    <span aria-live="polite"
      >{failed
        ? t("settings.debug.status.unavailable")
        : busy
          ? t("common.loading")
          : t("settings.system.defaultMediaApp.assigned")}</span
    >
    <button class="settings-action-btn" disabled={busy} onclick={refresh}
      >{t("settings.debug.button.refresh")}</button
    >
  </div>
  {#if !failed}
    {#each groups as group (group.name)}
      <details>
        <summary
          >{t(labels[group.name] ?? "dialogs.about.formats.other")}<span
            >{group.assigned.length} / {group.extensions.length}</span
          ></summary
        >
        <div class="types">
          {#each group.extensions as ext}
            {@const assigned = group.assigned.includes(ext)}
            <span class:assigned>{assigned ? "✓ " : ""}.{ext}</span>
          {/each}
        </div>
      </details>
    {/each}
  {/if}
</div>

<style>
  .status {
    padding: 0 16px 12px;
    font: 500 12px var(--font-family);
    color: var(--text-secondary);
  }
  .top {
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
    padding: 6px 0 10px;
    color: var(--text-mid);
  }
  summary {
    cursor: pointer;
    padding: 8px 0;
    border-top: 1px solid var(--border-subtle);
  }
  summary span {
    float: right;
    font: 12px var(--font-mono);
    color: var(--text-secondary);
  }
  .types {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 3px 0 12px;
  }
  .types span {
    font: 11px var(--font-mono);
    padding: 4px 7px;
    border-radius: 6px;
    background: var(--bg-elevated);
  }
  .types .assigned {
    color: var(--green);
    background: var(--green-bg);
  }
</style>
