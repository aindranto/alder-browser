//! Adblock lapis jaringan (Windows-only): WebView2 `WebResourceRequested`.
//!
//! Dipasang per webview tab via `Webview::with_webview` ->
//! `PlatformWebview::controller()` + `environment()`. Pola yang sama dengan
//! handler custom-protocol internal wry (wry mendaftarkan handler-nya sendiri
//! untuk skema `tauri://`; handler ini hanya menangani `http(s)://`, jadi
//! keduanya bisa hidup berdampingan — WebView2 mendukung banyak handler).
//!
//! RUNTIME BELUM TERVERIFIKASI (tidak ada Windows di sini) —
//! `cargo check --target x86_64-pc-windows-msvc` hanya membuktikan kode ini
//! ter-type-check. Lihat spesifikasi §2.4 & §8.

#![cfg(windows)]

use tauri::{AppHandle, Manager, Webview};
use webview2_com::{
  take_pwstr, WebResourceRequestedEventHandler,
  Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL, ICoreWebView2_22,
  },
};
use windows::core::{HSTRING, Interface, PWSTR};

fn context_to_request_type(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
  let v = ctx.0;
  if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE.0 {
    "image"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT.0 {
    "script"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET.0 {
    "stylesheet"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT.0 {
    "font"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA.0 {
    "media"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST.0 {
    "xmlhttprequest"
  } else if v == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT.0 {
    "document"
  } else {
    "other"
  }
}

/// Pasang intersepsi `WebResourceRequested` pada satu webview tab.
/// Dipanggil tepat setelah `add_child` membuat webview.
pub fn install_network_block(app: &AppHandle, webview: &Webview) {
  let app_for_handler = app.clone();
  let _ = webview.with_webview(move |platform| {
    let controller = platform.controller();
    let env = platform.environment();
    let Ok(webview2) = (unsafe { controller.CoreWebView2() }) else {
      return;
    };
    // Filter "*" + semua context (meniru contoh resmi Microsoft WebView2Browser).
    // Pakai API baru bila runtime mendukung (shared worker/iframe), fallback API lama.
    let filter = HSTRING::from("*");
    match webview2.cast::<ICoreWebView2_22>() {
      Ok(webview22) => {
        let _ = unsafe {
          webview22.AddWebResourceRequestedFilterWithRequestSourceKinds(
            &filter,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
          )
        };
      }
      Err(_) => {
        let _ = unsafe { webview2.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) };
      }
    }

    let env_for_handler = env.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
      let Some(args) = args else {
        return Ok(());
      };
      let request = unsafe { args.Request()? };
      let uri = {
        let mut uri_pwstr = PWSTR::null();
        unsafe { request.Uri(&mut uri_pwstr)? };
        take_pwstr(uri_pwstr)
      };
      // Hanya http(s) — skema kustom (tauri://, alder://, data:, blob:) tidak disentuh,
      // supaya tidak mengganggu handler internal wry.
      if !uri.starts_with("http://") && !uri.starts_with("https://") {
        return Ok(());
      }
      let method = {
        let mut m = PWSTR::null();
        unsafe { request.Method(&mut m)? };
        take_pwstr(m)
      };
      // Source URL = URL top-level webview (dari sender), fallback URL request sendiri.
      let source_url = sender
        .and_then(|s| {
          let mut p = PWSTR::null();
          unsafe { s.Source(&mut p) }.ok().map(|_| take_pwstr(p))
        })
        .unwrap_or_else(|| uri.clone());
      let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT(0);
      unsafe { args.ResourceContext(&mut ctx)? };
      let request_type = context_to_request_type(ctx);

      let state = app_for_handler.state::<crate::AppState>();
      if !state.db.get_setting_bool("adblock_enabled") {
        return Ok(());
      }
      let Some(host) = crate::util::host_of(&uri) else {
        return Ok(());
      };
      if !state.adblock.is_active_for(&state.db, true, &host) {
        return Ok(());
      }
      let Some(outcome) = state.adblock.check(&uri, &source_url, request_type, &method) else {
        return Ok(());
      };
      if outcome.block {
        // Respons kosong 403 (meniru Clint BlockedResponse).
        // $redirect tanpa resource bundle berperilaku sebagai blokir (lihat adblock.rs).
        let response = unsafe {
          env_for_handler.CreateWebResourceResponse(None, 403, &HSTRING::from("Blocked"), &HSTRING::from(""))
        }?;
        unsafe { args.SetResponse(&response)? };
      } else if let Some(rewritten) = outcome.rewritten_url {
        // $removeparam: arahkan request ke URL hasil rewrite.
        unsafe { request.SetUri(&HSTRING::from(rewritten))? };
      }
      Ok(())
    }));
    let mut token: i64 = 0;
    let _ = unsafe { webview2.add_WebResourceRequested(&handler, &mut token) };
  });
}
