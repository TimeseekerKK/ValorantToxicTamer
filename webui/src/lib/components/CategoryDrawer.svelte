<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, Plus, Pencil, Trash2 } from 'lucide-svelte';
  import type { CategoryInfo } from '../types';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    activeFilter: string;
    onClose: () => void;
    onCreate: (name: string) => Promise<void>;
    onRename: (id: string, name: string) => Promise<void>;
    onDelete: (id: string) => Promise<void>;
  }

  let { open, categories, activeFilter, onClose, onCreate, onRename, onDelete }: Props = $props();

  let selectedId = $state('uncategorized');
  let nameInput = $state('');
  let error = $state('');
  let busy = $state(false);
  let composing = $state(false);

  let selectedCategory = $derived(categories.find((c) => c.id === selectedId));

  $effect(() => {
    if (open) {
      selectedId = activeFilter !== 'all' ? activeFilter : 'uncategorized';
      nameInput = '';
      error = '';
      busy = false;
    }
  });

  async function run(fn: () => Promise<void>) {
    if (busy || composing) return;
    busy = true;
    error = '';
    try {
      await fn();
      nameInput = '';
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/30 backdrop-blur-[1.5px]"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !composing) onClose();
    }}
  >
    <div
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      class="flex h-full w-[420px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">类别管理</h2>
          <p class="mt-0.5 text-[11px] text-muted">最多 40 个字符；删除类别后消息会移入「未分类」</p>
        </div>
        <button
          type="button"
          onclick={onClose}
          class="rounded-[4px] p-1.5 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
          aria-label="关闭"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="flex flex-1 flex-col gap-4 overflow-hidden p-5">
        <div class="card-elevated rounded-[6px] p-3.5">
          <label for="cat-name" class="mb-1.5 block text-xs font-semibold text-ink">新类别名称</label>
          <div class="flex gap-2">
            <input
              id="cat-name"
              bind:value={nameInput}
              oncompositionstart={() => (composing = true)}
              oncompositionend={() => (composing = false)}
              placeholder="输入名称以新建或重命名所选类别…"
              class="flex-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-sm text-ink placeholder:text-muted/60 focus:border-ink/70 focus:outline-none"
            />
            <button
              type="button"
              disabled={busy || !nameInput.trim()}
              onclick={() => run(() => onCreate(nameInput.trim()))}
              class="flex items-center gap-1 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3.5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-45"
            >
              <Plus class="h-3.5 w-3.5" />
              <span>新建</span>
            </button>
          </div>
        </div>

        {#if error}
          <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
            {error}
          </div>
        {/if}

        <div class="editorial-scroll flex-1 space-y-1.5 overflow-y-auto pr-1">
          {#each categories as cat}
            <button
              type="button"
              onclick={() => (selectedId = cat.id)}
              class="flex w-full items-center justify-between rounded-[4px] border px-3 py-2 text-left text-xs transition-all {selectedId === cat.id
                ? 'border-valorant bg-valorant/[0.08] font-semibold text-ink shadow-2xs'
                : 'border-hairline bg-surface text-ink hover:border-hairline-strong'}"
            >
              <span class="min-w-0 truncate pr-2">{cat.name}</span>
              <span class="tabular shrink-0 font-mono text-[11px] text-muted">{cat.count} 条{cat.builtin ? ' · 内置' : ''}</span>
            </button>
          {/each}
        </div>

        <div class="flex items-center justify-between border-t border-hairline pt-4">
          <div class="flex items-center gap-2">
            <button
              type="button"
              disabled={busy || !selectedCategory || selectedCategory.builtin || !nameInput.trim()}
              onclick={() => run(() => onRename(selectedId, nameInput.trim()))}
              class="flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-40"
            >
              <Pencil class="h-3 w-3" />
              <span>重命名</span>
            </button>
            <button
              type="button"
              disabled={busy || !selectedCategory || selectedCategory.builtin}
              onclick={() =>
                run(async () => {
                  await onDelete(selectedId);
                  selectedId = 'uncategorized';
                })}
              class="flex items-center gap-1 rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-1.5 text-xs font-medium text-valorant hover:bg-valorant/18 disabled:opacity-40"
            >
              <Trash2 class="h-3 w-3" />
              <span>删除所选</span>
            </button>
          </div>
          <button
            type="button"
            onclick={onClose}
            class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
          >
            关闭
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
