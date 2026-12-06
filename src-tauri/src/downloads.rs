//! Download manager Alder Browser — engine sendiri berbasis reqwest + tokio.
//! Meniru Clint (`ClintDownloadManager`/`DownloadWorker`/`ParallelDownloader`)
//! pada hal yang penting MVP: file `.part`, pause/resume via HTTP Range +
//! `If-Range` (ETag/Last-Modified), checkpoint progres, retry error sementara.
//! PENYEDERHANAAN TERCATAT vs Clint: koneksi tunggal per download (Clint
//! multi-part sampai 128 part — Fase 2), tanpa speed limiter & scheduler (Fase 2).

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::store::Db;
use crate::util;

pub const MAX_RETRIES: u32 = 5;
/// Antrean maks 3 bersamaan (Clint default 1 — dipilih 3 sebagai default desktop).
pub const DEFAULT_CONCURRENT: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadItem {
  pub id: i64,
  pub url: String,
  pub filename: String,
  pub bytes_downloaded: i64,
  pub total_bytes: i64,
  pub status: String,
  pub file_path: String,
  pub error_message: String,
  pub started_at: i64,
  pub completed_at: Option<i64>,
  pub resumable: bool,
  pub profile_id: String,
  #[serde(default)]
  pub speed_bps: i64,
}

#[derive(Debug, Clone)]
struct Row {
  id: i64,
  url: String,
  filename: String,
  bytes_downloaded: i64,
  total_bytes: i64,
  status: String,
  file_path: String,
  error_message: String,
  started_at: i64,
  completed_at: Option<i64>,
  resumable: bool,
  etag: String,
  last_modified: String,
  profile_id: String,
}

pub struct DownloadManager {
  tokens: Mutex<HashMap<i64, CancellationToken>>,
  speeds: Mutex<HashMap<i64, i64>>,
}

impl DownloadManager {
  pub fn new() -> Self {
    DownloadManager { tokens: Mutex::new(HashMap::new()), speeds: Mutex::new(HashMap::new()) }
  }

  fn set_speed(&self, id: i64, bps: i64) {
    self.speeds.lock().unwrap().insert(id, bps);
  }

  fn speed(&self, id: i64) -> i64 {
    self.speeds.lock().unwrap().get(&id).copied().unwrap_or(0)
  }
}

fn row_to_item(_db: &Db, r: &Row) -> DownloadItem {
  DownloadItem {
    id: r.id,
    url: r.url.clone(),
    filename: r.filename.clone(),
    bytes_downloaded: r.bytes_downloaded,
    total_bytes: r.total_bytes,
    status: r.status.clone(),
    file_path: r.file_path.clone(),
    error_message: r.error_message.clone(),
    started_at: r.started_at,
    completed_at: r.completed_at,
    resumable: r.resumable,
    profile_id: r.profile_id.clone(),
    speed_bps: 0,
  }
}

pub fn list_downloads(db: &Db) -> Result<Vec<DownloadItem>, String> {
  let conn = db.conn.lock().map_err(|e| e.to_string())?;
  let mut stmt = conn
    .prepare("SELECT id, url, filename, bytes_downloaded, total_bytes, status, file_path, error_message, started_at, completed_at, resumable, etag, last_modified, profile_id FROM downloads ORDER BY started_at DESC")
    .map_err(|e| e.to_string())?;
  let rows = stmt
    .query_map([], |r| {
      Ok(Row {
        id: r.get(0)?,
        url: r.get(1)?,
        filename: r.get(2)?,
        bytes_downloaded: r.get(3)?,
        total_bytes: r.get(4)?,
        status: r.get(5)?,
        file_path: r.get(6)?,
        error_message: r.get(7)?,
        started_at: r.get(8)?,
        completed_at: r.get(9)?,
        resumable: r.get::<_, i64>(10)? != 0,
        etag: r.get(11)?,
        last_modified: r.get(12)?,
        profile_id: r.get(13)?,
      })
    })
    .map_err(|e| e.to_string())?;
  let mut out = Vec::new();
  for r in rows {
    out.push(row_to_item(db, &r.map_err(|e| e.to_string())?));
  }
  Ok(out)
}

