//! Utilitas murni Alder Browser: format URL, mesin pencari, identifier profil.
//! Logika ini meniru ClintBrowser (`MainUiDelegate.formatUrl`,
//! `CustomSearchEngine`) tanpa dependensi Android.

use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// Hasil format input address bar.
pub fn format_url(input: &str, search_url_for: &dyn Fn(&str) -> String) -> String {
  let input = input.trim();
  if input.is_empty() {
    return String::new();
  }
  if input.starts_with("alder://")
    || input.starts_with("http://")
    || input.starts_with("https://")
  {
    return input.to_string();
  }
  if !input.contains(' ') && input.contains('.') {
    // IP literal -> http, sisanya https (meniru Clint).
    if input.split('.').all(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty()) {
      return format!("http://{input}");
    }
    return format!("https://{input}");
  }
  search_url_for(input)
}

/// URL pencarian untuk query, berdasarkan id mesin pencari Clint.
/// `custom:<id>` memakai template yang disimpan (mengandung `{query}`).
pub fn search_url_for(engine_id: &str, query: &str, custom_templates: &[(String, String)]) -> String {
  let encoded = urlencoding(query);
  match engine_id {
    "google" => format!("https://www.google.com/search?q={encoded}"),
    "brave" => format!("https://search.brave.com/search?q={encoded}"),
    "ecosia" => format!("https://www.ecosia.org/search?q={encoded}"),
    id if id.starts_with("custom:") => {
      let wanted = &id["custom:".len()..];
      for (cid, template) in custom_templates {
        if cid == wanted && template.contains("{query}") {
          return template.replace("{query}", &encoded);
        }
      }
      format!("https://duckduckgo.com/?q={encoded}")
    }
    _ => format!("https://duckduckgo.com/?q={encoded}"),
  }
}

/// URL beranda mesin pencari.
pub fn search_home_url_for(engine_id: &str) -> String {
  match engine_id {
    "google" => "https://www.google.com".to_string(),
    "brave" => "https://search.brave.com".to_string(),
    "ecosia" => "https://www.ecosia.org".to_string(),
    _ => "https://duckduckgo.com".to_string(),
  }
}

fn urlencoding(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  for b in s.bytes() {
    match b {
      b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
      b' ' => out.push_str("%20"),
      _ => out.push_str(&format!("%{b:02X}")),
    }
  }
  out
}

/// Host dari URL, atau None bila bukan URL absolut.
pub fn host_of(url: &str) -> Option<String> {
  url::Url::parse(url).ok()?.host_str().map(|h| h.to_string())
}

/// Apakah URL ini halaman hasil mesin pencari (tidak dicatat ke history — meniru Clint).
pub fn is_search_engine_url(url: &str, custom_hosts: &[String]) -> bool {
  let Some(host) = host_of(url) else {
    return false;
  };
  let host = host.to_ascii_lowercase();
  if matches!(
    host.as_str(),
    "duckduckgo.com" | "duck.com" | "ddg.gg" | "search.brave.com" | "google.com" | "www.google.com" | "ecosia.org" | "www.ecosia.org"
  ) {
    return true;
  }
  custom_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host))
}

/// Hapus parameter pelacak dari URL (meniru pref `strip_tracking_params` Clint).
pub fn strip_tracking_params(url: &str) -> String {
  let Ok(mut parsed) = url::Url::parse(url) else {
    return url.to_string();
  };
  if parsed.query().is_none() {
    return url.to_string();
  }
  let kept: Vec<(String, String)> = parsed
    .query_pairs()
    .filter(|(k, _)| {
      let k = k.as_ref();
      !(k.starts_with("utm_")
        || matches!(k, "fbclid" | "gclid" | "gclsrc" | "dclid" | "msclkid" | "mc_cid" | "mc_eid" | "_ga"))
    })
    .map(|(k, v)| (k.into_owned(), v.into_owned()))
    .collect();
  parsed.set_query(None);
  if !kept.is_empty() {
    let q: Vec<String> = kept
      .iter()
      .map(|(k, v)| format!("{}={}", urlencoding(k), urlencoding(v)))
      .collect();
    parsed.set_query(Some(&q.join("&")));
  }
  parsed.to_string()
}

/// 16 byte pertama SHA-256("alder-browser-profile:"+id) — `profile_identifier` Tauri 2.13.
/// Deterministik dari ID profile yang tersimpan di DB (tidak ada file rahasia tambahan).
pub fn profile_identifier_bytes(profile_id: &str) -> [u8; 16] {
  let mut hasher = Sha256::new();
  hasher.update(b"alder-browser-profile:");
  hasher.update(profile_id.as_bytes());
  let digest = hasher.finalize();
  let mut out = [0u8; 16];
  out.copy_from_slice(&digest[..16]);
  out
}

/// Folder Download OS (`%USERPROFILE%\Downloads` di Windows, `~/Downloads` di Linux).
pub fn default_download_dir() -> PathBuf {
  dirs::download_dir()
    .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
    .unwrap_or_else(|| PathBuf::from("Downloads"))
}

pub fn now_ms() -> i64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_millis() as i64)
    .unwrap_or(0)
}

