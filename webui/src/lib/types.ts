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
  update_available: boolean;
  update_version: string | null;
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

export interface PackMeta {
  id: string;
  name: string;
  author: string;
  description: string;
  tags: string[];
  pack_version: string;
  updated_at: string;
  license: string;
}

export interface PackIndexItem {
  id: string;
  name: string;
  author: string;
  description: string;
  tags: string[];
  pack_version: string;
  updated_at: string;
  category_count: number;
  message_count: number;
  category_names: string[];
  sample_messages: string[];
  size: number;
}

export interface PackCategorySummary {
  index: number;
  name: string;
  message_count: number;
  conflict: boolean;
  existing_count: number;
  duplicate_count: number;
}

export interface PackPreviewState {
  status: 'idle' | 'loading' | 'ready' | 'error';
  source?: 'online' | 'local';
  label?: string;
  stale?: boolean;
  error?: string;
  meta?: PackMeta;
  recommended_wheel?: string[];
  categories?: PackCategorySummary[];
  total_messages?: number;
  duplicate_messages?: number;
  share_intro?: string;
}

export interface PacksHubState {
  index_url: string;
  repository: string;
  preset_tags: string[];
  index_status: 'idle' | 'loading' | 'ready' | 'error';
  index_error: string | null;
  generated_at: string;
  packs: PackIndexItem[];
  preview: PackPreviewState;
}

export interface PackPreviewRowItem {
  row: number;
  category_index: number;
  category_name: string;
  text: string;
  duplicate: boolean;
}

export interface PackPreviewPage {
  total: number;
  offset: number;
  limit: number;
  items: PackPreviewRowItem[];
}

export interface PackExportResult {
  cancelled?: boolean;
  path?: string;
  meta: PackMeta;
  category_count: number;
  message_count: number;
  size_bytes: number;
  pack_json: string;
  compact_json: string;
  share_intro: string;
  submit_url: string;
  submit_prefilled: boolean;
  submit_too_large: boolean;
  submit_chars: number;
}

export interface PackImportReport {
  added_messages: number;
  new_categories: number;
  skipped_duplicates: number;
  first_category_id: string | null;
  wheel_applied: boolean;
}
