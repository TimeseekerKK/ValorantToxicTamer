<script lang="ts">
  import {
    ArrowLeft,
    Check,
    ChevronLeft,
    ChevronRight,
    Copy,
    FolderUp,
    Loader2,
    RefreshCw,
    Search,
    Sparkles,
    AlertTriangle,
  } from 'lucide-svelte';
  import type {
    PackImportReport,
    PackPreviewPage,
    PackPreviewState,
    PacksHubState,
    Snapshot,
  } from '../types';
  import { rpc } from '../bridge';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    preview: PackPreviewState;
    onBack?: () => void;
    onRepickLocal?: () => void;
    onStateUpdate: (next: PacksHubState) => void;
    onImported: (snapshot: Snapshot, report: PackImportReport, packName: string) => void;
    onToast: (kind: 'success' | 'error' | 'info', text: string) => void;
  }

  let { preview, onBack, onRepickLocal, onStateUpdate, onImported, onToast }: Props = $props();

  const PAGE_SIZE = 50;

  let activeCategory = $state<number | null>(null);
  let searchQuery = $state('');
  let onlyNew = $state(false);
  let pageOffset = $state(0);
  let pageData = $state<PackPreviewPage | null>(null);
  let pageLoading = $state(false);
  let pageError = $state('');

  let selectedCategories = $state<number[]>([]);
  let conflictStrategy = $state<'merge' | 'rename'>('merge');
  let skipDuplicates = $state(true);
  let applyWheel = $state(false);
  let importing = $state(false);
  let importError = $state('');
  let lastPackKey = '';
  let pageSeq = 0;

  $effect(() => {
    if (preview.status !== 'ready' || !preview.meta || !preview.categories) {
      pageData = null;
      return;
    }
    const key = `${preview.source}:${preview.meta.id}:${preview.meta.pack_version}:${preview.categories.length}:${preview.total_messages}`;
    if (key !== lastPackKey) {
      lastPackKey = key;
      activeCategory = null;
      searchQuery = '';
      onlyNew = false;
      pageOffset = 0;
      selectedCategories = preview.categories.map((c) => c.index);
      conflictStrategy = 'merge';
      skipDuplicates = true;
      applyWheel = false;
      importError = '';
    }
  });

  $effect(() => {
    if (preview.status !== 'ready') return;
    const cat = activeCategory;
    const q = searchQuery;
    const only = onlyNew;
    const off = pageOffset;
    void fetchPage(cat, q, only, off);
  });

  async function fetchPage(
    categoryIndex: number | null,
    query: string,
    only: boolean,
    offset: number,
  ) {
    const seq = ++pageSeq;
    pageLoading = true;
    pageError = '';
    try {
      const res = await rpc<PackPreviewPage>('packs_preview_page', {
        category_index: categoryIndex,
        query,
        only_new: only,
        offset,
        limit: PAGE_SIZE,
      });
      if (seq !== pageSeq) return;
      pageData = res;
    } catch (err) {
      if (seq !== pageSeq) return;
      pageError = err instanceof Error ? err.message : String(err);
    } finally {
      if (seq === pageSeq) pageLoading = false;
    }
  }

  function toggleCategorySelection(index: number) {
    if (selectedCategories.includes(index)) {
      selectedCategories = selectedCategories.filter((i) => i !== index);
    } else {
      selectedCategories = [...selectedCategories, index].sort((a, b) => a - b);
    }
  }

  let selectedStats = $derived.by(() => {
    const cats = preview.categories ?? [];
    const chosen = cats.filter((c) => selectedCategories.includes(c.index));
    const total = chosen.reduce((sum, c) => sum + c.message_count, 0);
    const duplicates = chosen.reduce((sum, c) => sum + c.duplicate_count, 0);
    const added = skipDuplicates ? Math.max(0, total - duplicates) : total;
    const conflicts = chosen.filter((c) => c.conflict).length;
    return {
      categoryCount: chosen.length,
      total,
      duplicates,
      added,
      conflicts,
    };
  });

  let totalPages = $derived(
    pageData ? Math.max(1, Math.ceil(pageData.total / PAGE_SIZE)) : 1,
  );
  let currentPage = $derived(Math.floor(pageOffset / PAGE_SIZE) + 1);

  async function refreshStale() {
    try {
      const next = await rpc<PacksHubState>('packs_preview_refresh');
      onStateUpdate(next);
      await fetchPage(activeCategory, searchQuery, onlyNew, pageOffset);
      onToast('info', '已按当前本地消息库重新比对重复项');
    } catch (err) {
      onToast('error', err instanceof Error ? err.message : String(err));
    }
  }

  async function copyIntro() {
    if (!preview.share_intro) return;
    try {
      await navigator.clipboard.writeText(preview.share_intro);
      onToast('success', '已复制语录包分享介绍');
    } catch {
      onToast('error', '复制失败，请手动选中复制');
    }
  }

  async function commitImport() {
    if (importing || selectedCategories.length === 0) return;
    importing = true;
    importError = '';
    try {
      const res = await rpc<{
        report: PackImportReport;
        state: PacksHubState;
        snapshot: Snapshot;
      }>('packs_import_commit', {
        selected_categories: selectedCategories,
        conflict: conflictStrategy,
        skip_duplicates: skipDuplicates,
        apply_wheel: applyWheel,
      });
      onStateUpdate(res.state);
      onImported(res.snapshot, res.report, preview.meta?.name ?? '语录包');
      await fetchPage(activeCategory, searchQuery, onlyNew, pageOffset);
    } catch (err) {
      importError = err instanceof Error ? err.message : String(err);
    } finally {
      importing = false;
    }
  }
