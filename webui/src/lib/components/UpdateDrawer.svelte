<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, RefreshCw, Download, ShieldCheck, AlertTriangle, Wrench } from 'lucide-svelte';
  import type { UpdateState } from '../types';
  import { rpc } from '../bridge';

  interface Props {
    open: boolean;
    onClose: () => void;
  }

  let { open, onClose }: Props = $props();

  let updateState = $state<UpdateState | null>(null);
  let loading = $state(false);
  let error = $state('');
  let confirmInstall = $state(false);
  let timer: ReturnType<typeof setInterval> | null = null;

  function stopPolling() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
  }

  $effect(() => {
    if (open) {
      error = '';
      confirmInstall = false;
      void fetchState();
      return () => {
        stopPolling();
        if (updateState?.busy) {
          void rpc('update_cancel').catch(() => {});
        }
      };
    } else {
      stopPolling();
    }
  });

  function syncPolling(next: UpdateState) {
    if (next.busy && !timer) {
      timer = setInterval(() => void fetchState(), 200);
    } else if (!next.busy) {
      stopPolling();
    }
  }

  async function fetchState() {
    if (!updateState) loading = true;
    try {
      const next = await rpc<UpdateState>('update_state');
      if (!open) return;
      updateState = next;
      syncPolling(next);
    } catch (err) {
      stopPolling();
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  async function setChannel(channel: 'stable' | 'beta', repair = false) {
    if (!updateState || updateState.busy) return;
    error = '';
    confirmInstall = false;
    try {
      const next = await rpc<UpdateState>('update_set_channel', { channel, repair });
      updateState = next;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function startCheck() {
    if (!updateState || updateState.busy) return;
    error = '';
    confirmInstall = false;
    try {
      const next = await rpc<UpdateState>('update_check');
      updateState = next;
      syncPolling(next);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function startDownload() {
    if (!updateState || updateState.busy) return;
    error = '';
    confirmInstall = false;
    try {
      const next = await rpc<UpdateState>('update_download');
      updateState = next;
      syncPolling(next);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function runInstall() {
    error = '';
    try {
      await rpc('update_install');
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function handleClose() {
    stopPolling();
    if (updateState?.busy) {
      void rpc('update_cancel').catch(() => {});
    }
    onClose();
  }

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  }

  let progressPct = $derived.by(() => {
    if (!updateState || !updateState.expected) return 0;
    return Math.min(100, Math.round((updateState.received * 100) / updateState.expected));
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    transition:fade={{ duration: 150 }}
    class="fixed inset-0 z-40 flex justify-end bg-ink/30 backdrop-blur-[1.5px]"
    onclick={(e) => {
      if (e.target === e.currentTarget) handleClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') handleClose();
    }}
  >
    <div
      transition:fly={{ x: 32, duration: 180 }}
      role="dialog"
      aria-modal="true"
      class="flex h-full w-[480px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">检查更新</h2>
          <p class="mt-0.5 text-[11px] text-muted">下载并校验官方安装包；升级时保留个人数据目录</p>
        </div>
        <button
          type="button"
          onclick={handleClose}
          class="rounded-[4px] p-1.5 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
          aria-label="关闭"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="editorial-scroll flex flex-1 flex-col gap-3.5 overflow-y-auto p-5">
        {#if !updateState}
          {#if loading || !error}
            <div class="py-12 text-center text-xs text-muted">正在加载更新状态…</div>
          {:else}
            <div class="flex flex-col items-center gap-3 py-12 text-center">
              <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
                {error}
              </div>
              <button
                type="button"
                onclick={() => void fetchState()}
                class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
              >
                重新加载
              </button>
            </div>
          {/if}
        {:else}
          <!-- Current Version & Channel Card -->
          <div class="card-elevated rounded-[6px] p-4 space-y-3">
            <div class="flex items-center justify-between">
              <div>
                <div class="text-[11px] text-muted">当前版本</div>
                <div class="font-mono text-sm font-bold text-ink">v{updateState.current}</div>
              </div>

              <div class="flex items-center gap-2">
                {#if updateState.invalid_prefs}
                  <button
                    type="button"
                    disabled={updateState.busy}
                    onclick={() => void setChannel('stable', true)}
                    class="flex items-center gap-1 rounded-[4px] border border-amber-600/35 bg-amber-500/12 px-2.5 py-1 text-[11px] font-medium text-amber-800 hover:bg-amber-500/20 disabled:opacity-45"
                  >
                    <Wrench class="h-3 w-3" />
                    <span>修复设置</span>
                  </button>
                {/if}

                <div class="inline-flex rounded-[4px] border border-hairline-strong bg-paper p-0.5 text-xs">
                  <button
                    type="button"
                    disabled={updateState.busy}
                    onclick={() => void setChannel('stable')}
                    class="rounded-[3px] px-3 py-1 font-medium transition-colors disabled:opacity-50 {updateState.channel === 'stable'
                      ? 'bg-ink text-white'
                      : 'text-ink-soft hover:text-ink'}"
                  >
                    正式版
                  </button>
                  <button
                    type="button"
                    disabled={updateState.busy}
                    onclick={() => void setChannel('beta')}
                    class="rounded-[3px] px-3 py-1 font-medium transition-colors disabled:opacity-50 {updateState.channel === 'beta'
                      ? 'bg-valorant text-white'
                      : 'text-ink-soft hover:text-ink'}"
                  >
                    Beta
                  </button>
                </div>
              </div>
            </div>

            <p class="border-t border-hairline pt-2.5 text-[11px] leading-relaxed text-muted">
              {#if updateState.invalid_prefs}
                更新设置无法读取，暂用正式版。修复或切换渠道时会先备份原文件。
              {:else if updateState.channel === 'beta'}
                自动保存。接收正式版和 Beta 中版本号最高的一版；测试功能可能不稳定。
              {:else}
                自动保存。仅接收正式版；从 Beta 切回正式版时可能会降级。
              {/if}
            </p>
          </div>

          <!-- Status & Progress Card -->
          <div class="card-elevated flex flex-1 flex-col gap-3 rounded-[6px] p-4">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">更新状态与校验详情</span>
              </div>
              <span class="text-[11px] text-muted">
                {updateState.phase === 'checking'
                  ? '正在检查…'
                  : updateState.phase === 'downloading'
                    ? `下载中 ${progressPct}%`
                    : updateState.phase === 'verified'
                      ? '校验通过'
                      : updateState.phase === 'available'
                        ? '发现新版本'
                        : updateState.phase === 'up_to_date'
                          ? '已是最新'
                          : updateState.phase === 'error'
                            ? '操作失败'
                            : '就绪'}
              </span>
            </div>

            {#if updateState.phase === 'downloading'}
              <div class="space-y-1.5">
                <div class="h-2 w-full overflow-hidden rounded-full bg-canvas">
                  <div
                    class="h-full bg-valorant transition-all duration-150"
                    style="width: {progressPct}%;"
                  ></div>
                </div>
                <div class="tabular flex justify-between font-mono text-[11px] text-muted">
                  <span>{formatBytes(updateState.received)} / {formatBytes(updateState.expected)}</span>
                  <span>{progressPct}%</span>
                </div>
              </div>
            {/if}

            {#if updateState.available?.downgrade_warning || updateState.verified?.downgrade_warning}
              <div class="flex items-center gap-2 rounded-[4px] border border-amber-600/35 bg-amber-500/12 px-3 py-2 text-xs text-amber-800">
                <AlertTriangle class="h-4 w-4 shrink-0" />
                <span>目标正式版低于当前 Beta，安装后将降级。</span>
              </div>
            {/if}

            <div
              data-selectable="true"
              class="rounded-[4px] border border-hairline bg-paper/75 p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap break-all text-ink-soft select-text"
            >
              {#if updateState.verified}
                <div class="mb-1.5 flex items-center gap-1.5 font-sans text-xs font-semibold text-ready-ink">
                  <ShieldCheck class="h-4 w-4" />
                  <span>{updateState.verified.version} 安装包已通过大小、EXE 文件头与 SHA-256 校验</span>
                </div>
                选择「启动安装向导」后会关闭本程序并运行安装程序，重启后需重新启用发送。
              {:else if updateState.available}
                版本：{updateState.available.version}（{updateState.available.size !== undefined
                  ? `${formatBytes(updateState.available.size)}，${updateState.available.size.toLocaleString()} 字节`
                  : '未知大小'}）
                {'\n'}地址：{updateState.available.url}
                {'\n'}SHA-256：{updateState.available.digest}
              {:else if updateState.phase === 'up_to_date'}
                <div class="flex items-center gap-1.5 font-sans text-xs font-semibold text-ready-ink">
                  <ShieldCheck class="h-4 w-4" />
                  <span>{updateState.message}</span>
                </div>
              {:else if updateState.phase === 'error'}
                检查或下载未完成，请查看下方错误信息后重试。
                {'\n'}{updateState.feed}
              {:else}
                {updateState.message}
              {/if}
            </div>

            {#if confirmInstall && updateState.verified}
              <div class="mt-auto rounded-[5px] border border-valorant/45 bg-valorant/10 p-3 text-xs">
                <p class="font-medium text-ink">
                  关闭当前程序并运行 {updateState.verified.version} 安装向导？个人数据目录会保留。
                </p>
                <div class="mt-2.5 flex justify-end gap-2">
                  <button
                    type="button"
                    onclick={() => (confirmInstall = false)}
                    class="rounded-[3px] border border-hairline-strong bg-surface px-3 py-1 text-[11px] text-ink"
                  >
                    暂不安装
                  </button>
                  <button
                    type="button"
                    onclick={runInstall}
                    class="rounded-[3px] bg-valorant px-3 py-1 text-[11px] font-semibold text-white"
                  >
                    确认并退出安装
                  </button>
                </div>
              </div>
            {/if}
          </div>

          {#if error || updateState.phase === 'error'}
            <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
              {error || updateState.message}
            </div>
          {/if}
        {/if}

        <div class="mt-auto flex items-center justify-between border-t border-hairline pt-4">
          <button
            type="button"
            disabled={!updateState || updateState.busy}
            onclick={startCheck}
            class="flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover disabled:opacity-45"
          >
            <RefreshCw class="h-3.5 w-3.5 {updateState?.phase === 'checking' ? 'animate-spin' : ''}" />
            <span>检查更新</span>
          </button>

          <div class="flex items-center gap-2">
            {#if updateState?.verified}
              <button
                type="button"
                onclick={() => (confirmInstall = true)}
                class="flex items-center gap-1.5 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs hover:brightness-105"
              >
                <ShieldCheck class="h-3.5 w-3.5" />
                <span>启动安装向导</span>
              </button>
            {:else}
              <button
                type="button"
                disabled={!updateState || updateState.busy || !updateState.available}
                onclick={startDownload}
                class="flex items-center gap-1.5 rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-4 py-1.5 text-xs font-semibold text-white shadow-xs hover:brightness-105 disabled:opacity-45"
              >
                <Download class="h-3.5 w-3.5" />
                <span>下载并校验</span>
              </button>
            {/if}

            <button
              type="button"
              onclick={handleClose}
              class="rounded-[4px] border border-hairline-strong bg-surface px-4 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
            >
              {updateState?.busy ? '取消并关闭' : '关闭'}
            </button>
          </div>
        </div>
      </div>
    </div>
  </div>
{/if}
