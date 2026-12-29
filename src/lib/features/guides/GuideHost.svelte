<script lang="ts">
  import { guides, type Topic } from "./guides.svelte";
  import { menuStore } from "$lib/features/menus/menuVisibility.svelte";
  import { library } from "$lib/features/library/library.svelte";
  import { theme } from "$lib/features/theme/theme.svelte";
  import { appearance } from "$lib/features/theme/appearance.svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";
  import LanguageSelect from "$lib/features/i18n/LanguageSelect.svelte";
  import GuideToggle from "./GuideToggle.svelte";
  import WhatsNew from "./WhatsNew.svelte";
  import { LATEST } from "./releases";
  import QuickTour from "./QuickTour.svelte";
  import DefaultAppsButton from "$lib/features/system/DefaultAppsButton.svelte";
  import { invokeDefaultAppStatus } from "$lib/features/system/api";
  const t = locale.t;
  let {
    context,
    idle,
    openChangelog,
  }: {
    context: Topic | null;
    /** Nothing is open or loading, so a dialog interrupts nobody. */
    idle: boolean;
    openChangelog: () => void;
  } = $props();
  const modes = [
    ["system", "settings.appearance.theme.system"],
    ["light", "settings.appearance.theme.light"],
    ["dark", "settings.appearance.theme.dark"],
  ] as const;
  const active = $derived(guides.active);
  const available = $derived(
    context && (!menuStore.isAnyOpenExceptLibrary || context === "editor"),
  );
  // Behind an open menu or dialog there is nothing to point at.
  const anchored = $derived(
    !menuStore.isAnyOpenExceptLibrary || active === "editor",
  );
  // How many file types open with Vyu, refreshed when the user comes back
  // from Windows Settings.
  let defaults = $state({ assigned: 0, total: 0 });
  $effect(() => {
    if (active !== "setup") return;
    async function refresh() {
      try {
        const groups = await invokeDefaultAppStatus();
        defaults = {
          assigned: groups.reduce((sum, g) => sum + g.assigned.length, 0),
          total: groups.reduce((sum, g) => sum + g.extensions.length, 0),
        };
      } catch (e) {
        console.error("Failed to read Windows defaults", e);
      }
    }
    void refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  });
  function interruptible() {
    return (
      !document.querySelector('[aria-modal="true"],dialog[open]') &&
      document.visibilityState === "visible"
    );
  }
  // Keeps trying, because Vyu may be starting hidden in the tray.
  $effect(() => {
    if (
      !guides.newsPending ||
      !idle ||
      active ||
      menuStore.isAnyOpenExceptLibrary
    )
      return;
    const timer = setInterval(() => {
      if (interruptible()) guides.showNews();
    }, 900);
    return () => clearInterval(timer);
  });
  $effect(() => {
    if (guides.automatic && (!available || active !== context)) {
      guides.finish();
      return;
    }
    if (
      !context ||
      !available ||
      active ||
      !guides.enabled ||
      guides.seen(context)
    )
      return;
    const topic = context;
    const timer = setTimeout(() => {
      if (interruptible()) guides.play(topic, true);
    }, 1300);
    return () => clearTimeout(timer);
  });
  function show(node: HTMLDialogElement) {
    node.showModal();
    guides.setupShown();
    function shield(event: Event) {
      event.stopPropagation();
    }
    const events = ["keydown", "keyup", "paste", "wheel"];
    for (const name of events) node.addEventListener(name, shield);
    return {
      destroy() {
        node.close();
        for (const name of events) node.removeEventListener(name, shield);
      },
    };
  }
</script>

