<script lang="ts">
  import HelpIcon from "$lib/features/dialogs/HelpIcon.svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { guides } from "./guides.svelte";
  import { LATEST } from "./releases";
  let { openChangelog }: { openChangelog: () => void } = $props();
  const t = locale.t;
  const items = LATEST.groups
    .flatMap((group) => group.items)
    .filter((item) => item.highlight);
</script>

<ul>
  {#each items as item, i (item.title)}
    <li style:--i={i}>
      <span class="icon"><HelpIcon name={item.icon} /></span>
      <div>
        <strong>{t(item.title)}</strong>
        <p>{t(item.body)}</p>
      </div>
    </li>
  {/each}
</ul>
<footer>
  <button
    class="settings-action-btn"
    onclick={() => {
      guides.finish();
      openChangelog();
    }}>{t("changelog.see")}</button
  >
  <!-- svelte-ignore a11y_autofocus -->
  <button
    class="settings-action-btn green"
    autofocus
    onclick={() => guides.finish()}>{t("guides.done")}</button
  >
</footer>

<style>
  ul {
    margin: 0;
    padding: 0 14px;
    list-style: none;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--text-primary) 3%, transparent);
    box-shadow: var(--card-shadow);
  }
  li {
    display: flex;
    align-items: center;
    gap: 13px;
    padding: 11px 0;
    animation: rise 0.3s var(--ease-out) calc(120ms + var(--i) * 60ms) both;
  }
  li + li {
    border-top: 1px solid var(--surface-border);
  }
  .icon {
    display: grid;
    flex: none;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-md);
    background: var(--green-bg-faint);
    color: var(--green);
  }
  .icon :global(svg) {
    width: 16px;
    height: 16px;
    color: inherit;
  }
  strong {
    font: 650 13px var(--font-display);
  }
  p {
    margin: 2px 0 0;
    color: var(--text-mid);
    font: 450 12px/1.45 var(--font-family);
  }
  footer {
    display: flex;
    justify-content: space-between;
    gap: 14px;
    margin-top: 14px;
  }
  footer button {
    padding: 8px 16px;
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
  :global([data-reduce-motion="true"]) li {
    animation: none;
  }
</style>