/// Nama file yang aman dari URL (tanpa karakter terlarang Windows).
pub fn filename_from_url(url: &str) -> String {
  let mut name = url::Url::parse(url)
    .ok()
    .and_then(|u| {
      u.path_segments()
        .and_then(|mut s| s.next_back().map(|x| x.to_string()))
    })
    .unwrap_or_else(|| "unduhan".to_string());
  if name.is_empty() || name == "/" {
    name = "unduhan".to_string();
  }
  // Decode %XX sederhana + buang query.
  name = name.split('?').next().unwrap_or("unduhan").to_string();
  let decoded: String = percent_decode(&name);
  let cleaned: String = decoded
    .chars()
    .map(|c| {
      if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32 {
        '_'
      } else {
        c
      }
    })
    .collect();
  let cleaned = cleaned.trim_matches('.').trim().to_string();
  if cleaned.is_empty() {
    "unduhan".to_string()
  } else {
    cleaned
  }
}

fn percent_decode(s: &str) -> String {
  let bytes = s.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' && i + 2 < bytes.len() {
      if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
        out.push(v);
        i += 3;
        continue;
      }
    }
    out.push(bytes[i]);
    i += 1;
  }
  String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn format_url_meniru_clint() {
    let search = |q: &str| search_url_for("duckduckgo", q, &[]);
    assert_eq!(format_url("https://example.com", &search), "https://example.com");
    assert_eq!(format_url("example.com", &search), "https://example.com");
    assert_eq!(format_url("192.168.1.1", &search), "http://192.168.1.1");
    assert_eq!(
      format_url("cara membuat kopi", &search),
      "https://duckduckgo.com/?q=cara%20membuat%20kopi"
    );
    assert_eq!(format_url("alder://beranda", &search), "alder://beranda");
  }

  #[test]
  fn search_engines() {
    assert_eq!(
      search_url_for("google", "kopi", &[]),
      "https://www.google.com/search?q=kopi"
    );
    assert_eq!(
      search_url_for("brave", "kopi", &[]),
      "https://search.brave.com/search?q=kopi"
    );
    let custom = vec![("abc".to_string(), "https://cari.contoh/?q={query}".to_string())];
    assert_eq!(
      search_url_for("custom:abc", "kopi susu", &custom),
      "https://cari.contoh/?q=kopi%20susu"
    );
    assert_eq!(
      search_url_for("custom:tidak-ada", "kopi", &custom),
      "https://duckduckgo.com/?q=kopi"
    );
  }

  #[test]
  fn strip_tracking() {
    let u = strip_tracking_params("https://contoh.com/a?utm_source=x&fbclid=1&p=2");
    assert_eq!(u, "https://contoh.com/a?p=2");
    assert_eq!(
      strip_tracking_params("https://contoh.com/a?p=2"),
      "https://contoh.com/a?p=2"
    );
  }

  #[test]
  fn profile_identifier_deterministik() {
    let a = profile_identifier_bytes("default");
    let b = profile_identifier_bytes("default");
    let c = profile_identifier_bytes("p1234567890ab");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(a.len(), 16);
  }

  #[test]
  fn filename_dari_url() {
    assert_eq!(filename_from_url("https://contoh.com/file/Arsip%20Besar.zip?x=1"), "Arsip Besar.zip");
    assert_eq!(filename_from_url("https://contoh.com/"), "unduhan");
    assert_eq!(filename_from_url("bukan url"), "unduhan");
  }
}

/// URL logis halaman awal (ditampilkan di address bar & disimpan di DB).
pub const STARTPAGE_LOGICAL: &str = "alder://beranda";

/// URL web nyata halaman awal: file `startpage.html` dari bundle frontend
/// (Vite multi-page), diserve Tauri sebagai `tauri://localhost/startpage.html`
/// (di Windows: `http://tauri.localhost/startpage.html`).
/// Protokol kustom `alder://` TIDAK dipakai untuk memuat halaman — di Windows
/// Tauri memetakan skema kustom ke `http://<skema>.localhost/`, sehingga URL
/// engine tidak pernah berbentuk `alder://...`. `alder://beranda` hanya URL
/// logis untuk tampilan/penyimpanan.
pub fn startpage_web_url() -> String {
  "tauri://localhost/startpage.html".to_string()
}

/// Terjemahkan URL logis -> URL yang dimuat webview.
pub fn to_web_url(logical: &str) -> String {
  if logical == STARTPAGE_LOGICAL {
    startpage_web_url()
  } else {
    logical.to_string()
  }
}

/// Terjemahkan URL engine -> URL logis (untuk address bar / history / DB).
pub fn to_logical_url(web: &str) -> String {
  if web == "tauri://localhost/startpage.html" || web == "http://tauri.localhost/startpage.html" {
    STARTPAGE_LOGICAL.to_string()
  } else {
    web.to_string()
  }
}

/// Apakah URL ini halaman awal (logis atau web)?
pub fn is_startpage(url: &str) -> bool {
  url == STARTPAGE_LOGICAL || to_logical_url(url) == STARTPAGE_LOGICAL
}
