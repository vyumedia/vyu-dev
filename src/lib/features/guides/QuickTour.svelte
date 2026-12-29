<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import { keybindStore } from "$lib/features/keybinds/keybindStore.svelte";
  import SettingsDemo from "$lib/features/settings/SettingsDemo.svelte";
  import { SETTINGS_DEMOS } from "$lib/features/settings/settingsDemos";
  import GuideToggle from "./GuideToggle.svelte";
  import { guides, steps, topics, type Topic } from "./guides.svelte";
  let { topic }: { topic: Topic } = $props();
  const t = locale.t;
  let index = $state(0);
  let direction = $state(1);
  let frame = $state(0);
  let advanceEl = $state<HTMLButtonElement | null>(null);
  const list = $derived(steps[topic]);
  const last = $derived(index === list.length - 1);
  const [scene, title, body, ...keys] = $derived(list[index]);
  const demo = $derived(
    scene === "pages" || scene === "fullscreen" ? null : SETTINGS_DEMOS[scene],
  );
  const shortcuts = $derived(
    keys.map((id) => keybindStore.label(id)).filter(Boolean),
  );

  function go(step: number) {
    const next = index + step;
    if (next < 0 || next >= list.length) return;
    direction = step;
    index = next;
    // Back is about to be disabled, which would drop focus out of the dialog.
    if (next === 0) advanceEl?.focus();
  }

  $effect(() => {
    const count = Math.max(2, demo?.frames.length ?? 0);
    if (appearance.reducedMotion) {
      frame = 1;
      return;
    }
    frame = 0;
    const timer = setInterval(() => (frame = (frame + 1) % count), 2200);
    return () => clearInterval(timer);
  });

  // Tips float over the open file, so only the modal tour takes the arrow keys.
  $effect(() => {
    const dialog = advanceEl?.closest("dialog");
    if (!dialog) return;
    advanceEl?.focus();
    function onKeydown(event: KeyboardEvent) {
      if (event.key === "ArrowRight") go(1);
      else if (event.key === "ArrowLeft") go(-1);
      else return;
      event.preventDefault();
    }
    dialog.addEventListener("keydown", onKeydown);
    return () => dialog.removeEventListener("keydown", onKeydown);
  });
</script>

<header>
  <strong>{t(topics[topic].label)}</strong>
  <span>{index + 1} / {list.length}</span>
  <button
    class="close"
    onclick={() => guides.finish()}
    aria-label={t("guides.skip")}
  >
    <svg
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      aria-hidden="true"><path d="M18 6L6 18M6 6l12 12" /></svg
    >
  </button>
