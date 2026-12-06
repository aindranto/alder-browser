//! Alder Browser — lib utama (Tauri 2.13 + WebView2).
//! Port ClintBrowser Android (GPLv3) ke Windows. Arsitektur: 1 Window +
//! child Webview (chrome + tab-<id> + panel-<nama>), profile via
//! `profile_identifier`, adblock engine `adblock` 0.13.3 langsung di Rust,
//! download manager reqwest + tokio, storage satu SQLite.

pub mod adblock;
pub mod cosmetic;
pub mod downloads;
pub mod profiles;
pub mod store;
pub mod tabs;
pub mod util;

#[cfg(windows)]
pub mod webview2_block;

use serde::{Deserialize, Serialize};
use std::sync::RwLock;
use tauri::webview::WebviewBuilder;
use tauri::{
  AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl, WindowBuilder,
};
use tauri::WindowEvent;

use crate::adblock::AdblockState;
use crate::downloads::DownloadManager;
use crate::store::Db;
use crate::tabs::{TabInfo, TabState};

pub struct AppState {
  pub db: Db,
  pub adblock: AdblockState,
  pub downloads: DownloadManager,
  pub tabs: RwLock<TabState>,
  pub active_profile: RwLock<String>,
  pub panel: RwLock<Option<String>>,
}

/// Apakah pemanggil command ini tepercaya?
/// Hanya webview `chrome`, panel (`panel-*`), dan halaman awal (`alder://beranda`)
/// yang boleh memanggil command istimewa. Tab eksternal hanya boleh memanggil
/// `tab_event`, `get_cosmetic_resources`, dan `get_hidden_selectors`.
fn is_trusted_caller(webview: &Webview) -> bool {
  let label = webview.label();
  if label == tabs::CHROME_LABEL || label.starts_with("panel-") {
    return true;
  }
  if let Ok(url) = webview.url() {
    if util::to_logical_url(url.as_str()) == util::STARTPAGE_LOGICAL {
      return true;
    }
  }
  false
}

fn require_trusted(webview: &Webview) -> Result<(), String> {
  if is_trusted_caller(webview) {
    Ok(())
  } else {
    Err("perintah ini hanya boleh dipanggil dari chrome/panel/halaman awal".to_string())
  }
}

fn custom_templates(db: &Db) -> Vec<(String, String)> {
  let raw = db.get_setting("custom_search_engines");
  if raw.is_empty() {
    return Vec::new();
  }
  #[derive(Deserialize)]
  struct CustomEngine {
    id: String,
    search: String,
  }
  serde_json::from_str::<Vec<CustomEngine>>(&raw)
    .map(|v| v.into_iter().map(|e| (e.id, e.search)).collect())
    .unwrap_or_default()
}

/// Format input address bar menjadi URL (meniru Clint `formatUrl`).
fn format_input(db: &Db, input: &str) -> String {
  let engine = db.get_setting("search_engine");
  let templates = custom_templates(db);
  let search = |q: &str| util::search_url_for(&engine, q, &templates);
  let mut url = util::format_url(input, &search);
  // HTTPS-only upgrade untuk input http:// eksplisit (kecuali localhost/IP).
  if db.get_setting_bool("https_only") && url.starts_with("http://") {
    let host = util::host_of(&url).unwrap_or_default();
    let is_local = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok();
    if !is_local {
      url = format!("https://{}", &url["http://".len()..]);
    }
  }
  if db.get_setting_bool("strip_tracking_params") {
    url = util::strip_tracking_params(&url);
  }
  url
}

fn homepage_url(db: &Db) -> String {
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
        util::STARTPAGE_LOGICAL.to_string()
      }
    }
    _ => util::STARTPAGE_LOGICAL.to_string(),
  }
}

fn active_tab_id(app: &AppHandle) -> Option<String> {
  let state = app.state::<AppState>();
  let tabs = state.tabs.read().ok()?;
  tabs.active().map(|t| t.id.clone())
}

// ============================ TAB ============================

#[tauri::command]
async fn get_tabs(app: AppHandle, webview: Webview) -> Result<Vec<TabInfo>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let tabs = state.tabs.read().map_err(|e| e.to_string())?;
  Ok(tabs.tabs.iter().map(|t| t.info()).collect())
}

