<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, RefreshCw, Copy, Check, KeyRound } from 'lucide-svelte';
  import type { McpState } from '../types';
  import { rpc } from '../bridge';
  import { focusTrap } from '../focus_trap';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    open: boolean;
    onClose: () => void;
    onSync: () => Promise<void>;
  }

  let { open, onClose, onSync }: Props = $props();

  const PERMISSION_LABELS: { label: string; confirm?: boolean }[] = [
    { label: '运行状态与设置' },
    { label: '读取消息和类别' },
    { label: '新增、编辑和移动消息' },
    { label: '新建和重命名类别' },
    { label: '切换类别、暂停和继续' },
    { label: '创建手动备份' },
    { label: '删除消息或类别', confirm: true },
    { label: '恢复或撤销', confirm: true },
    { label: '修改发送设置', confirm: true },
    { label: '请求单次发送', confirm: true },
  ];

  let loading = $state(false);
  let busy = $state(false);
  let error = $state('');
  let mcp = $state<McpState | null>(null);
  let grants = $state<boolean[]>(Array(10).fill(false));
  let remember = $state(false);
  let tab = $state<'history' | 'json' | 'toml'>('history');
  let configText = $state('');
  let copied = $state(false);
  let confirmRotate = $state(false);

  $effect(() => {
    if (open) {
      tab = 'history';
      configText = '';
      confirmRotate = false;
      void load();
    }
  });

  function applyState(next: McpState) {
    mcp = next;
    grants = [...next.grants];
    remember = next.remembered;
  }

  async function load() {
    loading = true;
    error = '';
    try {
      const next = await rpc<McpState>('get_mcp_state');
      applyState(next);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  async function toggleService() {
    if (busy || loading) return;
    busy = true;
    error = '';
    confirmRotate = false;
    try {
      const res = await rpc<{ mcp: McpState }>('mcp_toggle', {
        grants,
        remember,
      });
      applyState(res.mcp);
      if (!res.mcp.active) {
        tab = 'history';
        configText = '';
      }
      await onSync();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function rotateSecret() {
    if (busy) return;
    busy = true;
    error = '';
    confirmRotate = false;
    try {
      const res = await rpc<{ mcp: McpState }>('mcp_rotate');
      applyState(res.mcp);
      if (tab !== 'history') {
        await switchTab(tab);
      }
      await onSync();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function switchTab(nextTab: 'history' | 'json' | 'toml') {
    tab = nextTab;
    copied = false;
    error = '';
    if (nextTab === 'history') {
      await load();
      return;
    }
    try {
      const res = await rpc<{ config: string }>('mcp_config', { toml: nextTab === 'toml' });
      configText = res.config;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
      tab = 'history';
    }
  }

  async function copyConfig() {
    if (!configText) return;
    try {
      await navigator.clipboard.writeText(configText);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      error = '复制配置失败';
    }
  }

  let locked = $derived(Boolean(mcp && (mcp.active || mcp.saved)));
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/35"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape' && !busy) {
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
      aria-label="本机 MCP 服务与权限"
      class="flex h-full w-[520px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div class="flex items-center gap-2.5">
          <div>
            <div class="flex items-center gap-2">
              <h2 class="text-sm font-bold text-ink">本机 MCP 服务与权限</h2>
              {#if mcp?.active}
                <span class="inline-flex items-center gap-1 rounded-full border border-emerald-600/25 bg-emerald-500/12 px-2 py-0.5 text-[10px] font-semibold text-ready-ink">
                  <span class="h-1.5 w-1.5 rounded-full bg-ready"></span>
                  运行中
                </span>
              {:else if mcp?.saved}
                <span class="rounded-full border border-amber-600/30 bg-amber-500/12 px-2 py-0.5 text-[10px] font-semibold text-amber-800 dark:text-amber-300">
                  待清理旧配置
                </span>
              {:else}
                <span class="rounded-full border border-hairline-strong bg-surface px-2 py-0.5 text-[10px] text-muted">
                  未启用
                </span>
              {/if}
            </div>
            <p class="mt-0.5 text-[11px] text-muted">
              先选权限再启用；勾选“重启后恢复”后，当前 Windows 账户将加密保存权限和令牌
            </p>
          </div>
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

      <div class="editorial-scroll flex flex-1 flex-col gap-3.5 overflow-y-auto p-5">
        {#if loading && !mcp}
          <div class="py-12 text-center text-xs text-muted">正在加载 MCP 状态…</div>
        {:else if !mcp}
          <div class="flex flex-col items-center gap-3 py-12 text-center">
            <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
              {error || '无法加载 MCP 状态'}
            </div>
            <button
              type="button"
              onclick={() => void load()}
              class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
            >
              重新加载
            </button>
          </div>
        {:else if mcp}
          <!-- Permissions Grid -->
          <div class="card-elevated rounded-[6px] p-3.5">
            <div class="mb-2.5 flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">分项授权</span>
              </div>
              {#if locked}
                <span class="text-[10.5px] text-muted">停用后可修改权限</span>
              {:else}
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    onclick={() => (grants = grants.map((_, i) => i < 2))}
                    class="rounded-[3px] border border-hairline-strong bg-paper px-2 py-0.5 text-[10.5px] text-ink-soft transition-colors hover:bg-surface-hover hover:text-ink"
                  >
                    仅只读
                  </button>
                  <button
                    type="button"
                    onclick={() => (grants = grants.map(() => false))}
                    class="rounded-[3px] border border-hairline-strong bg-paper px-2 py-0.5 text-[10.5px] text-ink-soft transition-colors hover:bg-surface-hover hover:text-ink"
                  >
                    清空勾选
                  </button>
                </div>
              {/if}
            </div>

            <div class="grid grid-cols-2 gap-1.5">
              {#each PERMISSION_LABELS as perm, idx}
                <label
                  class="flex items-center justify-between gap-2 rounded-[4px] border px-2.5 py-1.5 text-xs transition-colors {grants[idx]
                    ? 'border-ink/20 bg-paper text-ink'
                    : 'border-hairline bg-surface text-ink-soft'} {locked ? 'opacity-75' : 'cursor-pointer hover:border-hairline-strong'}"
                >
                  <span class="flex items-center gap-1.5 truncate">
                    <input
                      type="checkbox"
                      disabled={locked}
                      bind:checked={grants[idx]}
                      class="h-3.5 w-3.5 accent-valorant"
                    />
                    <span class="truncate">{perm.label}</span>
                  </span>
                  {#if perm.confirm}
                    <span class="shrink-0 rounded-[2px] bg-amber-500/15 px-1 py-0.5 text-[9.5px] font-semibold text-amber-800 dark:text-amber-300">
                      需确认
                    </span>
                  {/if}
                </label>
              {/each}
            </div>
          </div>

          <!-- Service Controls -->
          <div class="card-elevated flex flex-wrap items-center justify-between gap-3 rounded-[6px] px-4 py-3">
            <div class="flex items-center gap-3">
              <button
                type="button"
                disabled={busy}
                onclick={toggleService}
                class="rounded-[4px] px-4 py-1.5 text-xs font-semibold shadow-xs transition-all active:translate-y-[0.5px] disabled:opacity-50 {mcp.active
                  ? 'bg-ink text-paper hover:bg-ink-soft'
                  : 'bg-gradient-to-b from-[#FF5261] to-[#E13242] text-white hover:brightness-105'}"
              >
                {mcp.active ? '停用服务' : mcp.saved ? '清除配置' : '启用服务'}
              </button>

              <div class="flex items-center gap-2">
                <ToggleSwitch
                  checked={remember}
                  disabled={locked}
                  ariaLabel="重启后恢复"
                  onchange={(v) => (remember = v)}
                />
                <span class="text-xs text-ink-soft">重启后恢复</span>
              </div>
            </div>

            {#if mcp.active}
              <button
                type="button"
                disabled={busy}
                onclick={() => (confirmRotate = !confirmRotate)}
                class="flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
              >
                <KeyRound class="h-3.5 w-3.5 text-muted" />
                <span>重置密钥…</span>
              </button>
            {/if}
          </div>

          {#if confirmRotate}
            <div class="flex items-center justify-between gap-3 rounded-[5px] border border-valorant/50 bg-valorant/10 px-3.5 py-2.5 text-xs">
              <span class="text-ink">重置后旧客户端将立即断开，请重新复制配置。确认继续？</span>
              <div class="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  onclick={() => (confirmRotate = false)}
                  class="rounded-[3px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] text-ink"
                >
                  取消
                </button>
                <button
                  type="button"
                  onclick={rotateSecret}
                  class="rounded-[3px] bg-valorant px-2.5 py-1 text-[11px] font-semibold text-white"
                >
                  确认重置
                </button>
              </div>
            </div>
          {/if}

          {#if error}
            <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
              {error}
            </div>
          {/if}

          <!-- Console: History / JSON / TOML -->
          <div class="card-elevated flex min-h-[210px] flex-1 flex-col overflow-hidden rounded-[6px]">
            <div class="flex items-center justify-between border-b border-hairline bg-paper/70 px-3 py-2">
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  onclick={() => void switchTab('history')}
                  class="rounded-[3px] px-2.5 py-1 text-xs font-medium transition-colors {tab === 'history'
                    ? 'bg-ink text-paper'
                    : 'text-ink-soft hover:bg-surface-hover'}"
                >
                  请求历史
                </button>
                <button
                  type="button"
                  disabled={!mcp.active}
                  onclick={() => void switchTab('json')}
                  class="rounded-[3px] px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-40 {tab === 'json'
                    ? 'bg-ink text-paper'
                    : 'text-ink-soft hover:bg-surface-hover'}"
                >
                  JSON 配置
                </button>
                <button
                  type="button"
                  disabled={!mcp.active}
                  onclick={() => void switchTab('toml')}
                  class="rounded-[3px] px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-40 {tab === 'toml'
                    ? 'bg-ink text-paper'
                    : 'text-ink-soft hover:bg-surface-hover'}"
                >
                  TOML 配置
                </button>
              </div>

              {#if tab === 'history'}
                <button
                  type="button"
                  onclick={() => void load()}
                  class="flex items-center gap-1 rounded-[3px] px-2 py-1 text-[11px] text-muted hover:bg-surface-hover hover:text-ink"
                >
                  <RefreshCw class="h-3 w-3" />
                  <span>刷新</span>
                </button>
              {:else}
                <button
                  type="button"
                  onclick={copyConfig}
                  class="flex items-center gap-1 rounded-[3px] border border-hairline-strong bg-surface px-2.5 py-1 text-[11px] font-medium text-ink hover:bg-surface-hover"
                >
                  {#if copied}
                    <Check class="h-3 w-3 text-ready-ink" />
                    <span class="text-ready-ink">已复制</span>
                  {:else}
                    <Copy class="h-3 w-3 text-muted" />
                    <span>复制配置</span>
                  {/if}
                </button>
              {/if}
            </div>

            <pre
              data-selectable="true"
              class="editorial-scroll flex-1 overflow-auto bg-code-bg p-3.5 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-code-ink select-text"
            >{tab === 'history' ? (mcp.history || '暂无调用记录。') : configText}</pre>

            <div class="border-t border-hairline bg-paper/60 px-3 py-1.5 text-[10.5px] text-muted">
              {tab === 'history'
                ? '本次运行最近 100 条。诊断日志也会记录操作名和结果。'
                : '配置含密钥，请勿分享或截图传播。'}
            </div>
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}
