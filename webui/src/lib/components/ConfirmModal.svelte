<script lang="ts">
  import { fade, scale } from 'svelte/transition';
  import { AlertTriangle } from 'lucide-svelte';
  import type { PreviewItem } from '../types';
  import { focusTrap } from '../focus_trap';

  interface Props {
    open: boolean;
    items: PreviewItem[];
    totalCount: number;
    onBusyChange?: (busy: boolean) => void;
    onCancel: () => void;
    onConfirm: () => Promise<void>;
  }

  let { open, items, totalCount, onBusyChange, onCancel, onConfirm }: Props = $props();
  let busy = $state(false);

  $effect(() => {
    onBusyChange?.(busy);
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 140 }}
    class="fixed inset-0 z-50 flex items-center justify-center bg-ink/40"
    onclick={(e) => {
      if (e.target === e.currentTarget && !busy) onCancel();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !busy) {
        e.stopPropagation();
        onCancel();
      }
    }}
  >
    <div
      use:focusTrap
      transition:scale={{ start: 0.96, duration: 150 }}
      role="dialog"
      aria-modal="true"
      aria-label="确认删除消息"
      class="card-elevated w-[440px] rounded-[6px] bg-paper p-5 shadow-2xl"
    >
      <div class="flex items-start gap-3">
        <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[4px] bg-valorant/12 text-valorant">
          <AlertTriangle class="h-5 w-5" />
        </div>
        <div>
          <h3 class="text-sm font-bold text-ink">确定删除选中的 {totalCount} 条消息？</h3>
          <p class="mt-1 text-xs text-muted">删除后自动保存，受影响类别和全部消息的发送进度会重置。</p>
        </div>
      </div>

      <ul class="mt-4 space-y-1.5 rounded-[4px] border border-hairline bg-surface p-3 text-xs">
        {#each items.slice(0, 5) as item}
          <li class="flex items-center gap-2">
            <span class="tabular shrink-0 font-mono text-[11px] text-muted">#{item.row + 1}</span>
            <span class="truncate text-ink">{item.text}</span>
          </li>
        {/each}
        {#if totalCount > 5}
          <li class="text-[11px] text-muted">另有 {totalCount - 5} 条…</li>
        {/if}
      </ul>

      <div class="mt-5 flex justify-end gap-2">
        <button
          type="button"
          disabled={busy}
          onclick={onCancel}
          class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
        >
          保留消息
        </button>
        <button
          type="button"
          disabled={busy}
          onclick={async () => {
            busy = true;
            try {
              await onConfirm();
            } finally {
              busy = false;
            }
          }}
          class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-50"
        >
          {busy ? '删除中…' : '确认删除'}
        </button>
      </div>
    </div>
  </div>
{/if}
