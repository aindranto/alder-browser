//! Tab Alder Browser: 1 Window + child Webview per tab (multiwebview, Tauri 2.13).
//! Meniru Clint: satu tab = satu webview hidup, restore lazy (hanya tab aktif
//! langsung dimuat), tab tertutup maks 25, grup otomatis per host (Fase 1:
//! grup dihitung dari host, tanpa UI grup penuh — dicatat di spesifikasi).

use serde::{Deserialize, Serialize};
use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};
use uuid::Uuid;

use crate::store::{ClosedTabRow, SavedTab};
use crate::util;
use crate::AppState;

pub const CHROME_HEIGHT: f64 = 104.0;
pub const CHROME_LABEL: &str = "chrome";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabInfo {
  pub id: String,
  pub title: String,
  pub url: String,
  pub loading: bool,
  pub can_go_back: bool,
  pub can_go_forward: bool,
  pub incognito: bool,
  pub profile_id: String,
  pub pinned: bool,
  pub group_id: Option<String>,
  pub active: bool,
}

#[derive(Debug, Clone)]
pub struct TabRecord {
  pub id: String,
  pub title: String,
  pub url: String,
  pub loading: bool,
  pub incognito: bool,
  pub profile_id: String,
  pub pinned: bool,
  pub group_id: Option<String>,
  pub active: bool,
  pub webview_created: bool,
  pub history: Vec<String>,
  pub history_index: usize,
  pub last_active: i64,
}

impl TabRecord {
  pub fn info(&self) -> TabInfo {
    TabInfo {
      id: self.id.clone(),
      title: self.title.clone(),
      url: self.url.clone(),
      loading: self.loading,
      can_go_back: self.history_index > 0,
      can_go_forward: self.history_index + 1 < self.history.len(),
      incognito: self.incognito,
      profile_id: self.profile_id.clone(),
      pinned: self.pinned,
      group_id: self.group_id.clone(),
      active: self.active,
    }
  }

  fn group_for(url: &str) -> Option<String> {
    // Grup otomatis per host (meniru Clint groupBySite): id grup = "g-" + host.
    let host = util::host_of(url)?;
    if host.is_empty() {
      None
    } else {
      Some(format!("g-{host}"))
    }
  }
}

pub struct TabState {
  pub tabs: Vec<TabRecord>,
}

impl TabState {
  pub fn new() -> Self {
    TabState { tabs: Vec::new() }
  }

  pub fn active(&self) -> Option<&TabRecord> {
    self.tabs.iter().find(|t| t.active)
  }

  pub fn active_mut(&mut self) -> Option<&mut TabRecord> {
    self.tabs.iter_mut().find(|t| t.active)
  }

  pub fn get(&self, id: &str) -> Option<&TabRecord> {
    self.tabs.iter().find(|t| t.id == id)
  }

  pub fn get_mut(&mut self, id: &str) -> Option<&mut TabRecord> {
    self.tabs.iter_mut().find(|t| t.id == id)
  }
}

pub fn tab_label(id: &str) -> String {
  format!("tab-{id}")
}

pub fn panel_label(name: &str) -> String {
  format!("panel-{name}")
}

/// Catat navigasi ke histori internal tab (dipakai back/forward/link).
/// - URL sudah ada di histori -> pindah indeks (back/forward).
/// - URL baru -> potong histori maju, tambah di akhir.
fn record_navigation(tab: &mut TabRecord, url: &str) {
  if url.is_empty() {
    return;
  }
  if let Some(cur) = tab.history.get(tab.history_index) {
    if cur == url {
      return;
    }
  }
  if let Some(pos) = tab.history.iter().position(|u| u == url) {
    tab.history_index = pos;
    return;
  }
  tab.history.truncate(tab.history_index + 1);
  tab.history.push(url.to_string());
  tab.history_index = tab.history.len() - 1;
}

