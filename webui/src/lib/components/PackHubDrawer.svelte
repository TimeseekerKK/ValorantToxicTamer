<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import {
    Check,
    Compass,
    Copy,
    Download,
    ExternalLink,
    FileUp,
    Loader2,
    PackagePlus,
    RefreshCw,
    Search,
    Send,
    Upload,
    X,
  } from 'lucide-svelte';
  import type {
    CategoryInfo,
    PackExportResult,
    PackImportReport,
    PacksHubState,
    Snapshot,
  } from '../types';
  import { rpc } from '../bridge';
  import { focusTrap } from '../focus_trap';
  import PackPreviewPanel from './PackPreviewPanel.svelte';

  interface Props {
    open: boolean;
    categories: CategoryInfo[];
    onBusyChange?: (busy: boolean) => void;
    onClose: () => void;
    onImported: (snapshot: Snapshot, report: PackImportReport, packName: string) => void;
    onToast: (kind: 'success' | 'error' | 'info', text: string) => void;
  }

  let { open, categories, onBusyChange, onClose, onImported, onToast }: Props = $props();

  type HubTab = 'discover' | 'share' | 'local';
  const hubTabs: { id: HubTab; label: string; icon: typeof Download }[] = [
    { id: 'discover', label: '发现与下载', icon: Download },
    { id: 'share', label: '投稿与分享', icon: Upload },
    { id: 'local', label: '本地导入', icon: FileUp },
  ];
  let activeTab = $state<HubTab>('discover');
  let hub = $state<PacksHubState | null>(null);
  let pollTimer: ReturnType<typeof setInterval> | null = null;

  // Discover filters
  let discoverQuery = $state('');
  let discoverTag = $state('all');

  // Share / Export builder form
  let shareCatIds = $state<string[]>([]);
  let uncategorizedDisplayName = $state('');
  let packName = $state('');
  let packId = $state('');
  let packAuthor = $state('');
  let packVersion = $state('1.0.0');
  let packDescription = $state('');
  let selectedTags = $state<string[]>([]);
  let customTagInput = $state('');
  let includeWheel = $state(false);
  let agreeCompliance = $state(false);
  let agreeLicense = $state(false);
  let exportResult = $state<PackExportResult | null>(null);
  let exportError = $state('');
  let exportBusy = $state(false);
  let savedPath = $state('');
  let submitGuide = $state<PackExportResult | null>(null);
  let submitCopied = $state(false);
  let submitOpened = $state(false);

  // Local dropzone
  let dragging = $state(false);
  let localError = $state('');
  let pickingLocal = $state(false);

  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function ensurePolling(state: PacksHubState | null) {
    const busy =
      state?.index_status === 'loading' || state?.preview.status === 'loading';
    if (busy) {
      if (!pollTimer) {
        pollTimer = setInterval(() => void pollState(), 180);
      }
    } else {
      stopPolling();
    }
  }

  $effect(() => {
    onBusyChange?.(exportBusy || pickingLocal);
  });

  $effect(() => {
    if (open) {
      void initOpen();
      return () => {
        stopPolling();
      };
    } else {
      stopPolling();
    }
  });

  async function initOpen() {
    try {
      const state = await rpc<PacksHubState>('packs_state');
      hub = state;
      ensurePolling(state);
      if (state.index_status === 'idle' && activeTab === 'discover') {
        await fetchIndex();
      }
    } catch (err) {
      onToast('error', err instanceof Error ? err.message : String(err));
    }
    if (shareCatIds.length === 0) {
      shareCatIds = categories
        .filter((c) => !c.builtin && c.count > 0)
        .map((c) => c.id);
    }
  }

  async function pollState() {
    if (!open) {
      stopPolling();
      return;
    }
    try {
      const state = await rpc<PacksHubState>('packs_state');
      hub = state;
      ensurePolling(state);
    } catch {
      stopPolling();
    }
  }

  async function fetchIndex() {
    try {
      const state = await rpc<PacksHubState>('packs_fetch_index');
      hub = state;
      ensurePolling(state);
    } catch (err) {
      onToast('error', err instanceof Error ? err.message : String(err));
    }
  }

  async function openOnlinePreview(id: string) {
    try {
      const state = await rpc<PacksHubState>('packs_preview_online', { id });
      hub = state;
      ensurePolling(state);
    } catch (err) {
      onToast('error', err instanceof Error ? err.message : String(err));
    }
  }

  async function closePreview() {
    try {
      await rpc('packs_preview_close');
      const state = await rpc<PacksHubState>('packs_state');
      hub = state;
      ensurePolling(state);
    } catch (err) {
      onToast('error', err instanceof Error ? err.message : String(err));
    }
  }

  async function pickLocalPack() {
    if (pickingLocal) return;
    pickingLocal = true;
    localError = '';
    try {
      const res = await rpc<{ cancelled: boolean; state?: PacksHubState }>(
        'packs_preview_local_pick',
      );
      if (!res.cancelled && res.state) {
        hub = res.state;
        ensurePolling(res.state);
      }
    } catch (err) {
      localError = err instanceof Error ? err.message : String(err);
    } finally {
      pickingLocal = false;
    }
  }

  async function handleFileDrop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    localError = '';
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    if (file.size > 1024 * 1024) {
      localError = '语录包文件不能超过 1 MiB';
      return;
    }
    try {
      const content = await file.text();
      const state = await rpc<PacksHubState>('packs_preview_local_text', {
        filename: file.name,
        content,
      });
      hub = state;
      ensurePolling(state);
    } catch (err) {
      localError = err instanceof Error ? err.message : String(err);
    }
  }

  // Discover derived lists
  let allTags = $derived.by(() => {
    const preset = hub?.preset_tags ?? ['优雅回怼', '整活玩梗'];
    const set = new Set<string>(preset);
    for (const p of hub?.packs ?? []) {
      for (const t of p.tags) set.add(t);
    }
    return Array.from(set);
  });

  let filteredPacks = $derived.by(() => {
    const list = hub?.packs ?? [];
    const q = discoverQuery.trim().toLowerCase();
    return list.filter((p) => {
      if (discoverTag !== 'all' && !p.tags.includes(discoverTag)) return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.author.toLowerCase().includes(q) ||
        p.description.toLowerCase().includes(q) ||
        p.tags.some((t) => t.toLowerCase().includes(q)) ||
        p.category_names.some((c) => c.toLowerCase().includes(q))
      );
    });
  });

  // Share form helpers
  let nonEmptyCategories = $derived(categories.filter((c) => c.count > 0));
  let shareSummary = $derived.by(() => {
    const chosen = nonEmptyCategories.filter((c) => shareCatIds.includes(c.id));
    return {
      catCount: chosen.length,
      msgCount: chosen.reduce((sum, c) => sum + c.count, 0),
      includesUncategorized: chosen.some((c) => c.id === 'uncategorized'),
    };
  });

  function toggleShareCategory(id: string) {
    if (shareCatIds.includes(id)) {
      shareCatIds = shareCatIds.filter((x) => x !== id);
    } else {
      shareCatIds = [...shareCatIds, id];
    }
    agreeCompliance = false;
    exportResult = null;
  }

  function toggleTag(tag: string) {
    if (selectedTags.includes(tag)) {
      selectedTags = selectedTags.filter((t) => t !== tag);
    } else if (selectedTags.length < 5) {
      selectedTags = [...selectedTags, tag];
    } else {
      onToast('info', '最多选择 5 个标签');
    }
    exportResult = null;
  }

  function addCustomTag() {
    const cleaned = customTagInput.trim();
    if (!cleaned) return;
    if (selectedTags.length >= 5) {
      onToast('info', '最多包含 5 个标签');
      return;
    }
    if (!selectedTags.some((t) => t.toLowerCase() === cleaned.toLowerCase())) {
      selectedTags = [...selectedTags, cleaned];
    }
    customTagInput = '';
    exportResult = null;
  }

  let isMaintainerAuthor = $derived(packAuthor.trim().toLowerCase() === 'timeseekerkk');

  function buildExportPayload() {
    return {
      category_ids: shareCatIds,
      uncategorized_name: uncategorizedDisplayName,
      id: isMaintainerAuthor ? packId : '',
      name: packName,
      author: packAuthor,
      description: packDescription,
      tags: selectedTags,
      pack_version: packVersion,
      include_wheel: includeWheel,
      agreed_compliance: agreeCompliance,
      agreed_license: agreeLicense,
    };
  }

  async function generateExportPreview(): Promise<PackExportResult | null> {
    exportBusy = true;
    exportError = '';
    try {
      const res = await rpc<PackExportResult>('packs_build_export', buildExportPayload());
      exportResult = res;
      if (isMaintainerAuthor && !packId.trim()) packId = res.meta.id;
      return res;
    } catch (err) {
      exportError = err instanceof Error ? err.message : String(err);
      return null;
    } finally {
      exportBusy = false;
    }
  }

  async function savePackFile() {
    exportBusy = true;
    exportError = '';
    try {
      const res = await rpc<PackExportResult>('packs_export_save', buildExportPayload());
      if (!res.cancelled) {
        exportResult = res;
        savedPath = res.path ?? '';
        if (isMaintainerAuthor && !packId.trim()) packId = res.meta.id;
        onToast('success', '已导出 .vttpack.json 语录包文件');
      }
    } catch (err) {
      exportError = err instanceof Error ? err.message : String(err);
    } finally {
      exportBusy = false;
    }
  }

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      onToast('success', `已复制${label}`);
    } catch {
      onToast('error', `复制${label}失败，请手动复制`);
    }
  }

  let submitAgreed = $derived(agreeCompliance && agreeLicense);

  async function openGitHubSubmit() {
    if (!submitAgreed) {
      exportError = '投稿到社区前，请先手动勾选上方两项合规与授权确认。';
      return;
    }
    const res = exportResult ?? (await generateExportPreview());
    if (!res) return;
    if (res.submit_too_large) {
      exportError = `当前语录包共 ${res.message_count} 条（压缩后 ${res.submit_chars} 字符），超过 GitHub Discussions 单帖 65,536 字符上限。建议拆分为多个较小语录包投稿，或直接导出 .vttpack.json 文件本地分享。`;
      return;
    }
    const pastePayload = res.compact_json || res.pack_json;
    if (res.submit_prefilled) {
      try {
        await navigator.clipboard.writeText(pastePayload);
      } catch {
        // Prefilled in URL already; clipboard copy is best-effort backup.
      }
      try {
        await rpc('packs_open_submit', { url: res.submit_url });
        onToast('success', '已自动填好 Discussions 帖子与语录包内容，确认后直接点击发表即可');
      } catch (err) {
        exportError = err instanceof Error ? err.message : String(err);
      }
      return;
    }

    // Large pack: copy compact JSON first and open a clear 2-step paste guide before launching browser.
    submitOpened = false;
    try {
      await navigator.clipboard.writeText(pastePayload);
      submitCopied = true;
    } catch {
      submitCopied = false;
    }
    submitGuide = res;
  }

  async function confirmLargePackSubmit() {
    if (!submitGuide) return;
    const pastePayload = submitGuide.compact_json || submitGuide.pack_json;
    try {
      await navigator.clipboard.writeText(pastePayload);
      submitCopied = true;
    } catch {
      submitCopied = false;
    }
    try {
      await rpc('packs_open_submit', { url: submitGuide.submit_url });
      submitOpened = true;
      onToast(
        'info',
        '已打开 GitHub Discussions 发帖页：请在「语录包 JSON 内容」处按 Ctrl + V 粘贴后发表',
      );
    } catch (err) {
      exportError = err instanceof Error ? err.message : String(err);
    }
  }

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    return `${(bytes / 1024).toFixed(1)} KiB`;
  }

  let showingOnlinePreview = $derived(
    activeTab === 'discover' &&
      hub?.preview.status !== 'idle' &&
      (hub?.preview.source === 'online' || hub?.preview.status === 'error'),
  );
  let showingLocalPreview = $derived(
    activeTab === 'local' &&
      hub?.preview.status !== 'idle' &&
      (hub?.preview.source === 'local' || hub?.preview.status === 'error'),
  );
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/35"
    onclick={(e) => {
      if (e.target === e.currentTarget && !exportBusy && !pickingLocal) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !exportBusy && !pickingLocal) {
        e.stopPropagation();
        if (submitGuide) {
          submitGuide = null;
        } else {
          onClose();
        }
      }
    }}
  >
    <div
      use:focusTrap
      transition:fly={{ x: 36, duration: 180 }}
      role="dialog"
      aria-modal="true"
      aria-label="语录广场"
      class="flex h-full w-[740px] max-w-[95vw] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <!-- Top Header & Tabs -->
      <div class="border-b border-hairline bg-canvas/80 px-5 pt-4 pb-3">
        <div class="flex items-start justify-between gap-3">
          <div>
            <div class="flex items-center gap-2">
              <Compass class="h-4 w-4 text-valorant" />
              <h2 class="text-sm font-bold text-ink">语录广场</h2>
            </div>
            <p class="mt-0.5 text-[11px] text-muted">
              浏览并完整预览社区语录包后安全合并导入，或打包自己的语录导出分享 / 投稿至 GitHub Pages
            </p>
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

        <div class="mt-3 flex items-center gap-1.5">
          {#each hubTabs as tab}
            {@const active = activeTab === tab.id}
            {@const Icon = tab.icon}
            <button
              type="button"
              onclick={() => {
                activeTab = tab.id;
                if (tab.id === 'discover' && hub?.index_status === 'idle') {
                  void fetchIndex();
                }
              }}
              class="inline-flex items-center gap-1.5 rounded-[4px] border px-3 py-1.5 text-xs font-medium transition-colors {active
                ? 'border-valorant/40 bg-valorant/10 text-valorant'
                : 'border-transparent bg-transparent text-ink-soft hover:bg-surface hover:text-ink'}"
            >
              <Icon class="h-3.5 w-3.5" />
              <span>{tab.label}</span>
            </button>
          {/each}
        </div>
      </div>

      <!-- Tab Body -->
      <div class="flex min-h-0 flex-1 flex-col overflow-hidden p-5">
        {#if activeTab === 'discover'}
          {#if showingOnlinePreview && hub}
            <PackPreviewPanel
              preview={hub.preview}
              onBack={() => void closePreview()}
              onStateUpdate={(next) => (hub = next)}
              {onImported}
              {onToast}
            />
          {:else}
            <!-- Discover Search & Tag Filter -->
            <div class="mb-3 flex flex-wrap items-center gap-2">
              <div class="relative min-w-[220px] flex-1">
                <Search class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-muted" />
                <input
                  type="text"
                  bind:value={discoverQuery}
                  placeholder="搜索语录包名、作者、分类或简介…"
                  class="w-full rounded-[4px] border border-hairline-strong bg-surface py-1.5 pr-3 pl-8 text-xs text-ink placeholder:text-muted/75 focus:border-ink/70 focus:outline-none"
                />
              </div>
              <button
                type="button"
                disabled={hub?.index_status === 'loading'}
                onclick={() => void fetchIndex()}
                class="inline-flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-50"
              >
                <RefreshCw class="h-3.5 w-3.5 {hub?.index_status === 'loading' ? 'animate-spin' : ''}" />
                <span>刷新广场</span>
              </button>
            </div>

            <div class="mb-3 flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                onclick={() => (discoverTag = 'all')}
                class="rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors {discoverTag === 'all'
                  ? 'border-ink/30 bg-ink text-paper'
                  : 'border-hairline-strong bg-surface text-ink-soft hover:bg-surface-hover'}"
              >
                全部标签
              </button>
              {#each allTags as tag}
                <button
                  type="button"
                  onclick={() => (discoverTag = tag)}
                  class="rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors {discoverTag === tag
                    ? 'border-valorant/50 bg-valorant text-white'
                    : 'border-hairline-strong bg-surface text-ink-soft hover:bg-surface-hover'}"
                >
                  #{tag}
                </button>
              {/each}
            </div>

            {#if hub?.index_status === 'loading'}
              <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-2 rounded-[6px] py-16 text-xs text-muted">
                <Loader2 class="h-5 w-5 animate-spin text-valorant" />
                <span>正在从 GitHub Pages 加载社区精选语录包目录…</span>
              </div>
            {:else if hub?.index_status === 'error'}
              <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-3 rounded-[6px] p-6 text-center">
                <div class="max-w-md rounded-[4px] border border-valorant/40 bg-valorant/10 px-3.5 py-2.5 text-xs font-medium text-valorant">
                  {hub.index_error ?? '无法连接语录广场'}
                </div>
                <p class="max-w-md text-[11px] text-muted">
                  数据源：{hub.index_url}。若当前网络暂时无法直连 GitHub Pages，可开启系统代理后重试，或直接使用「本地导入」加载他人发来的 .vttpack.json。
                </p>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    onclick={() => void fetchIndex()}
                    class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white hover:brightness-105"
                  >
                    重试连接
                  </button>
                  <button
                    type="button"
                    onclick={() => (activeTab = 'local')}
                    class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
                  >
                    改用本地导入
                  </button>
                </div>
              </div>
            {:else if filteredPacks.length === 0}
              <div class="card-elevated flex flex-1 flex-col items-center justify-center gap-2 rounded-[6px] py-16 text-xs text-muted">
                <span>
                  {(hub?.packs.length ?? 0) === 0
                    ? '语录广场暂时还没有收录语录包，欢迎在「投稿与分享」提交第一份！'
                    : '没有匹配的语录包，换个关键词或标签试试'}
                </span>
              </div>
            {:else}
              <div class="editorial-scroll flex-1 space-y-3 overflow-y-auto pr-1">
                {#each filteredPacks as item (item.id)}
                  <div class="card-elevated rounded-[6px] p-4 transition-colors hover:border-ink/25">
                    <div class="flex items-start justify-between gap-3">
                      <div class="min-w-0 flex-1">
                        <div class="flex flex-wrap items-center gap-2">
                          <h3 class="text-sm font-bold text-ink">{item.name}</h3>
                          <span class="rounded-[3px] border border-hairline bg-paper px-1.5 py-0.5 font-mono text-[10px] text-muted">
                            v{item.pack_version}
                          </span>
                          {#each item.tags as tag}
                            <span class="rounded-full bg-valorant/10 px-2 py-0.5 text-[10px] font-medium text-valorant">
                              #{tag}
                            </span>
                          {/each}
                        </div>
                        <div class="mt-1 flex flex-wrap items-center gap-x-3 text-[11px] text-muted">
                          <span>作者：{item.author}</span>
                          <span>{item.category_count} 个分类 · {item.message_count} 条消息</span>
                          <span>{formatBytes(item.size)}</span>
                          {#if item.updated_at}
                            <span>{item.updated_at}</span>
                          {/if}
                        </div>
                        {#if item.description}
                          <p class="mt-1.5 text-xs leading-relaxed text-ink-soft">{item.description}</p>
                        {/if}
                      </div>

                      <button
                        type="button"
                        onclick={() => void openOnlinePreview(item.id)}
                        class="shrink-0 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3.5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105"
                      >
                        预览全部并导入
                      </button>
                    </div>

                    {#if item.category_names.length > 0}
                      <div class="mt-2.5 flex flex-wrap gap-1">
                        {#each item.category_names as catName}
                          <span class="rounded-[3px] border border-hairline bg-paper px-1.5 py-0.5 text-[10.5px] text-ink-soft">
                            {catName}
                          </span>
                        {/each}
                      </div>
                    {/if}

                    {#if item.sample_messages.length > 0}
                      <div class="mt-2.5 rounded-[4px] border border-hairline bg-paper/70 px-3 py-2 space-y-1">
                        <div class="text-[10px] font-bold tracking-wider text-muted">内容摘录</div>
                        {#each item.sample_messages.slice(0, 7) as sample}
                          <p class="truncate text-[11.5px] text-ink">· {sample}</p>
                        {/each}
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>

              <div class="mt-2.5 flex items-center justify-between text-[11px] text-muted">
                <span>数据源：{hub?.repository ?? 'TimeseekerKK/ValorantToxicTamer-Packs'}</span>
                {#if hub?.generated_at}
                  <span>索引更新：{hub.generated_at}</span>
                {/if}
              </div>
            {/if}
          {/if}
        {:else if activeTab === 'share'}
          <div class="editorial-scroll flex-1 space-y-3.5 overflow-y-auto pr-1">
            <!-- Step 1: Select categories -->
            <div class="card-elevated rounded-[6px] p-4 space-y-2.5">
              <div class="flex items-center justify-between">
                <div class="flex items-center gap-2">
                  <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                  <span class="text-[11px] font-bold tracking-wider text-ink-soft">
                    1. 选择要打包的分类
                  </span>
                </div>
                <span class="text-[11px] text-muted">
                  已选 {shareSummary.catCount} 类 · 共 {shareSummary.msgCount} 条（上限 20 类 / 2000 条）
                </span>
              </div>

              {#if nonEmptyCategories.length === 0}
                <p class="text-xs text-muted">当前本地消息库为空，请先添加一些消息后再打包分享。</p>
              {:else}
                <div class="flex flex-wrap gap-1.5">
                  {#each nonEmptyCategories as cat}
                    {@const checked = shareCatIds.includes(cat.id)}
                    <button
                      type="button"
                      onclick={() => toggleShareCategory(cat.id)}
                      class="inline-flex items-center gap-1.5 rounded-[4px] border px-2.5 py-1 text-xs font-medium transition-colors {checked
                        ? 'border-valorant/50 bg-valorant/10 text-ink'
                        : 'border-hairline-strong bg-surface text-ink-soft hover:bg-surface-hover'}"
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
                      <span>{cat.name}</span>
                      <span class="tabular font-mono text-[10.5px] text-muted">({cat.count})</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if shareSummary.includesUncategorized}
                <div class="pt-1">
                  <label for="pack-uncat-name" class="mb-1 block text-[11px] font-medium text-ink-soft">
                    「未分类」对外展示名称（可选，留空仍叫未分类）
                  </label>
                  <input
                    id="pack-uncat-name"
                    type="text"
                    maxlength={40}
                    bind:value={uncategorizedDisplayName}
                    oninput={() => (exportResult = null)}
                    placeholder="例如：日常整活"
                    class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
                  />
                </div>
              {/if}
            </div>

            <!-- Step 2: Metadata -->
            <div class="card-elevated rounded-[6px] p-4 space-y-3">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">
                  2. 填写语录包信息
                </span>
              </div>

              <div class="grid grid-cols-2 gap-3">
                <div>
                  <label for="pack-name" class="mb-1 block text-[11px] font-medium text-ink-soft">
                    语录包名称 <span class="text-valorant">*</span>
                  </label>
                  <input
                    id="pack-name"
                    type="text"
                    maxlength={40}
                    bind:value={packName}
                    oninput={() => (exportResult = null)}
                    placeholder="例如：文明优雅回怼合集"
                    class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
                  />
                </div>
                <div>
                  <label for="pack-author" class="mb-1 block text-[11px] font-medium text-ink-soft">
                    作者署名 <span class="text-valorant">*</span>
                  </label>
                  <input
                    id="pack-author"
                    type="text"
                    maxlength={32}
                    bind:value={packAuthor}
                    oninput={() => (exportResult = null)}
                    placeholder="你的昵称或 GitHub 用户名"
                    class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
                  />
                </div>
                <div>
                  <label for="pack-id" class="mb-1 block text-[11px] font-medium text-ink-soft">
                    {isMaintainerAuthor ? '语录包 ID（维护者自定义，留空自动生成）' : '语录包 ID'}
                  </label>
                  {#if isMaintainerAuthor}
                    <input
                      id="pack-id"
                      type="text"
                      maxlength={64}
                      bind:value={packId}
                      oninput={() => (exportResult = null)}
                      placeholder="例如：gentle-comeback"
                      class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none"
                    />
                  {:else}
                    <div
                      id="pack-id"
                      class="flex h-[30px] items-center rounded-[4px] border border-hairline bg-paper px-3 font-mono text-xs text-muted"
                    >
                      {exportResult?.meta.id ?? '自动生成（打包或入库时分配）'}
                    </div>
                  {/if}
                </div>
                <div>
                  <label for="pack-ver" class="mb-1 block text-[11px] font-medium text-ink-soft">
                    语录包版本
                  </label>
                  <input
                    id="pack-ver"
                    type="text"
                    maxlength={24}
                    bind:value={packVersion}
                    oninput={() => (exportResult = null)}
                    placeholder="1.0.0"
                    class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none"
                  />
                </div>
              </div>

              <div>
                <label for="pack-desc" class="mb-1 block text-[11px] font-medium text-ink-soft">
                  简介（最多 200 字，单行文本）
                </label>
                <input
                  id="pack-desc"
                  type="text"
                  maxlength={200}
                  bind:value={packDescription}
                  oninput={() => (exportResult = null)}
                  placeholder="一句话介绍这套语录包的风格、适用场景或亮点"
                  class="w-full rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink focus:border-ink/70 focus:outline-none"
                />
              </div>

              <div>
                <div class="mb-1.5 text-[11px] font-medium text-ink-soft">
                  标签（最多 5 个，推荐勾选预设标签）
                </div>
                <div class="flex flex-wrap items-center gap-1.5">
                  {#each hub?.preset_tags ?? ['优雅回怼', '整活玩梗'] as tag}
                    {@const active = selectedTags.includes(tag)}
                    <button
                      type="button"
                      onclick={() => toggleTag(tag)}
                      class="rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors {active
                        ? 'border-valorant bg-valorant text-white'
                        : 'border-hairline-strong bg-surface text-ink-soft hover:bg-surface-hover'}"
                    >
                      #{tag}
                    </button>
                  {/each}
                  {#each selectedTags.filter((t) => !(hub?.preset_tags ?? ['优雅回怼', '整活玩梗']).includes(t)) as customTag}
                    <button
                      type="button"
                      onclick={() => toggleTag(customTag)}
                      class="inline-flex items-center gap-1 rounded-full border border-ink/30 bg-ink/10 px-2.5 py-0.5 text-[11px] font-medium text-ink"
                      title="点击移除"
                    >
                      <span>#{customTag}</span>
                      <X class="h-2.5 w-2.5" />
                    </button>
                  {/each}
                  <div class="inline-flex items-center gap-1">
                    <input
                      type="text"
                      maxlength={16}
                      bind:value={customTagInput}
                      onkeydown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          addCustomTag();
                        }
                      }}
                      placeholder="自定义标签…"
                      class="w-28 rounded-[4px] border border-hairline-strong bg-surface px-2 py-0.5 text-[11px] text-ink focus:border-ink/70 focus:outline-none"
                    />
                    <button
                      type="button"
                      onclick={addCustomTag}
                      class="rounded-[4px] border border-hairline-strong bg-surface px-2 py-0.5 text-[11px] text-ink-soft hover:bg-surface-hover hover:text-ink"
                    >
                      添加
                    </button>
                  </div>
                </div>
              </div>

              <label class="flex cursor-pointer items-center gap-2 text-xs text-ink-soft select-none">
                <input
                  type="checkbox"
                  bind:checked={includeWheel}
                  onchange={() => (exportResult = null)}
                  class="h-3.5 w-3.5 rounded accent-[#E13242]"
                />
                <span>附带当前轮盘预设作为推荐顺序（仅包含已勾选的分类）</span>
              </label>
            </div>

            {#if exportError}
              <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
                {exportError}
              </div>
            {/if}

            <!-- Step 3: Confirmations, Actions & Share Intro Output -->
            <div class="card-elevated rounded-[6px] p-4 space-y-3">
              <div class="rounded-[5px] border border-hairline bg-paper/75 p-3 space-y-2">
                <div class="text-[11px] font-bold tracking-wider text-ink-soft">
                  投稿至社区前请手动确认（仅本地导出无需勾选）
                </div>
                <label class="flex cursor-pointer items-start gap-2 text-xs leading-relaxed text-ink select-none">
                  <input
                    type="checkbox"
                    bind:checked={agreeCompliance}
                    onchange={() => {
                      exportResult = null;
                      exportError = '';
                    }}
                    class="mt-0.5 h-3.5 w-3.5 shrink-0 rounded accent-[#E13242]"
                  />
                  <span>我已核对全部消息内容,不含色情涉政或广告引流,后果自负</span>
                </label>
                <label class="flex cursor-pointer items-start gap-2 text-xs leading-relaxed text-ink select-none">
                  <input
                    type="checkbox"
                    bind:checked={agreeLicense}
                    onchange={() => {
                      exportResult = null;
                      exportError = '';
                    }}
                    class="mt-0.5 h-3.5 w-3.5 shrink-0 rounded accent-[#E13242]"
                  />
                  <span>我同意将本语录包以 CC0-1.0 方式公开共享供社区玩家自由导入与使用</span>
                </label>
              </div>

              <div class="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={exportBusy || shareCatIds.length === 0}
                  onclick={() => void generateExportPreview()}
                  class="inline-flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-45"
                >
                  <PackagePlus class="h-3.5 w-3.5 text-muted" />
                  <span>校验并生成分享介绍</span>
                </button>
                <button
                  type="button"
                  disabled={exportBusy || shareCatIds.length === 0}
                  onclick={() => void savePackFile()}
                  class="inline-flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-45"
                >
                  <Download class="h-3.5 w-3.5 text-muted" />
                  <span>导出 .vttpack.json</span>
                </button>
                <button
                  type="button"
                  disabled={exportBusy || shareCatIds.length === 0 || !submitAgreed}
                  onclick={() => void openGitHubSubmit()}
                  title={submitAgreed ? '打开 GitHub Discussions 发帖页' : '请先手动勾选上方两项确认'}
                  class="inline-flex items-center gap-1.5 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3.5 py-1.5 text-xs font-semibold text-white shadow-xs hover:brightness-105 disabled:opacity-45"
                >
                  <Send class="h-3.5 w-3.5" />
                  <span>前往 GitHub 投稿</span>
                  <ExternalLink class="h-3 w-3 opacity-80" />
                </button>
              </div>

              {#if savedPath}
                <div class="rounded-[4px] border border-emerald-600/25 bg-emerald-500/10 px-3 py-1.5 text-[11px] text-ready-ink">
                  已保存：{savedPath}
                </div>
              {/if}

              {#if exportResult}
                <div class="space-y-2 border-t border-hairline pt-3">
                  <div class="flex items-center justify-between gap-2">
                    <span class="text-[11px] font-bold tracking-wider text-ink-soft">
                      分享介绍文案（{formatBytes(exportResult.size_bytes)} · 校验通过）
                    </span>
                    <div class="flex items-center gap-1.5">
                      <button
                        type="button"
                        onclick={() => void copyText(exportResult!.share_intro, '分享介绍')}
                        class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover"
                      >
                        <Copy class="h-3 w-3 text-muted" />
                        <span>复制分享介绍</span>
                      </button>
                      <button
                        type="button"
                        onclick={() => void copyText(exportResult!.pack_json, '语录包 JSON')}
                        class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover"
                      >
                        <Copy class="h-3 w-3 text-muted" />
                        <span>复制包 JSON</span>
                      </button>
                    </div>
                  </div>
                  <textarea
                    readonly
                    rows={12}
                    value={exportResult.share_intro}
                    class="w-full rounded-[4px] border border-hairline bg-paper p-2.5 font-sans text-xs leading-relaxed text-ink focus:outline-none"
                  ></textarea>
                </div>
              {/if}

              <div class="rounded-[4px] bg-paper/80 px-3 py-2 text-[11px] leading-relaxed text-muted">
                <strong class="text-ink-soft">投稿上线说明：</strong>
                点击「前往 GitHub 投稿」会打开社区 <strong>Discussions</strong> 发帖页：小语录包会自动填好全部介绍、声明与正文，确认后直接发表即可；较大语录包会先弹出指引并自动复制正文，打开网页后替换正文中的占位行按 <kbd class="rounded border border-hairline-strong bg-surface px-1 py-0.2 font-mono text-[10px] text-ink">Ctrl + V</kbd> 粘贴并发表。维护者审核通过并打上 <code class="font-mono text-ink">approved</code> 标签后将自动上线（请确保不含色情涉政或广告引流，后果自负）。
              </div>
            </div>
          </div>
        {:else if activeTab === 'local'}
          {#if showingLocalPreview && hub}
            <PackPreviewPanel
              preview={hub.preview}
              onRepickLocal={() => void pickLocalPack()}
              onBack={() => void closePreview()}
              onStateUpdate={(next) => (hub = next)}
              {onImported}
              {onToast}
            />
          {:else}
            <!-- Local Dropzone & Picker -->
            <div class="flex flex-1 flex-col gap-3">
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                ondragover={(e) => {
                  e.preventDefault();
                  dragging = true;
                }}
                ondragleave={() => (dragging = false)}
                ondrop={(e) => void handleFileDrop(e)}
                class="card-elevated flex flex-1 flex-col items-center justify-center gap-3 rounded-[6px] border-2 border-dashed p-8 text-center transition-colors {dragging
                  ? 'border-valorant bg-valorant/6'
                  : 'border-hairline-strong bg-surface/60'}"
              >
                <div class="flex h-11 w-11 items-center justify-center rounded-full bg-valorant/10 text-valorant">
                  <FileUp class="h-5 w-5" />
                </div>
                <div>
                  <div class="text-sm font-bold text-ink">选择或拖放 .vttpack.json 语录包</div>
                  <p class="mt-1 text-xs text-muted">
                    导入前将完整展示分类与所有消息内容，并与本地消息库比对重复项，不会覆盖原有语录
                  </p>
                </div>
                <button
                  type="button"
                  disabled={pickingLocal}
                  onclick={() => void pickLocalPack()}
                  class="mt-1 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs hover:brightness-105 disabled:opacity-50"
                >
                  {pickingLocal ? '等待选择文件…' : '选择本地语录包文件…'}
                </button>
                <span class="text-[11px] text-muted">支持 UTF-8 编码的 .vttpack.json，单文件上限 1 MiB / 2000 条</span>
              </div>

              {#if localError}
                <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
                  {localError}
                </div>
              {/if}
            </div>
          {/if}
        {/if}
      </div>

      {#if submitGuide}
        <!-- Large-pack submission paste guide modal -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          transition:fade={{ duration: 120 }}
          class="fixed inset-0 z-50 flex items-center justify-center bg-ink/45 p-4"
          onclick={(e) => {
            if (e.target === e.currentTarget) submitGuide = null;
          }}
          onkeydown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation();
              submitGuide = null;
            }
          }}
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-label="大语录包投稿指引"
            class="card-elevated w-full max-w-[460px] rounded-[8px] border border-hairline-strong bg-paper p-5 shadow-2xl space-y-3.5"
          >
            <div class="flex items-start justify-between gap-2">
              <div>
                <h3 class="text-sm font-bold text-ink">投稿提示：打开网页后需按 Ctrl + V 粘贴</h3>
                <p class="mt-0.5 text-[11px] text-muted">
                  当前语录包共 {submitGuide.message_count} 条（{formatBytes(submitGuide.size_bytes)}），超过网页链接可自动填入的长度上限
                </p>
              </div>
              <button
                type="button"
                onclick={() => (submitGuide = null)}
                class="rounded-[4px] p-1 text-muted hover:bg-surface-hover hover:text-ink"
                aria-label="关闭指引"
              >
                <X class="h-4 w-4" />
              </button>
            </div>

            {#if submitCopied}
              <div class="flex items-center gap-2 rounded-[4px] border border-emerald-600/30 bg-emerald-500/10 px-3 py-2 text-xs font-medium text-ready-ink">
                <Check class="h-3.5 w-3.5 shrink-0" />
                <span>已将完整语录包内容自动复制到剪贴板，无需再手动寻找文件</span>
              </div>
            {:else}
              <div class="rounded-[4px] border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
                自动写入剪贴板失败，请先点击下方「重新复制内容」，再打开网页粘贴。
              </div>
            {/if}

            <ol class="space-y-2 rounded-[5px] border border-hairline bg-surface/70 p-3.5 text-xs leading-relaxed text-ink">
              <li class="flex items-start gap-2">
                <span class="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-valorant text-[10px] font-bold text-white">1</span>
                <span>点击下方 <strong>「复制内容并打开 Discussions 发帖页」</strong>，标题、语录包介绍与合规确认已自动填好。</span>
              </li>
              <li class="flex items-start gap-2">
                <span class="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-valorant text-[10px] font-bold text-white">2</span>
                <span>
                  拉到正文最下方的 <strong>「语录包 JSON 内容」</strong> 代码块里，删掉占位提示行并按
                  <kbd class="mx-0.5 rounded border border-hairline-strong bg-paper px-1.5 py-0.5 font-mono text-[11px] font-semibold text-valorant">Ctrl + V</kbd>
                  粘贴，核对无误后点击 <strong>Start discussion</strong> 发表即可。
                </span>
              </li>
            </ol>

            {#if submitOpened}
              <p class="text-[11px] text-muted">
                已为你打开浏览器。如果中途复制了其他文字导致剪贴板被覆盖，可点下方「重新复制内容」后再回到网页按 Ctrl + V。
              </p>
            {/if}

            <div class="flex flex-wrap items-center justify-end gap-2 border-t border-hairline pt-3">
              <button
                type="button"
                onclick={() => {
                  const payload = submitGuide!.compact_json || submitGuide!.pack_json;
                  void copyText(payload, '紧凑语录包 JSON').then(() => {
                    submitCopied = true;
                  });
                }}
                class="inline-flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
              >
                <Copy class="h-3.5 w-3.5 text-muted" />
                <span>重新复制内容</span>
              </button>
              <button
                type="button"
                onclick={() => void confirmLargePackSubmit()}
                class="inline-flex items-center gap-1.5 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs hover:brightness-105"
              >
                <Send class="h-3.5 w-3.5" />
                <span>{submitOpened ? '再次打开 Discussions' : '复制内容并打开 Discussions 发帖页'}</span>
                <ExternalLink class="h-3 w-3 opacity-80" />
              </button>
            </div>
          </div>
        </div>
      {/if}
    </div>
  </div>
{/if}
