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
    ["nebula", "settings.appearance.theme.nebula"],
  ] as const;
  const active = $derived(guides.active);
  const available = $derived(
    context && (!menuStore.isAnyOpenExceptLibrary || context === "editor"),
  );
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
  <aside class="sheet hint" aria-label={t("guides.tours")}>
    {#key active}<QuickTour topic={active} />{/key}
  </aside>
{:else if active}
  <dialog
    use:show
    tabindex="-1"
    class="sheet"
    class:setup={active === "setup" || active === "news"}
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
      <div class="brand">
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
          <span>{t("settings.system.defaultMediaApp.label")}</span
          ><DefaultAppsButton />
        </div>
      </div>
      <footer>
        <button class="settings-action-btn" onclick={() => guides.finish()}
          >{t("guides.skip")}</button
        >
        <button
          class="settings-action-btn green go"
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
      <QuickTour topic={active} />
    {/if}
  </dialog>
{/if}

<style>
  .sheet {
    position: fixed;
    inset: 0;
    margin: auto;
    box-sizing: border-box;
    width: min(410px, calc(100vw - 32px));
    max-height: calc(100dvh - 36px);
    overflow: auto;
    scrollbar-width: thin;
    padding: 18px 20px 20px;
    color: var(--text-primary);
    font: 550 13px/1.4 var(--font-family);
    border: 1px solid var(--border-subtle);
    border-radius: var(--dialog-radius);
    background:
      radial-gradient(
        ellipse 85% 160px at 50% 0,
        var(--green-bg-subtle),
        transparent
      ),
      var(--bg-secondary);
    box-shadow: var(--dialog-shadow);
    animation: arrive 0.32s cubic-bezier(0.2, 0.75, 0.25, 1);
    transition: width 0.28s var(--ease-out);
  }
  .setup {
    width: min(484px, calc(100vw - 28px));
    padding: 22px 26px;
  }
  dialog::backdrop {
    background: var(--dialog-dim);
    backdrop-filter: blur(12px);
  }
  .setup::backdrop {
    background:
      radial-gradient(
        ellipse at center,
        var(--green-bg-subtle),
        transparent 70%
      ),
      color-mix(in srgb, var(--bg-primary) 94%, transparent);
  }
  .hint {
    inset: 52px 18px auto auto;
    width: min(310px, calc(100vw - 36px));
    padding: 14px 16px 16px;
    max-height: calc(100dvh - 110px);
    z-index: 995;
  }
  .brand {
    display: grid;
    place-items: center;
    height: 72px;
    position: relative;
  }
  .brand::before {
    content: "";
    position: absolute;
    width: 130px;
    height: 100%;
    background: radial-gradient(ellipse, var(--green-bg), transparent 70%);
    animation: glow 3s ease-in-out infinite alternate;
  }
  .brand img {
    width: 64px;
    height: 64px;
    position: relative;
    object-fit: contain;
    animation: logo 0.68s cubic-bezier(0.18, 0.9, 0.22, 1.22) both;
  }
  h1 {
    font: 700 26px/1.15 var(--font-display);
    text-align: center;
    margin: 10px 0 16px;
    letter-spacing: -0.03em;
  }
  p {
    margin: -7px auto 17px;
    color: var(--text-mid);
    text-align: center;
    text-wrap: balance;
  }
  .card {
    padding: 0 14px;
    margin-bottom: 10px;
    border: 1px solid var(--surface-border);
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--text-primary) 3%, transparent);
    box-shadow: var(--card-shadow);
  }
  .row,
  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
  }
  .row {
    min-height: 44px;
    padding: 7px 0;
    box-sizing: border-box;
  }
  .row + .row {
    border-top: 1px solid var(--surface-border);
  }
  .row > :global(.guide-toggle) {
    flex: 1;
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 7px;
    margin: 2px -4px 12px;
  }
  .themes button {
    padding: 5px 5px 7px;
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-secondary);
    font: 600 12px var(--font-family);
    overflow-wrap: anywhere;
    cursor: pointer;
    transition:
      background var(--dur-fast),
      color var(--dur-fast);
  }
  .themes button:hover {
    background: var(--hover-fill);
  }
  .themes button[aria-pressed="true"] {
    background: var(--green-bg-subtle);
    color: var(--green);
    border-color: var(--green-border-solid);
  }
  .sample {
    display: block;
    background: #17181b;
    height: 47px;
    position: relative;
    margin-bottom: 5px;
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
  .sample[data-mode="nebula"] {
    background: #10182c url(/nebula/headers/settings-appearance.webp)
      center/cover;
  }
  .sample i {
    position: absolute;
    inset: 7px 8px;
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
    inset: auto 10% 17% 46%;
    height: 3px;
    background: #28bd82;
    border-radius: 3px;
  }
  footer {
    margin-top: 14px;
  }
  footer button {
    padding: 8px 16px;
  }
  .go {
    font-weight: 600;
  }
  @keyframes arrive {
    from {
      opacity: 0;
      transform: translateY(9px) scale(0.98);
    }
  }
  @keyframes logo {
    from {
      opacity: 0;
      transform: scale(0.55) rotate(-15deg) translateY(10px);
    }
  }
  @keyframes glow {
    to {
      transform: scale(1.22);
      opacity: 0.65;
    }
  }
  :global([data-reduce-motion="true"]) :is(.sheet, .brand img, .brand::before) {
    animation: none;
  }
  @media (max-height: 600px), (max-width: 460px) {
    .setup {
      padding: 16px;
    }
    .brand,
    .brand img {
      height: 44px;
    }
    .row {
      min-height: 36px;
      padding: 4px 0;
    }
    .sample {
      height: 34px;
    }
    footer {
      margin-top: 7px;
    }
  }
</style>