fn get_row(db: &Db, id: i64) -> Result<Row, String> {
  let conn = db.conn.lock().map_err(|e| e.to_string())?;
  conn
    .query_row(
      "SELECT id, url, filename, bytes_downloaded, total_bytes, status, file_path, error_message, started_at, completed_at, resumable, etag, last_modified, profile_id FROM downloads WHERE id = ?1",
      rusqlite::params![id],
      |r| {
        Ok(Row {
          id: r.get(0)?,
          url: r.get(1)?,
          filename: r.get(2)?,
          bytes_downloaded: r.get(3)?,
          total_bytes: r.get(4)?,
          status: r.get(5)?,
          file_path: r.get(6)?,
          error_message: r.get(7)?,
          started_at: r.get(8)?,
          completed_at: r.get(9)?,
          resumable: r.get::<_, i64>(10)? != 0,
          etag: r.get(11)?,
          last_modified: r.get(12)?,
          profile_id: r.get(13)?,
        })
      },
    )
    .map_err(|e| e.to_string())
}

fn update_row(db: &Db, r: &Row) -> Result<(), String> {
  let conn = db.conn.lock().map_err(|e| e.to_string())?;
  conn
    .execute(
      "UPDATE downloads SET bytes_downloaded = ?2, total_bytes = ?3, status = ?4, file_path = ?5, error_message = ?6, completed_at = ?7, resumable = ?8, etag = ?9, last_modified = ?10 WHERE id = ?1",
      rusqlite::params![
        r.id, r.bytes_downloaded, r.total_bytes, r.status, r.file_path, r.error_message,
        r.completed_at, r.resumable as i64, r.etag, r.last_modified
      ],
    )
    .map_err(|e| e.to_string())?;
  Ok(())
}

fn set_status(db: &Db, id: i64, status: &str, err: &str) -> Result<(), String> {
  let conn = db.conn.lock().map_err(|e| e.to_string())?;
  conn
    .execute(
      "UPDATE downloads SET status = ?2, error_message = ?3 WHERE id = ?1",
      rusqlite::params![id, status, err],
    )
    .map_err(|e| e.to_string())?;
  Ok(())
}

/// Nama file unik di folder tujuan (tambah `(1)`, `(2)` bila bentrok — meniru Clint).
fn unique_filename(dir: &Path, filename: &str) -> String {
  let path = dir.join(filename);
  if !path.exists() && !dir.join(format!("{filename}.part")).exists() {
    return filename.to_string();
  }
  let (stem, ext) = match filename.rfind('.') {
    Some(i) if i > 0 => (&filename[..i], &filename[i..]),
    _ => (filename, ""),
  };
  for n in 1..1000 {
    let cand = format!("{stem} ({n}){ext}");
    if !dir.join(&cand).exists() && !dir.join(format!("{cand}.part")).exists() {
      return cand;
    }
  }
  filename.to_string()
}

pub fn add_download(db: &Db, mgr: &DownloadManager, app: &AppHandle, url: &str, profile_id: &str) -> Result<DownloadItem, String> {
  let dir = db.download_dir_setting();
  std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
  let filename = unique_filename(&dir, &util::filename_from_url(url));
  let file_path = dir.join(&filename).to_string_lossy().into_owned();
  let started = util::now_ms();
  let id = {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn
      .execute(
        "INSERT INTO downloads(url, filename, bytes_downloaded, total_bytes, status, file_path, error_message, started_at, completed_at, resumable, etag, last_modified, profile_id, page_url) VALUES (?1, ?2, 0, 0, 'queued', ?3, '', ?4, NULL, 0, '', '', ?5, '')",
        rusqlite::params![url, filename, file_path, started, profile_id],
      )
      .map_err(|e| e.to_string())?;
    conn.last_insert_rowid()
  };
  let item = DownloadItem {
    id,
    url: url.to_string(),
    filename,
    bytes_downloaded: 0,
    total_bytes: 0,
    status: "queued".to_string(),
    file_path,
    error_message: String::new(),
    started_at: started,
    completed_at: None,
    resumable: false,
    profile_id: profile_id.to_string(),
    speed_bps: 0,
  };
  emit_downloads_changed(app);
  try_dequeue(db, mgr, app);
  Ok(item)
}

fn active_count(db: &Db) -> usize {
  let conn = db.conn.lock().unwrap();
  let n: rusqlite::Result<i64> = conn.query_row(
    "SELECT COUNT(*) FROM downloads WHERE status IN ('connecting','downloading','retrying')",
    [],
    |r| r.get(0),
  );
  n.unwrap_or(0) as usize
}

fn max_concurrent(db: &Db) -> usize {
  db.get_setting("download_concurrent_limit").parse::<usize>().unwrap_or(DEFAULT_CONCURRENT).max(1)
}

