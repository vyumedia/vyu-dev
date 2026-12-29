<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { showToast } from "$lib/components/toast.svelte";
  import HelpIcon from "$lib/features/dialogs/HelpIcon.svelte";
  import { locale } from "$lib/features/i18n/locale.svelte";
  import { RELEASES } from "./releases";
  const t = locale.t;
  function openAll() {
    void openUrl("https://github.com/vyumedia/vyu/releases").catch((e) =>
      showToast({ message: String(e), color: "red" }),
    );
  }
</script>

{#each RELEASES as release (release.version)}
  <section>
    <h3>{release.version}</h3>
    {#each release.groups as group}
      {#if group.label}<h4>{t(group.label)}</h4>{/if}
      <div class="help-entries">
        {#each group.items as item (item.title)}
          <div class="help-entry">
            <div class="help-entry-head">
              <HelpIcon name={item.icon} />
              <span class="help-entry-title">{t(item.title)}</span>
            </div>
            <p class="help-entry-body">{t(item.body)}</p>
          </div>
        {/each}
      </div>
    {/each}
  </section>
{/each}
<button class="settings-action-btn" onclick={openAll}
  >{t("changelog.all")}</button
>

<style>
  section + section {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--surface-border);
  }
  h3 {
    margin: 2px;
    color: var(--text-primary);
    font: 700 15px var(--font-display);
  }
  h4 {
    margin: 10px 2px 2px;
    color: var(--text-muted);
    font: 600 11px var(--font-family);
  }
  button {
    margin-top: 14px;
    font-size: 11.5px;
  }
</style>