</script>

<div class="flex min-h-0 flex-1 flex-col gap-3">
  {#if preview.status === 'loading'}
    <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-2.5 rounded-[6px] py-16 text-xs text-muted">
      <Loader2 class="h-5 w-5 animate-spin text-valorant" />
      <span>正在加载并校验「{preview.label ?? '语录包'}」…</span>
      {#if onBack}
        <button
          type="button"
          onclick={onBack}
          class="mt-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1 text-xs text-ink hover:bg-surface-hover"
        >
          取消并返回
        </button>
      {/if}
    </div>
  {:else if preview.status === 'error'}
    <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-3 rounded-[6px] p-6 text-center">
      <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3.5 py-2.5 text-xs font-medium text-valorant">
        {preview.error ?? '语录包加载或校验失败'}
      </div>
      <div class="flex items-center gap-2">
        {#if onBack}
          <button
            type="button"
            onclick={onBack}
            class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
          >
            返回列表
          </button>
        {/if}
        {#if onRepickLocal}
          <button
            type="button"
            onclick={onRepickLocal}
            class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
          >
            重新选择文件…
          </button>
        {/if}
      </div>
    </div>
  {:else if preview.status === 'ready' && preview.meta && preview.categories}
    <!-- Header Metadata Card -->
    <div class="card-elevated rounded-[6px] p-3.5 space-y-2.5">
      <div class="flex items-start justify-between gap-3">
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-2">
            {#if onBack}
              <button
                type="button"
                onclick={onBack}
                class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2 py-0.5 text-[11px] font-medium text-ink-soft hover:bg-surface-hover hover:text-ink"
              >
                <ArrowLeft class="h-3 w-3" />
                <span>返回</span>
              </button>
            {/if}
            <h3 class="truncate text-sm font-bold text-ink">{preview.meta.name}</h3>
            <span class="rounded-[3px] border border-hairline bg-paper px-1.5 py-0.5 font-mono text-[10px] text-muted">
              v{preview.meta.pack_version}
            </span>
            <span class="rounded-[3px] bg-canvas px-1.5 py-0.5 text-[10px] font-medium text-ink-soft">
              {preview.source === 'online' ? '在线精选' : '本地文件'}
            </span>
          </div>
          <div class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted">
            <span>作者：{preview.meta.author}</span>
            {#if preview.meta.updated_at}
              <span>更新：{preview.meta.updated_at}</span>
            {/if}
            <span>{preview.categories.length} 个分类 · 共 {preview.total_messages ?? 0} 条</span>
          </div>
          {#if preview.meta.description}
            <p class="mt-1.5 text-xs leading-relaxed text-ink-soft">{preview.meta.description}</p>
          {/if}
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          {#if preview.share_intro}
            <button
              type="button"
              onclick={() => void copyIntro()}
              class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover"
              title="复制纯文本分享介绍"
            >
              <Copy class="h-3 w-3 text-muted" />
              <span>复制介绍</span>
            </button>
          {/if}
          {#if onRepickLocal}
            <button
              type="button"
              onclick={onRepickLocal}
              class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover"
            >
              <FolderUp class="h-3 w-3 text-muted" />
              <span>更换文件</span>
            </button>
          {/if}
        </div>
      </div>

      {#if preview.meta.tags.length > 0}
        <div class="flex flex-wrap gap-1.5">
          {#each preview.meta.tags as tag}
            <span class="rounded-full border border-valorant/25 bg-valorant/8 px-2 py-0.5 text-[10.5px] font-medium text-valorant">
              #{tag}
            </span>
          {/each}
        </div>
      {/if}

      {#if preview.stale}
        <div class="flex items-center justify-between gap-2 rounded-[4px] border border-amber-500/40 bg-amber-500/10 px-3 py-1.5 text-[11px] text-amber-800 dark:text-amber-300">
          <span class="flex items-center gap-1.5">
            <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
            <span>预览期间本地消息库发生变化，请先刷新比对后再导入。</span>
          </span>
          <button
            type="button"
            onclick={() => void refreshStale()}
            class="inline-flex shrink-0 items-center gap-1 rounded-[3px] border border-amber-600/35 bg-surface px-2 py-0.5 text-[11px] font-medium text-ink hover:bg-surface-hover"
          >
            <RefreshCw class="h-3 w-3" />
            <span>刷新比对</span>
          </button>
        </div>
      {/if}
    </div>

    <!-- Category Selection & Filter Chips -->
    <div class="card-elevated rounded-[6px] p-3 space-y-2">
      <div class="flex items-center justify-between gap-2 text-[11px]">
        <span class="font-bold tracking-wider text-ink-soft">
          预览分类与导入范围（勾选要导入的分类）
        </span>
        <div class="flex items-center gap-2 text-muted">
          <button
            type="button"
            onclick={() => (selectedCategories = preview.categories!.map((c) => c.index))}
            class="hover:text-ink"
          >
            全选
          </button>
          <span>·</span>
          <button
            type="button"
            onclick={() => (selectedCategories = [])}
            class="hover:text-ink"
          >
            清空
          </button>
        </div>
      </div>

      <div class="flex flex-wrap gap-1.5">
        <button
          type="button"
          onclick={() => {
            activeCategory = null;
            pageOffset = 0;
          }}
          class="rounded-[4px] border px-2.5 py-1 text-[11px] font-medium transition-colors {activeCategory === null
            ? 'border-ink/30 bg-ink text-paper'
            : 'border-hairline-strong bg-surface text-ink-soft hover:bg-surface-hover hover:text-ink'}"
        >
          全部 ({preview.total_messages ?? 0})
        </button>

        {#each preview.categories as cat}
          {@const checked = selectedCategories.includes(cat.index)}
          {@const viewing = activeCategory === cat.index}
          <div
            class="inline-flex items-center overflow-hidden rounded-[4px] border transition-colors {viewing
              ? 'border-valorant/50 bg-valorant/10'
              : checked
                ? 'border-hairline-strong bg-surface'
                : 'border-hairline bg-paper/60 opacity-60'}"
          >
            <button
              type="button"
              onclick={() => toggleCategorySelection(cat.index)}
              class="flex h-full items-center border-r border-hairline px-1.5 py-1 text-muted hover:text-ink"
              title={checked ? '取消导入此分类' : '勾选导入此分类'}
              aria-label={checked ? `取消导入分类 ${cat.name}` : `勾选导入分类 ${cat.name}`}
            >
              <span
                class="flex h-3.5 w-3.5 items-center justify-center rounded-[2px] border {checked
                  ? 'border-valorant bg-valorant text-white'
                  : 'border-hairline-strong bg-paper'}"
              >
                {#if checked}
                  <Check class="h-2.5 w-2.5" />
                {/if}
              </span>
            </button>
            <button
              type="button"
              onclick={() => {
                activeCategory = cat.index;
                pageOffset = 0;
              }}
              class="flex items-center gap-1.5 px-2 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover/70"
            >
              <span>{cat.name}</span>
              <span class="tabular font-mono text-[10px] text-muted">({cat.message_count})</span>
              {#if cat.conflict}
                <span class="rounded-[2px] bg-amber-500/15 px-1 py-0.2 text-[9.5px] font-semibold text-amber-800 dark:text-amber-300">
                  同名
                </span>
              {/if}
            </button>
          </div>
        {/each}
      </div>
    </div>

    <!-- Search & Full Message Content Preview -->
    <div class="card-elevated flex min-h-0 flex-1 flex-col rounded-[6px] p-3">
      <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <div class="relative min-w-[200px] flex-1">
          <Search class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-muted" />
          <input
            type="text"
            bind:value={searchQuery}
            oninput={() => (pageOffset = 0)}
            placeholder="在语录包内搜索关键词审阅内容…"
            class="w-full rounded-[4px] border border-hairline-strong bg-surface py-1.5 pr-3 pl-8 text-xs text-ink placeholder:text-muted/75 focus:border-ink/70 focus:outline-none"
          />
        </div>

        <label class="flex cursor-pointer items-center gap-2 text-[11px] text-ink-soft select-none">
          <ToggleSwitch
            checked={onlyNew}
            ariaLabel="仅看新增消息"
            onchange={(v) => {
              onlyNew = v;
              pageOffset = 0;
            }}
          />
          <span>仅看新增</span>
        </label>
      </div>

      {#if pageError}
        <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs text-valorant">
          {pageError}
        </div>
      {:else if pageLoading && !pageData}
        <div class="flex flex-1 items-center justify-center gap-2 py-8 text-xs text-muted">
          <Loader2 class="h-4 w-4 animate-spin text-valorant" />
          <span>正在加载语录内容…</span>
        </div>
      {:else if pageData && pageData.items.length === 0}
        <div class="flex flex-1 items-center justify-center py-8 text-xs text-muted">
          当前筛选条件下没有可预览的消息
        </div>
      {:else if pageData}
        <div class="editorial-scroll flex-1 space-y-1.5 overflow-y-auto pr-1">
          {#each pageData.items as item (item.row)}
            {@const catSelected = selectedCategories.includes(item.category_index)}
            {@const willSkip = !catSelected || (item.duplicate && skipDuplicates)}
            <div
              class="flex items-start gap-2 rounded-[4px] border border-hairline bg-paper/75 px-2.5 py-1.5 text-xs {willSkip
                ? 'opacity-55'
                : ''}"
            >
              <span class="tabular mt-0.5 w-8 shrink-0 font-mono text-[10.5px] text-muted">
                #{item.row}
              </span>
              <div class="min-w-0 flex-1">
                <p class="break-words leading-relaxed text-ink {willSkip ? 'line-through' : ''}">
                  {item.text}
                </p>
              </div>
              <span class="shrink-0 rounded-[2px] border border-hairline bg-surface px-1.5 py-0.5 text-[10px] text-muted">
                {item.category_name}
              </span>
              {#if !catSelected}
                <span class="shrink-0 rounded-[2px] bg-canvas px-1.5 py-0.5 text-[10px] text-muted">
                  不导入
                </span>
              {:else if item.duplicate && skipDuplicates}
                <span class="shrink-0 rounded-[2px] bg-canvas px-1.5 py-0.5 text-[10px] text-muted">
                  重复 · 跳过
                </span>
              {:else if item.duplicate}
                <span class="shrink-0 rounded-[2px] bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:text-amber-300">
                  重复 · 保留
                </span>
              {:else}
                <span class="shrink-0 rounded-[2px] bg-emerald-500/12 px-1.5 py-0.5 text-[10px] font-medium text-ready-ink">
                  新增
                </span>
              {/if}
            </div>
          {/each}
        </div>

        <div class="mt-2 flex items-center justify-between border-t border-hairline pt-2 text-[11px] text-muted">
          <span>共匹配 {pageData.total} 条 · 第 {currentPage} / {totalPages} 页</span>
          <div class="flex items-center gap-1.5">
            <button
              type="button"
              disabled={pageOffset === 0 || pageLoading}
              onclick={() => (pageOffset = Math.max(0, pageOffset - PAGE_SIZE))}
              class="inline-flex items-center gap-0.5 rounded-[3px] border border-hairline-strong bg-surface px-2 py-0.5 text-ink hover:bg-surface-hover disabled:opacity-40"
            >
              <ChevronLeft class="h-3 w-3" />
              <span>上一页</span>
            </button>
            <button
              type="button"
              disabled={pageOffset + PAGE_SIZE >= pageData.total || pageLoading}
              onclick={() => (pageOffset += PAGE_SIZE)}
              class="inline-flex items-center gap-0.5 rounded-[3px] border border-hairline-strong bg-surface px-2 py-0.5 text-ink hover:bg-surface-hover disabled:opacity-40"
            >
              <span>下一页</span>
              <ChevronRight class="h-3 w-3" />
            </button>
          </div>
        </div>
      {/if}
    </div>

    <!-- Bottom Merge Strategy & Commit Bar -->
    <div class="card-elevated rounded-[6px] p-3 space-y-2.5">
      <div class="flex flex-wrap items-center justify-between gap-3 text-xs">
        <div class="flex flex-wrap items-center gap-3">
          <div class="flex items-center gap-1.5">
            <span class="text-[11px] text-muted">同名分类：</span>
            <div class="inline-flex overflow-hidden rounded-[4px] border border-hairline-strong bg-surface text-[11px]">
              <button
                type="button"
                onclick={() => (conflictStrategy = 'merge')}
                class="px-2.5 py-1 font-medium transition-colors {conflictStrategy === 'merge'
                  ? 'bg-ink text-paper'
                  : 'text-ink-soft hover:bg-surface-hover'}"
              >
                合并进已有
              </button>
              <button
                type="button"
                onclick={() => (conflictStrategy = 'rename')}
                class="border-l border-hairline-strong px-2.5 py-1 font-medium transition-colors {conflictStrategy === 'rename'
                  ? 'bg-ink text-paper'
                  : 'text-ink-soft hover:bg-surface-hover'}"
              >
                新建重命名
              </button>
            </div>
          </div>

          <label class="flex cursor-pointer items-center gap-2 text-[11px] text-ink-soft select-none">
            <ToggleSwitch
              checked={skipDuplicates}
              ariaLabel="跳过重复消息"
              onchange={(v) => (skipDuplicates = v)}
            />
            <span>跳过重复消息</span>
          </label>
        </div>

        {#if (preview.recommended_wheel?.length ?? 0) > 0}
          <label class="flex cursor-pointer items-center gap-2 text-[11px] text-ink-soft select-none">
            <input
              type="checkbox"
              bind:checked={applyWheel}
              class="h-3.5 w-3.5 rounded accent-[#E13242]"
            />
            <span class="inline-flex items-center gap-1">
              <Sparkles class="h-3 w-3 text-valorant" />
              <span>同步应用推荐轮盘（{preview.recommended_wheel?.join(' / ')}）</span>
            </span>
          </label>
        {/if}
      </div>

      {#if importError}
        <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-1.5 text-xs text-valorant">
          {importError}
        </div>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2.5">
        <div class="text-[11px] text-muted">
          已选 <strong class="text-ink">{selectedStats.categoryCount}</strong> 个分类，预计新增
          <strong class="text-valorant">{selectedStats.added}</strong> 条
          {#if skipDuplicates && selectedStats.duplicates > 0}
            （跳过 {selectedStats.duplicates} 条重复）
          {/if}
          · 导入前自动保存本地快照
        </div>
        <button
          type="button"
          disabled={importing || preview.stale || selectedCategories.length === 0}
          onclick={() => void commitImport()}
          class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-45"
        >
          {importing ? '正在合并导入…' : `合并导入 ${selectedStats.added} 条`}
        </button>
      </div>
    </div>
  {/if}
</div>
