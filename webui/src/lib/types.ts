export interface CategoryInfo {
  id: string;
  name: string;
  count: number;
  builtin: boolean;
}

export interface WheelOption {
  id: string;
  name: string;
  count: number;
  available: boolean;
  is_all: boolean;
}

export interface PreviewItem {
  row: number;
  text: string;
  category: string;
  category_name: string;
}

export interface Snapshot {
  version: string;
  local: boolean;
  has_tray: boolean;
  enabled: boolean;
  paused: boolean;
  busy: boolean;
  mcp_active: boolean;
  keys: string;
  status: string;
  font_size: number;
  filter: string;
  query: string;
  total_messages: number;
  filtered_count: number;
  scope_count: number;
  revision: number;
  mode_label: string;
  progress_label: string;
  selected_categories: string[];
  next_row: number | null;
  next_filtered_index: number | null;
  clear_label: string;
  clear_count: number;
  categories: CategoryInfo[];
  wheel: {
    options: WheelOption[];
    order: string[];
    sorting: boolean;
    preview: PreviewItem[];
  };
}

export interface SettingsState {
  team_hotkey: string;
  all_hotkey: string;
  cooldown: number;
  font_size: number;
  start_hidden: boolean;
  autostart: boolean;
  auto_enable_hotkeys: boolean;
  hotkeys_enabled: boolean;
  data_dir: string;
  logs_failed: boolean;
}

export interface WheelPresetsState {
  enabled: boolean;
  categories: string[];
}

export interface McpState {
  active: boolean;
  saved: boolean;
  remembered: boolean;
  grants: boolean[];
  history: string;
}

export interface ImportPreviewItem {
  text: string;
  duplicate: boolean;
}

export interface ImportPollResult {
  status: 'idle' | 'loading' | 'ready' | 'error';
  filename?: string;
  total?: number;
  unique_count?: number;
  duplicate_count?: number;
  preview?: ImportPreviewItem[];
  error?: string;
}

export interface UpdateReleaseInfo {
  version: string;
  url?: string;
  size?: number;
  digest?: string;
  downgrade_warning: boolean;
}

export interface UpdateState {
  current: string;
  feed: string;
  channel: 'stable' | 'beta';
  invalid_prefs: boolean;
  busy: boolean;
  phase: 'idle' | 'checking' | 'available' | 'up_to_date' | 'downloading' | 'verified' | 'error';
  message: string;
  received: number;
  expected: number;
  available: UpdateReleaseInfo | null;
  verified: { version: string; downgrade_warning: boolean } | null;
}

export interface PageResult {
  total: number;
  scope_count: number;
  revision: number;
  next_row: number | null;
  offset: number;
  items: PreviewItem[];
}

export interface ScopeRowsResult {
  revision: number;
  rows: number[];
  preview: PreviewItem[];
}

export interface DeleteTarget {
  rows: number[];
  preview: PreviewItem[];
}

export interface DaemonEvent {
  event: 'state_changed' | 'focus_search' | 'focus' | 'open_panel' | 'window_state' | 'shutdown';
  search?: boolean;
  panel?: string;
  maximized?: boolean;
}
