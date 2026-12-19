<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, RotateCcw } from 'lucide-svelte';
  import type { CategoryInfo, WheelPresetsState } from '../types';
  import { rpc } from '../bridge';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    onClose: () => void;
    onSaved: () => Promise<void>;
  }

  let { open, categories, onClose, onSaved }: Props = $props();

  let loading = $state(false);
  let saving = $state(false);
  let error = $state('');
  let enabled = $state(true);
  let slots = $state<string[]>(['', '', '', '', '', '']);

  $effect(() => {
    if (open) {
      void load();
    }
  });

  async function load() {
    loading = true;
    error = '';
    try {
      const res = await rpc<WheelPresetsState>('get_wheel_presets');
      enabled = res.enabled;
      slots = Array.from({ length: 6 }, (_, i) => res.categories[i] ?? '');
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  let hasDuplicates = $derived.by(() => {
    const filled = slots.filter((s) => s !== '');
    return new Set(filled).size !== filled.length;
  });

  async function save() {
    if (saving || loading) return;
    if (hasDuplicates) {
      error = '预设类别不能重复，请调整后再保存';
      return;
    }
    saving = true;
    error = '';
    try {
      await rpc('save_wheel_presets', {
        enabled,
        categories: slots.filter((s) => s !== ''),
      });
      await onSaved();
      onClose();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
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
      if (e.key === 'Escape') onClose();
    }}
  >
    <div
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      class="flex h-full w-[440px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">轮盘预设</h2>
          <p class="mt-0.5 text-[11px] text-muted">从正上方顺时针排列，不可重复；留空时自动展示前六个非空类别</p>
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

      <div class="editorial-scroll flex flex-1 flex-col gap-4 overflow-y-auto p-5">
        {#if loading}
          <div class="py-12 text-center text-xs text-muted">正在读取轮盘预设…</div>
        {:else}
          <div class="card-elevated flex items-center justify-between rounded-[6px] p-4">
            <div>
              <div class="text-xs font-semibold text-ink">启用左 Alt 浮动轮盘</div>
              <div class="mt-0.5 text-[11px] text-muted">游戏内按住左 Alt 快速呼出扇形轮盘切换类别</div>
            </div>
            <ToggleSwitch
              checked={enabled}
              ariaLabel="启用左 Alt 浮动轮盘"
              onchange={(v) => (enabled = v)}
            />
          </div>

          <div class="card-elevated rounded-[6px] p-4">
            <div class="mb-3 flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">顺时针扇区槽位 (1–6)</span>
              </div>
              <button
                type="button"
                onclick={() => (slots = ['', '', '', '', '', ''])}
                class="flex items-center gap-1 rounded-[3px] px-2 py-0.5 text-[11px] text-muted transition-colors hover:bg-surface-hover hover:text-ink"
              >
                <RotateCcw class="h-3 w-3" />
                <span>全部留空</span>
              </button>
            </div>

            <div class="grid grid-cols-2 gap-3">
              {#each slots as _, idx}
                <div class="rounded-[4px] border border-hairline bg-paper/70 p-2.5">
                  <div class="mb-1.5 flex items-center gap-1.5">
                    <span class="tabular flex h-4 w-4 items-center justify-center rounded-[2px] bg-ink font-mono text-[10px] font-bold text-white">
                      {idx + 1}
                    </span>
                    <span class="text-[11px] font-medium text-ink-soft">槽位 {idx + 1}</span>
                  </div>
                  <select
                    bind:value={slots[idx]}
                    class="w-full rounded-[4px] border border-hairline-strong bg-surface px-2 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
                  >
                    <option value="">（空）</option>
                    {#each categories as cat}
                      <option value={cat.id}>{cat.name}（{cat.count}）</option>
                    {/each}
                  </select>
                </div>
              {/each}
            </div>
          </div>

          {#if hasDuplicates}
            <div class="rounded-[4px] border border-amber-600/35 bg-amber-500/10 px-3 py-2 text-xs text-amber-800">
              检测到重复类别，请调整后再保存。
            </div>
          {/if}

          {#if error}
            <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
              {error}
            </div>
          {/if}
        {/if}

        <div class="mt-auto flex items-center justify-end gap-2 border-t border-hairline pt-4">
          <button
            type="button"
            onclick={onClose}
            class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving || loading || hasDuplicates}
            onclick={save}
            class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-50"
          >
            {saving ? '保存中…' : '保存预设'}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
