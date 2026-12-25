<script lang="ts">
  import { Play, Pause, RotateCcw, Check } from 'lucide-svelte';
  import type { PreviewItem, WheelOption } from '../types';
  import { rpc } from '../bridge';

  interface Props {
    local: boolean;
    enabled: boolean;
    paused: boolean;
    busy: boolean;
    compactWidth?: boolean;
    compactHeight?: boolean;
    options: WheelOption[];
    selectedCategories: string[];
    preview: PreviewItem[];
    modeLabel: string;
    onChoose: (categories: string[]) => Promise<void>;
    onUseAll: () => Promise<void>;
    onTogglePause: () => Promise<void>;
    onSimulateNext: () => Promise<void>;
  }

  let {
    local,
    enabled,
    paused,
    busy,
    compactWidth = false,
    compactHeight = false,
    options,
    selectedCategories,
    preview,
    modeLabel,
    onChoose,
    onUseAll,
    onTogglePause,
    onSimulateNext,
  }: Props = $props();

  let hoverId = $state<string | null>(null);
  let draftOrder = $state<string[]>([]);
  let sorting = $state(false);
  let livePreview = $state<PreviewItem[]>([]);
  let previewRequest = 0;

  let wheelOptions = $derived(options.filter((o) => !o.is_all));

  $effect(() => {
    if (!hoverId && !sorting) {
      livePreview = preview;
    }
  });

  async function refreshPreview(ids: string[]) {
    const req = ++previewRequest;
    try {
      const res = await rpc<{ preview: PreviewItem[] }>('wheel_preview', { categories: ids });
      if (req === previewRequest) {
        livePreview = res.preview;
      }
    } catch {
      // Ignore transient preview errors
    }
  }

  const CX = 160;
  const CY = 160;
  const R_INNER = 48;
  const R_OUTER = 130;
  const TICKS = Array.from({ length: 60 }, (_, i) => i);

  function polar(angleDeg: number, radius: number): [number, number] {
    const rad = ((angleDeg - 90) * Math.PI) / 180;
    return [CX + radius * Math.cos(rad), CY + radius * Math.sin(rad)];
  }

  function sectorPath(index: number, total: number, rIn: number, rOut: number): string {
    if (total <= 1) {
      return `M ${CX} ${CY - rOut} A ${rOut} ${rOut} 0 1 1 ${CX - 0.01} ${CY - rOut} Z M ${CX} ${CY - rIn} A ${rIn} ${rIn} 0 1 0 ${CX - 0.01} ${CY - rIn} Z`;
    }
    const step = 360 / total;
    const gap = 2.0;
    const start = index * step - step / 2 + gap / 2;
    const end = (index + 1) * step - step / 2 - gap / 2;
    const [x1, y1] = polar(start, rOut);
    const [x2, y2] = polar(end, rOut);
    const [x3, y3] = polar(end, rIn);
    const [x4, y4] = polar(start, rIn);
    const large = end - start > 180 ? 1 : 0;
    return `M ${x1} ${y1} A ${rOut} ${rOut} 0 ${large} 1 ${x2} ${y2} L ${x3} ${y3} A ${rIn} ${rIn} 0 ${large} 0 ${x4} ${y4} Z`;
  }

  function outerArcPath(index: number, total: number, r: number): string {
    if (total <= 1) return '';
    const step = 360 / total;
    const gap = 5.0;
    const start = index * step - step / 2 + gap / 2;
    const end = (index + 1) * step - step / 2 - gap / 2;
    const [x1, y1] = polar(start, r);
    const [x2, y2] = polar(end, r);
    const large = end - start > 180 ? 1 : 0;
    return `M ${x1} ${y1} A ${r} ${r} 0 ${large} 1 ${x2} ${y2}`;
  }

  function labelPos(index: number, total: number): [number, number] {
    const step = 360 / Math.max(total, 1);
    const mid = index * step;
    return polar(mid, (R_INNER + R_OUTER) / 2);
  }

  function handleHover(opt: WheelOption | null) {
    const nextId = opt?.id ?? null;
    if (hoverId === nextId) return;
    hoverId = nextId;
    if (sorting) return;
    if (!opt) {
      previewRequest++;
      livePreview = preview;
      return;
    }
    if (opt.available) {
      void refreshPreview([opt.id]);
    } else {
      livePreview = [];
    }
  }

  function handleLeftClick(opt: WheelOption) {
    if (busy || !opt.available) return;
    if (!sorting) {
      sorting = true;
      draftOrder = [opt.id];
    } else if (draftOrder.includes(opt.id)) {
      draftOrder = draftOrder.filter((id) => id !== opt.id);
      if (draftOrder.length === 0) {
        sorting = false;
        livePreview = preview;
        return;
      }
    } else {
      draftOrder = [...draftOrder, opt.id];
    }
    void refreshPreview(draftOrder);
  }

  function handleRightClick(e: MouseEvent, opt: WheelOption) {
    e.preventDefault();
    if (!sorting) return;
    draftOrder = draftOrder.filter((id) => id !== opt.id);
    if (draftOrder.length === 0) {
      sorting = false;
      livePreview = preview;
    } else {
      void refreshPreview(draftOrder);
    }
  }

  async function applyDraft() {
    if (draftOrder.length === 0) return;
    const chosen = [...draftOrder];
    sorting = false;
    draftOrder = [];
    await onChoose(chosen);
  }

  function cancelDraft() {
    sorting = false;
    draftOrder = [];
    livePreview = preview;
  }

  function truncate(text: string, max = 10): string {
    return text.length > max ? `${text.slice(0, max - 1)}…` : text;
  }