</header>
<div class="stage" aria-live="polite">
  {#key index}
    <div class="step" style:--from="{direction * 18}px">
      <div class="scene" aria-hidden="true">
        {#if demo}
          <SettingsDemo
            {demo}
            frame={frame % Math.max(2, demo.frames.length)}
          />
        {:else if scene === "fullscreen"}
          <svg viewBox="0 0 240 136" class:turned={frame === 1}>
            <rect
              x="24"
              y="10"
              width="192"
              height="116"
              rx="8"
              fill="var(--bg-elevated)"
              stroke="var(--border-subtle)"
            />
            <g class="media">
              <rect
                x="72"
                y="39"
                width="96"
                height="58"
                rx="3"
                fill="#3f8fd8"
              />
              <circle cx="146" cy="55" r="7" fill="#ffd866" />
              <path d="M72 97V82l24-20 19 16 17-11 36 25v5z" fill="#1f5a4c" />
              <path d="M72 97v-7l32-9 64 11v5z" fill="#2f7d5f" />
            </g>
          </svg>
        {:else}
          <svg viewBox="0 0 240 136" class:turned={frame === 1}>
            {#each [0, 1] as i}
              <g transform="translate({36 + i * 88} 15)">
                <rect
                  width="80"
                  height="106"
                  rx="6"
                  fill="var(--bg-elevated)"
                  stroke="var(--border-subtle)"
                />
                <rect
                  x="10"
                  y="12"
                  width="60"
                  height="36"
                  rx="3"
                  fill="var(--green-bg)"
                />
                <path
                  d="M14 45l18-20 9 10 9-6 16 16z"
                  fill="var(--green)"
                  opacity=".7"
                />
                <path
                  d="M11 60h58M11 69h58M11 78h38"
                  stroke="var(--text-dim)"
                  stroke-width="3"
                />
                <text
                  x="40"
                  y="98"
                  text-anchor="middle"
                  fill="var(--text-secondary)"
                  font-size="10">{i + 1}</text
                >
              </g>
            {/each}
            <path class="mark" d="M90 13h14v28l-7-6-7 6z" fill="var(--green)" />
          </svg>
        {/if}
      </div>
      <h2>{t(title)}</h2>
      <p>{t(body)}</p>
      <div class="keys">
        {#each shortcuts as key}<kbd class="help-kbd-inline">{key}</kbd>{/each}
      </div>
    </div>
  {/key}
</div>
<footer>
  <button
    class="settings-action-btn"
    disabled={index === 0}
    onclick={() => go(-1)}>{t("dialogs.help.footer.previous")}</button
  >
  <div class="dots" aria-hidden="true">
    {#each list as _, i}<i class:current={i === index}></i>{/each}
  </div>
  <button
    class="settings-action-btn green"
    bind:this={advanceEl}
    onclick={() => (last ? guides.finish() : go(1))}
    >{last ? t("guides.done") : t("dialogs.help.footer.next")}</button
  >
</footer>
{#if guides.automatic}
  <div class="tips">
    <GuideToggle
      label={t("guides.tips")}
      checked={guides.enabled}
      onchange={(value) => {
        guides.enabled = value;
        if (!value) guides.finish();
      }}
    />
  </div>
{/if}

<style>
  header,
  footer,
  .dots,
  .keys {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  header {
    margin-bottom: 12px;
  }
  header span {
    color: var(--text-muted);
    font: 11px var(--font-mono);
  }
  strong {
    color: var(--green);
    font: 650 14px var(--font-display);
  }
  .close {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    margin: -4px -6px -4px auto;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background var(--dur-fast),
      color var(--dur-fast);
  }
  .close:hover {
    background: var(--hover-fill-strong);
    color: var(--text-primary);
  }
  .stage {
    overflow: hidden;
    /* Room for the scene's shadow inside the clipped area. */
    margin: 0 -8px;
    padding: 0 8px;
  }
  .step {
    text-align: center;
    animation: enter 0.24s var(--ease-out);
  }
  .scene {
    --demo-accent: var(--green);
    display: grid;
    justify-items: center;
    padding: 8px;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    background:
      radial-gradient(
        ellipse at 50% 40%,
        var(--green-bg-subtle),
        transparent 72%
      ),
      var(--bg-primary);
    box-shadow: var(--well-shadow);
  }
  .scene > :global(svg) {
    width: min(100%, 48vh, 290px);
    height: auto;
  }
  h2 {
    font: 650 18px/1.2 var(--font-display);
    margin: 14px 0 6px;
  }
  p {
    font: 500 13px/1.45 var(--font-family);
    color: var(--text-mid);
    margin: 0 auto;
    max-width: 40ch;
    min-height: 2.9em;
    text-wrap: balance;
  }
  .keys {
    justify-content: center;
    flex-wrap: wrap;
    min-height: 22px;
    margin: 8px 0 14px;
  }
  .keys kbd {
    padding: 4px 8px;
    font-size: 11px;
    color: var(--text-secondary);
  }
  footer {
    justify-content: space-between;
  }
  footer button:disabled {
    opacity: 0.35;
  }
  /* Diamonds, like the app's other position markers. */
  .dots {
    gap: 9px;
  }
  i {
    width: 6px;
    height: 6px;
    border-radius: 1px;
    background: var(--text-dim);
    rotate: 45deg;
    transition:
      background var(--dur-smooth),
      scale var(--dur-smooth),
      box-shadow var(--dur-smooth);
  }
  i.current {
    background: var(--green);
    scale: 1.3;
    box-shadow: 0 0 6px color-mix(in srgb, var(--green) 60%, transparent);
  }
  .tips {
    margin-top: 12px;
    padding-top: 11px;
    border-top: 1px solid var(--surface-border);
    font-size: 12px;
    color: var(--text-secondary);
  }
  .mark {
    transition: translate 0.5s ease;
  }
  .turned .mark {
    translate: 88px;
  }
  .media {
    transform-box: fill-box;
    transform-origin: center;
    transition: scale 0.6s var(--ease-out);
  }
  .turned .media {
    scale: 1.96;
  }
  @keyframes enter {
    from {
      opacity: 0;
      transform: translateX(var(--from));
    }
  }
  :global([data-reduce-motion="true"]) .step {
    animation: none;
  }
</style>
