<script lang="ts">
  import { Minus, Square, X, PanelLeftClose, PanelLeftOpen } from 'lucide-svelte';
  import { windowCmd } from '../bridge';

  interface Props {
    version: string;
    local: boolean;
    enabled: boolean;
    paused: boolean;
    sidebarOpen: boolean;
    onToggleSidebar: () => void;
    onOpenUpdate: () => void;
  }

  let { version, local, enabled, paused, sidebarOpen, onToggleSidebar, onOpenUpdate }: Props = $props();

  let statusMeta = $derived.by(() => {
    if (!local) {
      return {
        text: '只读预览',
        dot: 'bg-muted',
        pill: 'border-hairline-strong text-muted bg-canvas/70',
        pulse: false,
      };
    }
    if (!enabled) {
      return {
        text: '发送未启用',
        dot: 'bg-muted',
        pill: 'border-hairline-strong text-muted bg-canvas/70',
        pulse: false,
      };
    }
    if (paused) {
      return {
        text: '发送已暂停',
        dot: 'bg-amber',
        pill: 'border-amber-600/30 text-amber-800 bg-amber-500/12',
        pulse: false,
      };
    }
    return {
      text: '发送已就绪',
      dot: 'bg-ready',
      pill: 'border-emerald-600/25 text-ready-ink bg-emerald-500/10',
      pulse: true,
    };
  });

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
  <div class="flex items-center gap-2.5">
    <button
      type="button"
      onclick={onToggleSidebar}
      class="flex h-7 w-7 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-hover hover:text-ink active:scale-95"
      title={sidebarOpen ? '收起分类侧栏' : '展开分类侧栏'}
      aria-label={sidebarOpen ? '收起分类侧栏' : '展开分类侧栏'}
    >
      {#if sidebarOpen}
        <PanelLeftClose class="h-4 w-4" />
      {:else}
        <PanelLeftOpen class="h-4 w-4" />
      {/if}
    </button>

    <div class="flex h-6 w-6 items-center justify-center rounded-[4px] bg-gradient-to-br from-[#FF5463] to-[#E13242] text-white shadow-sm">
      <svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="currentColor">
        <path d="M3 4l7.5 10.2V19L3 9.2V4zm18 0l-7.5 10.2V19L21 9.2V4z" />
      </svg>
    </div>

    <span class="font-display text-[15px] font-bold tracking-wide text-ink">
      ValorantToxicTamer
    </span>

    {#if local}
      <button
        type="button"
        onclick={onOpenUpdate}
        title="检查更新"
        aria-label="检查更新"
        class="cursor-pointer rounded-[3px] border border-hairline bg-surface px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted transition-colors hover:border-ink/35 hover:bg-surface-hover hover:text-ink active:scale-95"
      >
        v{version}
      </button>
    {:else}
      <span class="rounded-[3px] border border-hairline bg-surface px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted">
        v{version}
      </span>
    {/if}

    <div class="ml-1 flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium {statusMeta.pill}">
      <span class="relative flex h-1.5 w-1.5">
        {#if statusMeta.pulse}
          <span class="absolute inline-flex h-full w-full animate-ping rounded-full bg-ready opacity-75"></span>
        {/if}
        <span class="relative inline-flex h-1.5 w-1.5 rounded-full {statusMeta.dot}"></span>
      </span>
      <span>{statusMeta.text}</span>
    </div>
  </div>

  <div class="flex items-center gap-1">
    <button
      type="button"
      onclick={() => windowCmd('minimize')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-hover hover:text-ink"
      aria-label="最小化"
    >
      <Minus class="h-3.5 w-3.5" />
    </button>
    <button
      type="button"
      onclick={() => windowCmd('toggle_maximize')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-hover hover:text-ink"
      aria-label="最大化或还原"
    >
      <Square class="h-3 w-3" />
    </button>
    <button
      type="button"
      onclick={() => windowCmd('close')}
      class="flex h-7 w-8 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-valorant hover:text-white"
      aria-label="关闭到托盘"
      title="关闭窗口"
    >
      <X class="h-3.5 w-3.5" />
    </button>
  </div>
</header>
