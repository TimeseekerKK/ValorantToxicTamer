<script lang="ts">
  import { fade, scale } from 'svelte/transition';
  import { AlertTriangle } from 'lucide-svelte';
  import { focusTrap } from '../focus_trap';

  interface Props {
    open: boolean;
    clearLabel: string;
    clearCount: number;
    onBusyChange?: (busy: boolean) => void;
    onCancel: () => void;
    onConfirm: () => Promise<void>;
  }

  let { open, clearLabel, clearCount, onBusyChange, onCancel, onConfirm }: Props = $props();
  let busy = $state(false);
  let error = $state('');

  $effect(() => {
    onBusyChange?.(busy);
  });

  $effect(() => {
    if (open) {
      busy = false;
      error = '';
    }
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
      aria-label="确认清空消息"
      class="card-elevated w-[440px] rounded-[6px] bg-paper p-5 shadow-2xl"
    >
      <div class="flex items-start gap-3">
        <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[4px] bg-valorant/12 text-valorant">
          <AlertTriangle class="h-5 w-5" />
        </div>
        <div>
          <h3 class="text-sm font-bold text-ink">
            确定清空{clearLabel}，共 {clearCount} 条消息？
          </h3>
          <p class="mt-1.5 text-xs leading-relaxed text-ink-soft">
            范围包括未匹配关键词和未勾选的消息；类别会保留。
          </p>
        </div>
      </div>

      <div class="mt-3.5 rounded-[4px] border border-hairline bg-surface px-3.5 py-2.5 text-xs text-muted">
        清空前会自动备份整个消息库。备份失败时不会删除消息，清空后发送进度会重置。
      </div>

      {#if error}
        <div class="mt-3 rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
          {error}
        </div>
      {/if}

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
            error = '';
            try {
              await onConfirm();
            } catch (err) {
              error = err instanceof Error ? err.message : String(err);
            } finally {
              busy = false;
            }
          }}
          class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-50"
        >
          {busy ? '清空中…' : '确认清空'}
        </button>
      </div>
    </div>
  </div>
{/if}
