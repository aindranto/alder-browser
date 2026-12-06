//! Penyimpanan lokal Alder Browser: satu SQLite `alder-browser.db` (rusqlite).
//! Skema meniru ClintBrowser (SQLite-nya portabel, API Android-nya yang diganti):
//! tabs/history/bookmarks/profiles/downloads + settings key-value.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

pub const DEFAULT_PROFILE_ID: &str = "default";
pub const DEFAULT_PROFILE_NAME: &str = "Default";
/// Warna default profile (abu-abu, sama dengan Clint).
pub const DEFAULT_PROFILE_COLOR: u32 = 0xFF757575;
/// Palet 8 warna profile (sama dengan Clint `ProfileRepository.palette`).
pub const PROFILE_PALETTE: [u32; 8] = [
  0xFF1E88E5, 0xFFE53935, 0xFF43A047, 0xFFFB8C00, 0xFF8E24AA, 0xFF00ACC1, 0xFFD81B60, 0xFF6D4C41,
];

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS profiles(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, color INTEGER NOT NULL,
  temporary INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS tabs(
  position INTEGER NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '',
  active INTEGER NOT NULL DEFAULT 0, tab_id TEXT PRIMARY KEY,
  last_active INTEGER NOT NULL DEFAULT 0, profile_id TEXT NOT NULL DEFAULT 'default',
  group_id TEXT, pinned INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS tab_groups(
  group_id TEXT PRIMARY KEY, position INTEGER NOT NULL DEFAULT 0,
  name TEXT NOT NULL, color INTEGER NOT NULL, collapsed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS closed_tabs(
  url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', profile_id TEXT NOT NULL DEFAULT 'default',
  group_name TEXT, group_color INTEGER, closed_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS search_history(
  id INTEGER PRIMARY KEY AUTOINCREMENT, query TEXT NOT NULL, title TEXT NOT NULL DEFAULT '',
  timestamp INTEGER NOT NULL, profile_id TEXT NOT NULL DEFAULT 'default',
  UNIQUE(query, profile_id));
CREATE INDEX IF NOT EXISTS idx_history_profile ON search_history(profile_id);
CREATE TABLE IF NOT EXISTS bookmarks(
  id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '',
  favicon_url TEXT NOT NULL DEFAULT '', added_at INTEGER NOT NULL, last_visit INTEGER NOT NULL DEFAULT 0,
  folder_id INTEGER, profile_id TEXT NOT NULL DEFAULT 'default',
  UNIQUE(url, profile_id));
CREATE TABLE IF NOT EXISTS bookmark_folders(
  id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, parent_id INTEGER,
  created_at INTEGER NOT NULL, profile_id TEXT NOT NULL DEFAULT 'default');
CREATE TABLE IF NOT EXISTS downloads(
  id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, filename TEXT NOT NULL,
  bytes_downloaded INTEGER NOT NULL DEFAULT 0, total_bytes INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'queued', file_path TEXT NOT NULL DEFAULT '',
  error_message TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL,
  completed_at INTEGER, resumable INTEGER NOT NULL DEFAULT 0,
  etag TEXT NOT NULL DEFAULT '', last_modified TEXT NOT NULL DEFAULT '',
  profile_id TEXT NOT NULL DEFAULT 'default', page_url TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS site_exceptions(host TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS filter_lists(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, url TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0, downloaded INTEGER NOT NULL DEFAULT 0,
  rule_count INTEGER NOT NULL DEFAULT 0, downloaded_at INTEGER NOT NULL DEFAULT 0);
"#;

/// Nilai default settings (meniru Clint; lihat Spesifikasi §2.6).
pub fn default_setting(key: &str) -> Option<String> {
  let v = match key {
    "search_engine" => "duckduckgo",
    "search_suggestions" => "duckduckgo",
    "homepage" => "alder",
    "homepage_custom_url" => "",
    "https_only" => "true",
    "do_not_track" => "true",
    "global_privacy_control" => "true",
    "block_third_party_cookies" => "true",
    "javascript_enabled" => "true",
    "back_close_tab" => "opener",
    "delete_inactive_tabs" => "never",
    "address_bar_position" => "top",
    "strip_url_scheme" => "true",
    "show_home_button" => "true",
    "download_concurrent_limit" => "3",
    "adblock_enabled" => "true",
    _ => return None,
  };
  Some(v.to_string())
}

pub struct Db {
  pub conn: Mutex<Connection>,
  pub path: PathBuf,
}

impl Db {
  pub fn open(path: PathBuf) -> Result<Self, String> {
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(&path).map_err(|e| e.to_string())?;
    conn
      .execute_batch(SCHEMA)
      .map_err(|e| format!("gagal membuat skema DB: {e}"))?;
    let db = Db { conn: Mutex::new(conn), path };
    db.ensure_default_profile()?;
    Ok(db)
  }

  fn ensure_default_profile(&self) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT OR IGNORE INTO profiles(id, name, color, temporary, position) VALUES (?1, ?2, ?3, 0, 0)",
        params![DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, DEFAULT_PROFILE_COLOR as i64],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  // ---------- settings ----------
  pub fn get_setting(&self, key: &str) -> String {
    let conn = self.conn.lock().unwrap();
    let v: rusqlite::Result<String> = conn.query_row(
      "SELECT value FROM settings WHERE key = ?1",
      params![key],
      |r| r.get(0),
    );
    match v {
      Ok(v) => v,
      Err(_) => default_setting(key).unwrap_or_default(),
    }
  }

  pub fn get_setting_bool(&self, key: &str) -> bool {
    self.get_setting(key) == "true"
  }

  pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn download_dir_setting(&self) -> PathBuf {
    let conn = self.conn.lock().unwrap();
    let v: rusqlite::Result<String> = conn.query_row(
      "SELECT value FROM settings WHERE key = 'download_dir'",
      [],
      |r| r.get(0),
    );
    match v {
      Ok(v) if !v.is_empty() => PathBuf::from(v),
      _ => crate::util::default_download_dir(),
    }
  }

  // ---------- profiles ----------
  pub fn list_profiles(&self) -> Result<Vec<ProfileRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
      .prepare("SELECT id, name, color, temporary FROM profiles ORDER BY position ASC, rowid ASC")
      .map_err(|e| e.to_string())?;
    let rows = stmt
      .query_map([], |r| {
        Ok(ProfileRow {
          id: r.get(0)?,
          name: r.get(1)?,
          color: r.get::<_, i64>(2)? as u32,
          temporary: r.get::<_, i64>(3)? != 0,
        })
      })
      .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn insert_profile(&self, p: &ProfileRow) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let pos: i64 = conn
      .query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM profiles", [], |r| r.get(0))
      .unwrap_or(0);
    conn
      .execute(
        "INSERT INTO profiles(id, name, color, temporary, position) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![p.id, p.name, p.color as i64, p.temporary as i64, pos],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn update_profile(&self, p: &ProfileRow) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "UPDATE profiles SET name = ?2, color = ?3, temporary = ?4 WHERE id = ?1",
        params![p.id, p.name, p.color as i64, p.temporary as i64],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn delete_profile_rows(&self, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM profiles WHERE id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    // Meniru Clint ProfileWiper: hapus history/bookmark/izin profile itu.
    conn
      .execute("DELETE FROM search_history WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM bookmarks WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM bookmark_folders WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    conn
      .execute(
        "UPDATE downloads SET profile_id = 'default' WHERE profile_id = ?1",
        params![profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn clear_profile_data_rows(&self, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM search_history WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM bookmarks WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM bookmark_folders WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  // ---------- tabs ----------
  pub fn save_tabs(&self, tabs: &[SavedTab]) -> Result<(), String> {
    let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM tabs", []).map_err(|e| e.to_string())?;
    for (i, t) in tabs.iter().enumerate() {
      tx.execute(
        "INSERT INTO tabs(position, url, title, active, tab_id, last_active, profile_id, group_id, pinned) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![i as i64, t.url, t.title, t.active as i64, t.tab_id, t.last_active, t.profile_id, t.group_id, t.pinned as i64],
      )
      .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn load_tabs(&self) -> Result<Vec<SavedTab>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
      .prepare("SELECT url, title, active, tab_id, last_active, profile_id, group_id, pinned FROM tabs ORDER BY position ASC")
      .map_err(|e| e.to_string())?;
    let rows = stmt
      .query_map([], |r| {
        Ok(SavedTab {
          url: r.get(0)?,
          title: r.get(1)?,
          active: r.get::<_, i64>(2)? != 0,
          tab_id: r.get(3)?,
          last_active: r.get(4)?,
          profile_id: r.get(5)?,
          group_id: r.get(6)?,
          pinned: r.get::<_, i64>(7)? != 0,
        })
      })
      .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn push_closed_tab(&self, t: &ClosedTabRow) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT INTO closed_tabs(url, title, profile_id, group_name, group_color, closed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![t.url, t.title, t.profile_id, t.group_name, t.group_color, t.closed_at],
      )
      .map_err(|e| e.to_string())?;
    // Maks 25 (meniru Clint MAX_CLOSED_TABS).
    conn
      .execute(
        "DELETE FROM closed_tabs WHERE rowid NOT IN (SELECT rowid FROM closed_tabs ORDER BY closed_at DESC LIMIT 25)",
        [],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn pop_closed_tab(&self) -> Result<Option<ClosedTabRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let row: Option<ClosedTabRow> = conn
      .query_row(
        "SELECT url, title, profile_id, group_name, group_color, closed_at FROM closed_tabs ORDER BY closed_at DESC LIMIT 1",
        [],
        |r| {
          Ok(ClosedTabRow {
            url: r.get(0)?,
            title: r.get(1)?,
            profile_id: r.get(2)?,
            group_name: r.get(3)?,
            group_color: r.get::<_, Option<i64>>(4)?.map(|v| v as u32),
            closed_at: r.get(5)?,
          })
        },
      )
      .ok();
    if let Some(ref t) = row {
      conn
        .execute(
          "DELETE FROM closed_tabs WHERE closed_at = ?1 AND url = ?2",
          params![t.closed_at, t.url],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(row)
  }

  // ---------- history ----------
  pub fn add_history(&self, query: &str, title: &str, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT INTO search_history(query, title, timestamp, profile_id) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(query, profile_id) DO UPDATE SET title = ?2, timestamp = ?3",
        params![query, title, crate::util::now_ms(), profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn list_history(&self, profile_id: &str, query: Option<&str>, limit: i64) -> Result<Vec<HistoryRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = if query.map(|q| !q.is_empty()).unwrap_or(false) {
      conn
        .prepare("SELECT query, title, timestamp, profile_id FROM search_history WHERE profile_id = ?1 AND (query LIKE ?2 OR title LIKE ?2) ORDER BY timestamp DESC LIMIT ?3")
        .map_err(|e| e.to_string())?
    } else {
      conn
        .prepare("SELECT query, title, timestamp, profile_id FROM search_history WHERE profile_id = ?1 ORDER BY timestamp DESC LIMIT ?2")
        .map_err(|e| e.to_string())?
    };
    let rows = if let Some(q) = query.filter(|q| !q.is_empty()) {
      let pat = format!("%{q}%");
      stmt
        .query_map(params![profile_id, pat, limit], row_history)
        .map_err(|e| e.to_string())?
    } else {
      stmt
        .query_map(params![profile_id, limit], row_history)
        .map_err(|e| e.to_string())?
    };
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn delete_history_item(&self, query: &str, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "DELETE FROM search_history WHERE query = ?1 AND profile_id = ?2",
        params![query, profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn clear_history(&self, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM search_history WHERE profile_id = ?1", params![profile_id])
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  // ---------- bookmarks ----------
  pub fn list_bookmarks(&self, profile_id: &str, folder_id: Option<i64>) -> Result<Vec<BookmarkRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = match folder_id {
      Some(_) => conn
        .prepare("SELECT id, url, title, favicon_url, added_at, last_visit, folder_id FROM bookmarks WHERE profile_id = ?1 AND folder_id = ?2 ORDER BY added_at DESC")
        .map_err(|e| e.to_string())?,
      None => conn
        .prepare("SELECT id, url, title, favicon_url, added_at, last_visit, folder_id FROM bookmarks WHERE profile_id = ?1 AND folder_id IS NULL ORDER BY added_at DESC")
        .map_err(|e| e.to_string())?,
    };
    let rows = match folder_id {
      Some(f) => stmt.query_map(params![profile_id, f], row_bookmark).map_err(|e| e.to_string())?,
      None => stmt.query_map(params![profile_id], row_bookmark).map_err(|e| e.to_string())?,
    };
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn list_all_bookmarks(&self, profile_id: &str) -> Result<Vec<BookmarkRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
      .prepare("SELECT id, url, title, favicon_url, added_at, last_visit, folder_id FROM bookmarks WHERE profile_id = ?1 ORDER BY added_at DESC")
      .map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![profile_id], row_bookmark).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn add_bookmark(&self, url: &str, title: &str, folder_id: Option<i64>, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT OR IGNORE INTO bookmarks(url, title, favicon_url, added_at, last_visit, folder_id, profile_id) VALUES (?1, ?2, '', ?3, 0, ?4, ?5)",
        params![url, title, crate::util::now_ms(), folder_id, profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn remove_bookmark(&self, url: &str, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute("DELETE FROM bookmarks WHERE url = ?1 AND profile_id = ?2", params![url, profile_id])
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn is_bookmarked(&self, url: &str, profile_id: &str) -> bool {
    let conn = self.conn.lock().unwrap();
    let n: rusqlite::Result<i64> = conn.query_row(
      "SELECT COUNT(*) FROM bookmarks WHERE url = ?1 AND profile_id = ?2",
      params![url, profile_id],
      |r| r.get(0),
    );
    n.unwrap_or(0) > 0
  }

  pub fn touch_bookmark(&self, url: &str, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "UPDATE bookmarks SET last_visit = ?1 WHERE url = ?2 AND profile_id = ?3",
        params![crate::util::now_ms(), url, profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn move_bookmark(&self, url: &str, folder_id: Option<i64>, profile_id: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "UPDATE bookmarks SET folder_id = ?1 WHERE url = ?2 AND profile_id = ?3",
        params![folder_id, url, profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn list_folders(&self, profile_id: &str) -> Result<Vec<FolderRow>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
      .prepare("SELECT id, name, parent_id, created_at FROM bookmark_folders WHERE profile_id = ?1 ORDER BY created_at ASC")
      .map_err(|e| e.to_string())?;
    let rows = stmt
      .query_map(params![profile_id], |r| {
        Ok(FolderRow {
          id: r.get(0)?,
          name: r.get(1)?,
          parent_id: r.get(2)?,
          created_at: r.get(3)?,
        })
      })
      .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn create_folder(&self, name: &str, parent_id: Option<i64>, profile_id: &str) -> Result<i64, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT INTO bookmark_folders(name, parent_id, created_at, profile_id) VALUES (?1, ?2, ?3, ?4)",
        params![name, parent_id, crate::util::now_ms(), profile_id],
      )
      .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
  }

  pub fn rename_folder(&self, id: i64, name: &str) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute("UPDATE bookmark_folders SET name = ?2 WHERE id = ?1", params![id, name])
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn delete_folder_recursive(&self, id: i64, profile_id: &str) -> Result<(), String> {
    // Hapus subfolder + bookmark di dalamnya (meniru Clint deleteFolderRecursive).
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stack = vec![id];
    let mut all = vec![id];
    while let Some(cur) = stack.pop() {
      let mut stmt = conn
        .prepare("SELECT id FROM bookmark_folders WHERE parent_id = ?1 AND profile_id = ?2")
        .map_err(|e| e.to_string())?;
      let kids = stmt
        .query_map(params![cur, profile_id], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
      for k in kids {
        all.push(k);
        stack.push(k);
      }
    }
    for fid in all {
      conn
        .execute(
          "DELETE FROM bookmarks WHERE folder_id = ?1 AND profile_id = ?2",
          params![fid, profile_id],
        )
        .map_err(|e| e.to_string())?;
      conn
        .execute(
          "DELETE FROM bookmark_folders WHERE id = ?1 AND profile_id = ?2",
          params![fid, profile_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
  }

  // ---------- site exceptions (adblock per-situs) ----------
  pub fn list_exceptions(&self) -> Result<Vec<String>, String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
      .prepare("SELECT host FROM site_exceptions ORDER BY host ASC")
      .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
  }

  pub fn set_exception(&self, host: &str, excepted: bool) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| e.to_string())?;
    if excepted {
      conn
        .execute("INSERT OR IGNORE INTO site_exceptions(host) VALUES (?1)", params![host])
        .map_err(|e| e.to_string())?;
    } else {
      conn
        .execute("DELETE FROM site_exceptions WHERE host = ?1", params![host])
        .map_err(|e| e.to_string())?;
    }
    Ok(())
  }

  pub fn is_excepted(&self, host: &str) -> bool {
    let conn = self.conn.lock().unwrap();
    let n: rusqlite::Result<i64> = conn.query_row(
      "SELECT COUNT(*) FROM site_exceptions WHERE host = ?1",
      params![host],
      |r| r.get(0),
    );
    n.unwrap_or(0) > 0
  }
}

fn row_history(r: &rusqlite::Row) -> rusqlite::Result<HistoryRow> {
  Ok(HistoryRow {
    query: r.get(0)?,
    title: r.get(1)?,
    timestamp: r.get(2)?,
    profile_id: r.get(3)?,
  })
}

fn row_bookmark(r: &rusqlite::Row) -> rusqlite::Result<BookmarkRow> {
  Ok(BookmarkRow {
    id: r.get(0)?,
    url: r.get(1)?,
    title: r.get(2)?,
    favicon_url: r.get(3)?,
    added_at: r.get(4)?,
    last_visit: r.get(5)?,
    folder_id: r.get(6)?,
  })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRow {
  pub id: String,
  pub name: String,
  pub color: u32,
  pub temporary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTab {
  pub url: String,
  pub title: String,
  pub active: bool,
  pub tab_id: String,
  pub last_active: i64,
  pub profile_id: String,
  pub group_id: Option<String>,
  pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedTabRow {
  pub url: String,
  pub title: String,
  pub profile_id: String,
  pub group_name: Option<String>,
  pub group_color: Option<u32>,
  pub closed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRow {
  pub query: String,
  pub title: String,
  pub timestamp: i64,
  pub profile_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkRow {
  pub id: i64,
  pub url: String,
  pub title: String,
  pub favicon_url: String,
  pub added_at: i64,
  pub last_visit: i64,
  pub folder_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderRow {
  pub id: i64,
  pub name: String,
  pub parent_id: Option<i64>,
  pub created_at: i64,
}
