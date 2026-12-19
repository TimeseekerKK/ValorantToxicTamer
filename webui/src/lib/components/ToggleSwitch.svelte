<script lang="ts">
  interface Props {
    checked: boolean;
    disabled?: boolean;
    ariaLabel: string;
    onchange: (next: boolean) => void;
  }

  let { checked, disabled = false, ariaLabel, onchange }: Props = $props();
</script>

<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={ariaLabel}
  {disabled}
  onclick={() => onchange(!checked)}
  class="relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-valorant/60 focus-visible:ring-offset-1 disabled:cursor-not-allowed disabled:opacity-45 {checked
    ? 'border-valorant bg-valorant'
    : 'border-hairline-strong bg-canvas'}"
>
  <span
    class="pointer-events-none inline-block h-3.5 w-3.5 rounded-full bg-white shadow-sm transition-transform duration-150 {checked
      ? 'translate-x-[18px]'
      : 'translate-x-[2px]'}"
  ></span>
</button>
