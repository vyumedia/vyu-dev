<script lang="ts">
  import "../app.css";
  import { theme } from "$lib/features/theme/theme.svelte";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";

  let { children } = $props();

  theme.init();
  appearance.init();
  locale.init();

  $effect(() => {
    const syncVisibility = () => {
      document.documentElement.dataset.windowHidden = document.hidden
        ? "true"
        : "false";
    };
    syncVisibility();
    document.addEventListener("visibilitychange", syncVisibility);
    return () => {
      document.removeEventListener("visibilitychange", syncVisibility);
    };
  });

  // Theme change: a disc grows from the clicked button until it covers the
  // window, the theme is applied behind it, then it fades away. Only transform
  // and opacity animate, so it stays smooth on large windows.
  const GROW_MS = 560;
  const FADE_MS = 340;
  let discEl = $state<HTMLDivElement | null>(null);

  const disc = $derived.by(() => {
    const { active, originX: x, originY: y } = theme.transition;
    if (!active) return "";
    const reach = Math.hypot(
      Math.max(x, window.innerWidth - x),
      Math.max(y, window.innerHeight - y),
    );
    // The outer 8% is the soft edge, which must end up off screen.
    const r = Math.ceil(reach / 0.9);
    return `left: ${x - r}px; top: ${y - r}px; width: ${2 * r}px; height: ${2 * r}px;`;
  });

  $effect(() => {
    const { active, phase, id } = theme.transition;
    const el = discEl;
    if (!active || !el) return;
    const growing = phase === "expanding";
    const animation = growing
      ? el.animate([{ transform: "scale(0)" }, { transform: "scale(1)" }], {
          duration: GROW_MS,
          easing: "cubic-bezier(0.45, 0, 0.2, 1)",
          fill: "forwards",
        })
      : el.animate([{ opacity: 1 }, { opacity: 0 }], {
          duration: FADE_MS,
          easing: "ease-out",
          fill: "forwards",
        });
    animation.onfinish = () => {
      if (growing) theme.onExpandComplete(id);
      else theme.onTransitionComplete(id);
    };
    return () => animation.cancel();
  });
</script>

{#if theme.transition.active}
  <div class="theme-transition" aria-hidden="true">
    <div
      class="theme-disc {theme.transition.target}"
      class:oled={theme.darkVariant === "oled"}
      bind:this={discEl}
      style={disc}
    ></div>
  </div>
{/if}

{@render children()}
