<script lang="ts">
  interface Props {
    modeLabel: string;
    progressLabel: string;
    keys: string;
    status: string;
    totalMessages: number;
  }

  let { modeLabel, progressLabel, keys, status, totalMessages }: Props = $props();

  let keyChips = $derived.by(() => {
    if (!keys.trim()) return [];
    return keys
      .split('/')
      .map((part) => part.trim())
      .filter(Boolean);
  });
</script>

<footer class="flex h-8 shrink-0 items-center justify-between border-t border-hairline bg-status-rail px-4 text-[11px] text-ink-soft select-none">
  <div class="flex min-w-0 items-center gap-2.5">
    <div class="flex max-w-[240px] shrink-0 items-center gap-1.5">
      <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-valorant"></span>
      <span class="truncate font-semibold text-ink" title={modeLabel}>{modeLabel}</span>
    </div>
    <span class="text-ink/20">|</span>
    <span class="tabular truncate font-mono text-[11px] text-ink-soft" title={progressLabel}>{progressLabel}</span>
    <span class="text-ink/20">|</span>
    <span class="truncate text-muted" title={status}>{status}</span>
  </div>

  <div class="flex shrink-0 items-center gap-2 pl-3">
    {#each keyChips as chip}
      <span class="keycap">{chip}</span>
    {/each}
    <span class="tabular font-mono text-[11px] text-muted">库内 {totalMessages} 条</span>
  </div>
</footer>