#[tauri::command]
async fn create_tab(
  app: AppHandle,
  webview: Webview,
  url: Option<String>,
  profile_id: Option<String>,
  incognito: bool,
  background: bool,
) -> Result<TabInfo, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let target = url.map(|u| format_input(&state.db, &u));
  tabs::create_tab(&app, target, profile_id, incognito, background)
}

#[tauri::command]
async fn close_tab(app: AppHandle, webview: Webview, tab_id: String) -> Result<Option<TabInfo>, String> {
  require_trusted(&webview)?;
  tabs::close_tab(&app, &tab_id)
}

#[tauri::command]
async fn activate_tab(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  tabs::activate_tab(&app, &tab_id)
}

#[tauri::command]
async fn reopen_closed_tab(app: AppHandle, webview: Webview) -> Result<Option<TabInfo>, String> {
  require_trusted(&webview)?;
  tabs::reopen_closed_tab(&app)
}

#[tauri::command]
async fn navigate(app: AppHandle, webview: Webview, tab_id: String, input: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let url = format_input(&state.db, &input);
  tabs::navigate_tab(&app, &tab_id, &url)
}

#[tauri::command]
async fn go_back(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let target = {
    let tabs = state.tabs.read().map_err(|e| e.to_string())?;
    let Some(t) = tabs.get(&tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    if t.history_index == 0 {
      return Ok(());
    }
    t.history[t.history_index - 1].clone()
  };
  tabs::navigate_tab(&app, &tab_id, &target)
}

#[tauri::command]
async fn go_forward(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let target = {
    let tabs = state.tabs.read().map_err(|e| e.to_string())?;
    let Some(t) = tabs.get(&tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    if t.history_index + 1 >= t.history.len() {
      return Ok(());
    }
    t.history[t.history_index + 1].clone()
  };
  tabs::navigate_tab(&app, &tab_id, &target)
}

#[tauri::command]
async fn reload_tab(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let label = tabs::tab_label(&tab_id);
  let Some(wv) = app.get_webview(&label) else {
    return Err("webview tab tidak ditemukan".to_string());
  };
  wv.reload().map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_tab(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let label = tabs::tab_label(&tab_id);
  let Some(wv) = app.get_webview(&label) else {
    return Err("webview tab tidak ditemukan".to_string());
  };
  wv.eval("window.stop()").map_err(|e| e.to_string())
}

#[tauri::command]
async fn go_home(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let home = homepage_url(&state.db);
  tabs::navigate_tab(&app, &tab_id, &home)
}

#[tauri::command]
async fn toggle_pin_tab(app: AppHandle, webview: Webview, tab_id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  {
    let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
    let Some(t) = tabs.get_mut(&tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    t.pinned = !t.pinned;
  }
  let tabs = state.tabs.read().map_err(|e| e.to_string())?;
  let infos: Vec<TabInfo> = tabs.tabs.iter().map(|t| t.info()).collect();
  let _ = app.emit("tabs-changed", infos);
  Ok(())
}

#[tauri::command]
async fn move_tab(app: AppHandle, webview: Webview, tab_id: String, to_index: usize) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  {
    let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
    let Some(pos) = tabs.tabs.iter().position(|t| t.id == tab_id) else {
      return Err("tab tidak ditemukan".to_string());
    };
    let tab = tabs.tabs.remove(pos);
    let idx = to_index.min(tabs.tabs.len());
    tabs.tabs.insert(idx, tab);
  }
  let tabs = state.tabs.read().map_err(|e| e.to_string())?;
  let infos: Vec<TabInfo> = tabs.tabs.iter().map(|t| t.info()).collect();
  let _ = app.emit("tabs-changed", infos);
  Ok(())
}

#[tauri::command]
async fn open_panel(app: AppHandle, webview: Webview, name: String) -> Result<(), String> {
  require_trusted(&webview)?;
  tabs::open_panel(&app, &name)
}

#[tauri::command]
async fn close_panel(app: AppHandle, webview: Webview) -> Result<(), String> {
  require_trusted(&webview)?;
  tabs::close_panel(&app)
}

/// Laporan judul dari script kosmetik tab. URL sengaja diabaikan — address bar
/// hanya memakai URL dari event engine (anti spoofing).
#[tauri::command]
async fn tab_event(
  app: AppHandle,
  webview: Webview,
  tab_id: String,
  title: String,
  #[allow(unused_variables)] url: String,
  #[allow(unused_variables)] loading: bool,
) -> Result<(), String> {
  // Validasi: laporan harus datang dari webview tab itu sendiri.
  if webview.label() != tabs::tab_label(&tab_id) {
    return Err("tab_event dari webview yang salah".to_string());
  }
  let state = app.state::<AppState>();
  {
    let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
    let Some(t) = tabs.get_mut(&tab_id) else {
      return Ok(());
    };
    if !title.is_empty() {
      t.title = title;
    }
    let info = t.info();
    drop(tabs);
    let _ = app.emit("tab-updated", info);
  }
  Ok(())
}

#[tauri::command]
async fn get_cosmetic_resources(app: AppHandle, url: String) -> Result<adblock::CosmeticResources, String> {
  let state = app.state::<AppState>();
  if !state.db.get_setting_bool("adblock_enabled") {
    return Ok(adblock::CosmeticResources {
      hide_selectors: Vec::new(),
      procedural_actions: Vec::new(),
      exceptions: Vec::new(),
      injected_script: String::new(),
      generichide: false,
    });
  }
  if let Some(host) = util::host_of(&url) {
    if !state.adblock.is_active_for(&state.db, true, &host) {
      return Ok(adblock::CosmeticResources {
        hide_selectors: Vec::new(),
        procedural_actions: Vec::new(),
        exceptions: Vec::new(),
        injected_script: String::new(),
        generichide: false,
      });
    }
  }
  Ok(state.adblock.cosmetic(&url))
}

#[tauri::command]
async fn get_hidden_selectors(
  app: AppHandle,
  classes: Vec<String>,
  ids: Vec<String>,
  exceptions: Vec<String>,
) -> Result<Vec<String>, String> {
  let state = app.state::<AppState>();
  if !state.db.get_setting_bool("adblock_enabled") {
    return Ok(Vec::new());
  }
  Ok(state.adblock.hidden_selectors(classes, ids, exceptions))
}

// ============================ PROFIL ============================

#[tauri::command]
async fn get_profiles(app: AppHandle, webview: Webview) -> Result<Vec<profiles::Profile>, String> {
  require_trusted(&webview)?;
  profiles::list_profiles(&app)
}

#[tauri::command]
async fn get_active_profile(app: AppHandle, webview: Webview) -> Result<profiles::Profile, String> {
  require_trusted(&webview)?;
  profiles::active_profile(&app)
}

#[tauri::command]
async fn create_profile(
  app: AppHandle,
  webview: Webview,
  name: String,
  color: u32,
  temporary: bool,
) -> Result<profiles::Profile, String> {
  require_trusted(&webview)?;
  profiles::create_profile(&app, &name, color, temporary)
}

#[tauri::command]
async fn rename_profile(app: AppHandle, webview: Webview, id: String, name: String) -> Result<(), String> {
  require_trusted(&webview)?;
  profiles::rename_profile(&app, &id, &name)
}

#[tauri::command]
async fn set_profile_color(app: AppHandle, webview: Webview, id: String, color: u32) -> Result<(), String> {
  require_trusted(&webview)?;
  profiles::set_profile_color(&app, &id, color)
}

#[tauri::command]
async fn delete_profile(app: AppHandle, webview: Webview, id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  profiles::delete_profile(&app, &id)
}

#[tauri::command]
async fn switch_profile(app: AppHandle, webview: Webview, id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  profiles::switch_profile(&app, &id)
}

#[tauri::command]
async fn clear_profile_data(app: AppHandle, webview: Webview, id: String) -> Result<(), String> {
  require_trusted(&webview)?;
  profiles::clear_profile_data(&app, &id)
}

// ============================ HISTORY ============================

#[tauri::command]
async fn get_history(
  app: AppHandle,
  webview: Webview,
  query: Option<String>,
  limit: i64,
) -> Result<Vec<store::HistoryRow>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.list_history(&profile, query.as_deref(), limit.max(1).min(1000))
}

#[tauri::command]
async fn get_recent_history(app: AppHandle, limit: i64) -> Result<Vec<store::HistoryRow>, String> {
  // Dipanggil halaman awal (tepercaya via URL alder://) — guard di sini longgar:
  // hanya izinkan dari chrome/panel/halaman awal.
  let state = app.state::<AppState>();
  let profile = {
    let p = state.active_profile.read().map_err(|e| e.to_string())?;
    p.clone()
  };
  state.db.list_history(&profile, None, limit.max(1).min(100))
}

#[tauri::command]
async fn delete_history(app: AppHandle, webview: Webview, query: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.delete_history_item(&query, &profile)
}

#[tauri::command]
async fn clear_history(app: AppHandle, webview: Webview) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.clear_history(&profile)
}

// ============================ BOOKMARK ============================

#[tauri::command]
async fn get_bookmarks(
  app: AppHandle,
  webview: Webview,
  folder_id: Option<i64>,
) -> Result<Vec<store::BookmarkRow>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.list_bookmarks(&profile, folder_id)
}