/// Geometri: chrome (atas/bawah) + area konten (tab aktif / panel).
/// Dipanggil saat setup, resize window, buka/tutup panel, ganti posisi address bar.
pub fn layout(app: &AppHandle) {
  let Some(window) = app.get_window("main") else {
    return;
  };
  let Ok(physical) = window.inner_size() else {
    return;
  };
  let Ok(scale) = window.scale_factor() else {
    return;
  };
  let w = physical.width as f64 / scale;
  let h = physical.height as f64 / scale;
  let state = app.state::<AppState>();
  let bottom_bar = state.db.get_setting("address_bar_position") == "bottom";
  let chrome_y = if bottom_bar { h - CHROME_HEIGHT } else { 0.0 };
  let content_y = if bottom_bar { 0.0 } else { CHROME_HEIGHT };
  let content_h = (h - CHROME_HEIGHT).max(0.0);

  let use_rect = |x: f64, y: f64, w: f64, h: f64| {
    tauri::Rect {
      position: tauri::Position::Logical(tauri::LogicalPosition::new(x, y)),
      size: tauri::Size::Logical(tauri::LogicalSize::new(w, h)),
    }
  };

  if let Some(chrome) = app.get_webview(CHROME_LABEL) {
    let _ = chrome.set_bounds(use_rect(0.0, chrome_y, w, CHROME_HEIGHT));
  }
  // Panel yang terbuka menempati area konten; bila tidak ada, tab aktif.
  let open_panel = state.panel.read().map(|p| p.clone()).unwrap_or(None);
  if let Some(name) = open_panel {
    if let Some(panel) = app.get_webview(&panel_label(&name)) {
      let _ = panel.set_bounds(use_rect(0.0, content_y, w, content_h));
    }
  }
  let tabs = state.tabs.read().unwrap();
  if let Some(active) = tabs.active() {
    if let Some(wv) = app.get_webview(&tab_label(&active.id)) {
      let _ = wv.set_bounds(use_rect(0.0, content_y, w, content_h));
    }
  }
}

fn content_rect(app: &AppHandle) -> (f64, f64, f64, f64) {
  let (mut w, mut h) = (1280.0, 800.0);
  if let Some(window) = app.get_window("main") {
    if let Ok(physical) = window.inner_size() {
      if let Ok(scale) = window.scale_factor() {
        w = physical.width as f64 / scale;
        h = physical.height as f64 / scale;
      }
    }
  }
  let state = app.state::<AppState>();
  let bottom_bar = state.db.get_setting("address_bar_position") == "bottom";
  let content_y = if bottom_bar { 0.0 } else { CHROME_HEIGHT };
  (0.0, content_y, w, (h - CHROME_HEIGHT).max(0.0))
}

fn emit_tabs(app: &AppHandle) {
  let state = app.state::<AppState>();
  let tabs = state.tabs.read().unwrap();
  let infos: Vec<TabInfo> = tabs.tabs.iter().map(|t| t.info()).collect();
  let _ = app.emit("tabs-changed", infos);
}

/// Fokus keyboard ke window utama (Tauri 2.13 tidak punya `Webview::focus`;
/// webview yang sedang tampil menerima input begitu window terfokus).
fn focus_main(app: &AppHandle) {
  if let Some(w) = app.get_window("main") {
    let _ = w.set_focus();
  }
}

fn save_tabs_to_db(app: &AppHandle) {
  let state = app.state::<AppState>();
  let tabs = state.tabs.read().unwrap();
  // Hanya tab non-incognito, URL tidak kosong (meniru Clint saveTabs).
  let saved: Vec<SavedTab> = tabs
    .tabs
    .iter()
    .filter(|t| !t.incognito && !t.url.is_empty() && t.url != "about:blank")
    .map(|t| SavedTab {
      url: t.url.clone(),
      title: t.title.clone(),
      active: t.active,
      tab_id: t.id.clone(),
      last_active: t.last_active,
      profile_id: t.profile_id.clone(),
      group_id: t.group_id.clone(),
      pinned: t.pinned,
    })
    .collect();
  let _ = state.db.save_tabs(&saved);
}

