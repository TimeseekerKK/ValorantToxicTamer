<script lang="ts">
  import { onDestroy } from 'svelte';
  import { fly } from 'svelte/transition';
  import {
    Search,
    X,
    Plus,
    ArrowUp,
    ArrowDown,
    Pencil,
    Trash2,
    FolderInput,
    Crosshair,
  } from 'lucide-svelte';
  import type {
    CategoryInfo,
    DeleteTarget,
    PageResult,
    PreviewItem,
    ScopeRowsResult,
  } from '../types';
  import { rpc } from '../bridge';
  import {
    clampFocusIndex,
    computeNextScrollTop,
    prunePageCache,
    shouldIgnoreListShortcut,
    splitHighlightParts,
  } from '../list_logic';

  interface Props {
    local: boolean;
    modalOpen?: boolean;
    filter: string;
    query: string;
    revision: number;
    filteredCount: number;
    scopeCount: number;
    nextRow: number | null;
    nextFilteredIndex: number | null;
    fontSize: number;
    categories: CategoryInfo[];
    focusSearchTick: number;
    onFilterChange: (filter: string) => void;
    onQueryChange: (query: string) => void;
    onAddMessage: () => void;
    onEditMessage: (item: PreviewItem) => void;
    onDeleteRows: (target: DeleteTarget) => void;
    onMoveRows: (rows: number[], category: string) => Promise<void>;
    onSwapRow: (row: number, direction: 'up' | 'down') => Promise<void>;
    onError?: (message: string) => void;
  }

  let {
    local,
    modalOpen = false,
    filter,
    query,
    revision,
    filteredCount,
    scopeCount,
    nextRow,
    nextFilteredIndex,
    fontSize,
    categories,
    focusSearchTick,
    onFilterChange,
    onQueryChange,
    onAddMessage,
    onEditMessage,
    onDeleteRows,
    onMoveRows,
    onSwapRow,
    onError,
  }: Props = $props();

  const ROW_HEIGHT = 50;
  const CHUNK = 100;
  const OVERSCAN = 6;
  const MAX_CACHE_ENTRIES = 400;

  let scrollEl = $state<HTMLDivElement | null>(null);
  let searchEl = $state<HTMLInputElement | null>(null);
  let scrollTop = $state(0);
  let viewportHeight = $state(500);

  let searchDraft = $state('');
  let lastSyncedQuery = '';
  let composing = $state(false);
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;
  let scrollRaf: number | null = null;
  let moving = $state(false);
  let swapping = $state(false);
  let selecting = $state(false);

  let batchCategory = $state('uncategorized');

  let cache = $state(new Map<number, PreviewItem>());
  let loadingPages = new Set<number>();
  let cacheVersion = '';
  let lastScopeKey = '';

  let focusIdx = $state<number | null>(null);
  let anchorIdx = $state<number | null>(null);
  let markedRows = $state(new Set<number>());
  let markedPreview = $state(new Map<number, PreviewItem>());

  onDestroy(() => {
    if (debounceTimer) clearTimeout(debounceTimer);
    if (scrollRaf !== null) cancelAnimationFrame(scrollRaf);
  });

  $effect(() => {
    if (query !== lastSyncedQuery) {
      lastSyncedQuery = query;
      if (!composing && document.activeElement !== searchEl) {
        searchDraft = query;
      }
    }
  });

  $effect(() => {
    if (!categories.some((c) => c.id === batchCategory)) {
      batchCategory = 'uncategorized';
    }
  });

  $effect(() => {
    if (focusSearchTick > 0) {
      requestAnimationFrame(() => {
        searchEl?.focus();
        searchEl?.select();
      });
    }
  });

  $effect(() => {
    const scopeKey = `${filter}|${query}`;
    const key = `${revision}|${scopeKey}`;
    if (key !== cacheVersion) {
      const scopeChanged = lastScopeKey !== '' && scopeKey !== lastScopeKey;
      lastScopeKey = scopeKey;
      cacheVersion = key;
      cache = new Map();
      loadingPages.clear();
      focusIdx = clampFocusIndex(focusIdx, filteredCount, scopeChanged);
      anchorIdx = clampFocusIndex(anchorIdx, filteredCount, scopeChanged);
      // Clear selection whenever revision or scope changes so row shifts can never target wrong items.
      markedRows = new Set();
      markedPreview = new Map();
      const nextTop = computeNextScrollTop(
        scrollTop,
        filteredCount,
        ROW_HEIGHT,
        viewportHeight,
        scopeChanged,
      );
      scrollTop = nextTop;
      if (scrollEl) scrollEl.scrollTop = nextTop;
    }
  });

  let startIdx = $derived(Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN));
  let endIdx = $derived(
    Math.min(filteredCount, Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN),
  );
  let visibleIndices = $derived.by(() => {
    const list: number[] = [];
    for (let i = startIdx; i < endIdx; i++) list.push(i);
    return list;
  });

  $effect(() => {
    const firstChunk = Math.floor(startIdx / CHUNK);
    const lastChunk = Math.floor(Math.max(0, endIdx - 1) / CHUNK);
    const expectedKey = cacheVersion;
    const centerIdx = Math.floor((startIdx + endIdx) / 2);
    for (let c = firstChunk; c <= lastChunk; c++) {
      const offset = c * CHUNK;
      if (offset >= filteredCount) continue;
      if (!cache.has(offset) && !loadingPages.has(c)) {
        loadingPages.add(c);
        void rpc<PageResult>('query_page', {
          filter,
          query,
          offset,
          limit: CHUNK,
        })
          .then((res) => {
            if (cacheVersion !== expectedKey) return;
            const next = new Map(cache);
            res.items.forEach((item, idx) => next.set(res.offset + idx, item));
            cache = prunePageCache(next, centerIdx, MAX_CACHE_ENTRIES);
          })
          .catch((err) => {
            if (cacheVersion === expectedKey) {
              onError?.(err instanceof Error ? err.message : String(err));
            }
          })
          .finally(() => {
            if (cacheVersion === expectedKey) {
              loadingPages.delete(c);
            }
          });
      }
    }
  });

  function handleScroll(e: Event) {
    const nextTop = (e.currentTarget as HTMLDivElement).scrollTop;
    if (scrollRaf !== null) return;
    scrollRaf = requestAnimationFrame(() => {
      scrollRaf = null;
      scrollTop = nextTop;
    });
  }

  async function swapRow(row: number, direction: 'up' | 'down') {
    if (swapping) return;
    swapping = true;
    try {
      await onSwapRow(row, direction);
    } finally {
      swapping = false;
    }
  }

  function scheduleSearch(val: string) {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      onQueryChange(val);
    }, 70);
  }

  function handleSearchInput(e: Event) {
    const val = (e.target as HTMLInputElement).value;
    searchDraft = val;
    if (!composing) {
      scheduleSearch(val);
    }
  }

  function clearSearch() {
    searchDraft = '';
    if (debounceTimer) clearTimeout(debounceTimer);
    onQueryChange('');
    searchEl?.focus();
  }

  function setPreviewEntry(map: Map<number, PreviewItem>, item: PreviewItem) {
    if (map.size < 20 || map.has(item.row)) {
      map.set(item.row, item);
    }
  }

  async function toggleMark(item: PreviewItem, idx: number, shift: boolean) {
    const next = new Set(markedRows);
    const nextPrev = new Map(markedPreview);

    if (shift && anchorIdx !== null) {
      const lo = Math.min(anchorIdx, idx);
      const hi = Math.max(anchorIdx, idx);
      let missing = false;
      for (let i = lo; i <= hi; i++) {
        if (!cache.has(i)) {
          missing = true;
          break;
        }
      }
      if (missing) {
        const expectedKey = cacheVersion;
        selecting = true;
        try {
          const res = await rpc<ScopeRowsResult>('query_scope_rows', {
            filter,
            query,
            start: lo,
            end: hi + 1,
          });
          if (cacheVersion !== expectedKey) return;
          for (const r of res.rows) next.add(r);
          for (const p of res.preview) setPreviewEntry(nextPrev, p);
        } catch (err) {
          onError?.(err instanceof Error ? err.message : String(err));
          return;
        } finally {
          selecting = false;
        }
      } else {
        for (let i = lo; i <= hi; i++) {
          const cached = cache.get(i);
          if (cached) {
            next.add(cached.row);
            setPreviewEntry(nextPrev, cached);
          }
        }
      }
    } else {
      if (next.has(item.row)) {
        next.delete(item.row);
        nextPrev.delete(item.row);
      } else {
        next.add(item.row);
        setPreviewEntry(nextPrev, item);
      }
      anchorIdx = idx;
    }

    markedRows = next;
    markedPreview = nextPrev;
    focusIdx = idx;
  }

  async function toggleSelectAll() {
    if (!local || filteredCount === 0 || selecting) return;
    if (markedRows.size >= filteredCount) {
      markedRows = new Set();
      markedPreview = new Map();
      return;
    }
    const expectedKey = cacheVersion;
    selecting = true;
    try {
      const res = await rpc<ScopeRowsResult>('query_scope_rows', {
        filter,
        query,
      });
      if (cacheVersion !== expectedKey) return;
      const next = new Set(res.rows);
      const nextPrev = new Map<number, PreviewItem>();
      for (const p of res.preview) nextPrev.set(p.row, p);
      markedRows = next;
      markedPreview = nextPrev;
    } catch (err) {
      onError?.(err instanceof Error ? err.message : String(err));
    } finally {
      selecting = false;
    }
  }

  function handleRowClick(e: MouseEvent, item: PreviewItem, idx: number) {
    if (!local) return;
    if (window.getSelection()?.toString().trim()) return;
    if (e.shiftKey || e.ctrlKey) {
      void toggleMark(item, idx, e.shiftKey);
      return;
    }
    focusIdx = idx;
    anchorIdx = idx;
    onEditMessage(item);
  }

  function collectDeletePreview(rows: number[]): PreviewItem[] {
    const out: PreviewItem[] = [];
    const seen = new Set<number>();
    for (const r of rows) {
      const fromMarked = markedPreview.get(r);
      if (fromMarked && !seen.has(r)) {
        out.push(fromMarked);
        seen.add(r);
      }
      if (out.length >= 5) return out;
    }
    for (const item of cache.values()) {
      if (markedRows.has(item.row) && !seen.has(item.row)) {
        out.push(item);
        seen.add(item.row);
      }
      if (out.length >= 5) return out;
    }
    return out;
  }

  function deleteMarkedOrFocused() {
    if (!local) return;
    if (markedRows.size > 0) {
      const rows = Array.from(markedRows).sort((a, b) => a - b);
      const preview = collectDeletePreview(rows);
      onDeleteRows({ rows, preview });
      return;
    }
    if (focusIdx !== null) {
      const item = cache.get(focusIdx);
      if (item) onDeleteRows({ rows: [item.row], preview: [item] });
    }
  }

  function jumpToNext() {
    if (nextFilteredIndex === null) return;
    focusIdx = nextFilteredIndex;
    ensureVisible(nextFilteredIndex);
  }

  function onListKeyDown(e: KeyboardEvent) {
    if (modalOpen) return;
    if (e.ctrlKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchEl?.focus();
      searchEl?.select();
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === 'n' && local) {
      e.preventDefault();
      onAddMessage();
      return;
    }
    if (shouldIgnoreListShortcut(e.target as HTMLElement | null, modalOpen)) {
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === 'a' && local && filteredCount > 0) {
      e.preventDefault();
      void toggleSelectAll();
      return;
    }
    if (filteredCount === 0) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      focusIdx = focusIdx === null ? 0 : Math.min(filteredCount - 1, focusIdx + 1);
      ensureVisible(focusIdx);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      focusIdx = focusIdx === null ? 0 : Math.max(0, focusIdx - 1);
      ensureVisible(focusIdx);
    } else if (e.key === 'PageDown') {
      e.preventDefault();
      const step = Math.max(1, Math.floor(viewportHeight / ROW_HEIGHT));
      focusIdx = focusIdx === null ? 0 : Math.min(filteredCount - 1, focusIdx + step);
      ensureVisible(focusIdx);
    } else if (e.key === 'PageUp') {
      e.preventDefault();
      const step = Math.max(1, Math.floor(viewportHeight / ROW_HEIGHT));
      focusIdx = focusIdx === null ? 0 : Math.max(0, focusIdx - step);
      ensureVisible(focusIdx);
    } else if (e.key === 'Home') {
      e.preventDefault();
      focusIdx = 0;
      ensureVisible(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      focusIdx = filteredCount - 1;
      ensureVisible(focusIdx);
    } else if (e.key === ' ' && focusIdx !== null && local) {
      e.preventDefault();
      const item = cache.get(focusIdx);
      if (item) void toggleMark(item, focusIdx, e.shiftKey);
    } else if ((e.key === 'Enter' || e.key === 'F2') && focusIdx !== null && local) {
      e.preventDefault();
      const item = cache.get(focusIdx);
      if (item) onEditMessage(item);
    } else if (e.key === 'Delete') {
      e.preventDefault();
      deleteMarkedOrFocused();
    } else if (e.key === 'Escape') {
      if (markedRows.size > 0) {
        markedRows = new Set();
        markedPreview = new Map();
      } else {
        focusIdx = null;
      }
    }
  }

  function ensureVisible(idx: number) {
    if (!scrollEl) return;
    const top = idx * ROW_HEIGHT;
    const bottom = top + ROW_HEIGHT;
    if (top < scrollEl.scrollTop) {
      scrollEl.scrollTop = top;
    } else if (bottom > scrollEl.scrollTop + viewportHeight) {
      scrollEl.scrollTop = bottom - viewportHeight;
    }
  }

  let activeFilterName = $derived(
    filter === 'all'
      ? '全部消息'
      : (categories.find((c) => c.id === filter)?.name ?? '当前类别'),
  );

  let countLabel = $derived(
    query.trim() ? `${filteredCount} / ${scopeCount} 条` : `共 ${filteredCount} 条`,
  );

  let allSelected = $derived(filteredCount > 0 && markedRows.size >= filteredCount);
  let virtualHeight = $derived(filteredCount * ROW_HEIGHT + (markedRows.size > 0 && local ? 64 : 0));