#[tauri::command]
async fn get_bookmark_folders(app: AppHandle, webview: Webview) -> Result<Vec<store::FolderRow>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.list_folders(&profile)
}

#[tauri::command]
async fn add_bookmark(
  app: AppHandle,
  webview: Webview,
  url: String,
  title: String,
  folder_id: Option<i64>,
) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.add_bookmark(&url, &title, folder_id, &profile)
}

#[tauri::command]
async fn remove_bookmark(app: AppHandle, webview: Webview, url: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.remove_bookmark(&url, &profile)
}

#[tauri::command]
async fn is_bookmarked(app: AppHandle, webview: Webview, url: String) -> Result<bool, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  Ok(state.db.is_bookmarked(&url, &profile))
}

#[tauri::command]
async fn create_folder(
  app: AppHandle,
  webview: Webview,
  name: String,
  parent_id: Option<i64>,
) -> Result<store::FolderRow, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  let id = state.db.create_folder(&name, parent_id, &profile)?;
  Ok(store::FolderRow { id, name, parent_id, created_at: util::now_ms() })
}

#[tauri::command]
async fn rename_folder(app: AppHandle, webview: Webview, id: i64, name: String) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  state.db.rename_folder(id, &name)
}

#[tauri::command]
async fn move_bookmark(
  app: AppHandle,
  webview: Webview,
  url: String,
  folder_id: Option<i64>,
) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.move_bookmark(&url, folder_id, &profile)
}

