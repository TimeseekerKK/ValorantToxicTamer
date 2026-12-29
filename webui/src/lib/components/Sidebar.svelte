<script lang="ts">
  import { fly } from 'svelte/transition';
  import {
    Compass,
    FolderOpen,
    SlidersHorizontal,
    Cpu,
    Settings,
    Tags,
    ChevronUp,
    Trash2,
    Inbox,
  } from 'lucide-svelte';
  import type { CategoryInfo } from '../types';

  interface Props {
    local: boolean;
    collapsed?: boolean;
    filter: string;
    totalMessages: number;
    categories: CategoryInfo[];
    clearLabel: string;
    clearCount: number;
    mcpActive: boolean;
    updateAvailable?: boolean;
    updateVersion?: string | null;
    onFilterChange: (id: string) => void;
    onOpenCategories: () => void;
    onOpenWheelPresets: () => void;
    onOpenMcp: () => void;
    onOpenSettings: () => void;
    onOpenPacks: () => void;
    onOpenImportTxt: () => void;
    onOpenClear: () => void;
    onOpenNative: (target: string) => void;
  }

  let {
    local,
    collapsed = false,
    filter,
    totalMessages,
    categories,
    clearLabel,
    clearCount,
    mcpActive,
    updateAvailable = false,
    updateVersion = null,
    onFilterChange,
    onOpenCategories,
    onOpenWheelPresets,
    onOpenMcp,
    onOpenSettings,
    onOpenPacks,
    onOpenImportTxt,
    onOpenClear,
    onOpenNative,
  }: Props = $props();

  let fileMenuOpen = $state(false);
  let settingsTitle = $derived(
    updateAvailable
      ? updateVersion
        ? `软件设置（发现新版本 ${updateVersion}）`
        : '软件设置（有新更新）'
      : '软件设置',
  );
</script>

<svelte:window
  onclick={(e) => {
    if (fileMenuOpen && !(e.target as HTMLElement).closest('[data-file-menu]')) {
      fileMenuOpen = false;
    }
  }}
/>

