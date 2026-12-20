<script lang="ts">
  import { onMount } from 'svelte';
  import { onDaemonEvent, rpc, windowCmd } from './lib/bridge';
  import type { PreviewItem, Snapshot } from './lib/types';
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
  import UpdateDrawer from './lib/components/UpdateDrawer.svelte';
  import ConfirmModal from './lib/components/ConfirmModal.svelte';
  import ClearConfirmModal from './lib/components/ClearConfirmModal.svelte';

  let snap = $state<Snapshot | null>(null);
  let filter = $state('all');
  let query = $state('');
  let focusSearchTick = $state(0);
  let sidebarOpen = $state(true);

  let msgDrawerOpen = $state(false);
  let editingItem = $state<PreviewItem | null>(null);
  let editingRevision = $state<number | null>(null);
  let catDrawerOpen = $state(false);
  let settingsDrawerOpen = $state(false);
  let wheelDrawerOpen = $state(false);
  let mcpDrawerOpen = $state(false);
  let importDrawerOpen = $state(false);
  let updateDrawerOpen = $state(false);
  let clearModalOpen = $state(false);
  let deleteItems = $state<PreviewItem[]>([]);
  let deleteRevision = $state<number | null>(null);
  let toastError = $state('');
  let connectError = $state('');
  let querySeq = 0;
  let snapSeq = 0;

  let anyModalOpen = $derived(
    msgDrawerOpen ||
      catDrawerOpen ||
      settingsDrawerOpen ||
      wheelDrawerOpen ||
      mcpDrawerOpen ||
      importDrawerOpen ||
      updateDrawerOpen ||
      clearModalOpen ||
      deleteItems.length > 0,
  );

  function closeTopOverlay(): boolean {
    if (deleteItems.length > 0) {
      deleteItems = [];
      deleteRevision = null;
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
    if (e.key === 'Escape' && closeTopOverlay()) {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  function formatError(err: unknown): string {
    return err instanceof Error ? err.message : String(err);
  }

  function openPanel(panel: 'settings' | 'wheel' | 'mcp' | 'categories' | 'import' | 'update') {
    msgDrawerOpen = false;
    catDrawerOpen = panel === 'categories';
    settingsDrawerOpen = panel === 'settings';
    wheelDrawerOpen = panel === 'wheel';
    mcpDrawerOpen = panel === 'mcp';
    importDrawerOpen = panel === 'import';
    updateDrawerOpen = panel === 'update';
  }

  function invalidateStaleRowUi() {
    const hadEditing = msgDrawerOpen && editingItem !== null;
    const hadDelete = deleteItems.length > 0;
    const hadClear = clearModalOpen;
    if (hadEditing) {
      msgDrawerOpen = false;
      editingItem = null;
      editingRevision = null;
    }
    if (hadDelete) {
      deleteItems = [];
      deleteRevision = null;
    }
    if (hadClear) {
      clearModalOpen = false;
    }
    if (hadEditing || hadDelete || hadClear) {
      toastError = '消息库已被其他操作更新，已关闭当前编辑或确认弹窗，请重新选择。';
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
      toastError = message;
    }
  }

  onMount(() => {
    void loadSnapshot().then(() => {
      requestAnimationFrame(() => windowCmd('ready'));
    });
    const unsub = onDaemonEvent((ev) => {
      if (ev.event === 'state_changed') {
        void loadSnapshot();
      } else if (ev.event === 'focus_search') {
        focusSearchTick++;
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
    return unsub;
  });

  async function callAndSync(
    method: string,
    params: Record<string, unknown> = {},
    rethrow = false,
  ) {
    toastError = '';
    try {
      const next = await rpc<Snapshot>(method, params);
      snap = next;
      filter = next.filter;
      query = next.query;
    } catch (err) {
      if (rethrow) {
        void loadSnapshot();
        throw err;
      }
      toastError = formatError(err);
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
        toastError = formatError(err);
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
    toastError = '';
    try {
      await rpc('open_native', { target });
    } catch (err) {
      toastError = formatError(err);
    }
  }
</script>

<svelte:window onkeydown={onWindowKeyDown} />

<div class="flex h-full w-full flex-col overflow-hidden border border-hairline-strong bg-canvas text-ink">
  <TitleBar
    version={snap?.version ?? '3.2.0-beta.1'}
    local={snap?.local ?? false}
    enabled={snap?.enabled ?? false}
    paused={snap?.paused ?? false}
    {sidebarOpen}
    onToggleSidebar={() => (sidebarOpen = !sidebarOpen)}
    onOpenUpdate={() => openPanel('update')}
  />

  {#if toastError}
    <div
      role="alert"
      class="flex items-center justify-between border-b border-valorant/35 bg-valorant/10 px-4 py-1.5 text-xs font-medium text-valorant"
    >
      <span>{toastError}</span>
      <button type="button" onclick={() => (toastError = '')} class="underline">关闭</button>
    </div>
  {/if}

  {#if snap}
    <main class="flex min-h-0 flex-1 overflow-hidden">
      {#if sidebarOpen}
        <Sidebar
          local={snap.local}
          {filter}
          totalMessages={snap.total_messages}
          categories={snap.categories}
          clearLabel={snap.clear_label}
          clearCount={snap.clear_count}
          mcpActive={snap.mcp_active}
          onFilterChange={(f) => void handleFilterChange(f)}
          onOpenCategories={() => openPanel('categories')}
          onOpenWheelPresets={() => openPanel('wheel')}
          onOpenMcp={() => openPanel('mcp')}
          onOpenSettings={() => openPanel('settings')}
          onOpenImportTxt={() => openPanel('import')}
          onOpenClear={() => (clearModalOpen = true)}
          onOpenNative={(target) => void openNative(target)}
        />
      {/if}

      <MessageList
        local={snap.local}
        modalOpen={anyModalOpen}
        {filter}
        {query}
        revision={snap.revision}
        filteredCount={snap.filtered_count}
        scopeCount={snap.scope_count}
        nextRow={snap.next_row}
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
          updateDrawerOpen = false;
          editingItem = item;
          editingRevision = snap?.revision ?? null;
          msgDrawerOpen = true;
        }}
        onDeleteRows={(items) => {
          deleteItems = items;
          deleteRevision = snap?.revision ?? null;
        }}
        onMoveRows={(rows, category) =>
          callAndSync('move_messages', { rows, category, revision: snap?.revision })}
        onSwapRow={(row, direction) =>
          callAndSync('swap_message', { row, direction, revision: snap?.revision })}
        onError={(msg) => (toastError = msg)}
      />

      <TacticalWheel
        local={snap.local}
        enabled={snap.enabled}
        paused={snap.paused}
        busy={snap.busy}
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
          ? callAndSync('add_message', { text, category }, true)
          : callAndSync(
              'update_message',
              { row, text, category, revision: editingRevision ?? snap?.revision },
              true,
            )}
      onDelete={(row) => {
        const item = editingItem;
        const rev = editingRevision ?? snap?.revision ?? null;
        msgDrawerOpen = false;
        editingItem = null;
        editingRevision = null;
        if (item && item.row === row) {
          deleteItems = [item];
          deleteRevision = rev;
        }
      }}
    />

    <CategoryDrawer
      open={catDrawerOpen}
      categories={snap.categories}
      activeFilter={filter}
      onClose={() => (catDrawerOpen = false)}
      onCreate={(name) => callAndSync('create_category', { name }, true)}
      onRename={(id, name) => callAndSync('rename_category', { id, name }, true)}
      onDelete={(id) => callAndSync('delete_category', { id }, true)}
    />

    <SettingsDrawer
      open={settingsDrawerOpen}
      version={snap.version}
      onClose={() => (settingsDrawerOpen = false)}
      onSaved={loadSnapshot}
      onOpenMcp={() => openPanel('mcp')}
      onOpenUpdate={() => openPanel('update')}
    />

    <WheelPresetsDrawer
      open={wheelDrawerOpen}
      categories={snap.categories}
      onClose={() => (wheelDrawerOpen = false)}
      onSaved={loadSnapshot}
    />

    <McpDrawer
      open={mcpDrawerOpen}
      onClose={() => (mcpDrawerOpen = false)}
      onSync={loadSnapshot}
    />

    <ImportTxtDrawer
      open={importDrawerOpen}
      categories={snap.categories}
      onClose={() => (importDrawerOpen = false)}
      onCommitted={loadSnapshot}
    />

    <UpdateDrawer
      open={updateDrawerOpen}
      onClose={() => (updateDrawerOpen = false)}
    />

    <ConfirmModal
      open={deleteItems.length > 0}
      items={deleteItems}
      totalCount={deleteItems.length}
      onCancel={() => {
        deleteItems = [];
        deleteRevision = null;
      }}
      onConfirm={async () => {
        const rows = deleteItems.map((i) => i.row);
        const revision = deleteRevision ?? snap?.revision;
        await callAndSync('delete_messages', { rows, revision });
        deleteItems = [];
        deleteRevision = null;
      }}
    />

    <ClearConfirmModal
      open={clearModalOpen}
      clearLabel={snap.clear_label}
      clearCount={snap.clear_count}
      onCancel={() => (clearModalOpen = false)}
      onConfirm={async () => {
        await callAndSync(
          'clear_messages',
          {
            category: filter,
            revision: snap!.revision,
            expected_count: snap!.clear_count,
          },
          true,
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
</div>