/// JS kosmetik yang diinjeksikan ke semua frame tab (document-start).
/// `tab_id` disisipkan per webview supaya laporan judul bisa divalidasi Rust.
pub fn cosmetic_js(tab_id: &str) -> String {
  crate::cosmetic::script(tab_id)
}

/// Buat webview untuk satu tab (dipanggil saat tab dibuat-aktif / restore aktif).
/// Hanya dari async command / setup — JANGAN dari sync command (deadlock Windows).
pub fn create_tab_webview(app: &AppHandle, tab: &TabRecord) -> Result<Webview, String> {
  let window = app.get_window("main").ok_or("window utama belum ada")?;
  let label = tab_label(&tab.id);
  let tab_id = tab.id.clone();
  let profile_id = tab.profile_id.clone();

  // Halaman awal dimuat dari bundle frontend (App URL); sisanya URL eksternal.
  let webview_url = if tab.url == util::STARTPAGE_LOGICAL {
    WebviewUrl::App("startpage.html".into())
  } else {
    let web_url = util::to_web_url(&tab.url);
    WebviewUrl::External(url::Url::parse(&web_url).map_err(|e| format!("URL tab tidak valid: {e}"))?)
  };

  let mut builder = WebviewBuilder::new(label.clone(), webview_url)
    .initialization_script_for_all_frames(cosmetic_js(&tab_id));
  if tab.incognito {
    builder = builder.incognito(true);
  } else {
    builder = builder.profile_identifier(util::profile_identifier_bytes(&profile_id));
  }

  // --- on_navigation: blokir / upgrade / strip / catat (URL dari ENGINE, tepercaya) ---
  {
    let app_nav = app.clone();
    let tab_nav = tab_id.clone();
    builder = builder.on_navigation(move |url| {
      // Terjemahkan URL engine -> URL logis (halaman awal tampil sebagai alder://beranda).
      let url_str = util::to_logical_url(&url.to_string());
      let state = app_nav.state::<AppState>();
      // Halaman internal alder:// selalu boleh.
      if url_str == util::STARTPAGE_LOGICAL {
        record_nav(&app_nav, &tab_nav, &url_str);
        return true;
      }
      // HTTPS-only upgrade (meniru Clint): http -> https, kecuali localhost/IP.
      if state.db.get_setting_bool("https_only") && url.scheme() == "http" {
        let host = url.host_str().unwrap_or("");
        let is_local = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok();
        if !is_local {
          let mut https = url.clone();
          let _ = https.set_scheme("https");
          let target = https.to_string();
          let app2 = app_nav.clone();
          let tab2 = tab_nav.clone();
          tauri::async_runtime::spawn(async move {
            let _ = navigate_tab(&app2, &tab2, &target);
          });
          return false;
        }
      }
      // Strip parameter pelacak.
      if state.db.get_setting_bool("strip_tracking_params") {
        let stripped = util::strip_tracking_params(&url_str);
        if stripped != url_str {
          let app2 = app_nav.clone();
          let tab2 = tab_nav.clone();
          tauri::async_runtime::spawn(async move {
            let _ = navigate_tab(&app2, &tab2, &stripped);
          });
          return false;
        }
      }
      // Quiver Guard: blokir navigasi top-level ke domain iklan/malware.
      if state.db.get_setting_bool("adblock_enabled") {
        if let Some(host) = url.host_str() {
          if state.adblock.is_active_for(&state.db, true, host)
            && state
              .adblock
              .check(&url_str, &url_str, "document", "get")
              .map(|o| o.block)
              .unwrap_or(false)
          {
            let _ = app_nav.emit("navigation-blocked", serde_json::json!({ "tabId": tab_nav, "url": url_str }));
            return false;
          }
        }
      }
      record_nav(&app_nav, &tab_nav, &url_str);
      true
    });
  }

  // --- on_page_load: loading + URL tepercaya + history ---
  {
    let app_pl = app.clone();
    let tab_pl = tab_id.clone();
    builder = builder.on_page_load(move |_webview, payload| {
      let url_str = util::to_logical_url(&payload.url().to_string());
      let state = app_pl.state::<AppState>();
      let mut tabs = state.tabs.write().unwrap();
      let Some(tab) = tabs.get_mut(&tab_pl) else {
        return;
      };
      match payload.event() {
        PageLoadEvent::Started => {
          tab.loading = true;
          tab.url = url_str.clone();
        }
        PageLoadEvent::Finished => {
          tab.loading = false;
          tab.url = url_str.clone();
          // Catat history (bukan incognito, bukan hasil mesin pencari, bukan alder://).
          if !tab.incognito && url_str.starts_with("http") {
            let custom_hosts: Vec<String> = Vec::new();
            if !util::is_search_engine_url(&url_str, &custom_hosts) {
              let title = tab.title.clone();
              let profile = tab.profile_id.clone();
              let _ = state.db.add_history(&url_str, &title, &profile);
              let _ = state.db.touch_bookmark(&url_str, &profile);
            }
          }
        }
      }
      let info = tab.info();
      drop(tabs);
      let _ = app_pl.emit("tab-updated", info);
    });
  }

  // --- on_download: tangkap klik download halaman -> manager Rust, cegah default WebView2 ---
  {
    let app_dl = app.clone();
    let tab_dl = tab_id.clone();
    builder = builder.on_download(move |_webview, event| match event {
      tauri::webview::DownloadEvent::Requested { url, .. } => {
        let app2 = app_dl.clone();
        let tab2 = tab_dl.clone();
        let url_str = url.to_string();
        tauri::async_runtime::spawn(async move {
          let state = app2.state::<AppState>();
          let profile = {
            let tabs = state.tabs.read().unwrap();
            tabs.get(&tab2).map(|t| t.profile_id.clone()).unwrap_or_else(|| "default".to_string())
          };
          if let Err(e) = crate::downloads::add_download(&state.db, &state.downloads, &app2, &url_str, &profile) {
            let _ = app2.emit("download-error", e);
          }
        });
        false // cegah download default WebView2
      }
      _ => true,
    });
  }

  let (_x, y, w, h) = content_rect(app);
  let webview = window
    .add_child(builder, LogicalPosition::new(0.0, y), LogicalSize::new(w, h))
    .map_err(|e| format!("gagal membuat webview tab: {e}"))?;
  let _ = webview.set_auto_resize(false);

  // Adblock lapis jaringan (Windows-only, WebView2 WebResourceRequested).
  #[cfg(windows)]
  crate::webview2_block::install_network_block(app, &webview);

  Ok(webview)
}

