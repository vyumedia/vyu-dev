<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import SettingsDemo from "$lib/features/settings/SettingsDemo.svelte";
  import { SETTINGS_DEMOS } from "$lib/features/settings/settingsDemos";
  import HelpIcon from "$lib/features/dialogs/HelpIcon.svelte";
  import GuideToggle from "./GuideToggle.svelte";
  import { guides, steps, topics, type Topic } from "./guides.svelte";
  let { topic, anchored }: { topic: Topic; anchored: boolean } = $props();
  const GAP = 18;
  const EDGE = 14;
  const RING = 7;
  const t = locale.t;
  let index = $state(0);
  let direction = $state(1);
  let frame = $state(0);
  let advanceEl = $state<HTMLButtonElement | null>(null);
  const list = $derived(steps[topic]);
  const last = $derived(index === list.length - 1);
  const { scene, title, body, target } = $derived(list[index]);
  const accent = $derived(topics[topic].accent);
  const demo = $derived(
    scene === "pages" || scene === "fullscreen" ? null : SETTINGS_DEMOS[scene],
  );
  type Side = "above" | "below" | "left" | "right";
  type Place = {
    x: number;
    y: number;
    side: Side | null;
    /** Where the diamond sits along the card's edge. */
    tip: number;
    ring: { x: number; y: number; w: number; h: number } | null;
  };
  let card = $state<HTMLElement | null>(null);
  let place = $state<Place | null>(null);

  function findTarget(selector: string): DOMRect | null {
    for (const option of selector.split(", "))
      for (const node of document.querySelectorAll(option)) {
        const rect = node.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) return rect;
      }
    return null;
  }
  const within = (value: number, min: number, max: number) =>
    Math.max(min, Math.min(Math.max(min, max), value));

  // Puts the card beside the control it explains, on the side with most room.
  function measure() {
    if (!card) return;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const w = card.offsetWidth;
    const h = card.offsetHeight;
    const rect = anchored && target ? findTarget(target) : null;
    let next: Place = {
      x: (vw - w) / 2,
      y: anchored ? vh - h - 96 : (vh - h) / 2,
      side: null,
      tip: 0,
      ring: null,
    };
    next.y = within(next.y, EDGE, vh - h - EDGE);
    // Most of the window is not something to point at.
    if (rect && (rect.width < vw * 0.7 || rect.height < vh * 0.5)) {
      const room: Record<Side, number> = {
        above: rect.top - h,
        below: vh - rect.bottom - h,
        right: vw - rect.right - w,
        left: rect.left - w,
      };
      const need = GAP + EDGE;
      const side =
        (["below", "above", "right", "left"] as const).find(
          (option) => room[option] >= need,
        ) ?? null;
      const cx = rect.left + rect.width / 2;
      const cy = rect.top + rect.height / 2;
      if (side === "above" || side === "below") {
        next.x = within(cx - w / 2, EDGE, vw - w - EDGE);
        next.y = side === "below" ? rect.bottom + GAP : rect.top - h - GAP;
        next.tip = within(cx - next.x, 20, w - 20);
      } else if (side) {
        next.x = side === "right" ? rect.right + GAP : rect.left - w - GAP;
        next.y = within(cy - h / 2, EDGE, vh - h - EDGE);
        next.tip = within(cy - next.y, 20, h - 20);
      }
      next.side = side;
      const left = Math.max(3, rect.left - RING);
      const top = Math.max(3, rect.top - RING);
      next.ring = {
        x: left,
        y: top,
        w: Math.min(vw - 3, rect.right + RING) - left,
        h: Math.min(vh - 3, rect.bottom + RING) - top,
      };
    }
    if (JSON.stringify(next) !== JSON.stringify(place)) place = next;
  }
  // Controls move as panels open and the window resizes, so keep following.
  $effect(() => {
    void index;
    void anchored;
    measure();
    const timer = setInterval(measure, 160);
    window.addEventListener("resize", measure);
    return () => {
      clearInterval(timer);
      window.removeEventListener("resize", measure);
    };
  });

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

