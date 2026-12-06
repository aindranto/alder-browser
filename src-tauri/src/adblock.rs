//! Quiver Guard — engine adblock Alder Browser.
//! Inti matching = crate `adblock` =0.13.3 (Brave adblock-rust), dipakai LANGSUNG
//! sebagai dependency Rust — tanpa lapisan JNI seperti di ClintBrowser.
//! Alur meniru Clint: daftar filter -> FilterSet -> Engine::serialize() ->
//! `engine.dat` + manifest JSON -> load saat start -> cek tiap request +
//! cosmetic resources + scriptlet.

use adblock::lists::{FilterFormat, ParseOptions};
use adblock::resources::PermissionMask;
use adblock::{Engine, FilterSet};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

/// Pembungkus `Engine` agar `Send + Sync`.
/// `adblock::Engine` sendiri TIDAK `Send`/`Sync` (isi `Rc`/`RefCell` internal),
/// tetapi semua akses ke engine diserialisasi lewat satu `Mutex` di `AdblockState`
/// dan engine tidak pernah membocorkan state internalnya ke thread lain —
/// jadi berbagi lewat Mutex ini aman (pola yang sama dipakai Brave untuk engine ini).
/// Tanpa pembungkus ini, engine tidak bisa disimpan di Tauri managed state.
struct SyncEngine(Engine);

unsafe impl Send for SyncEngine {}
unsafe impl Sync for SyncEngine {}

