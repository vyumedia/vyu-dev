<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { guides, topicIds, topics } from "./guides.svelte";
  const t = locale.t;
</script>

<div class="lock">
  <svg
    width="15"
    height="15"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    ><rect x="5" y="11" width="14" height="10" rx="2" /><path
      d="M8 11V7a4 4 0 0 1 8 0v4"
    /></svg
  >
  <span class="copy">
    <strong>{t("changelog.nebula.title")}</strong>
    <small>{t("guides.locked")}</small>
  </span>
  <span class="count">
    <span class="marks" aria-hidden="true">
      {#each topicIds as id (id)}
        <i class:done={guides.done(id)} style:--c="var(--{topics[id].accent})"
        ></i>
      {/each}
    </span>
    {guides.completed} / {topicIds.length}
  </span>
</div>

<style>
  .lock {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    overflow: hidden;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    color: #aeb6cf;
    background: #070a14;
    isolation: isolate;
  }
  /* The theme itself, faded until it is earned. */
  .lock::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    opacity: 0.34;
    filter: saturate(0.55);
    background: url(/nebula/headers/settings-appearance.webp) center / cover;
  }
  .lock > svg {
    flex: none;
  }
  .copy {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  strong {
    color: #e6eaf6;
    font: 600 12.5px var(--font-display);
  }
  small {
    font: 500 11.5px/1.35 var(--font-family);
  }
  .count {
    display: grid;
    justify-items: end;
    gap: 7px;
    font: 11px var(--font-mono);
  }
  .marks {
    display: flex;
    gap: 6px;
    padding-right: 2px;
  }
  i {
    width: 6px;
    height: 6px;
    border-radius: 1px;
    rotate: 45deg;
    background: #ffffff2e;
  }
  i.done {
    background: var(--c);
    box-shadow: 0 0 6px var(--c);
  }
</style>
