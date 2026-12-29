<script lang="ts">
  import { Minus, Square, X, PanelLeftClose, PanelLeftOpen, Sun, Moon, Monitor } from 'lucide-svelte';
  import appIcon from '../../assets/app-icon.png';
  import { windowCmd } from '../bridge';
  import type { ThemeMode } from '../theme';

  interface Props {
    version: string;
    local: boolean;
    hasTray: boolean;
    enabled: boolean;
    paused: boolean;
    updateAvailable?: boolean;
    updateVersion?: string | null;
    maximized: boolean;
    sidebarOpen: boolean;
    themeMode: ThemeMode;
    onToggleSidebar: () => void;
    onOpenUpdate: () => void;
    onOpenSettings: () => void;
    onTogglePause: () => void;
    onCycleTheme: () => void;
  }

  let {
    version,
    local,
    hasTray,
    enabled,
    paused,
    updateAvailable = false,
    updateVersion = null,
    maximized,
    sidebarOpen,
    themeMode,
    onToggleSidebar,
    onOpenUpdate,
    onOpenSettings,
    onTogglePause,
    onCycleTheme,
  }: Props = $props();

  let statusMeta = $derived.by(() => {
    if (!local) {
      return {
        text: '只读预览',
        dot: 'bg-muted',
        pill: 'border-hairline-strong text-muted bg-canvas/70',
        pulse: false,
        title: '当前为只读预览模式',
        clickable: false,
      };
    }
    if (!enabled) {
      return {
        text: '发送未启用',
        dot: 'bg-muted',
        pill: 'border-hairline-strong text-muted bg-canvas/70 hover:border-ink/35 hover:text-ink',
        pulse: false,
        title: '点击前往设置启用发送快捷键',
        clickable: true,
      };
    }
    if (paused) {
      return {
        text: '发送已暂停',
        dot: 'bg-amber',
        pill: 'border-amber-600/30 text-amber-800 dark:text-amber-300 bg-amber-500/12 hover:bg-amber-500/20',
        pulse: false,
        title: '点击继续发送',
        clickable: true,
      };
    }
    return {
      text: '发送已就绪',
      dot: 'bg-ready',
      pill: 'border-emerald-600/25 text-ready-ink bg-emerald-500/10 hover:bg-emerald-500/18',
      pulse: true,
      title: '点击暂停发送',
      clickable: true,
    };
  });

  let themeLabel = $derived(
    themeMode === 'dark' ? '外观：深色（点击切换为跟随系统）' : themeMode === 'system' ? '外观：跟随系统（点击切换为浅色）' : '外观：浅色（点击切换为深色）',
  );

  let closeLabel = $derived(hasTray ? '关闭到托盘' : '关闭窗口');
  let updateTitle = $derived(
    updateAvailable
      ? updateVersion
        ? `发现新版本 ${updateVersion}，点击检查更新`
        : '发现新版本，点击检查更新'
      : '检查更新',
  );

  function onStatusClick() {
    if (!local) return;
    if (!enabled) {
      onOpenSettings();
    } else {
      onTogglePause();
    }
  }

  function onHeaderMouseDown(e: MouseEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button')) return;
    windowCmd('drag');
  }

  function onHeaderDblClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest('button')) return;
    windowCmd('toggle_maximize');
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header
  class="flex h-[44px] shrink-0 items-center justify-between border-b border-hairline bg-paper px-3 select-none"
  onmousedown={onHeaderMouseDown}
  ondblclick={onHeaderDblClick}