/// Jalankan download antrean berikutnya bila ada slot (dipanggil setelah tambah/selesai/pause).
pub fn try_dequeue(db: &Db, mgr: &DownloadManager, app: &AppHandle) {
  while active_count(db) < max_concurrent(db) {
    let next: Option<i64> = {
      let conn = db.conn.lock().unwrap();
      conn
        .query_row(
          "SELECT id FROM downloads WHERE status = 'queued' ORDER BY started_at ASC LIMIT 1",
          [],
          |r| r.get(0),
        )
        .ok()
    };
    let Some(id) = next else { break };
    if set_status(db, id, "connecting", "").is_err() {
      break;
    }
    spawn_download(db, mgr, app, id);
  }
}

fn spawn_download(db: &Db, mgr: &DownloadManager, app: &AppHandle, id: i64) {
  let token = CancellationToken::new();
  mgr.tokens.lock().unwrap().insert(id, token.clone());
  let app2 = app.clone();
  tauri::async_runtime::spawn(async move {
    run_download(&app2, id, token).await;
    // Setelah selesai/gagal/pause: coba antrean berikutnya.
    let state = app2.state::<crate::AppState>();
    try_dequeue(&state.db, &state.downloads, &app2);
    emit_downloads_changed(&app2);
  });
  // `db` hanya dipakai sinkron di atas; run_download mengambil state dari AppHandle.
  let _ = db;
  let _ = mgr;
}

fn emit_progress(app: &AppHandle, item: &DownloadItem) {
  let _ = app.emit("download-progress", item);
}

fn emit_downloads_changed(app: &AppHandle) {
  let state = app.state::<crate::AppState>();
  if let Ok(items) = list_downloads(&state.db) {
    let _ = app.emit("downloads-changed", items);
  }
}

/// Loop utama satu download: resume via Range + If-Range, retry error sementara.
async fn run_download(app: &AppHandle, id: i64, token: CancellationToken) {
  let state = app.state::<crate::AppState>();
  let db = &state.db;
  let mut attempt: u32 = 0;
  loop {
    let mut row = match get_row(db, id) {
      Ok(r) => r,
      Err(_) => return,
    };
    if row.status == "cancelled" || row.status == "paused" {
      return;
    }
    match download_once(app, &mut row, &token).await {
      DownloadOutcome::Done => {
        row.status = "complete".to_string();
        row.completed_at = Some(util::now_ms());
        row.bytes_downloaded = row.total_bytes;
        let _ = update_row(db, &row);
        let mut item = row_to_item(db, &row);
        item.speed_bps = state.downloads.speed(id);
        emit_progress(app, &item);
        return;
      }
      DownloadOutcome::Paused => {
        // Jangan timpa status "cancelled" (user membatalkan saat task sedang jalan).
        let cur = get_row(db, id).map(|r| r.status).unwrap_or_default();
        if cur != "cancelled" {
          row.status = "paused".to_string();
          let _ = update_row(db, &row);
        }
        return;
      }
      DownloadOutcome::Failed(msg, transient) => {
        if transient && attempt < MAX_RETRIES {
          attempt += 1;
          row.status = "retrying".to_string();
          row.error_message = msg.clone();
          let _ = update_row(db, &row);
          let backoff = std::cmp::min(5u64 << (attempt - 1), 60);
          tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(backoff)) => {}
            _ = token.cancelled() => {
              let mut r2 = match get_row(db, id) { Ok(r) => r, Err(_) => return };
              r2.status = "paused".to_string();
              let _ = update_row(db, &r2);
              return;
            }
          }
          continue;
        }
        row.status = "failed".to_string();
        row.error_message = msg;
        let _ = update_row(db, &row);
        return;
      }
    }
  }
}

enum DownloadOutcome {
  Done,
  Paused,
  Failed(String, bool), // (pesan, transient?)
}

