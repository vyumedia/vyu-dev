<script lang="ts">
  import type { Snippet } from "svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { settingsSearchState } from "$lib/features/settings/settingsSearchState.svelte";

  // Expandable end of a settings section. The rows stay mounted while closed
  // because settings search indexes the DOM; searching opens it.
  let { children }: { children: Snippet } = $props();

  const t = locale.t;
  const bodyId = $props.id();
  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);
  const shown = $derived(open || settingsSearchState.active);

  function revealOpened(event: TransitionEvent) {
    if (event.propertyName !== "grid-template-rows" || !open) return;
    if (event.target !== event.currentTarget) return;
    root?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }
</script>

<div class="settings-advanced" class:open={shown} bind:this={root}>
  <button
    class="settings-advanced-toggle"
    type="button"
    aria-expanded={shown}
    aria-controls={bodyId}
    onclick={() => (open = !open)}
  >
    <span class="settings-advanced-label"
      >{shown
        ? t("settings.dialog.advanced.hide")
        : t("settings.dialog.advanced.show")}</span
    >
    <svg
      width="12"
      height="12"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2.5"
      stroke-linecap="round"
      stroke-linejoin="round"><path d="M6 9l6 6 6-6" /></svg
    >
  </button>
  <div
    id={bodyId}
    class="settings-advanced-body"
    inert={!shown}
    ontransitionend={revealOpened}
  >
    <div class="settings-advanced-inner">
      {@render children()}
    </div>
  </div>
</div>
