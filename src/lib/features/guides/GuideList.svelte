<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import HelpIcon from "$lib/features/dialogs/HelpIcon.svelte";
  import NebulaLock from "./NebulaLock.svelte";
  import GuideToggle from "./GuideToggle.svelte";
  import { guides, topicIds, topics } from "./guides.svelte";
  const t = locale.t;
</script>

<div class="help-entries">
  {#each topicIds as id (id)}
    {@const topic = topics[id]}
    {@const seen = guides.done(id)}
    <div class="help-entry tour">
      <div class="text">
        <div class="help-entry-head">
          <HelpIcon name={topic.icon} />
          <span class="help-entry-title" id="tour-{id}">{t(topic.label)}</span>
          {#if seen}
            <svg
              class="seen"
              width="11"
              height="11"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="3"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"><path d="M20 6L9 17l-5-5" /></svg
            >
          {/if}
        </div>
        <p class="help-entry-body">{t(topic.about)}</p>
      </div>
      <button
        class="settings-action-btn"
        class:green={!seen}
        id="tour-{id}-start"
        aria-labelledby="tour-{id}-start tour-{id}"
        onclick={() => guides.play(id)}
        >{t(seen ? "guides.replay" : "guides.start")}</button
      >
    </div>
  {/each}
  {#if !guides.nebulaUnlocked}
    <NebulaLock />
  {/if}
  <div class="help-entry tips">
    <GuideToggle
      label={t("guides.tips")}
      checked={guides.enabled}
      onchange={(value) => (guides.enabled = value)}
    />
  </div>
</div>

<style>
  .tour {
    flex-direction: row;
    align-items: center;
    gap: 14px;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .seen {
    flex: none;
    color: var(--green);
  }
  .tour button {
    flex: none;
    min-width: 72px;
    padding: 4px 10px;
    font-size: 11.5px;
    font-weight: 500;
  }
  .tips {
    padding: 11px 2px 4px;
    color: var(--text-secondary);
    font: 600 12px var(--font-display);
  }
</style>