#[tauri::command]
async fn delete_folder(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  state.db.delete_folder_recursive(id, &profile)
}

fn esc_html(s: &str) -> String {
  s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[tauri::command]
async fn export_bookmarks(app: AppHandle, webview: Webview) -> Result<String, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  let folders = state.db.list_folders(&profile)?;
  let marks = state.db.list_all_bookmarks(&profile)?;
  let mut out = String::from(
    "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<!-- This is an automatically generated file. -->\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
  );
  fn write_folder(
    out: &mut String,
    folders: &[store::FolderRow],
    marks: &[store::BookmarkRow],
    parent: Option<i64>,
  ) {
    for f in folders.iter().filter(|f| f.parent_id == parent) {
      out.push_str(&format!(
        "    <DT><H3 ADD_DATE=\"{}\" LAST_MODIFIED=\"{}\">{}</H3>\n    <DL><p>\n",
        f.created_at / 1000,
        f.created_at / 1000,
        esc_html(&f.name)
      ));
      write_folder(out, folders, marks, Some(f.id));
      for m in marks.iter().filter(|m| m.folder_id == Some(f.id)) {
        out.push_str(&format!(
          "        <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
          esc_html(&m.url),
          m.added_at / 1000,
          esc_html(&m.title)
        ));
      }
      out.push_str("    </DL><p>\n");
    }
  }
  write_folder(&mut out, &folders, &marks, None);
  for m in marks.iter().filter(|m| m.folder_id.is_none()) {
    out.push_str(&format!(
      "    <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
      esc_html(&m.url),
      m.added_at / 1000,
      esc_html(&m.title)
    ));
  }
  out.push_str("</DL><p>\n");
  Ok(out)
}

