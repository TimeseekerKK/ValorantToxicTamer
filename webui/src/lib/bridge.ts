import type {
  DaemonEvent,
  McpState,
  PageResult,
  PreviewItem,
  ScopeRowsResult,
  SettingsState,
  Snapshot,
  WheelPresetsState,
} from './types';

import { createRpcClient, type RpcMessage } from './bridge_core';

declare global {
  interface Window {
    ipc?: {
      postMessage: (msg: string) => void;
    };
    __vttBridge?: {
      onMessage: (msg: RpcMessage) => void;
      onEvent: (ev: DaemonEvent) => void;
    };
  }
}

const client = createRpcClient<DaemonEvent>((raw) => {
  if (!window.ipc) {
    throw new Error('桌面宿主连接不可用');
  }
  window.ipc.postMessage(raw);
});

window.__vttBridge = {
  onMessage(msg) {
    client.handleMessage(msg);
  },
  onEvent(ev) {
    client.emitEvent(ev);
  },
};

export function onDaemonEvent(cb: (ev: DaemonEvent) => void): () => void {
  return client.onEvent(cb);
}

export function windowCmd(
  cmd: 'ready' | 'drag' | 'minimize' | 'toggle_maximize' | 'close' | 'set_theme',
  extra: Record<string, unknown> = {},
) {
  window.ipc?.postMessage(JSON.stringify({ window: cmd, ...extra }));
}

export function rpc<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (!window.ipc) {
    if (!import.meta.env.DEV) {
      return Promise.reject(new Error('桌面宿主连接不可用'));
    }
    return mockRpc<T>(method, params);
  }
  return client.rpc<T>(method, params);
}

// Browser-only fallback for `vite dev` design preview outside WebView2.
const mockMessages: PreviewItem[] = [
  { row: 0, text: '打得好兄弟，下把继续稳住，我们节奏很好！', category: 'cheer', category_name: '鼓励' },
  { row: 1, text: 'A 点有脚步声，注意补防和交叉火力。', category: 'info', category_name: '报点' },
  { row: 2, text: '别吵了好好打，这把还能翻，稳住心态。', category: 'team', category_name: '配合' },
  { row: 3, text: '这回合一起慢摸 B 点，等我烟雾落地再进。', category: 'plan', category_name: '战术' },
  { row: 4, text: '我来封烟，你们注意身后和包点死角。', category: 'team', category_name: '配合' },
  { row: 5, text: '中路暂时安全，可以先控图拿信息。', category: 'info', category_name: '报点' },
];

let mockSettings: SettingsState = {
  team_hotkey: 'F8',
  all_hotkey: 'F9',
  cooldown: 0.5,
  font_size: 13,
  start_hidden: false,
  autostart: false,
  auto_enable_hotkeys: false,
  hotkeys_enabled: true,
  data_dir: 'C:\\Users\\Player\\AppData\\Local\\ValorantToxicTamer',
  logs_failed: false,
};

let mockWheelPresets: WheelPresetsState = {
  enabled: true,
  categories: ['cheer', 'info', 'team', 'plan'],
};

let mockFilter = 'all';
let mockQuery = '';
let mockPaused = false;

let mockMcp: McpState = {
  active: false,
  saved: false,
  remembered: false,
  grants: [true, true, false, false, false, false, false, false, false, false],
  history: '[演示模式] 尚未产生本机 MCP 调用记录。',
};

const MOCK_VERSION = '3.4.0-beta.4';
const MOCK_FEED = 'https://timeseekerkk.github.io/ValorantToxicTamer/updates.json';

