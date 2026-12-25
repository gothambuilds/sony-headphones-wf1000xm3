<script lang="ts">
  interface Props {
    checked: boolean;
    label: string;
    hint?: string;
    disabled?: boolean;
    onchange: (value: boolean) => void;
  }
  let { checked, label, hint, disabled = false, onchange }: Props = $props();
</script>

<button class="row switch-row" role="switch" aria-checked={checked} {disabled} onclick={() => onchange(!checked)}>
  <span class="row-text">
    <span class="row-label">{label}</span>
    {#if hint}<span class="hint">{hint}</span>{/if}
  </span>
  <span class="switch" class:on={checked}></span>
</button>