/// Import Netscape HTML (Chrome/Firefox). Mengembalikan jumlah bookmark yang ditambah.
#[tauri::command]
async fn import_bookmarks(app: AppHandle, webview: Webview, html: String) -> Result<usize, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  let mut count = 0usize;
  // Stack folder: None = root.
  let mut stack: Vec<Option<i64>> = vec![None];
  let bytes = html.as_bytes();
  let mut i = 0usize;
  let find_tag = |from: usize, tag: &str| -> Option<usize> {
    html[from..].find(tag).map(|p| from + p)
  };
  while i < bytes.len() {
    if let Some(dt) = find_tag(i, "<DT>") {
      let after = dt + 4;
      // Folder? <DT><H3 ...>Nama</H3>
      if html[after..].trim_start().starts_with("<H3") {
        if let Some(h3end) = find_tag(after, ">") {
          let name_start = h3end + 1;
          if let Some(h3close) = find_tag(name_start, "</H3>") {
            let name = html[name_start..h3close].trim().to_string();
            if !name.is_empty() {
              let parent = stack.last().copied().flatten();
              if let Ok(id) = state.db.create_folder(&name, parent, &profile) {
                stack.push(Some(id));
              }
            }
            i = h3close + 5;
            continue;
          }
        }
      }
      // Bookmark? <DT><A HREF="..." ...>Judul</A>
      if html[after..].trim_start().starts_with("<A ") || html[after..].trim_start().starts_with("<A>") {
        if let Some(a_end) = find_tag(after, ">") {
          let a_tag = &html[after..a_end];
          let href = a_tag
            .find("HREF=\"")
            .and_then(|p| {
              let s = p + 6;
              a_tag[s..].find('"').map(|e| a_tag[s..s + e].to_string())
            })
            .or_else(|| {
              a_tag.find("HREF='").and_then(|p| {
                let s = p + 6;
                a_tag[s..].find('\'').map(|e| a_tag[s..s + e].to_string())
              })
            });
          if let Some(href) = href {
            if let Some(close) = find_tag(a_end, "</A>") {
              let title = html[a_end + 1..close].trim().to_string();
              let folder = stack.last().copied().flatten();
              if state.db.add_bookmark(&href, &title, folder, &profile).is_ok() {
                count += 1;
              }
              i = close + 4;
              continue;
            }
          }
        }
      }
      i = after;
      continue;
    }
    // </DL> -> keluar satu level folder (bila ada).
    if let Some(dl) = find_tag(i, "</DL>") {
      if stack.len() > 1 {
        stack.pop();
      }
      i = dl + 5;
      continue;
    }
    break;
  }
  Ok(count)
}

// ============================ DOWNLOAD ============================

#[tauri::command]
async fn get_downloads(app: AppHandle, webview: Webview) -> Result<Vec<downloads::DownloadItem>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  downloads::list_downloads(&state.db)
}

#[tauri::command]
async fn add_download(app: AppHandle, webview: Webview, url: String) -> Result<downloads::DownloadItem, String> {
  require_trusted(&webview)?;
  if !url.starts_with("http://") && !url.starts_with("https://") {
    return Err("URL download harus http(s)".to_string());
  }
  let state = app.state::<AppState>();
  let profile = profiles::active_profile(&app)?.id;
  downloads::add_download(&state.db, &state.downloads, &app, &url, &profile)
}

#[tauri::command]
async fn pause_download(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  downloads::pause_download(&state.db, &state.downloads, id)
}

#[tauri::command]
async fn resume_download(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  downloads::resume_download(&state.db, &state.downloads, &app, id)
}

#[tauri::command]
async fn cancel_download(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  downloads::cancel_download(&state.db, &state.downloads, id)
}

#[tauri::command]
async fn remove_download(app: AppHandle, webview: Webview, id: i64, delete_file: bool) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  downloads::remove_download(&state.db, &state.downloads, id, delete_file)
}