function buildMockSnapshot(): Snapshot {
  const scopeList = mockMessages.filter((m) => mockFilter === 'all' || m.category === mockFilter);
  const q = mockQuery.trim().toLowerCase();
  const filteredList = scopeList.filter((m) => !q || m.text.toLowerCase().includes(q));
  return {
    version: MOCK_VERSION,
    local: true,
    has_tray: true,
    enabled: mockSettings.hotkeys_enabled,
    paused: mockPaused,
    busy: false,
    mcp_active: mockMcp.active,
    update_available: false,
    update_version: null,
    keys: `队伍 ${mockSettings.team_hotkey}  /  全体 ${mockSettings.all_hotkey}`,
    status: '浏览器预览模式（未连接桌面守护进程）',
    font_size: mockSettings.font_size,
    filter: mockFilter,
    query: mockQuery,
    total_messages: mockMessages.length,
    filtered_count: filteredList.length,
    scope_count: scopeList.length,
    revision: 1,
    mode_label: '全部消息',
    progress_label: '第 1 / 6 条',
    selected_categories: [],
    next_row: 0,
    next_filtered_index: filteredList.findIndex((m) => m.row === 0) >= 0 ? filteredList.findIndex((m) => m.row === 0) : null,
    clear_label: '全部消息',
    clear_count: mockMessages.length,
    categories: [
      { id: 'uncategorized', name: '未分类', count: 0, builtin: true },
      { id: 'team', name: '配合', count: 2, builtin: false },
      { id: 'info', name: '报点', count: 2, builtin: false },
      { id: 'cheer', name: '鼓励', count: 1, builtin: false },
      { id: 'plan', name: '战术', count: 1, builtin: false },
    ],
    wheel: {
      options: [
        { id: 'cheer', name: '鼓励', count: 1, available: true, is_all: false },
        { id: 'info', name: '报点', count: 2, available: true, is_all: false },
        { id: 'team', name: '配合', count: 2, available: true, is_all: false },
        { id: 'plan', name: '战术', count: 1, available: true, is_all: false },
        { id: 'all', name: '全部消息', count: 6, available: true, is_all: true },
      ],
      order: [],
      sorting: false,
      preview: mockMessages.slice(0, 5),
    },
  };
}