async fn download_once(app: &AppHandle, row: &mut Row, token: &CancellationToken) -> DownloadOutcome {
  let state = app.state::<crate::AppState>();
  let db = &state.db;
  let part_path = format!("{}.part", row.file_path);
  // Offset resume = ukuran file .part yang sudah ada.
  let mut offset: u64 = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
  if row.bytes_downloaded < 0 {
    row.bytes_downloaded = 0;
  }
  if (row.bytes_downloaded as u64) < offset {
    row.bytes_downloaded = offset as i64;
  }
  if (row.bytes_downloaded as u64) > offset {
    // File .part hilang/diubah — mulai dari nol.
    offset = 0;
    row.bytes_downloaded = 0;
  }

  let client = match reqwest::Client::builder()
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36")
    .timeout(std::time::Duration::from_secs(3600))
    .build()
  {
    Ok(c) => c,
    Err(e) => return DownloadOutcome::Failed(e.to_string(), false),
  };

  let mut req = client.get(&row.url);
  if offset > 0 {
    req = req.header("Range", format!("bytes={offset}-"));
    let validator = if !row.etag.is_empty() { row.etag.clone() } else { row.last_modified.clone() };
    if !validator.is_empty() {
      req = req.header("If-Range", validator);
    }
  }
  let resp = match req.send().await {
    Ok(r) => r,
    Err(e) => {
      let transient = e.is_connect() || e.is_timeout() || e.is_body() || e.is_decode();
      return DownloadOutcome::Failed(format!("gagal terhubung: {e}"), transient);
    }
  };
  let status = resp.status();
  // Validasi resume (meniru Clint): 206 = lanjut; 200/416 = restart dari nol.
  if offset > 0 {
    if status.as_u16() == 416 {
      offset = 0;
      row.bytes_downloaded = 0;
      let _ = std::fs::remove_file(&part_path);
    } else if !status.is_success() && status.as_u16() != 206 {
      let transient = status.is_server_error();
      return DownloadOutcome::Failed(format!("server menjawab HTTP {}", status.as_u16()), transient);
    } else if status.as_u16() == 200 {
      // Server mengabaikan Range (atau validator tidak cocok) — restart dari nol.
      offset = 0;
      row.bytes_downloaded = 0;
      let _ = std::fs::remove_file(&part_path);
    }
  }
  if !status.is_success() {
    let transient = status.is_server_error();
    return DownloadOutcome::Failed(format!("server menjawab HTTP {}", status.as_u16()), transient);
  }
  if status.as_u16() == 206 {
    row.resumable = true;
  }
  if let Some(len) = resp.content_length() {
    row.total_bytes = offset as i64 + len as i64;
  } else if row.total_bytes == 0 {
    row.total_bytes = offset as i64;
  }
  if let Some(etag) = resp.headers().get("etag").and_then(|v| v.to_str().ok()) {
    if !etag.starts_with("W/") {
      row.etag = etag.to_string();
    }
  }
  if let Some(lm) = resp.headers().get("last-modified").and_then(|v| v.to_str().ok()) {
    row.last_modified = lm.to_string();
  }
  if resp.headers().get("accept-ranges").and_then(|v| v.to_str().ok()) == Some("bytes") {
    row.resumable = true;
  }
  row.status = "downloading".to_string();
  let _ = update_row(db, row);

  let mut file = match OpenOptions::new().create(true).append(true).open(&part_path).await {
    Ok(f) => f,
    Err(e) => return DownloadOutcome::Failed(format!("gagal membuka file: {e}"), false),
  };
  // Bila restart dari nol, pastikan file kosong.
  if offset == 0 {
    if let Err(e) = file.set_len(0).await {
      return DownloadOutcome::Failed(format!("gagal menyiapkan file: {e}"), false);
    }
  }
  let mut stream = resp.bytes_stream();
  let mut downloaded: u64 = offset;
  let mut last_emit = std::time::Instant::now();
  let mut last_checkpoint = std::time::Instant::now();
  let mut window_start = std::time::Instant::now();
  let mut window_bytes: u64 = 0;
  let mut cancelled_pause = false;
  loop {
    tokio::select! {
      _ = token.cancelled() => {
        cancelled_pause = true;
        break;
      }
      chunk = stream.next() => {
        match chunk {
          Some(Ok(bytes)) => {
            if let Err(e) = file.write_all(&bytes).await {
              return DownloadOutcome::Failed(format!("gagal menulis file: {e}"), false);
            }
            downloaded += bytes.len() as u64;
            window_bytes += bytes.len() as u64;
            row.bytes_downloaded = downloaded as i64;
            let elapsed = window_start.elapsed();
            if elapsed.as_millis() >= 500 {
              let bps = (window_bytes as f64 / elapsed.as_secs_f64()) as i64;
              state.downloads.set_speed(row.id, bps);
              window_start = std::time::Instant::now();
              window_bytes = 0;
            }
            if last_emit.elapsed().as_millis() >= 250 {
              last_emit = std::time::Instant::now();
              let mut item = row_to_item(db, row);
              item.speed_bps = state.downloads.speed(row.id);
              emit_progress(app, &item);
            }
            if last_checkpoint.elapsed().as_secs() >= 2 {
              last_checkpoint = std::time::Instant::now();
              let _ = update_row(db, row);
              let _ = file.sync_data().await;
            }
          }
          Some(Err(e)) => {
            let transient = e.is_connect() || e.is_timeout() || e.is_body() || e.is_decode();
            return DownloadOutcome::Failed(format!("transfer terputus: {e}"), transient);
          }
          None => break,
        }
      }
    }
  }
  let _ = file.sync_all().await;
  drop(file);
  if cancelled_pause {
    // Pause: checkpoint progres terakhir, biarkan file .part.
    let _ = update_row(db, row);
    return DownloadOutcome::Paused;
  }
  // Selesai: verifikasi ukuran bila server memberinya.
  if row.total_bytes > 0 && downloaded as i64 != row.total_bytes {
    return DownloadOutcome::Failed(
      format!("ukuran tidak cocok: diterima {} dari {} byte", downloaded, row.total_bytes),
      true,
    );
  }
  row.bytes_downloaded = downloaded as i64;
  row.total_bytes = downloaded as i64;
  // Promote .part -> file akhir (meniru Clint promotePartFile).
  if let Err(e) = std::fs::rename(&part_path, &row.file_path) {
    // Rename lintas volume bisa gagal — fallback salin + hapus.
    if std::fs::copy(&part_path, &row.file_path).is_err() {
      return DownloadOutcome::Failed(format!("gagal memindahkan file: {e}"), false);
    }
    let _ = std::fs::remove_file(&part_path);
  }
  let _ = update_row(db, row);
  DownloadOutcome::Done
}