impl Deref for SyncEngine {
  type Target = Engine;
  fn deref(&self) -> &Engine {
    &self.0
  }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterListInfo {
  pub id: String,
  pub name: String,
  pub url: String,
  pub enabled: bool,
  pub downloaded: bool,
  pub rule_count: i64,
}

/// Daftar filter bawaan (URL sama dengan ClintBrowser `FilterListDatabase`).
/// `trusted` = hanya 5 daftar uBlock (meniru Clint `isTrusted()`).
pub struct BuiltinList {
  pub id: &'static str,
  pub name: &'static str,
  pub url: &'static str,
  pub enabled_default: bool,
  pub trusted: bool,
}

pub const BUILTIN_LISTS: &[BuiltinList] = &[
  BuiltinList { id: "easylist", name: "EasyList", url: "https://easylist.to/easylist/easylist.txt", enabled_default: true, trusted: false },
  BuiltinList { id: "easyprivacy", name: "EasyPrivacy", url: "https://easylist.to/easylist/easyprivacy.txt", enabled_default: true, trusted: false },
  BuiltinList { id: "fanboy-annoyances", name: "Fanboy Annoyances", url: "https://secure.fanboy.co.nz/fanboy-annoyance.txt", enabled_default: false, trusted: false },
  BuiltinList { id: "adguard-mobile", name: "AdGuard Mobile Ads", url: "https://filters.adtidy.org/extension/ublock/filters/11.txt", enabled_default: false, trusted: false },
  BuiltinList { id: "adguard-base", name: "AdGuard Base Filter", url: "https://filters.adtidy.org/extension/ublock/filters/2_without_easylist.txt", enabled_default: false, trusted: false },
  BuiltinList { id: "adguard-annoyances", name: "AdGuard Annoyances", url: "https://filters.adtidy.org/extension/ublock/filters/14.txt", enabled_default: false, trusted: false },
  BuiltinList { id: "ublock-filters", name: "uBlock filters", url: "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", enabled_default: false, trusted: true },
  BuiltinList { id: "ublock-privacy", name: "uBlock filters – Privacy", url: "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", enabled_default: false, trusted: true },
  BuiltinList { id: "ublock-badware", name: "uBlock filters – Badware risks", url: "https://ublockorigin.github.io/uAssets/filters/badware.min.txt", enabled_default: false, trusted: true },
  BuiltinList { id: "ublock-quick-fixes", name: "uBlock filters – Quick fixes", url: "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", enabled_default: false, trusted: true },
  BuiltinList { id: "ublock-unbreak", name: "uBlock filters – Unbreak", url: "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", enabled_default: false, trusted: true },
  BuiltinList { id: "peter-lowe", name: "Peter Lowe's Ad and tracking server list", url: "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext", enabled_default: false, trusted: false },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdblockStatus {
  pub enabled: bool,
  pub engine_ready: bool,
  pub rule_count: i64,
  pub blocked_total: u64,
  pub lists: Vec<FilterListInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CosmeticResources {
  pub hide_selectors: Vec<String>,
  pub procedural_actions: Vec<String>,
  pub exceptions: Vec<String>,
  pub injected_script: String,
  pub generichide: bool,
}

#[derive(Debug, Clone)]
pub struct CheckOutcome {
  pub block: bool,
  pub redirect_body: Option<String>,
  pub rewritten_url: Option<String>,
  pub csp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
  entries: Vec<ManifestEntry>,
  total_rule_lines: i64,
  output_file_size_bytes: u64,
  compiled_at_millis: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManifestEntry {
  id: String,
  name: String,
  rule_count: i64,
}

pub struct AdblockState {
  pub dir: PathBuf,
  engine: Mutex<Option<SyncEngine>>,
  lists: RwLock<Vec<FilterListInfo>>,
  pub blocked_total: AtomicU64,
  updating: std::sync::Mutex<bool>,
}

impl AdblockState {
  pub fn new(dir: PathBuf) -> Self {
    std::fs::create_dir_all(&dir).ok();
    AdblockState {
      dir,
      engine: Mutex::new(None),
      lists: RwLock::new(Vec::new()),
      blocked_total: AtomicU64::new(0),
      updating: std::sync::Mutex::new(false),
    }
  }

  fn engine_path(&self) -> PathBuf {
    self.dir.join("engine.dat")
  }

  fn manifest_path(&self) -> PathBuf {
    self.dir.join("manifest.json")
  }

  fn list_path(&self, id: &str) -> PathBuf {
    self.dir.join(format!("filter_list_{id}.txt"))
  }

  /// Muat daftar dari DB (atau isi default bila DB kosong) + engine dari disk.
  /// Fail-open seperti Clint: engine tidak ada/rusak -> browsing jalan tanpa blokir.
  pub fn init(&self, db: &crate::store::Db) {
    let conn = db.conn.lock().unwrap();
    let mut stmt = conn
      .prepare("SELECT id, name, url, enabled, downloaded, rule_count FROM filter_lists")
      .expect("siapkan query filter_lists");
    let rows = stmt
      .query_map([], |r| {
        Ok(FilterListInfo {
          id: r.get(0).unwrap_or_default(),
          name: r.get(1).unwrap_or_default(),
          url: r.get(2).unwrap_or_default(),
          enabled: r.get::<_, i64>(3).unwrap_or(0) != 0,
          downloaded: r.get::<_, i64>(4).unwrap_or(0) != 0,
          rule_count: r.get(5).unwrap_or(0),
        })
      })
      .map(|rows| rows.collect::<rusqlite::Result<Vec<_>>>().unwrap_or_default())
      .unwrap_or_default();
    drop(stmt);
    drop(conn);

    let mut lists = if rows.is_empty() {
      let fresh: Vec<FilterListInfo> = BUILTIN_LISTS
        .iter()
        .map(|b| FilterListInfo {
          id: b.id.to_string(),
          name: b.name.to_string(),
          url: b.url.to_string(),
          enabled: b.enabled_default,
          downloaded: false,
          rule_count: 0,
        })
        .collect();
      // Simpan default ke DB.
      for l in &fresh {
        let conn = db.conn.lock().unwrap();
        conn
          .execute(
            "INSERT OR IGNORE INTO filter_lists(id, name, url, enabled, downloaded, rule_count, downloaded_at) VALUES (?1, ?2, ?3, ?4, 0, 0, 0)",
            rusqlite::params![l.id, l.name, l.url, l.enabled as i64],
          )
          .ok();
      }
      fresh
    } else {
      rows
    };
    // Sinkronkan flag downloaded dengan file yang benar-benar ada.
    for l in lists.iter_mut() {
      l.downloaded = self.list_path(&l.id).exists();
    }
    *self.lists.write().unwrap() = lists;

    // Load engine dari disk (bila ada).
    if let Ok(bytes) = std::fs::read(self.engine_path()) {
      let mut engine = Engine::new_with_filter_set(FilterSet::new(false));
      if engine.deserialize(&bytes).is_ok() {
        *self.engine.lock().unwrap() = Some(SyncEngine(engine));
      }
    }
  }

  pub fn status(&self, enabled: bool) -> AdblockStatus {
    let lists = self.lists.read().unwrap().clone();
    let rule_count: i64 = lists.iter().map(|l| l.rule_count).sum();
    AdblockStatus {
      enabled,
      engine_ready: self.engine.lock().unwrap().is_some(),
      rule_count,
      blocked_total: self.blocked_total.load(Ordering::Relaxed),
      lists,
    }
  }

  pub fn set_list_enabled(&self, db: &crate::store::Db, id: &str, enabled: bool) -> Result<(), String> {
    {
      let mut lists = self.lists.write().map_err(|e| e.to_string())?;
      for l in lists.iter_mut() {
        if l.id == id {
          l.enabled = enabled;
        }
      }
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "UPDATE filter_lists SET enabled = ?2 WHERE id = ?1",
        rusqlite::params![id, enabled as i64],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  /// Deteksi format hosts (meniru Clint `QuiverGuardNative`): bila >= setengah
  /// baris rule berbentuk `0.0.0.0 host` / `127.0.0.1 host` / `::1 host` -> Hosts.
  fn detect_format(text: &str) -> FilterFormat {
    let mut rule_lines = 0usize;
    let mut hosts_lines = 0usize;
    for line in text.lines() {
      let line = line.trim();
      if line.is_empty() || line.starts_with('!') || line.starts_with('[') || line.starts_with('#') {
        continue;
      }
      rule_lines += 1;
      let first = line.split_whitespace().next().unwrap_or("");
      if matches!(first, "0.0.0.0" | "127.0.0.1" | "::" | "::1") && line.split_whitespace().count() >= 2 {
        hosts_lines += 1;
      }
    }
    if rule_lines > 0 && hosts_lines * 2 >= rule_lines {
      FilterFormat::Hosts
    } else {
      FilterFormat::Standard
    }
  }

  fn count_rules(text: &str) -> i64 {
    text
      .lines()
      .filter(|l| {
        let l = l.trim();
        !l.is_empty() && !l.starts_with('!') && !l.starts_with('[') && !l.starts_with('#')
      })
      .count() as i64
  }

  /// Compile daftar yang aktif + sudah diunduh menjadi engine baru (atomic swap
  /// via .tmp + rename, meniru Clint `QuiverGuardCompiler`).
  pub fn compile(&self, db: &crate::store::Db) -> Result<AdblockStatus, String> {
    let lists = self.lists.read().map_err(|e| e.to_string())?.clone();
    let mut set = FilterSet::new(false);
    let mut manifest_entries = Vec::new();
    let mut total_rules = 0i64;
    for l in lists.iter().filter(|l| l.enabled && l.downloaded) {
      let text = std::fs::read_to_string(self.list_path(&l.id)).map_err(|e| {
        format!("gagal membaca daftar {}: {e}", l.name)
      })?;
      let trusted = BUILTIN_LISTS.iter().find(|b| b.id == l.id).map(|b| b.trusted).unwrap_or(false);
      let opts = ParseOptions {
        format: Self::detect_format(&text),
        rule_types: Default::default(),
        permissions: if trusted {
          PermissionMask::from_bits(0b0000_0001)
        } else {
          PermissionMask::default()
        },
      };
      set.add_filter_list(text, opts);
      let n = l.rule_count;
      total_rules += n;
      manifest_entries.push(ManifestEntry { id: l.id.clone(), name: l.name.clone(), rule_count: n });
    }
    if manifest_entries.is_empty() {
      return Err("tidak ada daftar filter aktif yang sudah diunduh".to_string());
    }
    let engine = Engine::new_with_filter_set(set);
    let bytes = engine.serialize();
    // Tulis .tmp dulu, lalu rename (atomic swap; engine lama tetap aktif bila gagal).
    let tmp = self.dir.join("engine.dat.tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, self.engine_path()).map_err(|e| e.to_string())?;
    let manifest = Manifest {
      entries: manifest_entries,
      total_rule_lines: total_rules,
      output_file_size_bytes: bytes.len() as u64,
      compiled_at_millis: crate::util::now_ms(),
    };
    std::fs::write(self.manifest_path(), serde_json::to_string_pretty(&manifest).unwrap())
      .map_err(|e| e.to_string())?;
    *self.engine.lock().map_err(|e| e.to_string())? = Some(SyncEngine(engine));
    let _ = db; // DB sudah sinkron saat download.
    Ok(self.status(true))
  }

  /// Unduh daftar yang aktif (atau semua bila `all`) + compile ulang.
  /// Dipanggil dari command async; hanya satu update berjalan dalam satu waktu.
  pub async fn update_lists(&self, db: &crate::store::Db) -> Result<AdblockStatus, String> {
    {
      let mut updating = self.updating.lock().map_err(|e| e.to_string())?;
      if *updating {
        return Err("pembaruan daftar filter sedang berjalan".to_string());
      }
      *updating = true;
    }
    let res = self.update_lists_inner(db).await;
    *self.updating.lock().unwrap() = false;
    res
  }

  async fn update_lists_inner(&self, db: &crate::store::Db) -> Result<AdblockStatus, String> {
    let client = reqwest::Client::builder()
      .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36")
      .timeout(std::time::Duration::from_secs(60))
      .build()
      .map_err(|e| e.to_string())?;
    let lists = self.lists.read().map_err(|e| e.to_string())?.clone();
    let mut any_downloaded = false;
    for l in lists.iter().filter(|l| l.enabled) {
      match client.get(&l.url).send().await {
        Ok(resp) if resp.status().is_success() => {
          let text = resp.text().await.map_err(|e| e.to_string())?;
          let n = Self::count_rules(&text);
          std::fs::write(self.list_path(&l.id), &text).map_err(|e| e.to_string())?;
          {
            let mut lists = self.lists.write().map_err(|e| e.to_string())?;
            for item in lists.iter_mut() {
              if item.id == l.id {
                item.downloaded = true;
                item.rule_count = n;
              }
            }
          }
          let conn = db.conn.lock().map_err(|e| e.to_string())?;
          conn
            .execute(
              "UPDATE filter_lists SET downloaded = 1, rule_count = ?2, downloaded_at = ?3 WHERE id = ?1",
              rusqlite::params![l.id, n, crate::util::now_ms()],
            )
            .map_err(|e| e.to_string())?;
          any_downloaded = true;
        }
        Ok(resp) => {
          // Gagal HTTP: biarkan daftar lama (bila ada) tetap dipakai.
          let _ = resp;
        }
        Err(_) => {
          // Offline: biarkan daftar lama tetap dipakai (fail-open).
        }
      }
    }
    if !any_downloaded {
      let has_any = self.lists.read().map_err(|e| e.to_string())?.iter().any(|l| l.enabled && l.downloaded);
      if !has_any {
        return Err("gagal mengunduh daftar filter (periksa koneksi internet)".to_string());
      }
    }
    self.compile(db)
  }

  /// Cek satu request jaringan. Return None = lolos (engine belum siap / tidak match).
  pub fn check(&self, url: &str, source_url: &str, request_type: &str, method: &str) -> Option<CheckOutcome> {
    let engine = self.engine.lock().ok()?;
    let engine = engine.as_ref()?;
    let req = adblock::request::Request::new(url, source_url, request_type, method).ok()?;
    let result = engine.check_network_request(&req);
    let csp = engine.get_csp_directives(&req);
    if result.should_block() {
      self.blocked_total.fetch_add(1, Ordering::Relaxed);
      Some(CheckOutcome {
        block: true,
        // Tanpa resource bundle uBO, `redirect` praktis tidak pernah terisi;
        // aturan $redirect berperilaku sebagai blokir (dicatat di spesifikasi).
        redirect_body: result.redirect.clone(),
        rewritten_url: None,
        csp,
      })
    } else if let Some(rewritten) = result.rewritten_url.clone() {
      Some(CheckOutcome { block: false, redirect_body: None, rewritten_url: Some(rewritten), csp })
    } else if csp.is_some() {
      Some(CheckOutcome { block: false, redirect_body: None, rewritten_url: None, csp })
    } else {
      None
    }
  }

  /// Resource kosmetik untuk satu URL (dipanggil JS halaman via `get_cosmetic_resources`).
  pub fn cosmetic(&self, url: &str) -> CosmeticResources {
    let empty = CosmeticResources {
      hide_selectors: Vec::new(),
      procedural_actions: Vec::new(),
      exceptions: Vec::new(),
      injected_script: String::new(),
      generichide: false,
    };
    let engine = match self.engine.lock() {
      Ok(g) => g,
      Err(_) => return empty,
    };
    let Some(engine) = engine.as_ref() else {
      return empty;
    };
    let res = engine.url_cosmetic_resources(url);
    CosmeticResources {
      hide_selectors: res.hide_selectors.into_iter().collect(),
      procedural_actions: res.procedural_actions.into_iter().collect(),
      exceptions: res.exceptions.into_iter().collect(),
      injected_script: res.injected_script,
      generichide: res.generichide,
    }
  }

  /// Selector generic untuk class/id yang ada di DOM (dipanggil JS halaman).
  pub fn hidden_selectors(&self, classes: Vec<String>, ids: Vec<String>, exceptions: Vec<String>) -> Vec<String> {
    let engine = match self.engine.lock() {
      Ok(g) => g,
      Err(_) => return Vec::new(),
    };
    let Some(engine) = engine.as_ref() else {
      return Vec::new();
    };
    let exc: HashSet<String> = exceptions.into_iter().collect();
    engine.hidden_class_id_selectors(classes, ids, &exc)
  }

  /// Apakah host ini dikecualikan dari adblock (per-situs)?
  pub fn is_active_for(&self, db: &crate::store::Db, enabled: bool, host: &str) -> bool {
    enabled && !db.is_excepted(host)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn engine_with_rules(rules: &str) -> Engine {
    let mut set = FilterSet::new(false);
    set.add_filter_list(rules.to_string(), ParseOptions::default());
    Engine::new_with_filter_set(set)
  }

  #[test]
  fn blokir_iklan_dasar() {
    let engine = engine_with_rules("||iklan-contoh.com^\n||tracker-contoh.net^$third-party\n");
    let req = adblock::request::Request::new(
      "https://iklan-contoh.com/banner.js",
      "https://berita-contoh.com/artikel",
      "script",
      "get",
    )
    .unwrap();
    assert!(engine.check_network_request(&req).should_block());
    let ok = adblock::request::Request::new(
      "https://berita-contoh.com/gambar.jpg",
      "https://berita-contoh.com/artikel",
      "image",
      "get",
    )
    .unwrap();
    assert!(!engine.check_network_request(&ok).should_block());
  }

  #[test]
  fn exception_mengalahkan_blokir() {
    // Pengecualian domain (tanpa $document) membebaskan sub-resource dari host itu.
    // ($document hanya berlaku untuk request dokumen itu sendiri, bukan script di dalamnya.)
    let engine = engine_with_rules("||iklan-contoh.com^\n@@||iklan-contoh.com^\n");
    let req = adblock::request::Request::new(
      "https://iklan-contoh.com/banner.js",
      "https://iklan-contoh.com/",
      "script",
      "get",
    )
    .unwrap();
    assert!(!engine.check_network_request(&req).should_block());
  }

  #[test]
  fn serialize_deserialize_bulat() {
    let engine = engine_with_rules("||iklan-contoh.com^\n");
    let bytes = engine.serialize();
    assert!(!bytes.is_empty());
    let mut engine2 = Engine::new_with_filter_set(FilterSet::new(false));
    engine2.deserialize(&bytes).unwrap();
    let req = adblock::request::Request::new(
      "https://iklan-contoh.com/x.js",
      "https://contoh.com/",
      "script",
      "get",
    )
    .unwrap();
    assert!(engine2.check_network_request(&req).should_block());
  }

  #[test]
  fn kosmetik_hide_selector() {
    let engine = engine_with_rules("berita-contoh.com##.kotak-iklan\n");
    let res = engine.url_cosmetic_resources("https://berita-contoh.com/artikel");
    assert!(res.hide_selectors.contains(".kotak-iklan"));
  }

  #[test]
  fn deteksi_format_hosts() {
    assert!(matches!(
      AdblockState::detect_format("0.0.0.0 iklan.com\n127.0.0.1 tracker.net\n"),
      FilterFormat::Hosts
    ));
    assert!(matches!(
      AdblockState::detect_format("||iklan.com^\n@@||baik.com^\n"),
      FilterFormat::Standard
    ));
  }
}
