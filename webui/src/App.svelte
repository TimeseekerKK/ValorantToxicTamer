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
  import ConfirmModal from './lib/components/ConfirmModal.svelte';

  let snap = $state<Snapshot | null>(null);
  let filter = $state('all');
  let query = $state('');
  let focusSearchTick = $state(0);
  let sidebarOpen = $state(true);

  let msgDrawerOpen = $state(false);
  let editingItem = $state<PreviewItem | null>(null);
  let catDrawerOpen = $state(false);
  let settingsDrawerOpen = $state(false);
  let wheelDrawerOpen = $state(false);
  let mcpDrawerOpen = $state(false);
  let deleteItems = $state<PreviewItem[]>([]);
  let toastError = $state('');
  let querySeq = 0;

  async function loadSnapshot() {
    try {
      const next = await rpc<Snapshot>('get_snapshot');
      snap = next;
      filter = next.filter;
      query = next.query;
    } catch (err) {
      toastError = err instanceof Error ? err.message : String(err);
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
      }
    });
    return unsub;
  });

  async function callAndSync(method: string, params: Record<string, unknown> = {}) {
    toastError = '';
    const next = await rpc<Snapshot>(method, params);
    snap = next;
    filter = next.filter;
    query = next.query;
  }

  async function handleFilterChange(nextFilter: string) {
    const seq = ++querySeq;
    filter = nextFilter;
    await rpc('query_page', { filter: nextFilter, query, offset: 0, limit: 1 });
    const next = await rpc<Snapshot>('get_snapshot');
    if (seq !== querySeq) return;
    snap = next;
    filter = next.filter;
    query = next.query;
  }

  async function handleQueryChange(nextQuery: string) {
    const seq = ++querySeq;
    query = nextQuery;
    await rpc('query_page', { filter, query: nextQuery, offset: 0, limit: 1 });
    const next = await rpc<Snapshot>('get_snapshot');
    if (seq !== querySeq) return;
    snap = next;
    filter = next.filter;
    query = next.query;
  }
</script>

<div class="flex h-full w-full flex-col overflow-hidden border border-hairline-strong bg-canvas text-ink">
  <TitleBar
    version={snap?.version ?? '0.1.0-dev'}
    local={snap?.local ?? false}
    enabled={snap?.enabled ?? false}
    paused={snap?.paused ?? false}
    {sidebarOpen}
    onToggleSidebar={() => (sidebarOpen = !sidebarOpen)}
  />

  {#if toastError}
    <div class="flex items-center justify-between border-b border-valorant/35 bg-valorant/10 px-4 py-1.5 text-xs font-medium text-valorant">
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
          onOpenCategories={() => (catDrawerOpen = true)}
          onOpenWheelPresets={() => (wheelDrawerOpen = true)}
          onOpenMcp={() => (mcpDrawerOpen = true)}
          onOpenSettings={() => (settingsDrawerOpen = true)}
          onOpenNative={(target) => void rpc('open_native', { target })}
        />
      {/if}

      <MessageList
        local={snap.local}
        {filter}
        {query}
        revision={snap.revision}
        filteredCount={snap.filtered_count}
        scopeCount={snap.scope_count}
        nextRow={snap.next_row}
        fontSize={snap.font_size}
        categories={snap.categories}
        {focusSearchTick}
        onFilterChange={(f) => void handleFilterChange(f)}
        onQueryChange={(q) => void handleQueryChange(q)}
        onAddMessage={() => {
          editingItem = null;
          msgDrawerOpen = true;
        }}
        onEditMessage={(item) => {
          editingItem = item;
          msgDrawerOpen = true;
        }}
        onDeleteRows={(items) => (deleteItems = items)}
        onMoveRows={(rows, category) => callAndSync('move_messages', { rows, category })}
        onSwapRow={(row, direction) => callAndSync('swap_message', { row, direction })}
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
          ? callAndSync('add_message', { text, category })
          : callAndSync('update_message', { row, text, category })}
      onDelete={(row) => {
        const item = editingItem;
        if (item && item.row === row) deleteItems = [item];
      }}
    />

    <CategoryDrawer
      open={catDrawerOpen}
      categories={snap.categories}
      activeFilter={filter}
      onClose={() => (catDrawerOpen = false)}
      onCreate={(name) => callAndSync('create_category', { name })}
      onRename={(id, name) => callAndSync('rename_category', { id, name })}
      onDelete={(id) => callAndSync('delete_category', { id })}
    />

    <SettingsDrawer
      open={settingsDrawerOpen}
      onClose={() => (settingsDrawerOpen = false)}
      onSaved={loadSnapshot}
      onOpenMcp={() => (mcpDrawerOpen = true)}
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

    <ConfirmModal
      open={deleteItems.length > 0}
      items={deleteItems}
      totalCount={deleteItems.length}
      onCancel={() => (deleteItems = [])}
      onConfirm={async () => {
        const rows = deleteItems.map((i) => i.row);
        deleteItems = [];
        await callAndSync('delete_messages', { rows });
      }}
    />
  {:else}
    <div class="flex flex-1 items-center justify-center text-xs text-muted">
      正在连接本地消息库…
    </div>
  {/if}
</div>
