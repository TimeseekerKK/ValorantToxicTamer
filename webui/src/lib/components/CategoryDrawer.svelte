<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, Plus, Pencil, Trash2, Check } from 'lucide-svelte';
  import type { CategoryInfo } from '../types';
  import { focusTrap } from '../focus_trap';
  import { isImeEvent } from '../list_logic';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    onClose: () => void;
    onCreate: (name: string) => Promise<void>;
    onRename: (id: string, name: string) => Promise<void>;
    onDelete: (id: string) => Promise<void>;
  }

  let { open, categories, onClose, onCreate, onRename, onDelete }: Props = $props();

  let newName = $state('');
  let editingId = $state<string | null>(null);
  let editingName = $state('');
  let confirmDeleteId = $state<string | null>(null);
  let error = $state('');
  let busy = $state(false);
  let composing = $state(false);

  $effect(() => {
    if (open) {
      newName = '';
      editingId = null;
      editingName = '';
      confirmDeleteId = null;
      error = '';
      busy = false;
    }
  });

  async function runCreate(e?: Event) {
    e?.preventDefault();
    const trimmed = newName.trim();
    if (busy || composing || !trimmed) return;
    busy = true;
    error = '';
    try {
      await onCreate(trimmed);
      newName = '';
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  function startRename(cat: CategoryInfo) {
    confirmDeleteId = null;
    editingId = cat.id;
    editingName = cat.name;
    error = '';
  }

  async function submitRename(id: string) {
    const trimmed = editingName.trim();
    if (busy || composing || !trimmed) return;
    busy = true;
    error = '';
    try {
      await onRename(id, trimmed);
      editingId = null;
      editingName = '';
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function submitDelete(id: string) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      await onDelete(id);
      confirmDeleteId = null;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  function onOverlayKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      if (isImeEvent(e, composing)) return;
      if (editingId) {
        editingId = null;
        return;
      }
      if (confirmDeleteId) {
        confirmDeleteId = null;
        return;
      }
      onClose();
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/35"
    onclick={(e) => {
      if (e.target === e.currentTarget && !busy) onClose();
    }}
    onkeydown={onOverlayKeyDown}
  >
    <div
      use:focusTrap
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      aria-label="类别管理"
      class="flex h-full w-[440px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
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
        <form onsubmit={runCreate} class="card-elevated rounded-[6px] p-3.5">
          <div class="mb-1.5 flex items-center justify-between">
            <label for="cat-name" class="text-xs font-semibold text-ink">新建类别</label>
            <span class="tabular font-mono text-[10.5px] text-muted">{newName.trim().length} / 40</span>
          </div>
          <div class="flex gap-2">
            <input
              id="cat-name"
              data-autofocus
              maxlength="40"
              bind:value={newName}
              oncompositionstart={() => (composing = true)}
              oncompositionend={() => (composing = false)}
              placeholder="输入新类别名称并按回车…"
              class="flex-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-sm text-ink placeholder:text-muted/60 focus:border-ink/70 focus:outline-none"
            />
            <button
              type="submit"
              disabled={busy || !newName.trim()}
              class="flex shrink-0 items-center gap-1 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3.5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-45"
            >
              <Plus class="h-3.5 w-3.5" />
              <span>新建</span>
            </button>
          </div>
        </form>

        {#if error}
          <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
            {error}
          </div>
        {/if}

        <div class="editorial-scroll flex-1 space-y-1.5 overflow-y-auto pr-1">
          {#each categories as cat (cat.id)}
            {#if editingId === cat.id}
              <form
                onsubmit={(e) => {
                  e.preventDefault();
                  void submitRename(cat.id);
                }}
                class="flex items-center gap-1.5 rounded-[4px] border border-valorant bg-surface px-2.5 py-1.5 shadow-2xs"
              >
                <input
                  maxlength="40"
                  bind:value={editingName}
                  oncompositionstart={() => (composing = true)}
                  oncompositionend={() => (composing = false)}
                  class="min-w-0 flex-1 rounded-[3px] border border-hairline-strong bg-paper px-2 py-1 text-xs text-ink focus:border-ink/70 focus:outline-none"
                  aria-label="重命名类别"
                />
                <span class="tabular shrink-0 font-mono text-[10px] text-muted">{editingName.trim().length}/40</span>
                <button
                  type="submit"
                  disabled={busy || !editingName.trim()}
                  class="rounded-[3px] bg-valorant p-1 text-white hover:bg-valorant-dark disabled:opacity-45"
                  title="确认重命名"
                  aria-label="确认重命名"
                >
                  <Check class="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onclick={() => (editingId = null)}
                  class="rounded-[3px] p-1 text-muted hover:bg-surface-hover hover:text-ink"
                  title="取消"
                  aria-label="取消"
                >
                  <X class="h-3.5 w-3.5" />
                </button>
              </form>
            {:else if confirmDeleteId === cat.id}
              <div class="flex items-center justify-between gap-2 rounded-[4px] border border-valorant/50 bg-valorant/8 px-3 py-2 text-xs">
                <span class="min-w-0 flex-1 truncate text-ink">
                  删除「{cat.name}」？{#if cat.count > 0}<span class="text-muted">（{cat.count} 条移入未分类）</span>{/if}
                </span>
                <div class="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onclick={() => (confirmDeleteId = null)}
                    class="rounded-[3px] border border-hairline-strong bg-surface px-2 py-1 text-[11px] text-ink hover:bg-surface-hover"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onclick={() => void submitDelete(cat.id)}
                    class="rounded-[3px] bg-valorant px-2 py-1 text-[11px] font-semibold text-white hover:bg-valorant-dark disabled:opacity-50"
                  >
                    删除
                  </button>
                </div>
              </div>
            {:else}
              <div class="group flex items-center justify-between gap-2 rounded-[4px] border border-hairline bg-surface px-3 py-2 text-xs transition-colors hover:border-hairline-strong">
                <div class="flex min-w-0 flex-1 items-center gap-2">
                  <span class="min-w-0 truncate font-medium text-ink" title={cat.name}>{cat.name}</span>
                  {#if cat.builtin}
                    <span class="shrink-0 rounded-[2px] border border-hairline bg-paper px-1.5 py-0.5 text-[10px] text-muted">内置</span>
                  {/if}
                </div>
                <div class="flex shrink-0 items-center gap-1">
                  <span class="tabular mr-1 font-mono text-[11px] text-muted">{cat.count} 条</span>
                  {#if !cat.builtin}
                    <button
                      type="button"
                      disabled={busy}
                      onclick={() => startRename(cat)}
                      class="rounded-[3px] p-1 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
                      title="重命名"
                      aria-label={`重命名 ${cat.name}`}
                    >
                      <Pencil class="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onclick={() => {
                        editingId = null;
                        confirmDeleteId = cat.id;
                      }}
                      class="rounded-[3px] p-1 text-muted transition-colors hover:bg-valorant/12 hover:text-valorant"
                      title="删除"
                      aria-label={`删除 ${cat.name}`}
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                    </button>
                  {/if}
                </div>
              </div>
            {/if}
          {/each}
        </div>

        <div class="flex items-center justify-end border-t border-hairline pt-4">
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