{#if active && guides.automatic && active !== "setup" && active !== "news"}
  <aside class="layer" aria-label={t("guides.tours")}>
    {#key active}<QuickTour topic={active} {anchored} />{/key}
  </aside>
{:else if active}
  <dialog
    use:show
    tabindex="-1"
    class={active === "setup" || active === "news" ? "sheet" : "layer"}
    class:setup={active === "setup"}
    oncancel={(e) => {
      e.preventDefault();
      guides.finish();
    }}
    aria-label={active === "setup"
      ? t("guides.welcome")
      : active === "news"
        ? t("changelog.title")
        : t("guides.tours")}
  >
    {#if active === "setup" || active === "news"}
      <div class="brand" aria-hidden="true">
        <span class="orbit"><i></i><i></i><i></i><i></i></span>
        <img
          src="/favicon.png"
          class="app-icon"
          alt=""
          width="66"
          height="66"
        />
      </div>
    {/if}
    {#if active === "news"}
      <h1>{t("changelog.title")}</h1>
      <p>{t("dialogs.about.version", { version: LATEST.version })}</p>
      <WhatsNew {openChangelog} />
    {:else if active === "setup"}
      <h1>{t("guides.welcome")}</h1>
      <p>{t("guides.subtitle")}</p>
      <div class="card">
        <div class="row">
          <span>{t("settings.appearance.language.label")}</span><LanguageSelect
          />
        </div>
        <div
          class="themes"
          role="group"
          aria-label={t("settings.appearance.theme.label")}
        >
          {#each modes as [mode, label]}
            <button
              aria-pressed={theme.mode === mode}
              onclick={() => theme.setTheme(mode)}
            >
              <span class="sample" data-mode={mode}><i></i></span>{t(label)}
            </button>
          {/each}
        </div>
      </div>
      <div class="card">
        <div class="row">
          <GuideToggle
            label={t("settings.library.privacy.mode.label")}
            hint={t("settings.library.privacy.mode.hint")}
            checked={library.privacyMode}
            onchange={library.setPrivacyMode}
          />
        </div>
        <div class="row">
          <GuideToggle
            label={t("settings.accessibility.vision.reduceMotion.label")}
            hint={t("settings.accessibility.vision.reduceMotion.hint")}
            checked={appearance.reducedMotion}
            onchange={appearance.setReducedMotion}
          />
        </div>
        <div class="row">
          <GuideToggle
            label={t("guides.tips")}
            checked={guides.enabled}
            onchange={(value) => (guides.enabled = value)}
          />
        </div>
        <div class="row">
          <span class="default-label"
            >{t("settings.system.defaultMediaApp.label")}
            {#if defaults.assigned > 0}
              <span class="set">
                <svg
                  width="12"
                  height="12"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="3"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"><path d="M20 6L9 17l-5-5" /></svg
                >{defaults.assigned} / {defaults.total}
              </span>
            {/if}</span
          ><DefaultAppsButton />
        </div>
      </div>
      <footer>
        <button class="settings-action-btn" onclick={() => guides.finish()}
          >{t("guides.skip")}</button
        >
        <button
          class="settings-action-btn go"
          onclick={() => guides.play("welcome")}
          >{t("guides.continue")}
          <svg
            width="13"
            height="13"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6" /></svg
          ></button
        >
      </footer>
    {:else}
      {#key active}<QuickTour topic={active} {anchored} />{/key}
    {/if}
  </dialog>
{/if}

<style>
  .layer {
    position: fixed;
    inset: 0;
    z-index: 995;
    width: auto;
    height: auto;
    max-width: none;
    max-height: none;
    margin: 0;
    padding: 0;
    border: 0;
    overflow: hidden;
    background: transparent;
    pointer-events: none;
  }
  dialog.layer {
    pointer-events: auto;
  }
  dialog.layer::backdrop {
    background: transparent;
  }
  /* The highlight dims the window itself, so only dim when there is none. */
  dialog.layer:not(:has(:global(.ring)))::backdrop {
    background: var(--dialog-dim);
  }
  .sheet {
    position: fixed;
    inset: 0;
    margin: auto;
    box-sizing: border-box;
    width: min(484px, calc(100vw - 28px));
    max-height: calc(100dvh - 36px);
    overflow: hidden auto;
    scrollbar-width: thin;
    padding: 22px 26px;
    color: var(--text-primary);
    font: 550 13px/1.4 var(--font-family);
    border: 1px solid var(--border-subtle);
    border-radius: var(--dialog-radius);
    background: var(--bg-secondary);
    box-shadow: var(--dialog-shadow);
    animation: arrive 0.32s cubic-bezier(0.2, 0.75, 0.25, 1);
  }
  .sheet::backdrop {
    background: var(--dialog-dim);
    backdrop-filter: blur(12px);
  }
  /* First run fills the window: no panel, just black and the four colors. */
  .setup {
    --ground: #050505;
    width: 100vw;
    height: 100dvh;
    max-width: none;
    max-height: none;
    display: flex;
    flex-direction: column;
    justify-content: safe center;
    padding: 16px max(20px, calc(50vw - 220px));
    overflow: hidden auto;
    scrollbar-width: none;
    border: 0;
    border-radius: 0;
    box-shadow: none;
    background: var(--ground);
    animation: none;
  }
  .setup::-webkit-scrollbar {
    display: none;
  }
  :global([data-theme="light"]) .setup {
    --ground: var(--bg-primary);
  }
  .setup::backdrop {
    background: #050505;
  }
  .brand {
    display: grid;
    place-items: center;
    height: 72px;
    position: relative;
  }
  .setup .brand {
    height: 76px;
    flex-shrink: 0;
  }
  .brand img {
    width: 64px;
    height: 64px;
    position: relative;
    object-fit: contain;
    animation: logo 0.7s cubic-bezier(0.18, 0.9, 0.22, 1.2) both;
  }
  .setup .brand img {
    width: 60px;
    height: 60px;
  }
  /* Four diamonds leave the logo and settle around it. */
  .orbit {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
  }
  .orbit i {
    --size: 11px;
    grid-area: 1 / 1;
    width: var(--size);
    height: var(--size);
    border-radius: 2px;
    background: var(--c);
    box-shadow: 0 0 16px color-mix(in srgb, var(--c) 65%, transparent);
    translate: var(--x) var(--y);
    rotate: 45deg;
    animation:
      burst 0.95s cubic-bezier(0.16, 0.9, 0.24, 1.08) 0.2s backwards,
      drift 4.6s ease-in-out var(--delay) infinite alternate;
  }
  .orbit i:nth-child(1) {
    --c: var(--green);
    --x: -92px;
    --y: -14px;
    --delay: 1.2s;
  }
  .orbit i:nth-child(2) {
    --c: var(--yellow);
    --size: 7px;
    --x: -62px;
    --y: 24px;
    --delay: 1.7s;
  }
  .orbit i:nth-child(3) {
    --c: var(--blue);
    --size: 7px;
    --x: 62px;
    --y: -26px;
    --delay: 1.4s;
  }
  .orbit i:nth-child(4) {
    --c: var(--red);
    --x: 92px;
    --y: 12px;
    --delay: 1.9s;
  }
  h1 {
    font: 700 26px/1.15 var(--font-display);
    text-align: center;
    margin: 10px 0 16px;
    letter-spacing: -0.03em;
  }
  .setup h1 {
    font-size: 28px;
    margin: 6px 0 12px;
  }
  p {
    margin: -7px auto 17px;
    color: var(--text-mid);
    text-align: center;
    text-wrap: balance;
  }
  .setup p {
    margin-bottom: 16px;
  }
  /* The page arrives from top to bottom. */
  .setup > :is(h1, p, .card, footer) {
    animation: rise 0.55s cubic-bezier(0.2, 0.75, 0.25, 1) backwards;
    animation-delay: 0.38s;
  }
  .setup > p {
    animation-delay: 0.45s;
  }
  .setup > .card {
    animation-delay: 0.54s;
  }
  .setup > .card + .card {
    animation-delay: 0.63s;
  }
  .setup > footer {
    animation-delay: 0.72s;
  }
  .card {
    padding: 0 14px;
    margin-bottom: 10px;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--text-primary) 4%, transparent);
  }
  .row,
  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
  }
  .row {
    min-height: 46px;
    padding: 7px 0;
    box-sizing: border-box;
  }
  .row + .row {
    border-top: 1px solid var(--surface-border);
  }
  .row > :global(.guide-toggle) {
    flex: 1;
  }
  .default-label {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 3px 10px;
  }
  .set {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--green);
    font: 500 11.5px var(--font-mono);
    animation: pop 0.4s cubic-bezier(0.18, 0.9, 0.22, 1.4);
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
    margin: 2px 0 14px;
  }
  .themes button {
    padding: 5px 5px 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-secondary);
    font: 600 12px var(--font-family);
    overflow-wrap: anywhere;
    cursor: pointer;
    transition:
      background var(--dur-fast),
      color var(--dur-fast),
      border-color var(--dur-fast);
  }
  .themes button:hover {
    background: var(--hover-fill);
  }
  .themes button[aria-pressed="true"] {
    color: var(--text-primary);
    border-color: var(--text-primary);
  }
  .sample {
    display: block;
    background: #17181b;
    height: 58px;
    position: relative;
    margin-bottom: 6px;
    overflow: hidden;
    border-radius: 5px;
    border: 1px solid #8884;
  }
  .sample[data-mode="light"] {
    background: #eeeef1;
  }
  .sample[data-mode="system"] {
    background: linear-gradient(117deg, #eeeef1 50%, #17181b 50%);
  }
  .sample i {
    position: absolute;
    inset: 8px 9px;
    background: linear-gradient(
      90deg,
      #8885 24%,
      transparent 24% 30%,
      #8884 30%
    );
    border-radius: 3px;
  }
  .sample i::after {
    content: "";
    position: absolute;
    inset: auto 10% 18% 40%;
    height: 3px;
    border-radius: 3px;
    background: linear-gradient(
      90deg,
      #35c77b 25%,
      #f5c518 25% 50%,
      #3b82f6 50% 75%,
      #ef4444 75%
    );
  }
  footer {
    margin-top: 18px;
  }
  footer button {
    padding: 9px 18px;
  }
  .go,
  .go:hover {
    font-weight: 650;
    color: var(--bg-primary);
    background: var(--text-primary);
  }
  .go svg {
    transition: translate var(--dur-base) var(--ease-out);
  }
  .go:hover svg {
    translate: 3px;
  }
  @keyframes arrive {
    from {
      opacity: 0;
      transform: translateY(9px) scale(0.98);
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(16px);
    }
  }
  @keyframes logo {
    from {
      opacity: 0;
      transform: scale(0.4) rotate(-90deg);
    }
  }
  @keyframes burst {
    from {
      opacity: 0;
      translate: 0 0;
      rotate: -135deg;
      scale: 0.3;
    }
  }
  @keyframes drift {
    to {
      transform: translate(5px, 5px);
    }
  }
  @keyframes pop {
    from {
      opacity: 0;
      scale: 0.7;
    }
  }
  :global([data-reduce-motion="true"])
    :is(.sheet, .sheet > *, .brand img, .orbit i, .set) {
    animation: none;
  }
  .setup .row {
    min-height: 40px;
    padding: 5px 0;
  }
  .setup .themes {
    margin: 2px 0 10px;
  }
  .setup .sample {
    height: 46px;
  }
  .setup footer {
    margin-top: 12px;
  }
  @media (max-height: 640px), (max-width: 460px) {
    .setup {
      padding-block: 12px;
    }
    .setup .brand {
      height: 62px;
    }
    .setup .brand img {
      width: 50px;
      height: 50px;
    }
    .setup h1 {
      font-size: 25px;
      margin: 4px 0 12px;
    }
    .setup p {
      margin-bottom: 12px;
    }
    .setup .row {
      min-height: 38px;
      padding: 4px 0;
    }
    .setup .sample {
      height: 38px;
    }
    .setup footer {
      margin-top: 10px;
    }
  }
</style>
