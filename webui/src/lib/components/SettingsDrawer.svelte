<script lang="ts">
  import { fade, fly } from 'svelte/transition';
  import { X, FolderOpen, Copy, Check, FileText, Cpu, RefreshCw, AlertTriangle } from 'lucide-svelte';
  import type { SettingsState } from '../types';
  import { rpc } from '../bridge';
  import { parseCooldown } from '../list_logic';
  import { focusTrap } from '../focus_trap';
  import type { ThemeMode } from '../theme';
  import ToggleSwitch from './ToggleSwitch.svelte';

  interface Props {
    open: boolean;
    version: string;
    updateAvailable?: boolean;
    updateVersion?: string | null;
    themeMode: ThemeMode;
    onThemeChange: (mode: ThemeMode) => void;
    onClose: () => void;
    onSaved: () => Promise<void>;
    onOpenMcp: () => void;
    onOpenUpdate: () => void;
  }

  let {
    open,
    version,
    updateAvailable = false,
    updateVersion = null,
    themeMode,
    onThemeChange,
    onClose,
    onSaved,
    onOpenMcp,
    onOpenUpdate,
  }: Props = $props();

  const HOTKEYS = Array.from({ length: 11 }, (_, i) => `F${i + 1}`);
  const FONT_SIZES = Array.from({ length: 8 }, (_, i) => i + 9);

  let loading = $state(false);
  let saving = $state(false);
  let error = $state('');
  let copied = $state(false);

  let teamHotkey = $state('F8');
  let allHotkey = $state('F9');
  let cooldown = $state<string | number | null>('0.5');
  let fontSize = $state(13);
  let startHidden = $state(false);
  let autostart = $state(false);
  let autoEnableHotkeys = $state(false);
  let hotkeysEnabled = $state(false);
  let dataDir = $state('');
  let logsFailed = $state(false);

  let hotkeyConflict = $derived(teamHotkey === allHotkey);

  $effect(() => {
    if (open) {
      void load();
    }
  });

  async function load() {
    loading = true;
    error = '';
    copied = false;
    try {
      const s = await rpc<SettingsState>('get_settings');
      teamHotkey = s.team_hotkey;
      allHotkey = s.all_hotkey;
      cooldown = String(s.cooldown);
      fontSize = s.font_size;
      startHidden = s.start_hidden;
      autostart = s.autostart;
      autoEnableHotkeys = s.auto_enable_hotkeys;
      hotkeysEnabled = s.hotkeys_enabled;
      dataDir = s.data_dir;
      logsFailed = s.logs_failed;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  async function submit(e: Event) {
    e.preventDefault();
    if (saving || loading) return;
    if (hotkeyConflict) {
      error = '队伍快捷键和全体快捷键不能相同';
      return;
    }
    const cd = parseCooldown(cooldown);
    if (!Number.isFinite(cd) || cd < 0.2 || cd > 2.0) {
      error = '冷却时间应为 0.2 至 2 之间的数字';
      return;
    }
    saving = true;
    error = '';
    try {
      await rpc('save_settings', {
        team_hotkey: teamHotkey,
        all_hotkey: allHotkey,
        cooldown: cd,
        font_size: Number(fontSize),
        start_hidden: startHidden,
        autostart,
        auto_enable_hotkeys: autoEnableHotkeys,
        hotkeys_enabled: hotkeysEnabled,
      });
      await onSaved();
      onClose();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }

  async function openFolder(target: 'data' | 'logs') {
    error = '';
    try {
      await rpc('open_folder', { target });
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function copyPath() {
    if (!dataDir) return;
    try {
      await navigator.clipboard.writeText(dataDir);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      error = '复制路径失败';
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
      aria-label="快捷键与软件设置"
      class="flex h-full w-[460px] flex-col border-l border-hairline-strong bg-paper shadow-2xl"
    >
      <div class="flex items-center justify-between border-b border-hairline bg-canvas/70 px-5 py-4">
        <div>
          <h2 class="text-sm font-bold text-ink">快捷键与软件设置</h2>
          <p class="mt-0.5 text-[11px] text-muted">冷却时间 0.2–2.0 秒；队伍和全体共用发送进度</p>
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

      <form onsubmit={submit} class="editorial-scroll flex flex-1 flex-col gap-3.5 overflow-y-auto p-5">
        {#if loading}
          <div class="py-12 text-center text-xs text-muted">正在读取设置…</div>
        {:else}
          <!-- Card 1: Hotkeys & Typography -->
          <div class="card-elevated space-y-3 rounded-[6px] p-4">
            <div class="flex items-center gap-2">
              <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
              <span class="text-[11px] font-bold tracking-wider text-ink-soft">快捷键与外观</span>
            </div>

            <div class="grid grid-cols-2 gap-3">
              <div>
                <label for="set-team" class="mb-1 block text-xs font-medium text-ink-soft">队伍快捷键</label>
                <select
                  id="set-team"
                  bind:value={teamHotkey}
                  class="w-full rounded-[4px] border bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none {hotkeyConflict ? 'border-valorant' : 'border-hairline-strong'}"
                >
                  {#each HOTKEYS as k}
                    <option value={k}>{k}</option>
                  {/each}
                </select>
              </div>

              <div>
                <label for="set-all" class="mb-1 block text-xs font-medium text-ink-soft">全体快捷键</label>
                <select
                  id="set-all"
                  bind:value={allHotkey}
                  class="w-full rounded-[4px] border bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none {hotkeyConflict ? 'border-valorant' : 'border-hairline-strong'}"
                >
                  {#each HOTKEYS as k}
                    <option value={k}>{k}</option>
                  {/each}
                </select>
              </div>

              <div>
                <label for="set-cd" class="mb-1 block text-xs font-medium text-ink-soft">冷却（秒）</label>
                <input
                  id="set-cd"
                  type="number"
                  step="0.1"
                  min="0.2"
                  max="2"
                  bind:value={cooldown}
                  class="tabular w-full rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none"
                />
              </div>

              <div>
                <label for="set-fs" class="mb-1 block text-xs font-medium text-ink-soft">消息字号</label>
                <select
                  id="set-fs"
                  bind:value={fontSize}
                  class="tabular w-full rounded-[4px] border border-hairline-strong bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-ink/70 focus:outline-none"
                >
                  {#each FONT_SIZES as fs}
                    <option value={fs}>{fs} px</option>
                  {/each}
                </select>
              </div>
            </div>

            {#if hotkeyConflict}
              <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-1.5 text-[11px] font-medium text-valorant">
                队伍快捷键和全体快捷键不能相同，请重新选择。
              </div>
            {/if}

            <div class="rounded-[4px] border border-hairline bg-paper/75 px-3 py-2">
              <div class="mb-0.5 text-[10px] font-medium text-muted">字号预览（{fontSize} px）</div>
              <p class="truncate text-ink" style="font-size: {fontSize}px;">
                打得好兄弟，下把继续稳住，我们节奏很好！
              </p>
            </div>

            <div class="flex items-center justify-between border-t border-hairline pt-2.5">
              <span class="text-xs font-medium text-ink-soft">外观主题</span>
              <div class="inline-flex rounded-[4px] border border-hairline-strong bg-paper p-0.5 text-[11px]">
                {#each [
                  ['light', '浅色'],
                  ['dark', '深色'],
                  ['system', '跟随系统'],
                ] as [mode, label]}
                  <button
                    type="button"
                    onclick={() => onThemeChange(mode as ThemeMode)}
                    class="rounded-[3px] px-2.5 py-1 font-medium transition-colors {themeMode === mode
                      ? 'bg-ink text-paper'
                      : 'text-ink-soft hover:text-ink'}"
                  >
                    {label}
                  </button>
                {/each}
              </div>
            </div>
          </div>

          <!-- Card 2: Runtime Behavior -->
          <div class="card-elevated divide-y divide-hairline rounded-[6px] px-4">
            <div class="flex items-center justify-between py-3">
              <div>
                <div class="text-xs font-semibold text-ink">启用游戏发送快捷键</div>
                <div class="mt-0.5 text-[11px] text-muted">
                  无畏契约在前台时生效；按前请确认聊天框关闭并松开修饰键
                </div>
              </div>
              <ToggleSwitch
                checked={hotkeysEnabled}
                ariaLabel="启用游戏发送快捷键"
                onchange={(v) => (hotkeysEnabled = v)}
              />
            </div>

            <div class="flex items-center justify-between py-3">
              <div>
                <div class="text-xs font-semibold text-ink">启动软件自动开启发送快捷键</div>
                <div class="mt-0.5 text-[11px] text-muted">
                  首次安装默认关闭；开启后以后运行软件将自动启用发送快捷键
                </div>
              </div>
              <ToggleSwitch
                checked={autoEnableHotkeys}
                ariaLabel="启动软件自动开启发送快捷键"
                onchange={(v) => {
                  autoEnableHotkeys = v;
                  if (v) hotkeysEnabled = true;
                }}
              />
            </div>

            <div class="flex items-center justify-between py-3">
              <div class="text-xs font-medium text-ink">启动时隐藏到托盘</div>
              <ToggleSwitch
                checked={startHidden}
                ariaLabel="启动时隐藏到托盘"
                onchange={(v) => (startHidden = v)}
              />
            </div>

            <div class="flex items-center justify-between py-3">
              <div class="text-xs font-medium text-ink">随 Windows 登录启动</div>
              <ToggleSwitch
                checked={autostart}
                ariaLabel="随 Windows 登录启动"
                onchange={(v) => (autostart = v)}
              />
            </div>
          </div>

          <!-- Card 3: Local Data & Diagnostics -->
          <div class="card-elevated space-y-2.5 rounded-[6px] p-4">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">本地数据与诊断</span>
              </div>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  onclick={() => openFolder('data')}
                  class="flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2 py-1 text-[11px] text-ink hover:bg-surface-hover"
                >
                  <FolderOpen class="h-3 w-3 text-muted" />
                  <span>打开文件夹</span>
                </button>
                <button
                  type="button"
                  onclick={copyPath}
                  class="flex items-center gap-1 rounded-[4px] border border-hairline-strong bg-surface px-2 py-1 text-[11px] text-ink hover:bg-surface-hover"
                >
                  {#if copied}
                    <Check class="h-3 w-3 text-ready-ink" />
                    <span class="text-ready-ink">已复制</span>
                  {:else}
                    <Copy class="h-3 w-3 text-muted" />
                    <span>复制路径</span>
                  {/if}
                </button>
              </div>
            </div>

            <input
              readonly
              value={dataDir}
              class="w-full rounded-[4px] border border-hairline bg-paper px-2.5 py-1.5 font-mono text-[11px] text-ink-soft focus:outline-none"
            />

            {#if logsFailed}
              <div class="flex items-center gap-2 rounded-[4px] border border-amber-600/35 bg-amber-500/12 px-3 py-2 text-[11px] text-amber-800 dark:text-amber-300">
                <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
                <span>诊断日志写入异常，请检查数据目录权限或磁盘空间。</span>
              </div>
            {/if}

            <div class="flex items-center gap-2 pt-1">
              <button
                type="button"
                onclick={() => openFolder('logs')}
                class="flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink hover:bg-surface-hover"
              >
                <FileText class="h-3.5 w-3.5 text-muted" />
                <span>诊断日志</span>
              </button>
              <button
                type="button"
                onclick={() => {
                  onClose();
                  onOpenMcp();
                }}
                class="flex items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs text-ink hover:bg-surface-hover"
              >
                <Cpu class="h-3.5 w-3.5 text-muted" />
                <span>MCP 权限设置…</span>
              </button>
            </div>
          </div>

          <!-- Card 4: Version & Update -->
          <div class="card-elevated flex items-center justify-between gap-3 rounded-[6px] p-4">
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="h-3 w-[2.5px] rounded-full bg-valorant"></span>
                <span class="text-[11px] font-bold tracking-wider text-ink-soft">版本与更新</span>
                <span class="rounded-[3px] border border-hairline bg-paper px-1.5 py-0.5 font-mono text-[10px] font-medium text-ink-soft">
                  v{version}
                </span>
              </div>
              <p class="mt-1 text-[11px] text-muted">
                {#if updateAvailable}
                  当前所选渠道发现新版本{#if updateVersion}{' '}<span class="font-mono font-semibold text-valorant">{updateVersion}</span>{/if}，点击右侧按钮查看并安装更新
                {:else}
                  切换正式版或 Beta 渠道，启动时自动检查一次并支持手动校验官方安装包
                {/if}
              </p>
            </div>
            <button
              type="button"
              onclick={() => {
                onClose();
                onOpenUpdate();
              }}
              class="relative flex shrink-0 items-center gap-1.5 rounded-[4px] border border-hairline-strong bg-surface px-3 py-1.5 text-xs font-medium text-ink transition-colors hover:bg-surface-hover"
            >
              <RefreshCw class="h-3.5 w-3.5 text-muted" />
              <span>检查更新…</span>
              {#if updateAvailable}
                <span
                  class="pointer-events-none absolute -top-1 -right-1 h-2 w-2 rounded-full bg-valorant ring-2 ring-surface"
                  aria-hidden="true"
                ></span>
              {/if}
            </button>
          </div>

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
            type="submit"
            disabled={saving || loading || hotkeyConflict}
            class="rounded-[4px] bg-gradient-to-b from-[#FF5261] to-[#E13242] px-5 py-1.5 text-xs font-semibold text-white shadow-xs transition-all hover:brightness-105 disabled:opacity-50"
          >
            {saving ? '保存中…' : '保存设置'}
          </button>
        </div>
      </form>
    </div>
  </div>
{/if}