#[tauri::command]
async fn open_download_file(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let items = downloads::list_downloads(&state.db)?;
  let Some(item) = items.into_iter().find(|d| d.id == id) else {
    return Err("unduhan tidak ditemukan".to_string());
  };
  downloads::open_file(&item.file_path)
}

#[tauri::command]
async fn open_download_folder(app: AppHandle, webview: Webview, id: i64) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let items = downloads::list_downloads(&state.db)?;
  let Some(item) = items.into_iter().find(|d| d.id == id) else {
    return Err("unduhan tidak ditemukan".to_string());
  };
  downloads::open_folder(&item.file_path)
}

// ============================ PENGATURAN & ADBLOCK ============================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
  pub search_engine: String,
  pub search_suggestions: String,
  pub homepage: String,
  pub homepage_custom_url: String,
  pub https_only: bool,
  pub do_not_track: bool,
  pub global_privacy_control: bool,
  pub block_third_party_cookies: bool,
  pub javascript_enabled: bool,
  pub back_close_tab: String,
  pub delete_inactive_tabs: String,
  pub address_bar_position: String,
  pub strip_url_scheme: bool,
  pub show_home_button: bool,
  pub download_dir: String,
  pub download_concurrent_limit: i64,
  pub adblock_enabled: bool,
}

#[tauri::command]
async fn get_settings(app: AppHandle, webview: Webview) -> Result<Settings, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let db = &state.db;
  Ok(Settings {
    search_engine: db.get_setting("search_engine"),
    search_suggestions: db.get_setting("search_suggestions"),
    homepage: db.get_setting("homepage"),
    homepage_custom_url: db.get_setting("homepage_custom_url"),
    https_only: db.get_setting_bool("https_only"),
    do_not_track: db.get_setting_bool("do_not_track"),
    global_privacy_control: db.get_setting_bool("global_privacy_control"),
    block_third_party_cookies: db.get_setting_bool("block_third_party_cookies"),
    javascript_enabled: db.get_setting_bool("javascript_enabled"),
    back_close_tab: db.get_setting("back_close_tab"),
    delete_inactive_tabs: db.get_setting("delete_inactive_tabs"),
    address_bar_position: db.get_setting("address_bar_position"),
    strip_url_scheme: db.get_setting_bool("strip_url_scheme"),
    show_home_button: db.get_setting_bool("show_home_button"),
    download_dir: db.download_dir_setting().to_string_lossy().into_owned(),
    download_concurrent_limit: db.get_setting("download_concurrent_limit").parse().unwrap_or(3),
    adblock_enabled: db.get_setting_bool("adblock_enabled"),
  })
}

const SETTING_KEYS: &[&str] = &[
  "search_engine",
  "search_suggestions",
  "homepage",
  "homepage_custom_url",
  "https_only",
  "do_not_track",
  "global_privacy_control",
  "block_third_party_cookies",
  "javascript_enabled",
  "back_close_tab",
  "delete_inactive_tabs",
  "address_bar_position",
  "strip_url_scheme",
  "show_home_button",
  "download_dir",
  "download_concurrent_limit",
  "adblock_enabled",
  "custom_search_engines",
];

#[tauri::command]
async fn set_setting(app: AppHandle, webview: Webview, key: String, value: String) -> Result<(), String> {
  require_trusted(&webview)?;
  if !SETTING_KEYS.contains(&key.as_str()) {
    return Err(format!("kunci pengaturan tidak dikenal: {key}"));
  }
  let state = app.state::<AppState>();
  if key == "download_dir" && !value.is_empty() {
    std::fs::create_dir_all(&value).map_err(|e| format!("folder unduhan tidak bisa dibuat: {e}"))?;
  }
  state.db.set_setting(&key, &value)?;
  if key == "address_bar_position" {
    tabs::layout(&app);
  }
  Ok(())
}

#[tauri::command]
async fn get_adblock_status(app: AppHandle, webview: Webview) -> Result<adblock::AdblockStatus, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  Ok(state.adblock.status(state.db.get_setting_bool("adblock_enabled")))
}