async function mockRpc<T>(method: string, params: Record<string, unknown>): Promise<T> {
  if (method === 'get_snapshot') {
    return buildMockSnapshot() as T;
  }
  if (method === 'set_view_scope') {
    if (typeof params.filter === 'string') mockFilter = params.filter;
    if (typeof params.query === 'string') mockQuery = params.query;
    return buildMockSnapshot() as T;
  }
  if (method === 'query_page') {
    const f = (params.filter as string) || 'all';
    const rawQ = (params.query as string) || '';
    mockFilter = f;
    mockQuery = rawQ;
    const q = rawQ.trim().toLowerCase();
    const list = mockMessages.filter(
      (m) => (f === 'all' || m.category === f) && (!q || m.text.toLowerCase().includes(q)),
    );
    const page: PageResult = {
      total: list.length,
      scope_count: list.length,
      revision: 1,
      next_row: 0,
      offset: 0,
      items: list,
    };
    return page as T;
  }
  if (method === 'query_scope_rows') {
    const f = (params.filter as string) || mockFilter;
    const rawQ = (params.query as string) || '';
    const q = rawQ.trim().toLowerCase();
    const list = mockMessages.filter(
      (m) => (f === 'all' || m.category === f) && (!q || m.text.toLowerCase().includes(q)),
    );
    const total = list.length;
    const lo = typeof params.start === 'number' ? Math.max(0, Math.min(total, params.start)) : 0;
    const hi =
      typeof params.end === 'number' ? Math.max(lo, Math.min(total, params.end)) : total;
    const slice = list.slice(lo, hi);
    const res: ScopeRowsResult = {
      revision: 1,
      rows: slice.map((m) => m.row),
      preview: slice.slice(0, 5),
    };
    return res as T;
  }
  if (method === 'get_settings') {
    return { ...mockSettings } as T;
  }
  if (method === 'save_settings') {
    mockSettings = {
      ...mockSettings,
      team_hotkey: String(params.team_hotkey ?? mockSettings.team_hotkey),
      all_hotkey: String(params.all_hotkey ?? mockSettings.all_hotkey),
      cooldown: Number(params.cooldown ?? mockSettings.cooldown),
      font_size: Number(params.font_size ?? mockSettings.font_size),
      start_hidden: Boolean(params.start_hidden),
      autostart: Boolean(params.autostart),
      auto_enable_hotkeys: Boolean(params.auto_enable_hotkeys),
      hotkeys_enabled: Boolean(params.hotkeys_enabled),
    };
    return buildMockSnapshot() as T;
  }
  if (method === 'get_wheel_presets') {
    return { ...mockWheelPresets } as T;
  }
  if (method === 'save_wheel_presets') {
    mockWheelPresets = {
      enabled: Boolean(params.enabled),
      categories: Array.isArray(params.categories) ? (params.categories as string[]) : [],
    };
    return buildMockSnapshot() as T;
  }
  if (method === 'get_mcp_state') {
    return { ...mockMcp } as T;
  }
  if (method === 'mcp_toggle') {
    if (mockMcp.active || mockMcp.saved) {
      mockMcp = { ...mockMcp, active: false, saved: false, remembered: false };
    } else {
      mockMcp = {
        ...mockMcp,
        active: true,
        saved: false,
        remembered: Boolean(params.remember),
        grants: Array.isArray(params.grants) ? (params.grants as boolean[]) : mockMcp.grants,
        history: '[演示模式] MCP 服务已启用\n' + mockMcp.history,
      };
    }
    return { mcp: { ...mockMcp }, snapshot: buildMockSnapshot() } as T;
  }
  if (method === 'mcp_rotate') {
    mockMcp = { ...mockMcp, history: '[演示模式] 密钥已重置\n' + mockMcp.history };
    return { mcp: { ...mockMcp }, snapshot: buildMockSnapshot() } as T;
  }
  if (method === 'mcp_config') {
    const toml = Boolean(params.toml);
    const config = toml
      ? '[mcp_servers.valorant_toxic_tamer]\ncommand = "ValorantToxicTamer.exe"\nargs = ["--mcp-stdio"]\n'
      : JSON.stringify(
          {
            mcpServers: {
              valorant_toxic_tamer: {
                command: 'ValorantToxicTamer.exe',
                args: ['--mcp-stdio'],
                env: { VTT_MCP_TOKEN: 'demo-token-preview' },
              },
            },
          },
          null,
          2,
        );
    return { config } as T;
  }
  if (method === 'open_folder') {
    return { opened: true } as T;
  }
  if (method === 'clear_messages') {
    return buildMockSnapshot() as T;
  }
  if (method === 'import_txt_pick') {
    return {
      cancelled: false,
      filename: '示例话术.txt',
      default_category: mockFilter === 'all' ? 'uncategorized' : mockFilter,
    } as T;
  }
  if (method === 'import_txt_poll') {
    return {
      status: 'ready',
      filename: '示例话术.txt',
      total: 3,
      unique_count: 2,
      duplicate_count: 1,
      preview: [
        { text: '打得好兄弟，下把继续稳住，我们节奏很好！', duplicate: true },
        { text: '下回合我帮你们架过点烟，放心拉。', duplicate: false },
        { text: '经济局先保甲，下把全起道具。', duplicate: false },
      ],
    } as T;
  }
  if (method === 'import_txt_commit') {
    return buildMockSnapshot() as T;
  }
  if (method === 'import_txt_cancel') {
    return { cancelled: true } as T;
  }
  if (method === 'update_state') {
    return {
      current: MOCK_VERSION,
      feed: MOCK_FEED,
      channel: 'stable',
      invalid_prefs: false,
      busy: false,
      phase: 'idle',
      message: '启动时自动检查一次当前渠道更新，也可随时手动重新检查。（演示模式）',
      received: 0,
      expected: 0,
      available: null,
      verified: null,
    } as T;
  }
  if (method === 'update_set_channel') {
    return {
      current: MOCK_VERSION,
      feed: MOCK_FEED,
      channel: params.channel === 'beta' ? 'beta' : 'stable',
      invalid_prefs: false,
      busy: false,
      phase: 'idle',
      message: '已切换更新渠道。（演示模式）',
      received: 0,
      expected: 0,
      available: null,
      verified: null,
    } as T;
  }
  if (method === 'update_check') {
    return {
      current: MOCK_VERSION,
      feed: MOCK_FEED,
      channel: 'stable',
      invalid_prefs: false,
      busy: false,
      phase: 'up_to_date',
      message: '当前渠道没有可用更新。（演示模式）',
      received: 0,
      expected: 0,
      available: null,
      verified: null,
    } as T;
  }
  if (method === 'update_cancel') {
    return { cancelled: true } as T;
  }
  if (method === 'toggle_pause') {
    mockPaused = !mockPaused;
    return buildMockSnapshot() as T;
  }
  if (method === 'use_all' || method === 'wheel_choose' || method === 'simulate_next') {
    return buildMockSnapshot() as T;
  }
  return { preview: mockMessages.slice(0, 5) } as T;
}
