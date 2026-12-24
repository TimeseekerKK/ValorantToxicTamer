<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, RotateCcw } from 'lucide-svelte';
  import type { CategoryInfo, WheelPresetsState } from '../types';
  import { rpc } from '../bridge';
  import { focusTrap } from '../focus_trap';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    onClose: () => void;
    onSaved: () => Promise<void>;
  }

  let { open, categories, onClose, onSaved }: Props = $props();

  const SLOT_DIRS = ['正上', '右上', '右下', '正下', '左下', '左上'];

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

  let duplicateIds = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const s of slots) {
      if (!s) continue;
      counts.set(s, (counts.get(s) ?? 0) + 1);
    }
    const dups = new Set<string>();
    for (const [id, c] of counts.entries()) {
      if (c > 1) dups.add(id);
    }
    return dups;
  });

  let hasDuplicates = $derived(duplicateIds.size > 0);

  let hasSparseGap = $derived.by(() => {
    let seenEmpty = false;
    for (const s of slots) {
      if (!s) {
        seenEmpty = true;
      } else if (seenEmpty) {
        return true;
      }
    }
    return false;
  });

  let filledPositions = $derived.by(() => {
    const filled = slots
      .map((id) => ({ id, name: categories.find((c) => c.id === id)?.name ?? '' }))
      .filter((x) => x.id !== '');
    return filled;
  });

  function miniPos(idx: number, total: number): [number, number] {
    const angle = ((idx * (360 / Math.max(total, 1)) - 90) * Math.PI) / 180;
    return [56 + 38 * Math.cos(angle), 56 + 38 * Math.sin(angle)];
  }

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
    class="fixed inset-0 z-40 flex justify-end bg-ink/35"
    onclick={(e) => {
      if (e.target === e.currentTarget && !saving) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !saving) {
        e.stopPropagation();
        onClose();
      }
    }}
  >
    <div
      use:focusTrap
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      aria-label="轮盘预设"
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

            <!-- Compact Live Direction Preview -->
            <div class="mb-3 flex items-center gap-3 rounded-[4px] border border-hairline bg-paper/70 px-3 py-2">
              <svg viewBox="0 0 112 112" class="h-[88px] w-[88px] shrink-0">
                <circle cx="56" cy="56" r="42" fill="none" stroke="var(--color-hairline-strong)" stroke-width="1" stroke-dasharray="3 3" />
                <circle cx="56" cy="56" r="14" fill="var(--color-wheel-hub)" stroke="var(--color-hairline-strong)" stroke-width="1" />
                <text x="56" y="59" text-anchor="middle" fill="var(--color-muted)" class="text-[8px] font-medium">全部</text>
                {#each filledPositions as item, i}
                  {@const [cx, cy] = miniPos(i, filledPositions.length)}
                  <circle cx={cx} cy={cy} r="9" fill={duplicateIds.has(item.id) ? '#D97706' : '#FF4655'} />
                  <text x={cx} y={cy + 3} text-anchor="middle" fill="#FFFFFF" class="text-[9px] font-bold">{i + 1}</text>
                {/each}
              </svg>
              <div class="min-w-0 flex-1 text-[11px] leading-relaxed text-muted">
                {#if filledPositions.length === 0}
                  当前未指定槽位，将自动展示前 6 个非空类别。
                {:else}
                  <div class="font-medium text-ink-soft">实际顺时针顺序（{filledPositions.length} 项）</div>
                  <div class="mt-0.5 truncate text-ink">
                    {filledPositions.map((p, i) => `${i + 1}.${p.name}`).join(' → ')}
                  </div>
                {/if}
              </div>
            </div>

            <div class="grid grid-cols-2 gap-3">
              {#each slots as _, idx}
                {@const isDup = slots[idx] !== '' && duplicateIds.has(slots[idx])}
                <div class="rounded-[4px] border p-2.5 transition-colors {isDup ? 'border-amber-600/60 bg-amber-500/8' : 'border-hairline bg-paper/70'}">
                  <div class="mb-1.5 flex items-center gap-1.5">
                    <span class="tabular flex h-4 w-4 items-center justify-center rounded-[2px] bg-ink font-mono text-[10px] font-bold text-paper">
                      {idx + 1}
                    </span>
                    <span class="text-[11px] font-medium text-ink-soft">{SLOT_DIRS[idx]}</span>
                    {#if isDup}
                      <span class="ml-auto text-[10px] font-semibold text-amber-700 dark:text-amber-300">重复</span>
                    {/if}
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

          {#if hasSparseGap}
            <div class="rounded-[4px] border border-hairline-strong bg-paper px-3 py-2 text-[11px] text-muted">
              保存时会自动省略空槽位并按顺序顺时针排列。
            </div>
          {/if}

          {#if hasDuplicates}
            <div class="rounded-[4px] border border-amber-600/35 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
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