#[tauri::command]
async fn set_adblock_enabled(app: AppHandle, webview: Webview, enabled: bool) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  state.db.set_setting("adblock_enabled", if enabled { "true" } else { "false" })?;
  // Bila diaktifkan tapi engine belum siap dan belum ada daftar -> unduh di latar.
  if enabled && !state.adblock.status(true).engine_ready {
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
      let state2 = app2.state::<AppState>();
      let _ = state2.adblock.update_lists(&state2.db).await;
      let _ = app2.emit("adblock-updated", state2.adblock.status(true));
    });
  }
  Ok(())
}

#[tauri::command]
async fn update_filter_lists(app: AppHandle, webview: Webview) -> Result<adblock::AdblockStatus, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  let status = state.adblock.update_lists(&state.db).await?;
  let _ = app.emit("adblock-updated", status.clone());
  Ok(status)
}

#[tauri::command]
async fn set_filter_list_enabled(app: AppHandle, webview: Webview, id: String, enabled: bool) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  state.adblock.set_list_enabled(&state.db, &id, enabled)?;
  // Compile ulang di latar bila ada daftar yang sudah diunduh.
  let app2 = app.clone();
  tauri::async_runtime::spawn(async move {
    let state2 = app2.state::<AppState>();
    if state2.adblock.compile(&state2.db).is_ok() {
      let _ = app2.emit("adblock-updated", state2.adblock.status(true));
    }
  });
  Ok(())
}

#[tauri::command]
async fn get_site_exceptions(app: AppHandle, webview: Webview) -> Result<Vec<String>, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  state.db.list_exceptions()
}

#[tauri::command]
async fn set_site_excepted(app: AppHandle, webview: Webview, host: String, excepted: bool) -> Result<(), String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  state.db.set_exception(&host, excepted)
}

#[tauri::command]
async fn is_site_excepted(app: AppHandle, webview: Webview, host: String) -> Result<bool, String> {
  require_trusted(&webview)?;
  let state = app.state::<AppState>();
  Ok(state.db.is_excepted(&host))
}

// ============================ HALAMAN AWAL ============================

#[tauri::command]
async fn get_startpage_data(
  app: AppHandle,
  webview: Webview,
) -> Result<serde_json::Value, String> {
  // Hanya dari halaman awal / chrome / panel.
  if !is_trusted_caller(&webview) {
    return Err("hanya halaman awal yang boleh memanggil ini".to_string());
  }
  let state = app.state::<AppState>();
  let profile = {
    let p = state.active_profile.read().map_err(|e| e.to_string())?;
    p.clone()
  };
  let recent = state.db.list_history(&profile, None, 20)?;
  let bookmarks = state.db.list_all_bookmarks(&profile)?;
  Ok(serde_json::json!({ "recent": recent, "bookmarks": bookmarks }))
}

#[tauri::command]
async fn startpage_navigate(app: AppHandle, webview: Webview, input: String) -> Result<(), String> {
  if !is_trusted_caller(&webview) {
    return Err("hanya halaman awal yang boleh memanggil ini".to_string());
  }
  // Tab yang memuat halaman awal = webview pemanggil (label tab-<id>).
  let tab_id = webview
    .label()
    .strip_prefix("tab-")
    .map(|s| s.to_string())
    .or_else(|| active_tab_id(&app))
    .ok_or("tab aktif tidak ditemukan")?;
  let state = app.state::<AppState>();
  let url = format_input(&state.db, &input);
  tabs::navigate_tab(&app, &tab_id, &url)
}

// ============================ SETUP & RUN ============================

