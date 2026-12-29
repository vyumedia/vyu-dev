<script lang="ts">
  let {
    label,
    hint = "",
    checked,
    onchange,
  }: {
    label: string;
    hint?: string;
    checked: boolean;
    onchange: (value: boolean) => void;
  } = $props();
</script>

<label class="toggle-row guide-toggle">
  <span
    >{label}{#if hint}<small>{hint}</small>{/if}</span
  >
  <input
    type="checkbox"
    {checked}
    onchange={(e) => onchange(e.currentTarget.checked)}
  />
  <span class="toggle-track green-toggle" class:on={checked}
    ><span class="toggle-thumb"></span></span
  >
</label>

<style>
  .guide-toggle {
    position: relative;
    gap: 14px;
  }
  /* Hidden but focusable, so the switch works from the keyboard. */
  .guide-toggle input {
    display: block;
    position: absolute;
    right: 0;
    width: 36px;
    height: 20px;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }
  small {
    display: block;
    margin-top: 2px;
    color: var(--text-mid);
    font-size: 12px;
    font-weight: 450;
  }
</style>
