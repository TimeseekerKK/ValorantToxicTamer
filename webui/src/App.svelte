<script lang="ts">
  import { onMount } from 'svelte';
  import { fly } from 'svelte/transition';
  import { X, CheckCircle2, AlertCircle, Info } from 'lucide-svelte';
  import { onDaemonEvent, rpc, windowCmd } from './lib/bridge';
  import type { DeleteTarget, PreviewItem, Snapshot } from './lib/types';
  import { isImeEvent } from './lib/list_logic';
  import {
    applyTheme,
    getStoredTheme,
    watchSystemTheme,
    type ThemeMode,
  } from './lib/theme';
  import TitleBar from './lib/components/TitleBar.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import MessageList from './lib/components/MessageList.svelte';
  import TacticalWheel from './lib/components/TacticalWheel.svelte';
  import StatusRail from './lib/components/StatusRail.svelte';
  import MessageDrawer from './lib/components/MessageDrawer.svelte';
  import CategoryDrawer from './lib/components/CategoryDrawer.svelte';
  import SettingsDrawer from './lib/components/SettingsDrawer.svelte';
  import WheelPresetsDrawer from './lib/components/WheelPresetsDrawer.svelte';
  import McpDrawer from './lib/components/McpDrawer.svelte';
  import ImportTxtDrawer from './lib/components/ImportTxtDrawer.svelte';
  import PackHubDrawer from './lib/components/PackHubDrawer.svelte';
  import UpdateDrawer from './lib/components/UpdateDrawer.svelte';
  import ConfirmModal from './lib/components/ConfirmModal.svelte';
  import ClearConfirmModal from './lib/components/ClearConfirmModal.svelte';

  interface ToastItem {
    id: number;
    kind: 'error' | 'success' | 'info';
    text: string;
  }

  let snap = $state<Snapshot | null>(null);
  let filter = $state('all');
  let query = $state('');
  let focusSearchTick = $state(0);

  let windowWidth = $state(typeof window !== 'undefined' ? window.innerWidth : 1180);
  let windowHeight = $state(typeof window !== 'undefined' ? window.innerHeight : 760);
  let maximized = $state(false);
  let sidebarOverride = $state<boolean | null>(null);
  let themeMode = $state<ThemeMode>(getStoredTheme());

  let msgDrawerOpen = $state(false);
  let editingItem = $state<PreviewItem | null>(null);
  let editingRevision = $state<number | null>(null);
  let catDrawerOpen = $state(false);
  let settingsDrawerOpen = $state(false);
  let wheelDrawerOpen = $state(false);
  let mcpDrawerOpen = $state(false);
  let importDrawerOpen = $state(false);
  let packsDrawerOpen = $state(false);
  let updateDrawerOpen = $state(false);
  let clearModalOpen = $state(false);
  let deleteTarget = $state<(DeleteTarget & { revision: number | null }) | null>(null);
  let overlayBusy = $state(false);

  let toasts = $state<ToastItem[]>([]);
  let nextToastId = 1;
  const toastTimers = new Map<number, ReturnType<typeof setTimeout>>();
  let connectError = $state('');
  let querySeq = 0;
  let snapSeq = 0;

  let sidebarEffectiveOpen = $derived(
    sidebarOverride !== null ? sidebarOverride : windowWidth >= 1020,
  );

  let anyModalOpen = $derived(
    msgDrawerOpen ||
      catDrawerOpen ||
      settingsDrawerOpen ||
      wheelDrawerOpen ||
      mcpDrawerOpen ||
      importDrawerOpen ||
      packsDrawerOpen ||
      updateDrawerOpen ||
      clearModalOpen ||
      deleteTarget !== null,
  );

  function pushToast(kind: ToastItem['kind'], text: string) {
    const id = nextToastId++;
    const next = [...toasts, { id, kind, text }];
    if (next.length > 4) {
      const removed = next.shift();
      if (removed) {
        const t = toastTimers.get(removed.id);
        if (t) {
          clearTimeout(t);
          toastTimers.delete(removed.id);
        }
      }
    }
    toasts = next;
    const ttl = kind === 'error' ? 6000 : 3200;
    const timer = setTimeout(() => dismissToast(id), ttl);
    toastTimers.set(id, timer);
  }

  function dismissToast(id: number) {
    const timer = toastTimers.get(id);
    if (timer) {
      clearTimeout(timer);
      toastTimers.delete(id);
    }
    toasts = toasts.filter((t) => t.id !== id);
  }

  function setThemeMode(mode: ThemeMode) {
    themeMode = mode;
    applyTheme(mode);
  }

  function cycleTheme() {
    const next: ThemeMode =
      themeMode === 'light' ? 'dark' : themeMode === 'dark' ? 'system' : 'light';
    setThemeMode(next);
  }

  function closeTopOverlay(): boolean {
    if (deleteTarget !== null) {
      deleteTarget = null;
      return true;
    }
    if (clearModalOpen) {
      clearModalOpen = false;
      return true;
    }
    if (msgDrawerOpen) {
      msgDrawerOpen = false;
      return true;
    }
    if (updateDrawerOpen) {
      updateDrawerOpen = false;
      return true;
    }
    if (importDrawerOpen) {
      importDrawerOpen = false;
      return true;
    }
    if (packsDrawerOpen) {
      packsDrawerOpen = false;
      return true;
    }
    if (mcpDrawerOpen) {
      mcpDrawerOpen = false;
      return true;
    }
    if (wheelDrawerOpen) {
      wheelDrawerOpen = false;
      return true;
    }
    if (settingsDrawerOpen) {
      settingsDrawerOpen = false;
      return true;
    }
    if (catDrawerOpen) {
      catDrawerOpen = false;
      return true;
    }
    return false;
  }

  function onWindowKeyDown(e: KeyboardEvent) {
    if (isImeEvent(e) || overlayBusy) return;
    if (e.key === 'Escape' && closeTopOverlay()) {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  function formatError(err: unknown): string {
    return err instanceof Error ? err.message : String(err);
  }

  function openPanel(
    panel: 'settings' | 'wheel' | 'mcp' | 'categories' | 'import' | 'packs' | 'update',
  ) {
    msgDrawerOpen = false;
    catDrawerOpen = panel === 'categories';
    settingsDrawerOpen = panel === 'settings';
    wheelDrawerOpen = panel === 'wheel';
    mcpDrawerOpen = panel === 'mcp';
    importDrawerOpen = panel === 'import';
    packsDrawerOpen = panel === 'packs';
    updateDrawerOpen = panel === 'update';
  }

  function invalidateStaleRowUi() {
    const hadEditing = msgDrawerOpen && editingItem !== null;
    const hadDelete = deleteTarget !== null;
    const hadClear = clearModalOpen;
    if (hadEditing) {
      msgDrawerOpen = false;
      editingItem = null;
      editingRevision = null;
    }
    if (hadDelete) {
      deleteTarget = null;
    }
    if (hadClear) {
      clearModalOpen = false;
    }
    if (hadEditing || hadDelete || hadClear) {
      pushToast('info', '消息库已被其他操作更新，已关闭当前编辑或确认弹窗，请重新选择。');
    }
  }

  async function loadSnapshot() {
    const seq = ++snapSeq;
    try {
      const prevRevision = snap?.revision;
      const next = await rpc<Snapshot>('get_snapshot');
      if (seq !== snapSeq) return;
      connectError = '';
      snap = next;
      filter = next.filter;
      query = next.query;
      if (prevRevision !== undefined && next.revision !== prevRevision) {
        invalidateStaleRowUi();
      }
    } catch (err) {
      if (seq !== snapSeq) return;
      const message = formatError(err);
      if (!snap) connectError = message;
      pushToast('error', message);
    }
  }

  onMount(() => {
    applyTheme(themeMode);
    const unwatchTheme = watchSystemTheme(() => {
      if (themeMode === 'system') {
        applyTheme('system');
      }
    });
    void loadSnapshot().then(() => {
      requestAnimationFrame(() => windowCmd('ready'));
    });
    const unsub = onDaemonEvent((ev) => {
      if (ev.event === 'state_changed') {
        void loadSnapshot();
      } else if (ev.event === 'focus_search') {
        focusSearchTick++;
      } else if (ev.event === 'window_state' && typeof ev.maximized === 'boolean') {
        maximized = ev.maximized;
      } else if (ev.event === 'open_panel' && ev.panel) {
        if (
          ev.panel === 'settings' ||
          ev.panel === 'wheel' ||
          ev.panel === 'mcp' ||
          ev.panel === 'update'
        ) {
          openPanel(ev.panel);
        }
      }
    });
    return () => {
      unsub();
      unwatchTheme();
      for (const timer of toastTimers.values()) clearTimeout(timer);
      toastTimers.clear();
    };
  });

  async function callAndSync(
    method: string,
    params: Record<string, unknown> = {},
    rethrow = false,
    successMessage?: string,
  ) {
    try {
      const next = await rpc<Snapshot>(method, params);
      snap = next;
      filter = next.filter;
      query = next.query;
      if (successMessage) pushToast('success', successMessage);
    } catch (err) {
      if (rethrow) {
        void loadSnapshot();
        throw err;
      }
      pushToast('error', formatError(err));
      void loadSnapshot();
    }
  }

  async function applyViewScope(nextFilter: string, nextQuery: string) {
    const seq = ++querySeq;
    filter = nextFilter;
    query = nextQuery;
    try {
      const next = await rpc<Snapshot>('set_view_scope', {
        filter: nextFilter,
        query: nextQuery,
      });
      if (seq !== querySeq) return;
      snap = next;
      filter = next.filter;
      query = next.query;
    } catch (err) {
      if (seq === querySeq) {
        if (snap) {
          filter = snap.filter;
          query = snap.query;
        }
        pushToast('error', formatError(err));
      }
    }
  }

  function handleFilterChange(nextFilter: string) {
    void applyViewScope(nextFilter, query);
  }

  function handleQueryChange(nextQuery: string) {
    void applyViewScope(filter, nextQuery);
  }

  async function openNative(target: string) {
    try {
      await rpc('open_native', { target });
    } catch (err) {
      pushToast('error', formatError(err));
    }
  }
</script>

<svelte:window
  bind:innerWidth={windowWidth}
  bind:innerHeight={windowHeight}
  onkeydown={onWindowKeyDown}
/>

<div class="flex h-full w-full flex-col overflow-hidden border border-hairline-strong bg-canvas text-ink">
  <TitleBar
    version={snap?.version ?? '3.4.0-beta.4'}
    local={snap?.local ?? false}
    hasTray={snap?.has_tray ?? false}
    enabled={snap?.enabled ?? false}
    paused={snap?.paused ?? false}
    updateAvailable={snap?.update_available ?? false}
    updateVersion={snap?.update_version ?? null}
    {maximized}
    sidebarOpen={sidebarEffectiveOpen}
    {themeMode}
    onToggleSidebar={() => (sidebarOverride = !sidebarEffectiveOpen)}
    onOpenUpdate={() => openPanel('update')}
    onOpenSettings={() => openPanel('settings')}
    onTogglePause={() => void callAndSync('toggle_pause')}
    onCycleTheme={cycleTheme}
  />

  {#if snap}
    <main class="flex min-h-0 flex-1 overflow-hidden">
      <Sidebar
        local={snap.local}
        collapsed={!sidebarEffectiveOpen}
        {filter}
        totalMessages={snap.total_messages}
        categories={snap.categories}
        clearLabel={snap.clear_label}
        clearCount={snap.clear_count}
        mcpActive={snap.mcp_active}
        updateAvailable={snap.update_available}
        updateVersion={snap.update_version}
        onFilterChange={(f) => void handleFilterChange(f)}
        onOpenCategories={() => openPanel('categories')}
        onOpenWheelPresets={() => openPanel('wheel')}
        onOpenMcp={() => openPanel('mcp')}
        onOpenSettings={() => openPanel('settings')}
        onOpenPacks={() => openPanel('packs')}
        onOpenImportTxt={() => openPanel('import')}
        onOpenClear={() => (clearModalOpen = true)}
        onOpenNative={(target) => void openNative(target)}
      />

      <MessageList
        local={snap.local}
        modalOpen={anyModalOpen}
        {filter}
        {query}
        revision={snap.revision}
        filteredCount={snap.filtered_count}
        scopeCount={snap.scope_count}
        nextRow={snap.next_row}
        nextFilteredIndex={snap.next_filtered_index ?? null}
        fontSize={snap.font_size}
        categories={snap.categories}
        {focusSearchTick}
        onFilterChange={(f) => handleFilterChange(f)}
        onQueryChange={(q) => handleQueryChange(q)}
        onAddMessage={() => {
          catDrawerOpen = false;
          settingsDrawerOpen = false;
          wheelDrawerOpen = false;
          mcpDrawerOpen = false;
          importDrawerOpen = false;
          packsDrawerOpen = false;
          updateDrawerOpen = false;
          editingItem = null;
          editingRevision = null;
          msgDrawerOpen = true;
        }}
        onEditMessage={(item) => {
          catDrawerOpen = false;
          settingsDrawerOpen = false;
          wheelDrawerOpen = false;
          mcpDrawerOpen = false;
          importDrawerOpen = false;
          packsDrawerOpen = false;
          updateDrawerOpen = false;
          editingItem = item;
          editingRevision = snap?.revision ?? null;
          msgDrawerOpen = true;
        }}
        onDeleteRows={(target) => {
          deleteTarget = { ...target, revision: snap?.revision ?? null };
        }}
        onMoveRows={(rows, category) =>
          callAndSync(
            'move_messages',
            { rows, category, revision: snap?.revision },
            false,
            `已移动 ${rows.length} 条消息`,
          )}
        onSwapRow={(row, direction) =>
          callAndSync('swap_message', { row, direction, revision: snap?.revision })}
        onError={(msg) => pushToast('error', msg)}
      />

      <TacticalWheel
        local={snap.local}
        enabled={snap.enabled}
        paused={snap.paused}
        busy={snap.busy}
        compactWidth={windowWidth < 1060}
        compactHeight={windowHeight < 700}
        options={snap.wheel.options}
        selectedCategories={snap.selected_categories}
        preview={snap.wheel.preview}
        modeLabel={snap.mode_label}
        onChoose={(categories) => callAndSync('wheel_choose', { categories })}
        onUseAll={() => callAndSync('use_all')}
        onTogglePause={() => callAndSync('toggle_pause')}
        onSimulateNext={() => callAndSync('simulate_next')}
      />
    </main>

    <StatusRail
      modeLabel={snap.mode_label}
      progressLabel={snap.progress_label}
      keys={snap.keys}
      status={snap.status}
      totalMessages={snap.total_messages}
    />

    <MessageDrawer
      open={msgDrawerOpen}
      editing={editingItem}
      defaultCategory={filter}
      categories={snap.categories}
      onClose={() => (msgDrawerOpen = false)}
      onSave={(text, category, row) =>
        row === undefined
          ? callAndSync('add_message', { text, category }, true, '已添加消息')
          : callAndSync(
              'update_message',
              { row, text, category, revision: editingRevision ?? snap?.revision },
              true,
              '已保存消息修改',
            )}
      onDelete={(row) => {
        const item = editingItem;
        const rev = editingRevision ?? snap?.revision ?? null;
        msgDrawerOpen = false;
        editingItem = null;
        editingRevision = null;
        if (item && item.row === row) {
          deleteTarget = { rows: [item.row], preview: [item], revision: rev };
        }
      }}
    />

    <CategoryDrawer
      open={catDrawerOpen}
      categories={snap.categories}
      onClose={() => (catDrawerOpen = false)}
      onCreate={(name) => callAndSync('create_category', { name }, true, `已新建类别「${name}」`)}
      onRename={(id, name) =>
        callAndSync('rename_category', { id, name }, true, `已重命名为「${name}」`)}
      onDelete={(id) => callAndSync('delete_category', { id }, true, '已删除类别')}
    />

    <SettingsDrawer
      open={settingsDrawerOpen}
      version={snap.version}
      updateAvailable={snap.update_available}
      updateVersion={snap.update_version}
      {themeMode}
      onThemeChange={setThemeMode}
      onClose={() => (settingsDrawerOpen = false)}
      onSaved={async () => {
        await loadSnapshot();
        pushToast('success', '设置已保存');
      }}
      onOpenMcp={() => openPanel('mcp')}
      onOpenUpdate={() => openPanel('update')}
    />

    <WheelPresetsDrawer
      open={wheelDrawerOpen}
      categories={snap.categories}
      onClose={() => (wheelDrawerOpen = false)}
      onSaved={async () => {
        await loadSnapshot();
        pushToast('success', '轮盘预设已保存');
      }}
    />

    <McpDrawer
      open={mcpDrawerOpen}
      onClose={() => (mcpDrawerOpen = false)}
      onSync={loadSnapshot}
    />

    <ImportTxtDrawer
      open={importDrawerOpen}
      categories={snap.categories}
      onBusyChange={(b) => (overlayBusy = b)}
      onClose={() => (importDrawerOpen = false)}
      onCommitted={async () => {
        await loadSnapshot();
        pushToast('success', 'TXT 消息已追加');
      }}
    />

    <PackHubDrawer
      open={packsDrawerOpen}
      categories={snap.categories}
      onBusyChange={(b) => (overlayBusy = b)}
      onClose={() => (packsDrawerOpen = false)}
      onImported={(nextSnap, report, packName) => {
        snap = nextSnap;
        filter = nextSnap.filter;
        query = nextSnap.query;
        const suffix = report.wheel_applied ? '，已应用推荐轮盘' : '';
        pushToast(
          'success',
          `已导入「${packName}」：新增 ${report.added_messages} 条（新建 ${report.new_categories} 类，跳过 ${report.skipped_duplicates} 条重复${suffix}）`,
        );
        if (report.first_category_id) {
          void applyViewScope(report.first_category_id, '');
        }
      }}
      onToast={(kind, text) => pushToast(kind, text)}
    />

    <UpdateDrawer
      open={updateDrawerOpen}
      onClose={() => (updateDrawerOpen = false)}
    />

    <ConfirmModal
      open={deleteTarget !== null}
      items={deleteTarget?.preview ?? []}
      totalCount={deleteTarget?.rows.length ?? 0}
      onBusyChange={(b) => (overlayBusy = b)}
      onCancel={() => (deleteTarget = null)}
      onConfirm={async () => {
        if (!deleteTarget) return;
        const rows = deleteTarget.rows;
        const revision = deleteTarget.revision ?? snap?.revision;
        await callAndSync(
          'delete_messages',
          { rows, revision },
          false,
          `已删除 ${rows.length} 条消息`,
        );
        deleteTarget = null;
      }}
    />

    <ClearConfirmModal
      open={clearModalOpen}
      clearLabel={snap.clear_label}
      clearCount={snap.clear_count}
      onBusyChange={(b) => (overlayBusy = b)}
      onCancel={() => (clearModalOpen = false)}
      onConfirm={async () => {
        const label = snap!.clear_label;
        await callAndSync(
          'clear_messages',
          {
            category: filter,
            revision: snap!.revision,
            expected_count: snap!.clear_count,
          },
          true,
          `已清空${label}`,
        );
        clearModalOpen = false;
      }}
    />
  {:else}
    <div class="flex flex-1 flex-col items-center justify-center gap-3 text-xs text-muted">
      {#if connectError}
        <div class="rounded-[4px] border border-valorant/40 bg-valorant/10 px-3 py-2 text-xs font-medium text-valorant">
          {connectError}
        </div>
        <button
          type="button"
          onclick={() => void loadSnapshot()}
          class="rounded-[4px] border border-hairline-strong bg-surface px-3.5 py-1.5 text-xs font-medium text-ink hover:bg-surface-hover"
        >
          重新连接
        </button>
      {:else}
        <span>正在连接本地消息库…</span>
      {/if}
    </div>
  {/if}

  {#if toasts.length > 0}
    <div class="pointer-events-none fixed right-4 bottom-10 z-60 flex w-[340px] max-w-[calc(100vw-2rem)] flex-col gap-2">
      {#each toasts as toast (toast.id)}
        <div
          transition:fly={{ y: 12, duration: 150 }}
          role={toast.kind === 'error' ? 'alert' : 'status'}
          class="pointer-events-auto flex items-start gap-2.5 rounded-[5px] border px-3 py-2.5 text-xs shadow-xl {toast.kind === 'error'
            ? 'border-valorant/50 bg-surface text-valorant'
            : toast.kind === 'success'
              ? 'border-emerald-600/35 bg-surface text-ready-ink'
              : 'border-hairline-strong bg-surface text-ink'}"
        >
          {#if toast.kind === 'error'}
            <AlertCircle class="mt-0.5 h-3.5 w-3.5 shrink-0" />
          {:else if toast.kind === 'success'}
            <CheckCircle2 class="mt-0.5 h-3.5 w-3.5 shrink-0" />
          {:else}
            <Info class="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted" />
          {/if}
          <span class="min-w-0 flex-1 leading-relaxed font-medium text-ink">{toast.text}</span>
          <button
            type="button"
            onclick={() => dismissToast(toast.id)}
            class="shrink-0 rounded-[3px] p-0.5 text-muted transition-colors hover:bg-surface-hover hover:text-ink"
            aria-label="关闭提示"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
      {/each}
    </div>
  {/if}
</div>