</script>

<svelte:window onkeydown={onListKeyDown} />

<section class="relative flex min-w-0 flex-1 flex-col bg-paper">
  <!-- Minimal Elevated Search Toolbar -->
  <div class="flex items-center gap-2.5 border-b border-hairline bg-paper px-4 py-3">
    <div class="relative flex min-w-0 flex-1 items-center">
      <Search class="pointer-events-none absolute left-3 h-3.5 w-3.5 text-muted" />
      <input
        bind:this={searchEl}
        value={searchDraft}
        oninput={handleSearchInput}
        onkeydown={(e) => {
          if (e.key === 'Escape' && searchDraft && !composing) {
            e.preventDefault();
            e.stopPropagation();
            clearSearch();
          }
        }}
        oncompositionstart={() => (composing = true)}
        oncompositionend={(e) => {
          composing = false;
          scheduleSearch((e.target as HTMLInputElement).value);
        }}
        placeholder="搜索消息内容 (Ctrl+F)…"
        class="h-8 w-full rounded-[4px] border border-hairline-strong bg-surface pl-8 pr-8 text-xs text-ink shadow-2xs placeholder:text-muted/70 focus:border-ink/60 focus:outline-none"
      />
      {#if searchDraft}
        <button
          type="button"
          onclick={clearSearch}
          class="absolute right-2 rounded-[3px] p-0.5 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
          aria-label="清除搜索"
        >
          <X class="h-3.5 w-3.5" />
        </button>
      {/if}
    </div>

    {#if local}
      <button
        type="button"
        onclick={onAddMessage}
        class="flex h-8 shrink-0 items-center gap-1 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 active:translate-y-[0.5px]"
      >
        <Plus class="h-3.5 w-3.5" />
        <span>新增</span>
      </button>
    {/if}
  </div>

  <!-- Sub-header info bar -->
  <div class="flex items-center justify-between gap-2 border-b border-hairline bg-canvas/45 px-4 py-1.5 text-[11px] text-muted">
    <div class="flex min-w-0 items-center gap-2.5">
      {#if local && filteredCount > 0}
        <button
          type="button"
          disabled={selecting}
          onclick={() => void toggleSelectAll()}
          class="flex h-4 w-4 shrink-0 items-center justify-center rounded-[3px] border transition-all disabled:opacity-50 {allSelected
            ? 'border-valorant bg-valorant text-white'
            : markedRows.size > 0
              ? 'border-valorant/70 bg-valorant/15 text-valorant'
              : 'border-hairline-strong bg-surface hover:border-ink/60'}"
          title={allSelected ? '取消全选' : '全选当前范围 (Ctrl+A)'}
          aria-label={allSelected ? '取消全选' : '全选当前范围'}
        >
          {#if allSelected}
            <svg class="h-2.5 w-2.5" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2.2">
              <path d="M2.2 6.2L4.8 8.8L9.8 3.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          {:else if markedRows.size > 0}
            <span class="h-0.5 w-2 rounded-full bg-valorant"></span>
          {/if}
        </button>
      {/if}
      <span class="tabular min-w-0 truncate font-medium text-ink-soft">{activeFilterName} · {countLabel}</span>
      {#if nextFilteredIndex !== null}
        <button
          type="button"
          onclick={jumpToNext}
          class="inline-flex shrink-0 items-center gap-1 rounded-[3px] border border-valorant/30 bg-valorant/8 px-1.5 py-0.5 text-[10.5px] font-medium text-valorant transition-colors hover:bg-valorant/15"
          title="滚动并聚焦到下一条待发送消息"
        >
          <Crosshair class="h-2.5 w-2.5" />
          <span>定位下一条</span>
        </button>
      {/if}
    </div>
    <span class="hidden min-w-0 truncate text-right lg:inline">
      {local ? '单击编辑 · 空格/Ctrl 勾选 · Shift 连选' : '只读预览模式'}
    </span>
  </div>

  <!-- Virtualized Message List -->
  <div
    bind:this={scrollEl}
    bind:clientHeight={viewportHeight}
    onscroll={handleScroll}
    class="editorial-scroll relative flex-1 overflow-y-auto"
  >
    {#if filteredCount === 0}
      <div class="flex h-full flex-col items-center justify-center gap-3 p-8 text-center">
        <p class="text-sm text-muted">
          {query.trim() ? '没有匹配当前关键词的消息' : '当前类别暂无消息'}
        </p>
        <div class="flex items-center gap-2">
          {#if query.trim()}
            <button
              type="button"
              onclick={clearSearch}
              class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
            >
              清除搜索
            </button>
            {#if filter !== 'all'}
              <button
                type="button"
                onclick={() => onFilterChange('all')}
                class="rounded-[4px] bg-valorant px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-valorant-dark"
              >
                搜索全部类别
              </button>
            {/if}
          {:else if local}
            <button
              type="button"
              onclick={onAddMessage}
              class="rounded-[4px] bg-valorant px-4 py-1.5 text-xs font-semibold text-white hover:bg-valorant-dark"
            >
              添加第一条消息
            </button>
          {/if}
        </div>
      </div>
    {:else}
      <div class="relative w-full" style="height: {virtualHeight}px;">
        {#each visibleIndices as idx (idx)}
          {@const item = cache.get(idx)}
          {@const isNext = item ? item.row === nextRow : false}
          {@const isMarked = item ? markedRows.has(item.row) : false}
          {@const isFocused = focusIdx === idx}
          <div
            style="position: absolute; top: {idx * ROW_HEIGHT}px; left: 0; right: 0; height: {ROW_HEIGHT}px;"
            class="group relative flex items-center border-b border-hairline px-4 transition-colors {isFocused
              ? 'bg-surface-hover ring-1 ring-inset ring-ink/30'
              : isNext
                ? 'bg-valorant/[0.05]'
                : isMarked
                  ? 'bg-valorant/[0.07]'
                  : 'hover:bg-surface/80'}"
          >
            <!-- Next-to-send crimson left rail -->
            <div
              class="mr-2.5 h-6 w-[3px] shrink-0 rounded-full transition-colors {isNext ? 'bg-valorant' : 'bg-transparent'}"
              title={isNext ? '下一条待发送' : ''}
            ></div>

            {#if local && item}
              <button
                type="button"
                role="checkbox"
                aria-checked={isMarked}
                onclick={(e) => {
                  e.stopPropagation();
                  void toggleMark(item, idx, e.shiftKey);
                }}
                class="mr-3 flex h-4 w-4 shrink-0 items-center justify-center rounded-[3px] border transition-all {isMarked
                  ? 'border-valorant bg-valorant text-white'
                  : 'border-hairline-strong bg-surface hover:border-ink/60'}"
                aria-label="勾选消息"
              >
                {#if isMarked}
                  <svg class="h-2.5 w-2.5" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2.2">
                    <path d="M2.2 6.2L4.8 8.8L9.8 3.4" stroke-linecap="round" stroke-linejoin="round" />
                  </svg>
                {/if}
              </button>
            {/if}

            {#if item}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                onclick={(e) => handleRowClick(e, item, idx)}
                class="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 py-2"
              >
                <span class="tabular w-11 shrink-0 font-mono text-[11px] text-muted">#{item.row + 1}</span>
                {#if isNext}
                  <span class="shrink-0 rounded-[2px] bg-valorant px-1.5 py-0.5 font-display text-[9.5px] font-bold tracking-wider text-white">
                    下一条
                  </span>
                {/if}
                <span
                  data-selectable="true"
                  class="min-w-0 flex-1 truncate text-ink {isNext ? 'font-semibold' : ''}"
                  style="font-size: {fontSize}px;"
                  title={item.text}
                >
                  {#if query.trim()}
                    {#each splitHighlightParts(item.text, query) as part}
                      {#if part.match}
                        <mark class="rounded-[2px] bg-valorant/20 px-0.5 text-ink">{part.text}</mark>
                      {:else}
                        {part.text}
                      {/if}
                    {/each}
                  {:else}
                    {item.text}
                  {/if}
                </span>
                {#if filter === 'all'}
                  <span class="max-w-[130px] shrink-0 truncate rounded-[3px] border border-hairline bg-canvas/70 px-2 py-0.5 text-[11px] font-medium text-ink-soft transition-opacity group-hover:opacity-0 group-focus-within:opacity-0">
                    {item.category_name}
                  </span>
                {/if}
              </div>

              {#if local}
                <div class="pointer-events-none absolute top-1/2 right-3 flex -translate-y-1/2 items-center gap-0.5 rounded-[4px] border border-hairline-strong bg-surface p-0.5 opacity-0 shadow-md transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100">
                  {#if !query.trim()}
                    <button
                      type="button"
                      disabled={idx === 0 || swapping}
                      onclick={() => void swapRow(item.row, 'up')}
                      class="rounded-[3px] p-1 text-muted transition-colors hover:bg-surface-hover hover:text-ink disabled:opacity-25"
                      title="上移一条"
                      aria-label="上移一条"
                    >
                      <ArrowUp class="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={idx === filteredCount - 1 || swapping}
                      onclick={() => void swapRow(item.row, 'down')}
                      class="rounded-[3px] p-1 text-muted transition-colors hover:bg-surface-hover hover:text-ink disabled:opacity-25"
                      title="下移一条"
                      aria-label="下移一条"
                    >
                      <ArrowDown class="h-3.5 w-3.5" />
                    </button>
                  {/if}
                  <button
                    type="button"
                    onclick={() => onEditMessage(item)}
                    class="rounded-[3px] p-1 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
                    title="编辑"
                    aria-label="编辑消息"
                  >
                    <Pencil class="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    onclick={() => onDeleteRows({ rows: [item.row], preview: [item] })}
                    class="rounded-[3px] p-1 text-muted transition-colors hover:bg-valorant/12 hover:text-valorant"
                    title="删除"
                    aria-label="删除消息"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </button>
                </div>
              {/if}
            {:else}
              <div class="h-3 w-48 animate-pulse rounded-[3px] bg-surface-hover"></div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Inverted Charcoal Floating Batch Bar -->
  {#if markedRows.size > 0 && local}
    <div
      transition:fly={{ y: 10, duration: 160 }}
      class="absolute bottom-3 left-1/2 z-20 flex w-max max-w-[calc(100%-1.5rem)] -translate-x-1/2 items-center justify-center gap-1.5 rounded-[5px] border border-valorant/80 bg-[#141D28] px-3 py-1.5 text-white shadow-xl"
    >
      <span class="tabular shrink-0 text-xs font-semibold text-white">已选 {markedRows.size} 项</span>
      <span class="shrink-0 text-white/25">|</span>
      <select
        bind:value={batchCategory}
        class="h-7 min-w-[88px] max-w-[140px] rounded-[3px] border border-white/20 bg-[#1B2432] px-2 text-xs text-white focus:border-valorant focus:outline-none"
      >
        {#each categories as cat}
          <option value={cat.id}>{cat.name}</option>
        {/each}
      </select>
      <button
        type="button"
        disabled={moving}
        onclick={async () => {
          if (moving) return;
          moving = true;
          const rows = Array.from(markedRows);
          try {
            await onMoveRows(rows, batchCategory);
            markedRows = new Set();
            markedPreview = new Map();
          } finally {
            moving = false;
          }
        }}
        class="flex shrink-0 items-center gap-1 rounded-[3px] border border-white/20 bg-white/10 px-2.5 py-1 text-xs text-white transition-colors hover:bg-white/20 disabled:opacity-50"
      >
        <FolderInput class="h-3.5 w-3.5" />
        <span>移动</span>
      </button>
      <button
        type="button"
        onclick={deleteMarkedOrFocused}
        class="flex shrink-0 items-center gap-1 rounded-[3px] bg-valorant px-2.5 py-1 text-xs font-semibold text-white transition-colors hover:bg-valorant-dark"
      >
        <Trash2 class="h-3.5 w-3.5" />
        <span>删除</span>
      </button>
      <button
        type="button"
        onclick={() => {
          markedRows = new Set();
          markedPreview = new Map();
        }}
        class="shrink-0 rounded-[3px] px-2 py-1 text-xs text-white/70 transition-colors hover:text-white"
      >
        取消
      </button>
    </div>
  {/if}
</section>
