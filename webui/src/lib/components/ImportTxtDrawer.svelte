<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, FileUp, Loader2 } from 'lucide-svelte';
  import type { CategoryInfo, ImportPollResult } from '../types';
  import { rpc } from '../bridge';
  import { focusTrap } from '../focus_trap';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    onBusyChange?: (busy: boolean) => void;
    onClose: () => void;
    onCommitted: () => Promise<void>;
  }

  let { open, categories, onBusyChange, onClose, onCommitted }: Props = $props();

  let picking = $state(false);
  let committing = $state(false);
  let error = $state('');
  let targetCategory = $state('uncategorized');
  let skipDuplicates = $state(true);
  let pollData = $state<ImportPollResult | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;
  let sessionId = 0;

  function stopPolling() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
  }

  $effect(() => {
    onBusyChange?.(committing);
  });

  $effect(() => {
    if (open) {
      void startPick(true);
      return () => {
        stopPolling();
        void rpc('import_txt_cancel').catch(() => {});
      };
    } else {
      stopPolling();
      pollData = null;
      error = '';
    }
  });

  async function startPick(closeOnCancel: boolean) {
    const seq = ++sessionId;
    stopPolling();
    picking = true;
    error = '';
    try {
      const res = await rpc<{
        cancelled: boolean;
        filename?: string;
        default_category?: string;
      }>('import_txt_pick');
      if (seq !== sessionId || !open) return;
      if (res.cancelled) {
        if (closeOnCancel) onClose();
        return;
      }
      if (res.default_category) {
        targetCategory = res.default_category;
      }
      pollData = { status: 'loading', filename: res.filename };
      await pollOnce(seq);
      if (seq === sessionId && pollData?.status === 'loading') {
        timer = setInterval(() => void pollOnce(seq), 120);
      }
    } catch (err) {
      if (seq === sessionId) {
        error = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (seq === sessionId) picking = false;
    }
  }

  async function pollOnce(seq: number) {
    try {
      const res = await rpc<ImportPollResult>('import_txt_poll');
      if (seq !== sessionId || !open) return;
      pollData = res;
      if (res.status !== 'loading') {
        stopPolling();
      }
      if (res.status === 'error' && res.error) {
        error = res.error;
      }
    } catch (err) {
      if (seq === sessionId) {
        stopPolling();
        error = err instanceof Error ? err.message : String(err);
      }
    }
  }

  let appendCount = $derived.by(() => {
    if (!pollData || pollData.status !== 'ready') return 0;
    return skipDuplicates ? (pollData.unique_count ?? 0) : (pollData.total ?? 0);
  });

  let skippedCount = $derived.by(() => {
    if (!pollData || pollData.status !== 'ready') return 0;
    return (pollData.total ?? 0) - appendCount;
  });

  async function commit() {
    if (committing || appendCount === 0) return;
    committing = true;
    error = '';
    try {
      await rpc('import_txt_commit', {
        category: targetCategory,
        skip_duplicates: skipDuplicates,
      });
      await onCommitted();
      onClose();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      committing = false;
    }
  }

  function handleClose() {
    stopPolling();
    void rpc('import_txt_cancel').catch(() => {});
    onClose();
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/35"
    onclick={(e) => {
      if (e.target === e.currentTarget && !committing) handleClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !committing) {
        e.stopPropagation();
        handleClose();
      }
    }}
  >
    <div
      use:focusTrap
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      aria-label="导入 TXT 话术"
      class="flex h-full w-[480px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">导入 TXT 话术</h2>
          <p class="mt-0.5 text-[11px] text-muted">追加后自动保存，并重置目标类别和全部消息的发送进度</p>
        </div>
        <button
          type="button"
          onclick={handleClose}
          class="rounded-[4px] p-1.5 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
          aria-label="关闭"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="editorial-scroll flex flex-1 flex-col gap-3.5 overflow-y-auto p-5">
        <!-- File & Target Category Card -->
        <div class="card-elevated rounded-[6px] p-4 space-y-3">
          <div class="flex items-center justify-between gap-2">
            <div class="min-w-0">
              <div class="text-[11px] font-bold tracking-wider text-muted">已选文件</div>
              <div class="mt-0.5 truncate text-xs font-semibold text-ink">
                {pollData?.filename || (picking ? '等待选择文件…' : '未选择文件')}
              </div>
            </div>
            <button
              type="button"
              disabled={picking || committing}
              onclick={() => void startPick(false)}
              class="flex shrink-0 items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-50"
            >
              <FileUp class="h-3.5 w-3.5 text-muted" />
              <span>更换文件…</span>
            </button>
          </div>

          <div>
            <label for="import-cat" class="mb-1 block text-xs font-medium text-ink-soft">目标类别</label>
            <select
              id="import-cat"
              bind:value={targetCategory}
              disabled={committing}
              class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
            >
              {#each categories as cat}
                <option value={cat.id}>{cat.name}（{cat.count}）</option>
              {/each}
            </select>
          </div>
        </div>

        {#if pollData?.status === 'loading'}
          <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-2 rounded-[6px] py-12 text-xs text-muted">
            <Loader2 class="h-5 w-5 animate-spin text-valorant" />
            <span>正在读取文件并检查重复消息…</span>
          </div>
        {:else if pollData?.status === 'ready'}
          <!-- Duplicate Option & Summary -->
          <div class="card-elevated rounded-[6px] p-4 space-y-3">
            <div class="flex items-center justify-between gap-3">
              <div>
                <div class="text-xs font-semibold text-ink">跳过重复消息</div>
                <div class="mt-0.5 text-[11px] text-muted">与整个消息库和文件内较早的消息比较</div>
              </div>
              <ToggleSwitch
                checked={skipDuplicates}
                ariaLabel="跳过重复消息"
                onchange={(v) => (skipDuplicates = v)}
              />
            </div>

            <div class="grid grid-cols-3 gap-2 border-t border-hairline pt-3 text-center">
              <div class="rounded-[4px] bg-paper px-2 py-2">
                <div class="tabular font-mono text-sm font-bold text-ink">{pollData.total ?? 0}</div>
                <div class="text-[10.5px] text-muted">文件有效行</div>
              </div>
              <div class="rounded-[4px] bg-paper px-2 py-2">
                <div class="tabular font-mono text-sm font-bold text-amber">{pollData.duplicate_count ?? 0}</div>
                <div class="text-[10.5px] text-muted">检测到重复</div>
              </div>
              <div class="rounded-[4px] bg-valorant/10 px-2 py-2">
                <div class="tabular font-mono text-sm font-bold text-valorant">{appendCount}</div>
                <div class="text-[10.5px] text-valorant">将追加条目</div>
              </div>
            </div>
          </div>

          <!-- Preview Rows -->
          <div class="card-elevated flex min-h-0 flex-1 flex-col rounded-[6px] p-4">
            <div class="mb-2.5 flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">
                  前 {Math.min(5, pollData.total ?? 0)} 条预览
                </span>
              </div>
              <span class="text-[11px] text-muted">跳过 {skippedCount} 条</span>
            </div>

            <div class="editorial-scroll flex-1 space-y-2 overflow-y-auto pr-0.5">
              {#each pollData.preview ?? [] as row, i}
                {@const skipped = row.duplicate && skipDuplicates}
                <div class="flex items-start gap-2.5 rounded-[4px] border border-hairline bg-paper/70 px-3 py-2 text-xs {skipped ? 'opacity-60' : ''}">
                  <span class="tabular mt-0.5 font-mono text-[11px] text-muted">#{i + 1}</span>
                  <p class="min-w-0 flex-1 leading-relaxed text-ink {skipped ? 'line-through' : ''}">
                    {row.text}
                  </p>
                  {#if row.duplicate && skipDuplicates}
                    <span class="shrink-0 rounded-[2px] bg-canvas px-1.5 py-0.5 text-[10px] font-medium text-muted">
                      重复 · 跳过
                    </span>
                  {:else if row.duplicate}
                    <span class="shrink-0 rounded-[2px] bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:text-amber-300">
                      重复 · 保留
                    </span>
                  {:else}
                    <span class="shrink-0 rounded-[2px] bg-emerald-500/12 px-1.5 py-0.5 text-[10px] font-medium text-ready-ink">
                      追加
                    </span>
                  {/if}
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if error}
          <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
            {error}
          </div>
        {/if}

        <div class="mt-auto flex items-center justify-end gap-2 border-t border-hairline pt-4">
          <button
            type="button"
            disabled={committing}
            onclick={handleClose}
            class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
          >
            取消
          </button>
          <button
            type="button"
            disabled={committing || pollData?.status !== 'ready' || appendCount === 0}
            onclick={commit}
            class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-45"
          >
            {committing ? '正在追加…' : `追加 ${appendCount} 条`}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
