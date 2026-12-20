<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, Trash2 } from 'lucide-svelte';
  import type { CategoryInfo, PreviewItem } from '../types';

  interface Props {
    open: boolean;
    editing: PreviewItem | null;
    defaultCategory: string;
    categories: CategoryInfo[];
    onClose: () => void;
    onSave: (text: string, category: string, row?: number) => Promise<void>;
    onDelete: (row: number) => void;
  }

  let { open, editing, defaultCategory, categories, onClose, onSave, onDelete }: Props = $props();

  let text = $state('');
  let category = $state('uncategorized');
  let error = $state('');
  let saving = $state(false);
  let composing = $state(false);
  let inputEl = $state<HTMLInputElement | null>(null);

  $effect(() => {
    if (open) {
      text = editing ? editing.text : '';
      category = editing
        ? editing.category
        : defaultCategory !== 'all'
          ? defaultCategory
          : 'uncategorized';
      error = '';
      saving = false;
      requestAnimationFrame(() => inputEl?.focus());
    }
  });

  async function submit(e?: Event) {
    e?.preventDefault();
    if (composing || saving) return;
    const trimmed = text.trim();
    if (!trimmed) {
      error = '请输入非空消息内容';
      return;
    }
    saving = true;
    error = '';
    try {
      await onSave(trimmed, category, editing?.row);
      onClose();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape' && !composing) {
      e.stopPropagation();
      onClose();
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
    onkeydown={onKeyDown}
  >
    <div
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      class="flex h-full w-[420px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">{editing ? '编辑消息' : '新增消息'}</h2>
          <p class="mt-0.5 text-[11px] text-muted">单行文本，保存后自动同步到本地消息库</p>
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

      <form onsubmit={submit} class="flex flex-1 flex-col gap-4 p-5">
        <div class="card-elevated rounded-[6px] p-4 space-y-4">
          <div>
            <label for="msg-text" class="mb-1.5 block text-xs font-semibold text-ink">消息内容</label>
            <input
              id="msg-text"
              bind:this={inputEl}
              bind:value={text}
              oncompositionstart={() => (composing = true)}
              oncompositionend={() => (composing = false)}
              placeholder="输入要在游戏内发送的消息…"
              class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-2 text-sm text-ink placeholder:text-muted/60 focus:border-ink/70 focus:outline-none"
            />
          </div>

          <div>
            <label for="msg-cat" class="mb-1.5 block text-xs font-semibold text-ink">所属类别</label>
            <select
              id="msg-cat"
              bind:value={category}
              class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-2 text-sm text-ink focus:border-ink/70 focus:outline-none"
            >
              {#each categories as cat}
                <option value={cat.id}>{cat.name}（{cat.count}）</option>
              {/each}
            </select>
          </div>
        </div>

        {#if error}
          <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
            {error}
          </div>
        {/if}

        <div class="mt-auto flex items-center justify-between border-t border-hairline pt-4">
          {#if editing}
            <button
              type="button"
              onclick={() => {
                const row = editing.row;
                onClose();
                onDelete(row);
              }}
              class="flex items-center gap-1.5 rounded-[4px] border border-valorant/35 bg-valorant/10 px-3 py-1.5 text-xs font-medium text-valorant transition-colors hover:bg-valorant/15"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>删除消息</span>
            </button>
          {:else}
            <span></span>
          {/if}

          <div class="flex items-center gap-2">
            <button
              type="button"
              onclick={onClose}
              class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={saving}
              class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 active:translate-y-[0.5px] disabled:opacity-50"
            >
              {saving ? '保存中…' : '保存'}
            </button>
          </div>
        </div>
      </form>
    </div>
  </div>
{/if}