pub fn pause_download(db: &Db, mgr: &DownloadManager, id: i64) -> Result<(), String> {
  let row = get_row(db, id)?;
  // Meniru Clint: tolak pause bila tidak resumable dan sudah ada byte terunduh.
  if (row.status == "downloading" || row.status == "connecting" || row.status == "retrying")
    && !row.resumable
    && row.bytes_downloaded > 0
    && row.total_bytes > 0
  {
    return Err("unduhan ini tidak bisa dilanjutkan (server tidak mendukung resume)".to_string());
  }
  if let Some(tok) = mgr.tokens.lock().unwrap().get(&id) {
    tok.cancel();
  }
  if row.status == "queued" {
    set_status(db, id, "paused", "")?;
  }
  Ok(())
}

pub fn resume_download(db: &Db, mgr: &DownloadManager, app: &AppHandle, id: i64) -> Result<(), String> {
  let row = get_row(db, id)?;
  if row.status != "paused" && row.status != "failed" {
    return Err(format!("unduhan berstatus {} tidak bisa dilanjutkan", row.status));
  }
  set_status(db, id, "queued", "")?;
  try_dequeue(db, mgr, app);
  Ok(())
}

pub fn cancel_download(db: &Db, mgr: &DownloadManager, id: i64) -> Result<(), String> {
  let row = get_row(db, id)?;
  if let Some(tok) = mgr.tokens.lock().unwrap().get(&id) {
    tok.cancel();
  }
  let part_path = format!("{}.part", row.file_path);
  let _ = std::fs::remove_file(&part_path);
  set_status(db, id, "cancelled", "")?;
  Ok(())
}

pub fn remove_download(db: &Db, mgr: &DownloadManager, id: i64, delete_file: bool) -> Result<(), String> {
  let row = get_row(db, id)?;
  if row.status == "downloading" || row.status == "connecting" || row.status == "retrying" {
    cancel_download(db, mgr, id)?;
  }
  if delete_file {
    let _ = std::fs::remove_file(&row.file_path);
    let _ = std::fs::remove_file(format!("{}.part", row.file_path));
  }
  let conn = db.conn.lock().map_err(|e| e.to_string())?;
  conn.execute("DELETE FROM downloads WHERE id = ?1", rusqlite::params![id]).map_err(|e| e.to_string())?;
  Ok(())
}

/// Pulihkan status saat start (meniru Clint `RECOVERABLE_STATUSES`): download yang
/// tertinggal di status aktif saat aplikasi ditutup -> antre lagi; .part tetap ada.
pub fn recover_on_startup(db: &Db) {
  let conn = match db.conn.lock() {
    Ok(c) => c,
    Err(_) => return,
  };
  let _ = conn.execute(
    "UPDATE downloads SET status = 'queued', error_message = '' WHERE status IN ('connecting','downloading','retrying')",
    [],
  );
}

pub fn open_file(path: &str) -> Result<(), String> {
  #[cfg(windows)]
  {
    std::process::Command::new("explorer")
      .arg(format!("/select,{path}"))
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  #[cfg(not(windows))]
  {
    std::process::Command::new("xdg-open")
      .arg(path)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  Ok(())
}

pub fn open_folder(path: &str) -> Result<(), String> {
  let dir = Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
  #[cfg(windows)]
  {
    std::process::Command::new("explorer")
      .arg(dir)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  #[cfg(not(windows))]
  {
    std::process::Command::new("xdg-open")
      .arg(dir)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  Ok(())
}
