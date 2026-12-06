//! Script kosmetik Quiver Guard — diinjeksikan ke semua frame tiap tab via
//! `initialization_script_for_all_frames` (jalan sebelum dokumen di-parse).
//! Meniru Clint `quiver_guard_cosmetic.js`: ambil resource kosmetik dari Rust
//! (`url_cosmetic_resources`), sembunyikan selector, jalankan scriptlet,
//! lalu generic-hide class/id inkremental. Laporan judul hanya dari frame utama.

/// Hasilkan script untuk satu tab (TAB_ID disisipkan supaya Rust bisa
/// memvalidasi laporan judul berasal dari webview tab itu sendiri).
pub fn script(tab_id: &str) -> String {
  let safe_id: String = tab_id
    .chars()
    .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
    .collect();
  format!(
    r#"(function() {{
  if (window.__alderCosmetic) return;
  window.__alderCosmetic = true;
  var TAB_ID = "{safe_id}";
  function invoke(cmd, args) {{
    return new Promise(function(resolve) {{
      var tries = 0;
      (function attempt() {{
        if (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) {{
          window.__TAURI__.core.invoke(cmd, args).then(resolve, function() {{ resolve(null); }});
        }} else if (tries++ < 100) {{
          setTimeout(attempt, 50);
        }} else {{
          resolve(null);
        }}
      }})();
    }});
  }}
  // --- Laporan judul (hanya frame utama; URL address bar TIDAK dari sini,
  // --- melainkan dari event engine Rust — anti spoofing URL) ---
  function reportTitle() {{
    if (window.top !== window) return;
    invoke("tab_event", {{ tab_id: TAB_ID, title: document.title || "", url: "", loading: false }});
  }}
  if (document.title) reportTitle();
  new MutationObserver(reportTitle).observe(document.documentElement || document, {{ childList: true, subtree: true }});
  document.addEventListener("DOMContentLoaded", reportTitle);
  // --- Kosmetik: hide selector + scriptlet + generic hide ---
  var styleEl = null;
  function ensureStyle() {{
    if (!styleEl) {{
      styleEl = document.createElement("style");
      styleEl.setAttribute("data-alder-cosmetic", "1");
      (document.head || document.documentElement).appendChild(styleEl);
    }}
    return styleEl;
  }}
  function addSelectors(selectors) {{
    if (!selectors || !selectors.length) return;
    var css = selectors.map(function(s) {{ return s + "{{display:none!important}}"; }}).join("\n");
    ensureStyle().textContent += "\n" + css;
  }}
  var genericDone = false;
  function applyCosmetic() {{
    var url = location.href;
    invoke("get_cosmetic_resources", {{ url: url }}).then(function(res) {{
      if (!res) return;
      addSelectors(res.hide_selectors);
      if (res.injected_script) {{
        try {{ new Function(res.injected_script)(); }} catch (e) {{}}
      }}
      if (!res.generichide && !genericDone) {{
        genericDone = true;
        setTimeout(collectGeneric, 300);
      }}
    }});
  }}
  function collectGeneric() {{
    var classes = new Set(), ids = new Set();
    document.querySelectorAll("[class],[id]").forEach(function(el) {{
      if (el.className && typeof el.className === "string") {{
        el.className.split(/\s+/).forEach(function(c) {{ if (c) classes.add(c); }});
      }}
      if (el.id) ids.add(el.id);
    }});
    if (!classes.size && !ids.size) return;
    invoke("get_hidden_selectors", {{
      classes: Array.from(classes).slice(0, 500),
      ids: Array.from(ids).slice(0, 500),
      exceptions: []
    }}).then(function(selectors) {{ addSelectors(selectors || []); }});
  }}
  if (document.readyState === "loading") {{
    document.addEventListener("DOMContentLoaded", applyCosmetic);
  }} else {{
    applyCosmetic();
  }}
  setTimeout(applyCosmetic, 1500);
}})();
"#
  )
}