fn record_nav(app: &AppHandle, tab_id: &str, url: &str) {
  let state = app.state::<AppState>();
  let mut tabs = state.tabs.write().unwrap();
  if let Some(tab) = tabs.get_mut(tab_id) {
    tab.url = url.to_string();
    record_navigation(tab, url);
    // Grup otomatis per host.
    tab.group_id = TabRecord::group_for(url);
    let info = tab.info();
    drop(tabs);
    let _ = app.emit("tab-updated", info);
  }
}

/// Navigasi tab ke URL (dipakai command `navigate` + redirect internal).
pub fn navigate_tab(app: &AppHandle, tab_id: &str, url: &str) -> Result<(), String> {
  let state = app.state::<AppState>();
  {
    let mut tabs = state.tabs.write().unwrap();
    if let Some(tab) = tabs.get_mut(tab_id) {
      tab.url = url.to_string();
      tab.loading = true;
    }
  }
  let label = tab_label(tab_id);
  let Some(wv) = app.get_webview(&label) else {
    // Webview belum dibuat (tab restore lazy) -> buat sekarang.
    let tab = {
      let tabs = state.tabs.read().unwrap();
      tabs.get(tab_id).cloned()
    };
    let Some(mut tab) = tab else {
      return Err("tab tidak ditemukan".to_string());
    };
    tab.url = url.to_string();
    create_tab_webview(app, &tab)?;
    {
      let mut tabs = state.tabs.write().unwrap();
      if let Some(t) = tabs.get_mut(tab_id) {
        t.webview_created = true;
      }
    }
    return Ok(());
  };
  let web_url = util::to_web_url(url);
  let parsed = url::Url::parse(&web_url).map_err(|e| format!("URL tidak valid: {e}"))?;
  wv.navigate(parsed).map_err(|e| e.to_string())?;
  Ok(())
}