>
  <div class="flex min-w-0 items-center gap-2.5">
    <button
      type="button"
      onclick={onToggleSidebar}
      class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-hover hover:text-ink active:scale-95"
      title={sidebarOpen ? '收起分类侧栏' : '展开分类侧栏'}
      aria-label={sidebarOpen ? '收起分类侧栏' : '展开分类侧栏'}
    >
      {#if sidebarOpen}
        <PanelLeftClose class="h-4 w-4" />
      {:else}
        <PanelLeftOpen class="h-4 w-4" />
      {/if}
    </button>

    <img
      src={appIcon}
      alt="ValorantToxicTamer"
      draggable="false"
      class="h-6 w-6 shrink-0 rounded-[4px] object-cover shadow-sm"
    />

    <span class="titlebar-trim-cap truncate font-display text-[15px] leading-none font-bold tracking-wide text-ink">
      ValorantToxicTamer
    </span>

    {#if local}
      <button
        type="button"
        onclick={onOpenUpdate}
        title={updateTitle}
        aria-label={updateTitle}
        class="relative inline-flex h-5 shrink-0 cursor-pointer items-center justify-center rounded-[3px] border border-hairline bg-surface px-1.5 font-mono text-[10px] leading-none font-medium text-muted transition-colors hover:border-ink/35 hover:bg-surface-hover hover:text-ink active:scale-95"
      >
        <span class="titlebar-trim-cap">v{version}</span>
        {#if updateAvailable}
          <span
            class="pointer-events-none absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-valorant ring-2 ring-paper"
            aria-hidden="true"
          ></span>
        {/if}
      </button>
    {:else}
      <span class="inline-flex h-5 shrink-0 items-center justify-center rounded-[3px] border border-hairline bg-surface px-1.5 font-mono text-[10px] leading-none font-medium text-muted">
        <span class="titlebar-trim-cap">v{version}</span>
      </span>
    {/if}

    {#if statusMeta.clickable}
      <button
        type="button"
        onclick={onStatusClick}
        title={statusMeta.title}
        aria-label={statusMeta.title}
        class="ml-1 inline-flex h-[22px] shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-[11px] leading-none font-medium transition-colors active:scale-95 {statusMeta.pill}"
      >
        <span
          class="inline-flex h-1.5 w-1.5 shrink-0 rounded-full {statusMeta.dot} {statusMeta.pulse
            ? 'shadow-[0_0_0_2.5px_rgba(16,185,129,0.22)]'
            : ''}"
        ></span>
        <span class="titlebar-trim-text">{statusMeta.text}</span>
      </button>
    {:else}
      <div class="ml-1 inline-flex h-[22px] shrink-0 items-center gap-1.5 rounded-full border px-2.5 text-[11px] leading-none font-medium {statusMeta.pill}">
        <span class="inline-flex h-1.5 w-1.5 shrink-0 rounded-full {statusMeta.dot}"></span>
        <span class="titlebar-trim-text">{statusMeta.text}</span>
      </div>
    {/if}
  </div>

  <div class="flex shrink-0 items-center gap-1">
    <button
      type="button"
      onclick={onCycleTheme}
      class="mr-1 flex h-7 w-7 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-hover hover:text-ink active:scale-95"
      title={themeLabel}
      aria-label={themeLabel}
    >
      {#if themeMode === 'dark'}
        <Moon class="h-3.5 w-3.5" />
      {:else if themeMode === 'system'}
        <Monitor class="h-3.5 w-3.5" />
      {:else}
        <Sun class="h-3.5 w-3.5" />
      {/if}
    </button>

    <button
      type="button"
      onclick={() => windowCmd('minimize')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-hover hover:text-ink"
      title="最小化"
      aria-label="最小化"
    >
      <Minus class="h-3.5 w-3.5" />
    </button>
    <button
      type="button"
      onclick={() => windowCmd('toggle_maximize')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-hover hover:text-ink"
      title={maximized ? '还原窗口' : '最大化窗口'}
      aria-label={maximized ? '还原窗口' : '最大化窗口'}
    >
      {#if maximized}
        <svg class="h-3 w-3" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2">
          <rect x="2" y="4" width="6.5" height="6.5" rx="0.6" />
          <path d="M4.2 4V2.2a.6.6 0 0 1 .6-.6h5a.6.6 0 0 1 .6.6v5a.6.6 0 0 1-.6.6H8.5" />
        </svg>
      {:else}
        <Square class="h-3 w-3" />
      {/if}
    </button>
    <button
      type="button"
      onclick={() => windowCmd('close')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-valorant hover:text-white"
      aria-label={closeLabel}
      title={closeLabel}
    >
      <X class="h-3.5 w-3.5" />
    </button>
  </div>
</header>

<style>
  .titlebar-trim-cap {
    text-box-trim: trim-both;
    text-box-edge: cap alphabetic;
  }

  .titlebar-trim-text {
    text-box-trim: trim-both;
    text-box-edge: text;
  }

  @supports not (text-box-trim: trim-both) {
    .titlebar-trim-cap {
      transform: translateY(1px);
    }
  }
</style>
