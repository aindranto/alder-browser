// API frontend Alder Browser — pembungkus invoke Tauri + tipe yang sama dengan Rust.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface TabInfo {
  id: string;
  title: string;
  url: string;
  loading: boolean;
  can_go_back: boolean;
  can_go_forward: boolean;
  incognito: boolean;
  profile_id: string;
  pinned: boolean;
  group_id: string | null;
  active: boolean;
}

export interface Profile {
  id: string;
  name: string;
  color: number;
  temporary: boolean;
}

export interface HistoryItem {
  query: string;
  title: string;
  timestamp: number;
  profile_id: string;
}

export interface Bookmark {
  id: number;
  url: string;
  title: string;
  favicon_url: string;
  added_at: number;
  last_visit: number;
  folder_id: number | null;
}

export interface BookmarkFolder {
  id: number;
  name: string;
  parent_id: number | null;
  created_at: number;
}

export interface DownloadItem {
  id: number;
  url: string;
  filename: string;
  bytes_downloaded: number;
  total_bytes: number;
  status: string;
  file_path: string;
  error_message: string;
  started_at: number;
  completed_at: number | null;
  resumable: boolean;
  profile_id: string;
  speed_bps: number;
}

export interface FilterListInfo {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  downloaded: boolean;
  rule_count: number;
}

export interface AdblockStatus {
  enabled: boolean;
  engine_ready: boolean;
  rule_count: number;
  blocked_total: number;
  lists: FilterListInfo[];
}

export interface Settings {
  search_engine: string;
  search_suggestions: string;
  homepage: string;
  homepage_custom_url: string;
  https_only: boolean;
  do_not_track: boolean;
  global_privacy_control: boolean;
  block_third_party_cookies: boolean;
  javascript_enabled: boolean;
  back_close_tab: string;
  delete_inactive_tabs: string;
  address_bar_position: string;
  strip_url_scheme: boolean;
  show_home_button: boolean;
  download_dir: string;
  download_concurrent_limit: number;
  adblock_enabled: boolean;
}