fn homepage_url(db: &crate::store::Db) -> String {
  match db.get_setting("homepage").as_str() {
    "search_engine" => {
      let engine = db.get_setting("search_engine");
      util::search_home_url_for(&engine)
    }
    "custom" => {
      let custom = db.get_setting("homepage_custom_url");
      if custom.starts_with("http://") || custom.starts_with("https://") {
        custom
      } else {
        "alder://beranda".to_string()
      }
    }
    _ => "alder://beranda".to_string(),
  }
}

/// Buat tab baru (record + webview bila langsung aktif).
pub fn create_tab(
  app: &AppHandle,
  url: Option<String>,
  profile_id: Option<String>,
  incognito: bool,
  background: bool,
) -> Result<TabInfo, String> {
  let state = app.state::<AppState>();
  let active_profile = state.active_profile.read().map_err(|e| e.to_string())?.clone();
  let profile = profile_id.unwrap_or(active_profile);
  let target_url = url.unwrap_or_else(|| homepage_url(&state.db));
  let id = Uuid::new_v4().to_string();
  let record = TabRecord {
    id: id.clone(),
    title: "Tab Baru".to_string(),
    url: target_url.clone(),
    loading: false,
    incognito,
    profile_id: profile,
    pinned: false,
    group_id: TabRecord::group_for(&target_url),
    active: !background,
    webview_created: false,
    history: vec![target_url.clone()],
    history_index: 0,
    last_active: util::now_ms(),
  };
  {
    let mut tabs = state.tabs.write().unwrap();
    if !background {
      for t in tabs.tabs.iter_mut() {
        t.active = false;
      }
    }
    tabs.tabs.push(record.clone());
  }
  // Tutup panel bila ada (tab baru tampil di depan).
  *state.panel.write().unwrap() = None;
  if !background {
    create_tab_webview(app, &record)?;
    {
      let mut tabs = state.tabs.write().unwrap();
      if let Some(t) = tabs.get_mut(&id) {
        t.webview_created = true;
      }
    }
    // Sembunyikan webview tab lain.
    let tabs = state.tabs.read().unwrap();
    for t in tabs.tabs.iter() {
      if t.id != id {
        if let Some(wv) = app.get_webview(&tab_label(&t.id)) {
          let _ = wv.hide();
        }
      }
    }
    if let Some(wv) = app.get_webview(&tab_label(&id)) {
      let _ = wv.show();
      focus_main(app);
    }
  }
  save_tabs_to_db(app);
  layout(app);
  emit_tabs(app);
  Ok(record.info())
}

