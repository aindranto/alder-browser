//! Profile Alder Browser — meniru Clint (`BrowserProfile`, `ProfileRepository`,
//! `WebProfiles`, `ProfileWiper`): ID `p` + 12 hex, palet 8 warna, tanpa batas
//! jumlah, tanpa password. Pemisahan cookie/data memakai Tauri 2.13
//! `profile_identifier` (WebView2 named profile), bukan CookieManager manual.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::store::{ProfileRow, DEFAULT_PROFILE_ID};
#[cfg(windows)]
use crate::util;
use crate::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
  pub id: String,
  pub name: String,
  pub color: u32,
  pub temporary: bool,
}

impl From<ProfileRow> for Profile {
  fn from(r: ProfileRow) -> Self {
    Profile { id: r.id, name: r.name, color: r.color, temporary: r.temporary }
  }
}

fn new_profile_id() -> String {
  format!("p{}", Uuid::new_v4().to_string().replace('-', "").chars().take(12).collect::<String>())
}

pub fn list_profiles(app: &AppHandle) -> Result<Vec<Profile>, String> {
  let state = app.state::<AppState>();
  Ok(state.db.list_profiles()?.into_iter().map(Profile::from).collect())
}

pub fn active_profile(app: &AppHandle) -> Result<Profile, String> {
  let state = app.state::<AppState>();
  let id = state.active_profile.read().map_err(|e| e.to_string())?.clone();
  let profiles = state.db.list_profiles()?;
  profiles
    .into_iter()
    .find(|p| p.id == id)
    .map(Profile::from)
    .ok_or_else(|| "profil aktif tidak ditemukan".to_string())
}

pub fn create_profile(app: &AppHandle, name: &str, color: u32, temporary: bool) -> Result<Profile, String> {
  let state = app.state::<AppState>();
  let name = name.trim();
  if name.is_empty() {
    return Err("nama profil tidak boleh kosong".to_string());
  }
  let existing = state.db.list_profiles()?;
  // Warna baru default = palet[profiles.size % palet.size] (meniru Clint)
  // bila pemanggil memberi 0; bila tidak, pakai warna yang diminta.
  let color = if color == 0 {
    crate::store::PROFILE_PALETTE[existing.len() % crate::store::PROFILE_PALETTE.len()]
  } else {
    color
  };
  let row = ProfileRow { id: new_profile_id(), name: name.to_string(), color, temporary };
  state.db.insert_profile(&row)?;
  Ok(Profile::from(row))
}

pub fn rename_profile(app: &AppHandle, id: &str, name: &str) -> Result<(), String> {
  let state = app.state::<AppState>();
  let name = name.trim();
  if name.is_empty() {
    return Err("nama profil tidak boleh kosong".to_string());
  }
  let mut profiles = state.db.list_profiles()?;
  let Some(p) = profiles.iter_mut().find(|p| p.id == id) else {
    return Err("profil tidak ditemukan".to_string());
  };
  p.name = name.to_string();
  state.db.update_profile(p)?;
  Ok(())
}

pub fn set_profile_color(app: &AppHandle, id: &str, color: u32) -> Result<(), String> {
  let state = app.state::<AppState>();
  let mut profiles = state.db.list_profiles()?;
  let Some(p) = profiles.iter_mut().find(|p| p.id == id) else {
    return Err("profil tidak ditemukan".to_string());
  };
  p.color = color;
  state.db.update_profile(p)?;
  Ok(())
}

/// Hapus profile: tutup tab-tabnya, hapus data WebView2 profile
/// (`AppHandle::remove_profile` — bisa gagal sesaat setelah window terakhir
/// profil ditutup; di-retry sekali setelah jeda), lalu hapus baris DB
/// (history/bookmark/izin profile itu; download dialihkan ke default — meniru Clint).
pub fn delete_profile(app: &AppHandle, id: &str) -> Result<(), String> {
  if id == DEFAULT_PROFILE_ID {
    return Err("profil Default tidak bisa dihapus".to_string());
  }
  let state = app.state::<AppState>();
  // Tutup tab-tab profile ini dulu (tanpa menyimpan ke tab tertutup).
  let tab_ids: Vec<String> = {
    let tabs = state.tabs.read().unwrap();
    tabs.tabs.iter().filter(|t| t.profile_id == id).map(|t| t.id.clone()).collect()
  };
  for tid in tab_ids {
    let _ = crate::tabs::close_tab(app, &tid);
  }
  // Hapus data WebView2 (Windows-only: `AppHandle::remove_profile` hanya ada
  // di Windows/macOS; di Linux tidak ada data WebView2 yang perlu dihapus).
  // Async + retry sekali bila gagal karena file masih dilepas WebView2.
  #[cfg(windows)]
  {
    let identifier = util::profile_identifier_bytes(id);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
      if app2.remove_profile(identifier).await.is_err() {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let _ = app2.remove_profile(identifier).await;
      }
    });
  }
  state.db.delete_profile_rows(id)?;
  // Bila profil aktif dihapus, kembali ke Default.
  {
    let mut active = state.active_profile.write().map_err(|e| e.to_string())?;
    if *active == id {
      *active = DEFAULT_PROFILE_ID.to_string();
    }
  }
  Ok(())
}

/// Ganti profile aktif: pindah ke tab terakhir profile itu, atau buka tab baru
/// (meniru Clint `MainTabDelegate.switchProfile`).
pub fn switch_profile(app: &AppHandle, id: &str) -> Result<(), String> {
  let state = app.state::<AppState>();
  let exists = state.db.list_profiles()?.iter().any(|p| p.id == id);
  if !exists {
    return Err("profil tidak ditemukan".to_string());
  }
  {
    let mut active = state.active_profile.write().map_err(|e| e.to_string())?;
    *active = id.to_string();
  }
  let last_tab = {
    let tabs = state.tabs.read().unwrap();
    tabs
      .tabs
      .iter()
      .filter(|t| t.profile_id == id)
      .max_by_key(|t| t.last_active)
      .map(|t| t.id.clone())
  };
  match last_tab {
    Some(tid) => crate::tabs::activate_tab(app, &tid),
    None => {
      crate::tabs::create_tab(app, None, Some(id.to_string()), false, false)?;
      Ok(())
    }
  }
}

/// Hapus data browsing satu profile (cookie/storage WebView2 + history/bookmark
/// profile itu), profilnya tetap ada dan bisa dipakai lagi.
/// Untuk profile Default, cookie WebView2 tidak ikut terhapus di MVP
/// (tidak ada API Tauri untuk menghapus cookie satu profile tanpa menutup
/// webview-nya — dicatat sebagai batasan; clear browsing data penuh = Fase 2).
pub fn clear_profile_data(app: &AppHandle, id: &str) -> Result<(), String> {
  if id == DEFAULT_PROFILE_ID {
    let state = app.state::<AppState>();
    return state.db.clear_profile_data_rows(id);
  }
  let state = app.state::<AppState>();
  let tab_ids: Vec<String> = {
    let tabs = state.tabs.read().unwrap();
    tabs.tabs.iter().filter(|t| t.profile_id == id).map(|t| t.id.clone()).collect()
  };
  for tid in tab_ids {
    let _ = crate::tabs::close_tab(app, &tid);
  }
  // Hapus data WebView2 profile (Windows-only — lihat delete_profile).
  #[cfg(windows)]
  {
    let identifier = util::profile_identifier_bytes(id);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
      if app2.remove_profile(identifier).await.is_err() {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let _ = app2.remove_profile(identifier).await;
      }
    });
  }
  state.db.clear_profile_data_rows(id)?;
  Ok(())
}