</script>

<aside class="flex shrink-0 flex-col gap-2.5 border-l border-hairline bg-canvas p-3 transition-[width] duration-150 {compactWidth ? 'w-[304px]' : 'w-[348px]'}">
  <!-- 1. Combat Control Card -->
  <div class="card-elevated rounded-[6px] p-3">
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2">
        <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
        <span class="text-[11px] font-bold tracking-wider text-ink-soft">实战发送控制</span>
      </div>

      {#if sorting}
        <span class="rounded-full bg-valorant/10 px-2 py-0.5 text-[10.5px] font-semibold text-valorant">
          排序中 · 已选 {draftOrder.length} 项
        </span>
      {:else}
        <span class="max-w-[165px] truncate rounded-full border border-hairline bg-paper px-2 py-0.5 text-[10.5px] text-muted" title={modeLabel}>
          {local ? modeLabel : '只读演示'}
        </span>
      {/if}
    </div>

    <div class="mt-2.5">
      {#if enabled}
        <button
          type="button"
          disabled={busy}
          onclick={onTogglePause}
          class="flex w-full items-center justify-center gap-2 rounded-[4px] px-4 py-2 text-xs font-bold tracking-wide text-white shadow-xs transition-all active:translate-y-[0.5px] disabled:opacity-50 {paused
            ? 'bg-gradient-to-b from-[#1F2937] to-[#111822] hover:brightness-110'
            : 'bg-gradient-to-b from-[#FF5261] to-[#E13242] hover:brightness-105'}"
        >
          {#if paused}
            <Play class="h-3.5 w-3.5 fill-current" />
            <span>继续发送</span>
          {:else}
            <Pause class="h-3.5 w-3.5 fill-current" />
            <span>暂停发送</span>
          {/if}
        </button>
      {:else}
        <button
          type="button"
          onclick={onSimulateNext}
          class="flex w-full items-center justify-center gap-2 rounded-[4px] border border-hairline-strong bg-paper px-4 py-2 text-xs font-semibold text-ink transition-all hover:bg-surface-hover active:translate-y-[0.5px]"
          title="仅推进本地演示进度，不向游戏发送按键"
        >
          <Play class="h-3.5 w-3.5" />
          <span>模拟下一条</span>
        </button>
      {/if}
    </div>
  </div>

  <!-- 2. Precision Tactical Instrument Wheel -->
  <div class="card-elevated relative flex flex-col items-center rounded-[6px] bg-gradient-to-b from-surface to-paper/60 px-2.5 py-2.5">
    <!-- Four architectural SVG corner brackets -->
    <svg class="pointer-events-none absolute top-2 left-2 h-2.5 w-2.5 text-ink/25" viewBox="0 0 10 10" fill="none">
      <path d="M1 9V1H9" stroke="currentColor" stroke-width="1.2" />
    </svg>
    <svg class="pointer-events-none absolute top-2 right-2 h-2.5 w-2.5 text-ink/25" viewBox="0 0 10 10" fill="none">
      <path d="M1 1H9V9" stroke="currentColor" stroke-width="1.2" />
    </svg>
    <svg class="pointer-events-none absolute bottom-2 left-2 h-2.5 w-2.5 text-ink/25" viewBox="0 0 10 10" fill="none">
      <path d="M1 1V9H9" stroke="currentColor" stroke-width="1.2" />
    </svg>
    <svg class="pointer-events-none absolute bottom-2 right-2 h-2.5 w-2.5 text-ink/25" viewBox="0 0 10 10" fill="none">
      <path d="M9 1V9H1" stroke="currentColor" stroke-width="1.2" />
    </svg>

    <svg viewBox="0 0 320 320" class="select-none overflow-visible transition-[width,height] duration-150 {compactHeight ? 'h-[192px] w-[192px]' : 'h-[234px] w-[234px]'}">
      <defs>
        <linearGradient id="wheelRedGrad" x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stop-color="#FF5463" />
          <stop offset="100%" stop-color="#E03040" />
        </linearGradient>
      </defs>

      <!-- Recessed dial plate ring -->
      <circle cx={CX} cy={CY} r={R_OUTER + 1} fill="var(--color-hairline)" opacity="0.45" stroke="var(--color-hairline-strong)" stroke-width="1" />
      <circle cx={CX} cy={CY} r={R_INNER - 2} fill="none" stroke="var(--color-hairline-strong)" stroke-width="1" />

      <!-- Outer precision degree ticks -->
      {#each TICKS as tick}
        {@const deg = tick * 6}
        {@const major = tick % 15 === 0}
        {@const mid = tick % 5 === 0}
        {@const [x1, y1] = polar(deg, R_OUTER + 5)}
        {@const [x2, y2] = polar(deg, R_OUTER + (major ? 13 : mid ? 9 : 7))}
        <line
          {x1}
          {y1}
          {x2}
          {y2}
          stroke="var(--color-ink)"
          stroke-opacity={major ? 0.45 : mid ? 0.25 : 0.12}
          stroke-width={major ? 1.3 : 0.9}
        />
      {/each}

      {#each wheelOptions as opt, idx}
        {@const isHovered = hoverId === opt.id}
        {@const draftIdx = draftOrder.indexOf(opt.id)}
        {@const isActive = selectedCategories.includes(opt.id)}
        {@const [lx, ly] = labelPos(idx, wheelOptions.length)}
        {@const step = 360 / Math.max(wheelOptions.length, 1)}
        {@const rad = ((idx * step - 90) * Math.PI) / 180}
        {@const pop = isHovered && opt.available ? 4.5 : 0}
        {@const tx = Math.cos(rad) * pop}
        {@const ty = Math.sin(rad) * pop}
        {@const isRedFill = draftIdx < 0 && (isHovered || isActive) && opt.available}

        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <g
          class="cursor-pointer transition-transform duration-200 ease-out"
          style="transform: translate({tx}px, {ty}px);"
          onmouseenter={() => handleHover(opt)}
          onmouseleave={() => handleHover(null)}
          onclick={() => handleLeftClick(opt)}
          oncontextmenu={(e) => handleRightClick(e, opt)}
        >
          <title>{opt.name}（{opt.count} 条）</title>
          <path
            d={sectorPath(idx, wheelOptions.length, R_INNER, R_OUTER)}
            fill-rule="evenodd"
            fill={!opt.available
              ? 'var(--color-wheel-disabled)'
              : draftIdx >= 0
                ? '#141D28'
                : isRedFill
                  ? 'url(#wheelRedGrad)'
                  : 'var(--color-wheel-surface)'}
            stroke={!opt.available
              ? 'var(--color-hairline)'
              : draftIdx >= 0
                ? '#FF4655'
                : isRedFill
                  ? '#D42838'
                  : 'var(--color-hairline-strong)'}
            stroke-width={draftIdx >= 0 || isHovered ? 1.4 : 1}
            class="transition-colors duration-150"
          />

          {#if isRedFill || draftIdx >= 0}
            <path
              d={outerArcPath(idx, wheelOptions.length, R_OUTER - 3)}
              fill="none"
              stroke={draftIdx >= 0 ? '#FF4655' : 'rgba(255, 255, 255, 0.55)'}
              stroke-width="1.6"
              stroke-linecap="round"
            />
          {/if}

          <text
            x={lx}
            y={ly - 4}
            text-anchor="middle"
            dominant-baseline="middle"
            class="pointer-events-none text-[12px] font-bold"
            fill={!opt.available
              ? 'var(--color-wheel-disabled-text)'
              : draftIdx >= 0 || isRedFill
                ? '#FFFFFF'
                : 'var(--color-ink)'}
          >
            {truncate(opt.name, 7)}
          </text>
          <text
            x={lx}
            y={ly + 12}
            text-anchor="middle"
            dominant-baseline="middle"
            class="pointer-events-none text-[10px]"
            fill={!opt.available
              ? 'var(--color-wheel-disabled-sub)'
              : draftIdx >= 0 || isRedFill
                ? 'rgba(255,255,255,0.84)'
                : 'var(--color-muted)'}
          >
            {opt.count} 条
          </text>

          {#if draftIdx >= 0}
            <circle cx={lx} cy={ly - 23} r="9" fill="#FF4655" stroke="#FFFFFF" stroke-width="1.5" />
            <text
              x={lx}
              y={ly - 22.5}
              text-anchor="middle"
              dominant-baseline="middle"
              fill="#FFFFFF"
              class="pointer-events-none text-[10px] font-bold"
            >
              {draftIdx + 1}
            </text>
          {/if}
        </g>
      {/each}

      <!-- Center Reset Hub -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <g
        class="cursor-pointer"
        onclick={() => {
          cancelDraft();
          void onUseAll();
        }}
      >
        <title>切回全部消息</title>
        <circle cx={CX} cy={CY + 2} r={R_INNER - 5} fill="var(--color-hairline)" />
        <circle
          cx={CX}
          cy={CY}
          r={R_INNER - 6}
          fill={selectedCategories.length === 0 ? 'var(--color-wheel-hub-active)' : 'var(--color-wheel-hub)'}
          stroke={selectedCategories.length === 0 ? '#FF4655' : 'var(--color-hairline-strong)'}
          stroke-width={selectedCategories.length === 0 ? 1.8 : 1.2}
        />
        <circle
          cx={CX}
          cy={CY}
          r={R_INNER - 10}
          fill="none"
          stroke="var(--color-hairline)"
          stroke-width="0.8"
        />
        <text x={CX} y={CY - 5} text-anchor="middle" fill="var(--color-ink)" class="text-[12px] font-bold">
          全部消息
        </text>
        <text x={CX} y={CY + 11} text-anchor="middle" fill="var(--color-muted)" class="text-[10px]">
          {selectedCategories.length === 0 ? '当前范围' : '点击切回'}
        </text>
      </g>
    </svg>

    {#if sorting}
      <div class="mt-2 flex w-full items-center gap-2 px-1">
        <button
          type="button"
          onclick={applyDraft}
          class="flex flex-1 items-center justify-center gap-1.5 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-3 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 active:translate-y-[0.5px]"
        >
          <Check class="h-3.5 w-3.5" />
          <span>{draftOrder.length === 1 ? '锁定该类别' : `应用交替顺序 (${draftOrder.length})`}</span>
        </button>
        <button
          type="button"
          onclick={cancelDraft}
          class="flex items-center justify-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1.5 text-xs text-ink-soft hover:bg-surface-hover"
        >
          <RotateCcw class="h-3.5 w-3.5" />
          <span>取消</span>
        </button>
      </div>
    {:else if wheelOptions.length === 0}
      <p class="mt-1 px-2 text-center text-[10.5px] text-muted">
        暂无可用预设类别，可点击左侧「轮盘预设」配置
      </p>
    {:else}
      <p class="mt-1 px-2 text-center text-[10.5px] text-muted">
        左键点选加入/移出排序，右键移出；下方确认应用
      </p>
    {/if}
  </div>

  <!-- 3. Next 5 Queue Preview (Hero #1 + Compact #2-#5) -->
  <div class="card-elevated flex min-h-0 flex-1 flex-col rounded-[6px] p-3">
    <div class="mb-2 flex items-center justify-between">
      <div class="flex items-center gap-2">
        <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
        <span class="text-[11px] font-bold tracking-wider text-ink-soft">接下来 5 条预览</span>
      </div>
      <span class="text-[10.5px] text-muted">
        {hoverId ? '悬停预览' : sorting ? '草稿预览' : '当前队列'}
      </span>
    </div>

    {#if livePreview.length === 0}
      <div class="flex flex-1 items-center justify-center text-xs text-muted">
        当前范围暂无可用消息
      </div>
    {:else}
      {@const first = livePreview[0]}
      {@const rest = livePreview.slice(1)}
      <div class="editorial-scroll flex flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
        <!-- Hero Next #1 Card -->
        <div class="rounded-[5px] border border-white/10 border-l-[3px] border-l-valorant bg-[#141D28] px-3 py-2.5 text-white shadow-xs">
          <div class="mb-1 flex items-center justify-between gap-2">
            <span class="rounded-[2px] bg-valorant px-1.5 py-0.5 font-display text-[10px] font-bold tracking-wider text-white">
              NEXT #1
            </span>
            <span class="truncate text-[10.5px] text-white/65">{first.category_name}</span>
          </div>
          <p class="line-clamp-2 text-xs leading-relaxed font-medium text-white" title={first.text}>
            {first.text}
          </p>
        </div>

        <!-- Compact #2-#5 Items -->
        {#each rest as item, idx}
          <div class="flex items-center gap-2 rounded-[4px] border border-hairline bg-paper/70 px-2.5 py-1.5 text-xs">
            <span class="tabular flex h-4 w-4 shrink-0 items-center justify-center rounded-[2px] border border-hairline-strong bg-surface font-mono text-[10px] font-semibold text-ink-soft">
              {idx + 2}
            </span>
            <p class="min-w-0 flex-1 truncate text-ink" title={item.text}>{item.text}</p>
            <span class="max-w-[100px] shrink-0 truncate text-[10px] text-muted">{item.category_name}</span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</aside>