export const api = {
  // Tab
  getTabs: () => invoke<TabInfo[]>("get_tabs"),
  createTab: (url?: string | null, profileId?: string | null, incognito = false, background = false) =>
    invoke<TabInfo>("create_tab", { url: url ?? null, profile_id: profileId ?? null, incognito, background }),
  closeTab: (tabId: string) => invoke<void>("close_tab", { tab_id: tabId }),
  activateTab: (tabId: string) => invoke<void>("activate_tab", { tab_id: tabId }),
  reopenClosedTab: () => invoke<TabInfo | null>("reopen_closed_tab"),
  navigate: (tabId: string, input: string) => invoke<void>("navigate", { tab_id: tabId, input }),
  goBack: (tabId: string) => invoke<void>("go_back", { tab_id: tabId }),
  goForward: (tabId: string) => invoke<void>("go_forward", { tab_id: tabId }),
  reloadTab: (tabId: string) => invoke<void>("reload_tab", { tab_id: tabId }),
  stopTab: (tabId: string) => invoke<void>("stop_tab", { tab_id: tabId }),
  goHome: (tabId: string) => invoke<void>("go_home", { tab_id: tabId }),
  togglePinTab: (tabId: string) => invoke<void>("toggle_pin_tab", { tab_id: tabId }),
  moveTab: (tabId: string, toIndex: number) => invoke<void>("move_tab", { tab_id: tabId, to_index: toIndex }),
  // Panel
  openPanel: (name: string) => invoke<void>("open_panel", { name }),
  closePanel: () => invoke<void>("close_panel"),
  // Profil
  getProfiles: () => invoke<Profile[]>("get_profiles"),
  getActiveProfile: () => invoke<Profile>("get_active_profile"),
  createProfile: (name: string, color: number, temporary: boolean) =>
    invoke<Profile>("create_profile", { name, color, temporary }),
  renameProfile: (id: string, name: string) => invoke<void>("rename_profile", { id, name }),
  setProfileColor: (id: string, color: number) => invoke<void>("set_profile_color", { id, color }),
  deleteProfile: (id: string) => invoke<void>("delete_profile", { id }),
  switchProfile: (id: string) => invoke<void>("switch_profile", { id }),
  clearProfileData: (id: string) => invoke<void>("clear_profile_data", { id }),
  // History
  getHistory: (query?: string | null, limit = 200) =>
    invoke<HistoryItem[]>("get_history", { query: query ?? null, limit }),
  getRecentHistory: (limit = 20) => invoke<HistoryItem[]>("get_recent_history", { limit }),
  deleteHistory: (query: string) => invoke<void>("delete_history", { query }),
  clearHistory: () => invoke<void>("clear_history"),
  // Bookmark
  getBookmarks: (folderId?: number | null) => invoke<Bookmark[]>("get_bookmarks", { folder_id: folderId ?? null }),
  getBookmarkFolders: () => invoke<BookmarkFolder[]>("get_bookmark_folders"),
  addBookmark: (url: string, title: string, folderId?: number | null) =>
    invoke<void>("add_bookmark", { url, title, folder_id: folderId ?? null }),
  removeBookmark: (url: string) => invoke<void>("remove_bookmark", { url }),
  isBookmarked: (url: string) => invoke<boolean>("is_bookmarked", { url }),
  createFolder: (name: string, parentId?: number | null) =>
    invoke<BookmarkFolder>("create_folder", { name, parent_id: parentId ?? null }),
  renameFolder: (id: number, name: string) => invoke<void>("rename_folder", { id, name }),
  moveBookmark: (url: string, folderId: number | null) =>
    invoke<void>("move_bookmark", { url, folder_id: folderId }),
  deleteFolder: (id: number) => invoke<void>("delete_folder", { id }),
  exportBookmarks: () => invoke<string>("export_bookmarks"),
  importBookmarks: (html: string) => invoke<number>("import_bookmarks", { html }),
  // Download
  getDownloads: () => invoke<DownloadItem[]>("get_downloads"),
  addDownload: (url: string) => invoke<DownloadItem>("add_download", { url }),
  pauseDownload: (id: number) => invoke<void>("pause_download", { id }),
  resumeDownload: (id: number) => invoke<void>("resume_download", { id }),
  cancelDownload: (id: number) => invoke<void>("cancel_download", { id }),
  removeDownload: (id: number, deleteFile: boolean) =>
    invoke<void>("remove_download", { id, delete_file: deleteFile }),
  openDownloadFile: (id: number) => invoke<void>("open_download_file", { id }),
  openDownloadFolder: (id: number) => invoke<void>("open_download_folder", { id }),
  // Pengaturan & adblock
  getSettings: () => invoke<Settings>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  getAdblockStatus: () => invoke<AdblockStatus>("get_adblock_status"),
  setAdblockEnabled: (enabled: boolean) => invoke<void>("set_adblock_enabled", { enabled }),
  updateFilterLists: () => invoke<AdblockStatus>("update_filter_lists"),
  setFilterListEnabled: (id: string, enabled: boolean) =>
    invoke<void>("set_filter_list_enabled", { id, enabled }),
  getSiteExceptions: () => invoke<string[]>("get_site_exceptions"),
  setSiteExcepted: (host: string, excepted: boolean) =>
    invoke<void>("set_site_excepted", { host, excepted }),
  isSiteExcepted: (host: string) => invoke<boolean>("is_site_excepted", { host }),
  getStartpageData: () => invoke<{ recent: HistoryItem[]; bookmarks: Bookmark[] }>("get_startpage_data"),
};

export function onEvent<T>(event: string, cb: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => cb(e.payload));
}

export function fmtBytes(n: number): string {
  if (n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
}

export function fmtSpeed(bps: number): string {
  return `${fmtBytes(bps)}/dtk`;
}

export function timeAgo(ts: number): string {
  const diff = Date.now() - ts;
  const m = Math.floor(diff / 60000);
  if (m < 1) return "baru saja";
  if (m < 60) return `${m} mnt lalu`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} jam lalu`;
  const d = Math.floor(h / 24);
  if (d === 1) return "kemarin";
  if (d < 30) return `${d} hari lalu`;
  return new Date(ts).toLocaleDateString("id-ID");
}

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export function displayUrl(url: string, stripScheme: boolean): string {
  if (!stripScheme) return url;
  return url.replace(/^https?:\/\//, "");
}
