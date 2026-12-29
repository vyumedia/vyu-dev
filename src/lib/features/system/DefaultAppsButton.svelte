<script lang="ts">
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { invokeOpenDefaultAppsSettings } from "./api";
  const t = locale.t;
  let failed = $state(false);
  async function open() {
    failed = false;
    try {
      await invokeOpenDefaultAppsSettings();
    } catch (e) {
      failed = true;
      console.error("Failed to open Windows defaults", e);
    }
  }
</script>

<div>
  <button
    class="settings-action-btn"
    onclick={open}
    title={t("settings.system.defaultMediaApp.hint")}
    >{t("settings.system.defaultMediaApp.open")}
    <svg
      width="11"
      height="11"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"><path d="M7 17L17 7M8 7h9v9" /></svg
    ></button
  >
  {#if failed}<small role="alert"
      >{t("settings.system.defaultMediaApp.failure")}</small
    >{/if}
</div>

<style>
  div {
    display: grid;
    justify-items: end;
    gap: 4px;
  }
  small {
    color: var(--red);
    max-width: 22ch;
    text-align: right;
  }
</style>