{#if collapsed}
  <aside class="flex w-[52px] shrink-0 flex-col items-center justify-between border-r border-hairline bg-canvas py-2.5 select-none">
    <div class="flex flex-col items-center gap-1.5">
      <button
        type="button"
        onclick={() => onFilterChange('all')}
        class="relative flex h-8 w-8 items-center justify-center rounded-[5px] border transition-colors {filter === 'all'
          ? 'border-ink/15 bg-surface text-ink shadow-xs'
          : 'border-transparent text-muted hover:bg-surface/75 hover:text-ink'}"
        title={`全部消息（${totalMessages}）`}
        aria-label={`全部消息（${totalMessages}）`}
      >
        {#if filter === 'all'}
          <span class="pointer-events-none absolute top-1.5 bottom-1.5 left-0 w-[2.5px] rounded-r-full bg-valorant"></span>
        {/if}
        <Inbox class="h-4 w-4" />
      </button>

      {#if local}
        <button
          type="button"
          onclick={onOpenCategories}
          class="flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-surface/75 hover:text-ink"
          title="新建 / 管理类别"
          aria-label="新建 / 管理类别"
        >
          <Tags class="h-4 w-4" />
        </button>
      {/if}
    </div>

    {#if local}
      <div class="flex flex-col items-center gap-1 border-t border-hairline pt-2.5">
        <button
          type="button"
          onclick={onOpenPacks}
          class="flex h-8 w-8 items-center justify-center rounded-[5px] text-valorant/90 transition-colors hover:bg-valorant/12 hover:text-valorant"
          title="语录广场（下载 / 分享）"
          aria-label="语录广场（下载 / 分享）"
        >
          <Compass class="h-4 w-4" />
        </button>

        <div class="relative" data-file-menu>
          <button
            type="button"
            onclick={() => (fileMenuOpen = !fileMenuOpen)}
            class="flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-surface/75 hover:text-ink"
            title="导入 / 导出"
            aria-label="导入 / 导出"
          >
            <FolderOpen class="h-4 w-4" />
          </button>

          {#if fileMenuOpen}
            <div
              transition:fly={{ x: -6, duration: 140 }}
              class="card-elevated absolute bottom-0 left-full z-30 ml-2 w-48 rounded-[5px] py-1 shadow-xl"
            >
              <button
                type="button"
                onclick={() => {
                  fileMenuOpen = false;
                  onOpenImportTxt();
                }}
                class="flex w-full items-center px-3 py-1.5 text-left text-xs text-ink transition-colors hover:bg-surface-hover"
              >
                导入 TXT…
              </button>
              {#each [
                ['export_txt', '导出 TXT…'],
                ['backup_json', '备份消息库为 JSON'],
                ['restore_json', '从 JSON 恢复消息库'],
                ['import_legacy', '导入旧版数据（空目录）'],
              ] as [target, label]}
                <button
                  type="button"
                  onclick={() => {
                    fileMenuOpen = false;
                    onOpenNative(target);
                  }}
                  class="flex w-full items-center px-3 py-1.5 text-left text-xs text-ink transition-colors hover:bg-surface-hover"
                >
                  {label}
                </button>
              {/each}
            </div>
          {/if}
        </div>

        <button
          type="button"
          onclick={onOpenWheelPresets}
          class="flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-surface/75 hover:text-ink"
          title="轮盘预设"
          aria-label="轮盘预设"
        >
          <SlidersHorizontal class="h-4 w-4" />
        </button>

        <button
          type="button"
          onclick={onOpenMcp}
          class="relative flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-surface/75 hover:text-ink"
          title={mcpActive ? 'MCP 服务（运行中）' : 'MCP 服务'}
          aria-label={mcpActive ? 'MCP 服务（运行中）' : 'MCP 服务'}
        >
          <Cpu class="h-4 w-4" />
          {#if mcpActive}
            <span class="absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-ready ring-2 ring-canvas"></span>
          {/if}
        </button>

        <button
          type="button"
          onclick={onOpenSettings}
          class="relative flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-surface/75 hover:text-ink"
          title={settingsTitle}
          aria-label={settingsTitle}
        >
          <Settings class="h-4 w-4" />
          {#if updateAvailable}
            <span
              class="pointer-events-none absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-valorant ring-2 ring-canvas"
              aria-hidden="true"
            ></span>
          {/if}
        </button>

        <div class="my-0.5 w-6 border-t border-hairline"></div>

        <button
          type="button"
          disabled={clearCount === 0}
          onclick={onOpenClear}
          class="flex h-8 w-8 items-center justify-center rounded-[5px] text-muted transition-colors hover:bg-valorant/12 hover:text-valorant disabled:opacity-35"
          title={`清空${clearLabel}（${clearCount}）…`}
          aria-label={`清空${clearLabel}（${clearCount}）…`}
        >
          <Trash2 class="h-4 w-4" />
        </button>
      </div>
    {/if}
  </aside>
{:else}
  <aside class="flex w-[212px] shrink-0 flex-col border-r border-hairline bg-canvas select-none">
    <div class="flex min-h-0 flex-1 flex-col">
      <div class="flex items-center gap-2 px-4 pt-3.5 pb-2">
        <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
        <span class="text-[11px] font-bold tracking-wider text-ink-soft">消息分类</span>
      </div>

      <div class="editorial-scroll flex-1 space-y-1 overflow-y-auto px-2.5 pb-2">
        <button
          type="button"
          onclick={() => onFilterChange('all')}
          class="relative flex w-full items-center justify-between overflow-hidden rounded-[5px] border py-2 pl-3 pr-2.5 text-left text-xs transition-colors {filter === 'all'
            ? 'border-ink/12 bg-surface font-semibold text-ink shadow-[0_1px_2px_rgba(17,24,34,0.05)]'
            : 'border-transparent bg-transparent text-ink-soft hover:bg-surface/65 hover:text-ink'}"
        >
          {#if filter === 'all'}
            <span class="pointer-events-none absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-r-full bg-valorant"></span>
          {/if}
          <span class="min-w-0 flex-1 truncate">全部消息</span>
          <span class="tabular ml-2 shrink-0 font-mono text-[11px] {filter === 'all' ? 'font-semibold text-ink-soft' : 'text-muted'}">
            {totalMessages}
          </span>
        </button>

        {#each categories as cat}
          {@const active = filter === cat.id}
          <button
            type="button"
            onclick={() => onFilterChange(cat.id)}
            class="relative flex w-full items-center justify-between overflow-hidden rounded-[5px] border py-2 pl-3 pr-2.5 text-left text-xs transition-colors {active
              ? 'border-ink/12 bg-surface font-semibold text-ink shadow-[0_1px_2px_rgba(17,24,34,0.05)]'
              : 'border-transparent bg-transparent text-ink-soft hover:bg-surface/65 hover:text-ink'}"
            title={cat.name}
          >
            {#if active}
              <span class="pointer-events-none absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-r-full bg-valorant"></span>
            {/if}
            <span class="min-w-0 flex-1 truncate">{cat.name}</span>
            <span class="tabular ml-2 shrink-0 font-mono text-[11px] {active ? 'font-semibold text-ink-soft' : 'text-muted'}">
              {cat.count}
            </span>
          </button>
        {/each}
      </div>

      {#if local}
        <div class="px-2.5 pb-3 pt-1">
          <button
            type="button"
            onclick={onOpenCategories}
            class="flex w-full items-center justify-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface py-1.5 text-xs font-medium text-ink shadow-xs transition-all hover:border-ink/35 hover:bg-surface-hover active:scale-[0.98]"
          >
            <Tags class="h-3.5 w-3.5 text-muted" />
            <span>新建 / 管理类别</span>
          </button>
        </div>
      {/if}
    </div>

    {#if local}
      <div class="space-y-0.5 border-t border-hairline bg-canvas/80 p-2.5">
        <button
          type="button"
          onclick={onOpenPacks}
          class="flex w-full items-center justify-between rounded-[4px] px-2.5 py-1.5 text-xs font-medium text-ink transition-colors hover:bg-valorant/10 hover:text-valorant"
          title="浏览社区精选语录包或打包分享"
        >
          <span class="flex items-center gap-2">
            <Compass class="h-3.5 w-3.5 text-valorant" />
            <span>语录广场</span>
          </span>
          <span class="rounded-[2px] bg-valorant/12 px-1.5 py-0.5 text-[9.5px] font-semibold text-valorant">
            分享
          </span>
        </button>

        <div class="relative" data-file-menu>
          <button
            type="button"
            onclick={() => (fileMenuOpen = !fileMenuOpen)}
            class="flex w-full items-center justify-between rounded-[4px] px-2.5 py-1.5 text-xs text-ink-soft transition-colors hover:bg-surface/75 hover:text-ink"
          >
            <span class="flex items-center gap-2">
              <FolderOpen class="h-3.5 w-3.5 text-muted" />
              <span>导入 / 导出</span>
            </span>
            <ChevronUp class="h-3 w-3 text-muted transition-transform duration-150 {fileMenuOpen ? 'rotate-180' : ''}" />
          </button>

          {#if fileMenuOpen}
            <div
              transition:fly={{ y: 6, duration: 140 }}
              class="card-elevated absolute bottom-full left-0 z-30 mb-1.5 w-52 rounded-[5px] py-1 shadow-xl"
            >
              <button
                type="button"
                onclick={() => {
                  fileMenuOpen = false;
                  onOpenImportTxt();
                }}
                class="flex w-full items-center px-3 py-1.5 text-left text-xs text-ink transition-colors hover:bg-surface-hover"
              >
                导入 TXT…
              </button>
              {#each [
                ['export_txt', '导出 TXT…'],
                ['backup_json', '备份消息库为 JSON'],
                ['restore_json', '从 JSON 恢复消息库'],
                ['import_legacy', '导入旧版数据（空目录）'],
              ] as [target, label]}
                <button
                  type="button"
                  onclick={() => {
                    fileMenuOpen = false;
                    onOpenNative(target);
                  }}
                  class="flex w-full items-center px-3 py-1.5 text-left text-xs text-ink transition-colors hover:bg-surface-hover"
                >
                  {label}
                </button>
              {/each}
            </div>
          {/if}
        </div>

        <button
          type="button"
          onclick={onOpenWheelPresets}
          class="flex w-full items-center gap-2 rounded-[4px] px-2.5 py-1.5 text-xs text-ink-soft transition-colors hover:bg-surface/75 hover:text-ink"
          title="配置轮盘预设类别"
        >
          <SlidersHorizontal class="h-3.5 w-3.5 text-muted" />
          <span>轮盘预设</span>
        </button>

        <button
          type="button"
          onclick={onOpenMcp}
          class="flex w-full items-center justify-between rounded-[4px] px-2.5 py-1.5 text-xs text-ink-soft transition-colors hover:bg-surface/75 hover:text-ink"
          title="配置本机 MCP 服务与权限"
        >
          <span class="flex items-center gap-2">
            <Cpu class="h-3.5 w-3.5 text-muted" />
            <span>MCP 服务</span>
          </span>
          {#if mcpActive}
            <span class="inline-flex items-center gap-1 rounded-full border border-emerald-600/25 bg-emerald-500/12 px-1.5 py-0.5 text-[10px] font-medium text-ready-ink">
              <span class="h-1.5 w-1.5 rounded-full bg-ready"></span>
              运行中
            </span>
          {/if}
        </button>

        <button
          type="button"
          onclick={onOpenSettings}
          class="flex w-full items-center justify-between rounded-[4px] px-2.5 py-1.5 text-xs text-ink-soft transition-colors hover:bg-surface/75 hover:text-ink"
          title={settingsTitle}
          aria-label={settingsTitle}
        >
          <span class="flex items-center gap-2">
            <Settings class="h-3.5 w-3.5 text-muted" />
            <span>软件设置</span>
          </span>
          {#if updateAvailable}
            <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-valorant" aria-hidden="true"></span>
          {/if}
        </button>

        <div class="my-1 border-t border-hairline"></div>

        <button
          type="button"
          disabled={clearCount === 0}
          onclick={onOpenClear}
          class="flex w-full items-center gap-2 rounded-[4px] px-2.5 py-1.5 text-xs text-muted transition-colors hover:bg-valorant/10 hover:text-valorant disabled:opacity-40"
          title={`清空${clearLabel}（${clearCount}）…`}
        >
          <Trash2 class="h-3.5 w-3.5 shrink-0" />
          <span class="min-w-0 flex-1 truncate text-left">清空{clearLabel}（{clearCount}）</span>
        </button>
      </div>
    {/if}
  </aside>
{/if}