pub fn activate_tab(app: &AppHandle, tab_id: &str) -> Result<(), String> {
  let state = app.state::<AppState>();
  let record = {
    let mut tabs = state.tabs.write().unwrap();
    let Some(pos) = tabs.tabs.iter().position(|t| t.id == tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    for t in tabs.tabs.iter_mut() {
      t.active = t.id == tab_id;
    }
    tabs.tabs[pos].last_active = util::now_ms();
    tabs.tabs[pos].clone()
  };
  *state.panel.write().unwrap() = None;
  if !record.webview_created {
    create_tab_webview(app, &record)?;
    let mut tabs = state.tabs.write().unwrap();
    if let Some(t) = tabs.get_mut(tab_id) {
      t.webview_created = true;
    }
  }
  let tabs = state.tabs.read().unwrap();
  for t in tabs.tabs.iter() {
    if let Some(wv) = app.get_webview(&tab_label(&t.id)) {
      if t.id == tab_id {
        let _ = wv.show();
        focus_main(app);
      } else {
        let _ = wv.hide();
      }
    }
  }
  // Sembunyikan panel yang mungkin terbuka.
  for name in ["history", "bookmarks", "downloads", "profiles", "settings"] {
    if let Some(p) = app.get_webview(&panel_label(name)) {
      let _ = p.hide();
    }
  }
  save_tabs_to_db(app);
  layout(app);
  emit_tabs(app);
  Ok(())
}

pub fn close_tab(app: &AppHandle, tab_id: &str) -> Result<Option<TabInfo>, String> {
  let state = app.state::<AppState>();
  let removed = {
    let mut tabs = state.tabs.write().unwrap();
    let Some(pos) = tabs.tabs.iter().position(|t| t.id == tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    tabs.tabs.remove(pos)
  };
  // Simpan ke tab tertutup (bukan incognito, URL tidak kosong).
  if !removed.incognito && !removed.url.is_empty() && removed.url != "about:blank" {
    let _ = state.db.push_closed_tab(&ClosedTabRow {
      url: removed.url.clone(),
      title: removed.title.clone(),
      profile_id: removed.profile_id.clone(),
      group_name: None,
      group_color: None,
      closed_at: util::now_ms(),
    });
  }
  if let Some(wv) = app.get_webview(&tab_label(tab_id)) {
    let _ = wv.close();
  }
  // Profile temporary: bila tak ada tab tersisa -> hapus datanya (meniru Clint).
  if removed.profile_id != crate::store::DEFAULT_PROFILE_ID {
    let still_used = {
      let tabs = state.tabs.read().unwrap();
      tabs.tabs.iter().any(|t| t.profile_id == removed.profile_id)
    };
    if !still_used {
      let is_temp = state
        .db
        .list_profiles()
        .map(|ps| ps.iter().any(|p| p.id == removed.profile_id && p.temporary))
        .unwrap_or(false);
      if is_temp {
        let _ = crate::profiles::delete_profile(app, &removed.profile_id);
      }
    }
  }
  // Pilih tab aktif berikutnya (saudara se-grup dulu, lalu indeks sama/terakhir).
  let next_active: Option<String> = {
    let mut tabs = state.tabs.write().unwrap();
    if tabs.tabs.is_empty() {
      None
    } else {
      // Bila tab yang ditutup adalah tab aktif, aktifkan tetangga.
      let was_active = removed.active;
      if was_active {
        // Cari saudara se-grup.
        let sibling = tabs
          .tabs
          .iter()
          .find(|t| t.group_id == removed.group_id && t.group_id.is_some())
          .map(|t| t.id.clone());
        let chosen = sibling.unwrap_or_else(|| tabs.tabs.last().unwrap().id.clone());
        for t in tabs.tabs.iter_mut() {
          t.active = t.id == chosen;
        }
        Some(chosen)
      } else {
        tabs.active().map(|t| t.id.clone())
      }
    }
  };
  save_tabs_to_db(app);
  match next_active {
    Some(next) => {
      activate_tab(app, &next)?;
      Ok(state.tabs.read().unwrap().get(&next).map(|t| t.info()))
    }
    None => {
      // Tidak ada tab tersisa -> buka tab baru (beranda).
      let info = create_tab(app, None, None, false, false)?;
      Ok(Some(info))
    }
  }
}

pub fn reopen_closed_tab(app: &AppHandle) -> Result<Option<TabInfo>, String> {
  let state = app.state::<AppState>();
  let Some(closed) = state.db.pop_closed_tab()? else {
    return Ok(None);
  };
  let info = create_tab(app, Some(closed.url), Some(closed.profile_id), false, false)?;
  Ok(Some(info))
}

/// Restore sesi dari DB (meniru Clint restoreTabs): hanya tab aktif langsung
/// dibuat webview-nya; sisanya record saja (lazy load saat diaktifkan).
pub fn restore_tabs(app: &AppHandle) -> Result<(), String> {
  let state = app.state::<AppState>();
  let saved = state.db.load_tabs()?;
  if saved.is_empty() {
    return Ok(());
  }
  let active_id = saved.iter().find(|t| t.active).map(|t| t.tab_id.clone());
  {
    let mut tabs = state.tabs.write().unwrap();
    for s in saved {
      tabs.tabs.push(TabRecord {
        id: s.tab_id,
        title: if s.title.is_empty() { "Tab Baru".to_string() } else { s.title },
        url: s.url.clone(),
        loading: false,
        incognito: false,
        profile_id: s.profile_id,
        pinned: s.pinned,
        group_id: s.group_id,
        active: false,
        webview_created: false,
        history: vec![s.url],
        history_index: 0,
        last_active: s.last_active,
      });
    }
    if let Some(active) = active_id {
      for t in tabs.tabs.iter_mut() {
        t.active = t.id == active;
      }
    } else if let Some(first) = tabs.tabs.first_mut() {
      first.active = true;
    }
  }
  if let Some(active) = state.tabs.read().unwrap().active().cloned() {
    create_tab_webview(app, &active)?;
    let mut tabs = state.tabs.write().unwrap();
    if let Some(t) = tabs.get_mut(&active.id) {
      t.webview_created = true;
    }
  }
  layout(app);
  emit_tabs(app);
  Ok(())
}

/// Buka/tutup panel (Riwayat/Bookmark/Unduhan/Profil/Pengaturan).
pub fn open_panel(app: &AppHandle, name: &str) -> Result<(), String> {
  let valid = ["history", "bookmarks", "downloads", "profiles", "settings"];
  if !valid.contains(&name) {
    return Err(format!("panel tidak dikenal: {name}"));
  }
  let state = app.state::<AppState>();
  let label = panel_label(name);
  if app.get_webview(&label).is_none() {
    let window = app.get_window("main").ok_or("window utama belum ada")?;
    let (_x, y, w, h) = content_rect(app);
    let builder = WebviewBuilder::new(label.clone(), WebviewUrl::App("index.html".into()));
    let webview = window
      .add_child(builder, LogicalPosition::new(0.0, y), LogicalSize::new(w, h))
      .map_err(|e| format!("gagal membuat panel: {e}"))?;
    let _ = webview.set_auto_resize(false);
  }
  *state.panel.write().unwrap() = Some(name.to_string());
  // Sembunyikan semua tab, tampilkan panel.
  let tabs = state.tabs.read().unwrap();
  for t in tabs.tabs.iter() {
    if let Some(wv) = app.get_webview(&tab_label(&t.id)) {
      let _ = wv.hide();
    }
  }
  if let Some(p) = app.get_webview(&label) {
    let _ = p.show();
    focus_main(app);
  }
  layout(app);
  Ok(())
}

pub fn close_panel(app: &AppHandle) -> Result<(), String> {
  let state = app.state::<AppState>();
  if let Some(name) = state.panel.write().unwrap().take() {
    if let Some(p) = app.get_webview(&panel_label(&name)) {
      let _ = p.hide();
    }
  }
  if let Some(active) = state.tabs.read().unwrap().active().cloned() {
    if let Some(wv) = app.get_webview(&tab_label(&active.id)) {
      let _ = wv.show();
      focus_main(app);
    }
  }
  layout(app);
  Ok(())
}