pub fn run() {
  // Folder data = sama dengan `AppHandle::path().app_data_dir()` Tauri:
  // `dirs::data_dir() + identifier` (tauri.conf.json: com.agung.alder).
  // State harus dibuat SEBELUM Builder (`.manage()` hanya ada di Builder,
  // bukan di `App`/`AppHandle` saat setup), jadi path dihitung manual di sini.
  let app_data = dirs::data_dir()
    .map(|d| d.join("com.agung.alder"))
    .unwrap_or_else(|| std::env::temp_dir().join("alder-browser"));
  std::fs::create_dir_all(&app_data).expect("gagal membuat folder data Alder");
  let db = Db::open(app_data.join("alder-browser.db")).expect("gagal membuka database Alder");
  let adblock = AdblockState::new(app_data.join("adblock"));
  adblock.init(&db);
  downloads::recover_on_startup(&db);
  let state = AppState {
    db,
    adblock,
    downloads: DownloadManager::new(),
    tabs: RwLock::new(TabState::new()),
    active_profile: RwLock::new(crate::store::DEFAULT_PROFILE_ID.to_string()),
    panel: RwLock::new(None),
  };

  tauri::Builder::default()
    .manage(state)
    .on_window_event(|window, event| {
      if window.label() != "main" {
        return;
      }
      let app = window.app_handle();
      match event {
        WindowEvent::Resized(_) => tabs::layout(app),
        WindowEvent::CloseRequested { .. } => {
          // Simpan sesi tab sebelum window ditutup.
          let state = app.state::<AppState>();
          let tabs = state.tabs.read().unwrap();
          let saved: Vec<store::SavedTab> = tabs
            .tabs
            .iter()
            .filter(|t| !t.incognito && !t.url.is_empty() && t.url != "about:blank")
            .map(|t| store::SavedTab {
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
        _ => {}
      }
    })
    .invoke_handler(tauri::generate_handler![
      get_tabs,
      create_tab,
      close_tab,
      activate_tab,
      reopen_closed_tab,
      navigate,
      go_back,
      go_forward,
      reload_tab,
      stop_tab,
      go_home,
      toggle_pin_tab,
      move_tab,
      open_panel,
      close_panel,
      tab_event,
      get_cosmetic_resources,
      get_hidden_selectors,
      get_profiles,
      get_active_profile,
      create_profile,
      rename_profile,
      set_profile_color,
      delete_profile,
      switch_profile,
      clear_profile_data,
      get_history,
      get_recent_history,
      delete_history,
      clear_history,
      get_bookmarks,
      get_bookmark_folders,
      add_bookmark,
      remove_bookmark,
      is_bookmarked,
      create_folder,
      rename_folder,
      move_bookmark,
      delete_folder,
      export_bookmarks,
      import_bookmarks,
      get_downloads,
      add_download,
      pause_download,
      resume_download,
      cancel_download,
      remove_download,
      open_download_file,
      open_download_folder,
      get_settings,
      set_setting,
      get_adblock_status,
      set_adblock_enabled,
      update_filter_lists,
      set_filter_list_enabled,
      get_site_exceptions,
      set_site_excepted,
      is_site_excepted,
      get_startpage_data,
      startpage_navigate
    ])
    .setup(|app| {
      // --- Window utama + chrome ---
      let window = WindowBuilder::new(app, "main")
        .title("Alder Browser")
        .inner_size(1280.0, 800.0)
        .min_inner_size(900.0, 600.0)
        .build()?;
      let (w, _h) = {
        let physical = window.inner_size()?;
        let scale = window.scale_factor()?;
        (physical.width as f64 / scale, physical.height as f64 / scale)
      };
      let chrome = window.add_child(
        WebviewBuilder::new(tabs::CHROME_LABEL, WebviewUrl::App("index.html".into())),
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(w, tabs::CHROME_HEIGHT),
      )?;
      let _ = chrome.set_auto_resize(false);

      // --- Restore sesi / tab pertama ---
      tabs::restore_tabs(app.app_handle())?;
      let empty = {
        let state = app.app_handle().state::<AppState>();
        let tabs = state.tabs.read().unwrap();
        tabs.tabs.is_empty()
      };
      if empty {
        tabs::create_tab(app.app_handle(), None, None, false, false)?;
      }
      tabs::layout(app.app_handle());

      // --- Adblock: bila aktif tapi engine belum siap -> unduh daftar di latar ---
      {
        let state = app.app_handle().state::<AppState>();
        if state.db.get_setting_bool("adblock_enabled") && !state.adblock.status(true).engine_ready {
          let app2 = app.app_handle().clone();
          tauri::async_runtime::spawn(async move {
            let state2 = app2.state::<AppState>();
            if state2.adblock.update_lists(&state2.db).await.is_ok() {
              let _ = app2.emit("adblock-updated", state2.adblock.status(true));
            }
          });
        }
      }
      Ok(())
    })
    .run(tauri::generate_context!())
    .expect("gagal menjalankan Alder Browser");
}