{#if place?.ring}
  <div
    class="ring"
    class:dim={!guides.automatic}
    style:--accent="var(--{accent})"
    style:translate="{place.ring.x}px {place.ring.y}px"
    style:width="{place.ring.w}px"
    style:height="{place.ring.h}px"
    aria-hidden="true"
  ></div>
{/if}
<section
  class="tour-card"
  class:placed={place !== null}
  style:--accent="var(--{accent})"
  style:translate="{place?.x ?? 0}px {place?.y ?? 0}px"
  bind:this={card}
>
  {#if place?.side}
    <span
      class="tip"
      data-side={place.side}
      style:--at="{place.tip}px"
      aria-hidden="true"
    ></span>
  {/if}
  <header>
    <HelpIcon name={topics[topic].icon} /><strong
      >{t(topics[topic].label)}</strong
    >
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
                    fill="color-mix(in srgb, var(--accent) 22%, transparent)"
                  />
                  <path
                    d="M14 45l18-20 9 10 9-6 16 16z"
                    fill="var(--accent)"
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
              <path
                class="mark"
                d="M90 13h14v28l-7-6-7 6z"
                fill="var(--accent)"
              />
            </svg>
          {/if}
        </div>
        <h2>{t(title)}</h2>
        <p>{t(body)}</p>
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
      {#each list as _, i}<i class:current={i === index} class:past={i < index}
        ></i>{/each}
    </div>
    <button
      class="settings-action-btn next"
      bind:this={advanceEl}
      onclick={() => (last ? guides.finish(true) : go(1))}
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
</section>

<style>
  .ring,
  .tour-card {
    position: fixed;
    top: 0;
    left: 0;
    box-sizing: border-box;
  }
  .ring {
    pointer-events: none;
    border-radius: 11px;
    border: 1.5px solid var(--accent);
    box-shadow: 0 0 18px color-mix(in srgb, var(--accent) 45%, transparent);
    transition:
      translate 0.42s cubic-bezier(0.3, 0.9, 0.3, 1),
      width 0.42s cubic-bezier(0.3, 0.9, 0.3, 1),
      height 0.42s cubic-bezier(0.3, 0.9, 0.3, 1);
    animation: ring-in 0.4s var(--ease-out);
  }
  /* A soft pulse that leaves the control, twice, then rests. */
  .ring::after {
    content: "";
    position: absolute;
    inset: -1.5px;
    border: 1.5px solid var(--accent);
    border-radius: inherit;
    opacity: 0;
    animation: pulse 1.5s ease-out 0.4s 2;
  }
  /* Started by hand: the rest of the window steps back. */
  .ring.dim {
    box-shadow:
      0 0 18px color-mix(in srgb, var(--accent) 45%, transparent),
      0 0 0 200vmax rgb(0 0 0 / 52%);
  }
  .tour-card {
    width: min(304px, calc(100vw - 28px));
    max-height: calc(100dvh - 28px);
    padding: 12px;
    visibility: hidden;
    pointer-events: auto;
    color: var(--text-primary);
    border: 1px solid var(--border-subtle);
    border-radius: var(--dialog-radius);
    background:
      radial-gradient(
        120% 110px at 50% 0,
        color-mix(in srgb, var(--accent) 11%, transparent),
        transparent
      ),
      var(--bg-secondary);
    box-shadow: var(--dialog-shadow);
  }
  .tour-card.placed {
    visibility: visible;
    animation: card-in 0.34s cubic-bezier(0.2, 0.75, 0.25, 1);
    transition: translate 0.42s cubic-bezier(0.3, 0.9, 0.3, 1);
  }
  .tip {
    position: absolute;
    width: 11px;
    height: 11px;
    margin: -6px;
    border-radius: 2px;
    rotate: 45deg;
    background: var(--accent);
    box-shadow: 0 0 10px color-mix(in srgb, var(--accent) 70%, transparent);
    transition:
      left 0.42s cubic-bezier(0.3, 0.9, 0.3, 1),
      top 0.42s cubic-bezier(0.3, 0.9, 0.3, 1);
  }
  .tip[data-side="below"] {
    top: 0;
    left: var(--at);
  }
  .tip[data-side="above"] {
    top: 100%;
    left: var(--at);
  }
  .tip[data-side="right"] {
    left: 0;
    top: var(--at);
  }
  .tip[data-side="left"] {
    left: 100%;
    top: var(--at);
  }
  header,
  footer,
  .dots {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  header {
    margin: 0 2px 10px;
    color: var(--accent);
  }
  header span {
    margin-left: auto;
    color: var(--text-muted);
    font: 11px var(--font-mono);
  }
  strong {
    font: 600 12.5px var(--font-display);
  }
  .close {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    margin: -4px -4px -4px 0;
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
  }
  .step {
    animation: enter 0.28s var(--ease-out);
  }
  .scene {
    --demo-accent: var(--accent);
    display: grid;
    justify-items: center;
    padding: 6px;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    background:
      radial-gradient(
        90% 110% at 50% 0,
        color-mix(in srgb, var(--accent) 14%, transparent),
        transparent 75%
      ),
      var(--bg-primary);
  }
  .scene > :global(svg) {
    width: min(100%, 38vh, 214px);
    height: auto;
  }
  h2 {
    font: 650 16px/1.25 var(--font-display);
    margin: 13px 4px 4px;
  }
  p {
    font: 500 12.5px/1.5 var(--font-family);
    color: var(--text-mid);
    margin: 0 4px 14px;
    min-height: 3em;
    text-wrap: pretty;
  }
  footer {
    justify-content: space-between;
  }
  footer button {
    min-width: 74px;
    padding: 6px 12px;
  }
  footer button:disabled {
    visibility: hidden;
  }
  .next {
    color: var(--accent);
    font-weight: 600;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .next:hover {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 24%, transparent);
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
  i.past {
    background: color-mix(in srgb, var(--accent) 60%, transparent);
  }
  i.current {
    background: var(--accent);
    scale: 1.35;
    box-shadow: 0 0 7px color-mix(in srgb, var(--accent) 65%, transparent);
  }
  .tips {
    margin-top: 11px;
    padding: 9px 4px 0;
    border-top: 1px solid var(--surface-border);
    font: 500 11.5px var(--font-family);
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
  @keyframes card-in {
    from {
      opacity: 0;
      transform: translateY(10px) scale(0.96);
    }
  }
  @keyframes ring-in {
    from {
      opacity: 0;
      scale: 1.12;
    }
  }
  @keyframes pulse {
    from {
      opacity: 0.8;
    }
    to {
      opacity: 0;
      scale: 1.16;
    }
  }
  :global([data-reduce-motion="true"])
    :is(.step, .ring, .ring::after, .tour-card, .tip) {
    animation: none;
    transition: none;
  }
</style>
