<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { menuOut } from "$lib/features/menus/menuTransition";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import SettingsDemoScene from "./SettingsDemo.svelte";
  import { OFF, SETTINGS_DEMOS, type SettingsDemo } from "./settingsDemos";
  import type { SettingsPreviewItem } from "./previewState.svelte";

  // Floating card beside the dialog that explains the hovered or focused
  // setting: a looping demo plus one or two plain sentences. It glides along
  // the dialog's edge, and a diamond in the gap marks the setting itself.
  let { item, anchorY }: { item: SettingsPreviewItem; anchorY: number } =
    $props();

  const FRAME_MS = 2400;
  const t = locale.t;

  const demo = $derived<SettingsDemo>(SETTINGS_DEMOS[item.id]);
  const isSwitch = $derived(demo.frames[0] === OFF);
  let frame = $state(0);

  let rail = $state<HTMLElement | null>(null);
  let railHeight = $state(0);
  let cardHeight = $state(0);
  const pointerY = $derived.by(() => {
    void railHeight;
    return rail ? anchorY - rail.getBoundingClientRect().top : 0;
  });
  const cardY = $derived(
    Math.max(0, Math.min(railHeight - cardHeight, pointerY - cardHeight / 2)),
  );

  $effect(() => {
    const count = Math.max(demo.frames.length, 2);
    // Without motion, hold the state that shows what the setting does.
    if (appearance.reducedMotion) {
      frame = 1;
      return;
    }
    frame = 0;
    const timer = setInterval(() => (frame = (frame + 1) % count), FRAME_MS);
    return () => clearInterval(timer);
  });

  function frameLabel(value: string): string {
    return value.startsWith("settings.") ? t(value) : value;
  }
</script>

<aside
  class="settings-preview"
  data-section={item.section}
  aria-label={t("settings.preview.aria")}
  bind:this={rail}
  bind:clientHeight={railHeight}
  out:menuOut={{ y: 10, scale: 0.92, duration: 180 }}
>
  <span class="pointer" style:translate="0 {pointerY}px" aria-hidden="true"
  ></span>
  <div
    class="delete-dialog card"
    style:translate="0 {cardY}px"
    bind:offsetHeight={cardHeight}
  >
    <div class="stage">
      {#key item.id}
        <div class="scene"><SettingsDemoScene {demo} {frame} /></div>
      {/key}
    </div>
    <div class="copy">
      {#if demo.frames.length > 0}
        <div class="caption" aria-hidden="true">
          {#if isSwitch}
            <span class="toggle-track" class:on={frame === 1}
              ><span class="toggle-thumb"></span></span
            >
            <span>{frameLabel(demo.frames[frame] ?? demo.frames[0])}</span>
          {:else}
            {#each demo.frames as label, i (label)}
              <span class="state" class:current={i === frame}
                >{frameLabel(label)}</span
              >
            {/each}
          {/if}
        </div>
      {/if}
      <p class="title">{item.label}</p>
      <p class="text">{demo.explain ? t(demo.explain) : item.hint}</p>
    </div>
  </div>
</aside>

<style>
  .settings-preview {
    --demo-accent: var(--section-accent, var(--text-secondary));
    position: relative;
    flex: 0 0 216px;
    pointer-events: none;
    font-family: var(--font-family);
  }

  .card {
    position: absolute;
    inset: 0 0 auto;
    width: auto;
    gap: 0;
    padding: 0;
    overflow: hidden;
    pointer-events: auto;
    transition: translate 0.34s cubic-bezier(0.3, 0.9, 0.3, 1);
  }

  .pointer {
    position: absolute;
    z-index: 1;
    top: -4.5px;
    left: -14.5px;
    width: 9px;
    height: 9px;
    border-radius: 2px;
    background: var(--demo-accent);
    rotate: 45deg;
    box-shadow:
      0 0 4px color-mix(in srgb, var(--demo-accent) 80%, transparent),
      0 0 14px color-mix(in srgb, var(--demo-accent) 60%, transparent);
    transition:
      translate 0.28s cubic-bezier(0.3, 0.9, 0.3, 1),
      background 0.3s ease;
    animation: pointerIn 0.3s ease 0.12s backwards;
  }

  /* The demo fills the top of the card, lit by the section color. */
  .stage {
    padding: 10px 8px;
    border-bottom: 0.5px solid var(--bg-border);
    background:
      radial-gradient(
        90% 110% at 50% 0%,
        color-mix(in srgb, var(--demo-accent) 20%, transparent),
        transparent 75%
      ),
      var(--bg-primary);
    transition: background 0.3s ease;
  }

  .scene {
    animation: sceneIn 0.26s ease;
  }

  .copy {
    padding: 12px 14px 15px;
  }

  .caption {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 3px 8px;
    min-height: 20px;
    margin-bottom: 9px;
    font-size: 11px;
    line-height: 16px;
    color: var(--text-muted);
  }

  .settings-preview .caption .toggle-track.on {
    --toggle-on: var(--demo-accent);
    background: var(--toggle-on);
  }

  .state {
    color: var(--text-dim);
    transition: color 0.25s ease;
  }

  .state.current {
    color: var(--demo-accent);
    font-weight: 600;
  }

  .title {
    margin: 0 0 4px;
    font-size: 14px;
    line-height: 19px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .text {
    margin: 0;
    font-size: 12.5px;
    line-height: 18px;
    color: var(--text-muted);
  }

  @keyframes pointerIn {
    from {
      opacity: 0;
      scale: 0.2;
    }
  }

  @keyframes sceneIn {
    from {
      opacity: 0;
      scale: 0.97;
    }
  }

  /* No room beside the dialog. */
  @media (max-width: 799px), (max-height: 439px) {
    .settings-preview {
      display: none;
    }
  }
</style>
