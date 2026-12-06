// Alder Browser — chrome (tab strip + address bar) & panel (riwayat/bookmark/
// unduhan/profil/pengaturan). Satu bundle, routing berdasarkan label webview:
// `chrome` -> chrome, `panel-<nama>` -> panel.
import "./styles.css";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, displayUrl, fmtBytes, fmtSpeed, hostOf, onEvent, timeAgo, type TabInfo, type Profile, type Settings } from "./api";

const app = document.getElementById("app")!;

function el(html: string): HTMLElement {
  const t = document.createElement("template");
  t.innerHTML = html.trim();
  return t.content.firstElementChild as HTMLElement;
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c] ?? c));
}

function colorCss(c: number): string {
  return `#${(c & 0xffffff).toString(16).padStart(6, "0")}`;
}

function closeDropdowns() {
  document.querySelectorAll(".dropdown").forEach((d) => d.remove());
}
document.addEventListener("click", (e) => {
  const t = e.target as HTMLElement;
  if (!t.closest(".dropdown") && !t.closest("[data-menu]")) closeDropdowns();
});

// ============================ CHROME ============================

interface ChromeState {
  tabs: TabInfo[];
  settings: Settings | null;
  profile: Profile | null;
  bookmarked: boolean;
  shieldExcepted: boolean;
  blockedTotal: number;
}

const chromeState: ChromeState = {
  tabs: [],
  settings: null,
  profile: null,
  bookmarked: false,
  shieldExcepted: false,
  blockedTotal: 0,
};

function activeTab(): TabInfo | undefined {
  return chromeState.tabs.find((t) => t.active);
}

async function refreshChrome() {
  try {
    chromeState.tabs = await api.getTabs();
  } catch {
    chromeState.tabs = [];
  }
  try {
    chromeState.settings = await api.getSettings();
  } catch { /* abaikan */ }
  try {
    chromeState.profile = await api.getActiveProfile();
  } catch { /* abaikan */ }
  try {
    const st = await api.getAdblockStatus();
    chromeState.blockedTotal = st.blocked_total;
  } catch { /* abaikan */ }
  renderTabs();
  renderToolbar();
  await refreshBookmarkStar();
}

function renderTabs() {
  const strip = document.getElementById("tabstrip");
  if (!strip) return;
  strip.querySelectorAll(".tab").forEach((n) => n.remove());
  const newBtn = document.getElementById("new-tab-btn");
  for (const t of chromeState.tabs) {
    const tabEl = el(
      `<div class="tab${t.active ? " active" : ""}${t.pinned ? " pinned" : ""}" data-id="${esc(t.id)}" title="${esc(t.title)} — ${esc(t.url)}">
        ${t.loading ? '<span class="t-spinner"></span>' : ""}
        ${t.pinned ? '<span class="t-pin">📌</span>' : ""}
        ${t.incognito ? '<span title="Mode penyamaran">🕶️</span>' : ""}
        <span class="t-title">${esc(t.title || "Tab Baru")}</span>
        <button class="t-close" title="Tutup tab">×</button>
      </div>`,
    );
    tabEl.addEventListener("click", (e) => {
      const target = e.target as HTMLElement;
      if (target.classList.contains("t-close")) {
        e.stopPropagation();
        void api.closeTab(t.id);
        return;
      }
      void api.activateTab(t.id);
    });
    tabEl.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      closeDropdowns();
      const dd = el(`<div class="dropdown">
        <button data-act="pin">${t.pinned ? "Lepas pin tab" : "Pin tab"}</button>
        <button data-act="close-others">Tutup tab lain</button>
        <button data-act="duplicate">Duplikat tab</button>
      </div>`);
      dd.style.left = `${e.clientX}px`;
      dd.style.top = `${e.clientY}px`;
      dd.addEventListener("click", (ev) => {
        const act = (ev.target as HTMLElement).dataset.act;
        closeDropdowns();
        if (act === "pin") void api.togglePinTab(t.id);
        if (act === "duplicate") void api.createTab(t.url || null);
        if (act === "close-others") {
          void Promise.all(chromeState.tabs.filter((x) => x.id !== t.id && !x.pinned).map((x) => api.closeTab(x.id)));
        }
      });
      document.body.appendChild(dd);
    });
    if (newBtn) strip.insertBefore(tabEl, newBtn);
    else strip.appendChild(tabEl);
  }
}

function renderToolbar() {
  const t = activeTab();
  const addr = document.getElementById("addr") as HTMLInputElement | null;
  if (addr && document.activeElement !== addr) {
    addr.value = t ? displayUrl(t.url, chromeState.settings?.strip_url_scheme ?? true) : "";
  }
  const back = document.getElementById("btn-back") as HTMLButtonElement | null;
  const fwd = document.getElementById("btn-fwd") as HTMLButtonElement | null;
  if (back) back.disabled = !t?.can_go_back;
  if (fwd) fwd.disabled = !t?.can_go_forward;
  const reload = document.getElementById("btn-reload") as HTMLButtonElement | null;
  if (reload) reload.textContent = t?.loading ? "✕" : "⟳";
  const home = document.getElementById("btn-home") as HTMLButtonElement | null;
  if (home) home.style.display = chromeState.settings?.show_home_button === false ? "none" : "";
  const profileBtn = document.getElementById("profile-btn");
  if (profileBtn && chromeState.profile) {
    const dot = profileBtn.querySelector(".dot") as HTMLElement | null;
    const name = profileBtn.querySelector(".pname") as HTMLElement | null;
    if (dot) dot.style.background = colorCss(chromeState.profile.color);
    if (name) name.textContent = chromeState.profile.name;
  }
  const shield = document.getElementById("btn-shield") as HTMLButtonElement | null;
  if (shield) {
    shield.classList.toggle("on", !chromeState.shieldExcepted);
    shield.classList.toggle("off", chromeState.shieldExcepted);
    shield.title = chromeState.shieldExcepted
      ? "Quiver Guard nonaktif di situs ini — klik untuk mengaktifkan"
      : `Quiver Guard aktif — ${chromeState.blockedTotal} diblokir — klik untuk menonaktifkan di situs ini`;
  }
}

async function refreshBookmarkStar() {
  const t = activeTab();
  const star = document.getElementById("btn-star") as HTMLButtonElement | null;
  if (!star || !t || !t.url.startsWith("http")) {
    if (star) star.style.visibility = "hidden";
    chromeState.bookmarked = false;
    return;
  }
  star.style.visibility = "visible";
  try {
    chromeState.bookmarked = await api.isBookmarked(t.url);
  } catch {
    chromeState.bookmarked = false;
  }
  star.textContent = chromeState.bookmarked ? "★" : "☆";
  star.classList.toggle("on", chromeState.bookmarked);
}

async function refreshShield() {
  const t = activeTab();
  if (!t) return;
  const host = hostOf(t.url);
  if (!host) return;
  try {
    chromeState.shieldExcepted = await api.isSiteExcepted(host);
  } catch {
    chromeState.shieldExcepted = false;
  }
  renderToolbar();
}

function buildChrome() {
  app.innerHTML = `
  <div id="chrome">
    <div id="tabstrip">
      <button id="new-tab-btn" title="Tab baru (Ctrl+T)">+</button>
    </div>
    <div id="toolbar">
      <button id="btn-back" class="nav-btn" title="Kembali">←</button>
      <button id="btn-fwd" class="nav-btn" title="Maju">→</button>
      <button id="btn-reload" class="nav-btn" title="Muat ulang / Berhenti">⟳</button>
      <button id="btn-home" class="nav-btn" title="Beranda">⌂</button>
      <input id="addr" type="text" placeholder="Cari atau ketik alamat web" spellcheck="false" autocomplete="off" />
      <button id="btn-star" class="icon-btn" title="Bookmark halaman ini">☆</button>
      <button id="btn-shield" class="icon-btn" title="Quiver Guard">🛡️</button>
      <button id="profile-btn" data-menu title="Profil aktif">
        <span class="dot"></span><span class="pname">Profil</span>
      </button>
      <button id="btn-menu" class="icon-btn" data-menu title="Menu">⋮</button>
    </div>
  </div>`;

  const addr = document.getElementById("addr") as HTMLInputElement;
  addr.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      const t = activeTab();
      if (!t) return;
      const v = addr.value.trim();
      if (!v) return;
      void api.navigate(t.id, v).then(() => addr.blur());
    }
    if (e.key === "Escape") {
      addr.blur();
      renderToolbar();
    }
  });
  addr.addEventListener("focus", () => {
    const t = activeTab();
    if (t) addr.value = t.url;
    addr.select();
  });
  addr.addEventListener("blur", () => renderToolbar());

  document.getElementById("btn-back")!.addEventListener("click", () => {
    const t = activeTab();
    if (t) void api.goBack(t.id);
  });
  document.getElementById("btn-fwd")!.addEventListener("click", () => {
    const t = activeTab();
    if (t) void api.goForward(t.id);
  });
  document.getElementById("btn-reload")!.addEventListener("click", () => {
    const t = activeTab();
    if (!t) return;
    if (t.loading) void api.stopTab(t.id);
    else void api.reloadTab(t.id);
  });
  document.getElementById("btn-home")!.addEventListener("click", () => {
    const t = activeTab();
    if (t) void api.goHome(t.id);
  });
  document.getElementById("new-tab-btn")!.addEventListener("click", () => void api.createTab());
  document.getElementById("btn-star")!.addEventListener("click", async () => {
    const t = activeTab();
    if (!t) return;
    if (chromeState.bookmarked) {
      await api.removeBookmark(t.url);
    } else {
      await api.addBookmark(t.url, t.title || t.url);
    }
    await refreshBookmarkStar();
  });
  document.getElementById("btn-shield")!.addEventListener("click", async () => {
    const t = activeTab();
    if (!t) return;
    const host = hostOf(t.url);
    if (!host) return;
    await api.setSiteExcepted(host, !chromeState.shieldExcepted);
    await refreshShield();
  });

  // Menu profil
  document.getElementById("profile-btn")!.addEventListener("click", async (e) => {
    e.stopPropagation();
    closeDropdowns();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const dd = el(`<div class="dropdown"><div class="dd-head">Profil</div></div>`);
    try {
      const profiles = await api.getProfiles();
      for (const p of profiles) {
        const item = el(`<button data-id="${esc(p.id)}">
          <span class="dot" style="background:${colorCss(p.color)}"></span>
          <span style="flex:1">${esc(p.name)}${p.temporary ? " (sementara)" : ""}</span>
          ${chromeState.profile?.id === p.id ? "✓" : ""}
        </button>`);
        item.addEventListener("click", () => {
          closeDropdowns();
          void api.switchProfile(p.id).then(() => void refreshChrome());
        });
        dd.appendChild(item);
      }
    } catch { /* abaikan */ }
    const sep = el(`<div class="dd-sep"></div>`);
    dd.appendChild(sep);
    const create = el(`<button>+ Profil baru…</button>`);
    create.addEventListener("click", () => {
      closeDropdowns();
      const name = window.prompt("Nama profil baru:", "Profil Baru");
      if (name?.trim()) void api.createProfile(name.trim(), 0, false).then(() => void refreshChrome());
    });
    dd.appendChild(create);
    const manage = el(`<button>Kelola profil…</button>`);
    manage.addEventListener("click", () => {
      closeDropdowns();
      void api.openPanel("profiles");
    });
    dd.appendChild(manage);
    dd.style.right = `${window.innerWidth - rect.right}px`;
    dd.style.top = `${rect.bottom + 4}px`;
    document.body.appendChild(dd);
  });

  // Menu utama
  document.getElementById("btn-menu")!.addEventListener("click", (e) => {
    e.stopPropagation();
    closeDropdowns();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const dd = el(`<div class="dropdown">
      <button data-act="new">Tab baru</button>
      <button data-act="incognito">Tab baru (mode penyamaran)</button>
      <button data-act="reopen">Buka kembali tab tertutup</button>
      <div class="dd-sep"></div>
      <button data-act="history">Riwayat</button>
      <button data-act="bookmarks">Bookmark</button>
      <button data-act="downloads">Unduhan</button>
      <button data-act="profiles">Profil</button>
      <button data-act="settings">Pengaturan</button>
      <div class="dd-sep"></div>
      <button data-act="about">Tentang Alder</button>
    </div>`);
    dd.addEventListener("click", (ev) => {
      const act = (ev.target as HTMLElement).dataset.act;
      closeDropdowns();
      if (act === "new") void api.createTab();
      if (act === "incognito") void api.createTab(null, null, true);
      if (act === "reopen") void api.reopenClosedTab();
      if (["history", "bookmarks", "downloads", "profiles", "settings"].includes(act ?? "")) {
        void api.openPanel(act!);
      }
      if (act === "about") {
        window.alert("Alder Browser 0.1.0\nPort ClintBrowser (GPLv3) ke Windows dengan Tauri 2 + WebView2.\n\n© 2026 — Lisensi GPLv3. Lihat Attribution.md untuk atribusi.");
      }
    });
    dd.style.right = `${window.innerWidth - rect.right}px`;
    dd.style.top = `${rect.bottom + 4}px`;
    document.body.appendChild(dd);
  });

  // Event dari Rust
  void onEvent<TabInfo[]>("tabs-changed", (tabs) => {
    chromeState.tabs = tabs;
    renderTabs();
    renderToolbar();
    void refreshBookmarkStar();
    void refreshShield();
  });
  void onEvent<TabInfo>("tab-updated", (info) => {
    const i = chromeState.tabs.findIndex((t) => t.id === info.id);
    if (i >= 0) chromeState.tabs[i] = info;
    else chromeState.tabs.push(info);
    renderTabs();
    renderToolbar();
    if (info.active) {
      void refreshBookmarkStar();
      void refreshShield();
    }
  });
  void onEvent<{ tabId: string; url: string }>("navigation-blocked", () => {
    chromeState.blockedTotal += 1;
    renderToolbar();
  });
  void onEvent("adblock-updated", () => {
    void api.getAdblockStatus().then((st) => {
      chromeState.blockedTotal = st.blocked_total;
      renderToolbar();
    });
  });

  void refreshChrome();
}

// ============================ PANEL ============================

function panelShell(title: string): HTMLElement {
  app.innerHTML = `
  <div id="panel">
    <header>
      <h1>${esc(title)}</h1>
      <button class="close-btn" id="panel-close" title="Tutup panel">×</button>
    </header>
    <main id="panel-main"></main>
  </div>`;
  document.getElementById("panel-close")!.addEventListener("click", () => void api.closePanel());
  return document.getElementById("panel-main")!;
}

async function buildHistoryPanel() {
  const main = panelShell("Riwayat");
  const render = async (q = "") => {
    const items = await api.getHistory(q || null, 200);
    main.innerHTML = `
      <div class="toolbar-row">
        <input id="hist-q" type="search" placeholder="Cari riwayat…" value="${esc(q)}" />
        <button class="btn danger" id="hist-clear">Hapus semua</button>
      </div>
      <div id="hist-list"></div>`;
    const list = document.getElementById("hist-list")!;
    if (!items.length) {
      list.innerHTML = `<div class="empty">Belum ada riwayat.</div>`;
    } else {
      for (const it of items) {
        const row = el(`<div class="row">
          <div class="grow">
            <div class="title">${esc(it.title || it.query)}</div>
            <div class="sub">${esc(it.query)} · ${esc(timeAgo(it.timestamp))}</div>
          </div>
          <div class="actions">
            <button class="btn btn-sm" data-act="open">Buka</button>
            <button class="btn btn-sm danger" data-act="del">Hapus</button>
          </div>
        </div>`);
        row.querySelector('[data-act="open"]')!.addEventListener("click", () => void api.createTab(it.query));
        row.querySelector('[data-act="del"]')!.addEventListener("click", async () => {
          await api.deleteHistory(it.query);
          await render((document.getElementById("hist-q") as HTMLInputElement)?.value ?? "");
        });
        list.appendChild(row);
      }
    }
    (document.getElementById("hist-q") as HTMLInputElement).addEventListener("input", (e) => {
      const v = (e.target as HTMLInputElement).value;
      void render(v);
    });
    document.getElementById("hist-clear")!.addEventListener("click", async () => {
      if (window.confirm("Hapus seluruh riwayat profil ini?")) {
        await api.clearHistory();
        await render("");
      }
    });
  };
  await render("");
}

async function buildBookmarksPanel() {
  const main = panelShell("Bookmark");
  let currentFolder: number | null = null;
  const render = async () => {
    const [folders, marks] = await Promise.all([api.getBookmarkFolders(), api.getBookmarks(currentFolder)]);
    const curName = currentFolder === null ? "Semua (root)" : (folders.find((f) => f.id === currentFolder)?.name ?? "Folder");
    main.innerHTML = `
      <div class="toolbar-row">
        <select id="bm-folder"></select>
        <button class="btn" id="bm-new-folder">Folder baru</button>
        <button class="btn" id="bm-rename-folder">Ganti nama folder</button>
        <button class="btn danger" id="bm-del-folder">Hapus folder</button>
      </div>
      <div class="toolbar-row">
        <button class="btn" id="bm-export">Ekspor HTML</button>
        <button class="btn" id="bm-import">Impor HTML</button>
        <input type="file" id="bm-import-file" accept=".html,.htm" style="display:none" />
      </div>
      <div id="bm-list"></div>
      <textarea id="import-text" style="display:none" placeholder="Tempel HTML bookmark di sini lalu tekan Impor"></textarea>
      <div class="toolbar-row" id="import-actions" style="display:none">
        <button class="btn primary" id="bm-do-import">Impor dari teks</button>
      </div>`;
    const sel = document.getElementById("bm-folder") as HTMLSelectElement;
    sel.innerHTML = `<option value="">${esc("Semua (root)")}</option>` + folders.map((f) => `<option value="${f.id}" ${f.id === currentFolder ? "selected" : ""}>${esc(f.name)}</option>`).join("");
    sel.addEventListener("change", () => {
      currentFolder = sel.value ? Number(sel.value) : null;
      void render();
    });
    const list = document.getElementById("bm-list")!;
    const subfolders = folders.filter((f) => (f.parent_id ?? null) === currentFolder);
    for (const f of subfolders) {
      const row = el(`<div class="row">
        <div class="grow"><div class="title">📁 ${esc(f.name)}</div><div class="sub">Folder</div></div>
        <div class="actions"><button class="btn btn-sm" data-act="open">Buka</button></div>
      </div>`);
      row.querySelector('[data-act="open"]')!.addEventListener("click", () => {
        currentFolder = f.id;
        void render();
      });
      list.appendChild(row);
    }
    if (!marks.length && !subfolders.length) list.innerHTML += `<div class="empty">Belum ada bookmark di ${esc(curName)}.</div>`;
    for (const m of marks) {
      const row = el(`<div class="row">
        <div class="grow">
          <div class="title">${esc(m.title || m.url)}</div>
          <div class="sub">${esc(m.url)} · ${esc(timeAgo(m.added_at))}</div>
        </div>
        <div class="actions">
          <button class="btn btn-sm" data-act="open">Buka</button>
          <button class="btn btn-sm danger" data-act="del">Hapus</button>
        </div>
      </div>`);
      row.querySelector('[data-act="open"]')!.addEventListener("click", () => void api.createTab(m.url));
      row.querySelector('[data-act="del"]')!.addEventListener("click", async () => {
        await api.removeBookmark(m.url);
        await render();
      });
      list.appendChild(row);
    }
    document.getElementById("bm-new-folder")!.addEventListener("click", async () => {
      const name = window.prompt("Nama folder baru:");
      if (name?.trim()) {
        await api.createFolder(name.trim(), currentFolder);
        await render();
      }
    });
    document.getElementById("bm-rename-folder")!.addEventListener("click", async () => {
      if (currentFolder === null) return window.alert("Pilih folder dulu.");
      const name = window.prompt("Nama baru folder:", curName);
      if (name?.trim()) {
        await api.renameFolder(currentFolder, name.trim());
        await render();
      }
    });
    document.getElementById("bm-del-folder")!.addEventListener("click", async () => {
      if (currentFolder === null) return window.alert("Pilih folder dulu.");
      if (window.confirm(`Hapus folder "${curName}" beserta isinya?`)) {
        await api.deleteFolder(currentFolder);
        currentFolder = null;
        await render();
      }
    });
    document.getElementById("bm-export")!.addEventListener("click", async () => {
      const html = await api.exportBookmarks();
      const blob = new Blob([html], { type: "text/html" });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = "alder-bookmarks.html";
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 5000);
    });
    document.getElementById("bm-import")!.addEventListener("click", () => {
      (document.getElementById("bm-import-file") as HTMLInputElement).click();
    });
    (document.getElementById("bm-import-file") as HTMLInputElement).addEventListener("change", async (e) => {
      const f = (e.target as HTMLInputElement).files?.[0];
      if (!f) return;
      const text = await f.text();
      const n = await api.importBookmarks(text);
      window.alert(`${n} bookmark diimpor.`);
      await render();
    });
    document.getElementById("bm-do-import")!.addEventListener("click", async () => {
      const text = (document.getElementById("import-text") as HTMLTextAreaElement).value;
      const n = await api.importBookmarks(text);
      window.alert(`${n} bookmark diimpor.`);
      await render();
    });
  };
  await render();
}

async function buildDownloadsPanel() {
  const main = panelShell("Unduhan");
  const statusLabel = (d: { status: string; error_message: string }): string =>
    ({ queued: "Antre", connecting: "Menghubungkan…", downloading: "Mengunduh", retrying: "Mencoba lagi…", paused: "Jeda", complete: "Selesai", failed: `Gagal: ${d.error_message}`, cancelled: "Dibatalkan" }[d.status] ?? d.status);
  const render = async () => {
    const items = await api.getDownloads();
    const settings = await api.getSettings();
    main.innerHTML = `
      <div class="toolbar-row">
        <input id="dl-url" type="text" placeholder="Tempel URL file…" />
        <button class="btn primary" id="dl-add">Unduh</button>
      </div>
      <p class="note" style="color:var(--muted);font-size:13px;margin-bottom:12px">Folder unduhan: ${esc(settings.download_dir)} · maks ${settings.download_concurrent_limit} bersamaan</p>
      <div id="dl-list"></div>`;
    const list = document.getElementById("dl-list")!;
    if (!items.length) list.innerHTML = `<div class="empty">Belum ada unduhan.</div>`;
    for (const d of items) {
      const pct = d.total_bytes > 0 ? Math.round((d.bytes_downloaded / d.total_bytes) * 100) : 0;
      const row = el(`<div class="row" data-id="${d.id}">
        <div class="grow">
          <div class="title">${esc(d.filename)}</div>
          <div class="sub">${esc(statusLabel(d))} · ${esc(fmtBytes(d.bytes_downloaded))}${d.total_bytes > 0 ? ` / ${esc(fmtBytes(d.total_bytes))} (${pct}%)` : ""}${d.status === "downloading" && d.speed_bps > 0 ? ` · ${esc(fmtSpeed(d.speed_bps))}` : ""}</div>
          ${d.total_bytes > 0 ? `<div class="progress"><div style="width:${pct}%"></div></div>` : ""}
          <div class="sub">${esc(d.url)}</div>
        </div>
        <div class="actions">
          ${d.status === "downloading" || d.status === "connecting" || d.status === "retrying" ? `<button class="btn btn-sm" data-act="pause">Jeda</button>` : ""}
          ${d.status === "paused" || d.status === "failed" ? `<button class="btn btn-sm primary" data-act="resume">Lanjut</button>` : ""}
          ${d.status === "complete" ? `<button class="btn btn-sm" data-act="open">Buka file</button><button class="btn btn-sm" data-act="folder">Buka folder</button>` : ""}
          ${(d.status === "downloading" || d.status === "queued" || d.status === "paused") ? `<button class="btn btn-sm danger" data-act="cancel">Batal</button>` : ""}
          <button class="btn btn-sm danger" data-act="remove">Hapus</button>
        </div>
      </div>`);
      const act = (a: string) => row.querySelector(`[data-act="${a}"]`);
      act("pause")?.addEventListener("click", () => void api.pauseDownload(d.id).catch((e) => window.alert(String(e))));
      act("resume")?.addEventListener("click", () => void api.resumeDownload(d.id).catch((e) => window.alert(String(e))));
      act("cancel")?.addEventListener("click", () => void api.cancelDownload(d.id));
      act("open")?.addEventListener("click", () => void api.openDownloadFile(d.id));
      act("folder")?.addEventListener("click", () => void api.openDownloadFolder(d.id));
      act("remove")?.addEventListener("click", async () => {
        const del = window.confirm(`Hapus entri ini? File di disk ${d.status === "complete" ? "ikut dihapus bila Anda setuju" : "tidak ikut dihapus"}.`);
        if (!del) return;
        const delFile = d.status === "complete" ? window.confirm("Hapus juga file di disk?") : false;
        await api.removeDownload(d.id, delFile);
        await render();
      });
      list.appendChild(row);
    }
    document.getElementById("dl-add")!.addEventListener("click", async () => {
      const url = (document.getElementById("dl-url") as HTMLInputElement).value.trim();
      if (!url) return;
      try {
        await api.addDownload(url);
        await render();
      } catch (e) {
        window.alert(String(e));
      }
    });
  };
  await render();
  void onEvent("downloads-changed", () => void render());
  void onEvent("download-progress", (d: { id: number; bytes_downloaded: number; total_bytes: number; speed_bps: number }) => {
    const row = main.querySelector(`[data-id="${d.id}"]`);
    if (!row) return;
    const pct = d.total_bytes > 0 ? Math.round((d.bytes_downloaded / d.total_bytes) * 100) : 0;
    const bar = row.querySelector(".progress > div") as HTMLElement | null;
    if (bar) bar.style.width = `${pct}%`;
    const sub = row.querySelector(".sub") as HTMLElement | null;
    if (sub) sub.textContent = `Mengunduh · ${fmtBytes(d.bytes_downloaded)}${d.total_bytes > 0 ? ` / ${fmtBytes(d.total_bytes)} (${pct}%)` : ""}${d.speed_bps > 0 ? ` · ${fmtSpeed(d.speed_bps)}` : ""}`;
  });
}

async function buildProfilesPanel() {
  const main = panelShell("Profil");
  const render = async () => {
    const [profiles, active] = await Promise.all([api.getProfiles(), api.getActiveProfile()]);
    main.innerHTML = `
      <p class="note" style="color:var(--muted);margin-bottom:12px">Setiap profil punya cookie, login, dan data situs sendiri (WebView2 named profile). Profil sementara dihapus otomatis bila tidak ada tab tersisa.</p>
      <div class="toolbar-row">
        <input id="pf-name" type="text" placeholder="Nama profil baru" />
        <label style="display:flex;align-items:center;gap:6px"><input id="pf-temp" type="checkbox" /> Sementara</label>
        <button class="btn primary" id="pf-create">Buat profil</button>
      </div>
      <div id="pf-list"></div>`;
    const list = document.getElementById("pf-list")!;
    for (const p of profiles) {
      const row = el(`<div class="row">
        <span class="dot" style="width:14px;height:14px;border-radius:50%;background:${colorCss(p.color)};flex:none"></span>
        <div class="grow">
          <div class="title">${esc(p.name)} ${p.id === active.id ? '<span class="badge green">Aktif</span>' : ""} ${p.temporary ? '<span class="badge orange">Sementara</span>' : ""}</div>
          <div class="sub">${esc(p.id)}</div>
        </div>
        <div class="actions">
          ${p.id !== active.id ? `<button class="btn btn-sm primary" data-act="switch">Aktifkan</button>` : ""}
          <button class="btn btn-sm" data-act="rename">Ganti nama</button>
          <label class="btn btn-sm" style="display:flex;align-items:center">Warna <input type="color" data-act="color" value="${colorCss(p.color)}" style="border:none;padding:0;width:24px;height:18px;background:none" /></label>
          <button class="btn btn-sm" data-act="clear">Hapus data</button>
          ${p.id !== "default" ? `<button class="btn btn-sm danger" data-act="delete">Hapus</button>` : ""}
        </div>
      </div>`);
      const act = (a: string) => row.querySelector(`[data-act="${a}"]`);
      act("switch")?.addEventListener("click", async () => { await api.switchProfile(p.id); await render(); });
      act("rename")?.addEventListener("click", async () => {
        const name = window.prompt("Nama baru profil:", p.name);
        if (name?.trim()) { await api.renameProfile(p.id, name.trim()); await render(); }
      });
      act("color")?.addEventListener("change", async (e) => {
        const v = (e.target as HTMLInputElement).value;
        const num = parseInt(v.slice(1), 16) | 0xff000000;
        await api.setProfileColor(p.id, num >>> 0);
        await render();
      });
      act("clear")?.addEventListener("click", async () => {
        if (window.confirm(`Hapus data browsing profil "${p.name}" (cookie, riwayat, bookmark)?`)) {
          await api.clearProfileData(p.id);
          await render();
        }
      });
      act("delete")?.addEventListener("click", async () => {
        if (window.confirm(`Hapus profil "${p.name}" beserta datanya?`)) {
          await api.deleteProfile(p.id);
          await render();
        }
      });
      list.appendChild(row);
    }
    document.getElementById("pf-create")!.addEventListener("click", async () => {
      const name = (document.getElementById("pf-name") as HTMLInputElement).value.trim();
      if (!name) return window.alert("Isi nama profil dulu.");
      const temp = (document.getElementById("pf-temp") as HTMLInputElement).checked;
      await api.createProfile(name, 0, temp);
      await render();
    });
  };
  await render();
}

async function buildSettingsPanel() {
  const main = panelShell("Pengaturan");
  const settings = await api.getSettings();
  const [adblock, exceptions] = await Promise.all([api.getAdblockStatus(), api.getSiteExceptions()]);
  main.innerHTML = `
  <section><h2>Pencarian</h2>
    <div class="field"><label>Mesin pencari<span class="desc">Dipakai untuk kata kunci di address bar.</span></label>
      <select id="s-search_engine">
        <option value="duckduckgo">DuckDuckGo</option>
        <option value="google">Google</option>
        <option value="brave">Brave</option>
        <option value="ecosia">Ecosia</option>
      </select></div>
    <div class="field"><label>Saran pencarian</label>
      <select id="s-search_suggestions">
        <option value="duckduckgo">DuckDuckGo</option>
        <option value="google">Google</option>
        <option value="brave">Brave</option>
        <option value="none">Tidak ada</option>
      </select></div>
  </section>
  <section><h2>Beranda</h2>
    <div class="field"><label>Halaman beranda</label>
      <select id="s-homepage">
        <option value="alder">Halaman awal Alder</option>
        <option value="search_engine">Beranda mesin pencari</option>
        <option value="custom">URL kustom</option>
      </select></div>
    <div class="field"><label>URL beranda kustom</label>
      <input id="s-homepage_custom_url" type="text" style="width:260px" placeholder="https://…" /></div>
  </section>
  <section><h2>Privasi &amp; keamanan</h2>
    <div class="field"><label>Hanya HTTPS<span class="desc">Naikkan http:// ke https:// otomatis (kecuali localhost/IP).</span></label><input id="s-https_only" type="checkbox" /></div>
    <div class="field"><label>Do Not Track</label><input id="s-do_not_track" type="checkbox" /></div>
    <div class="field"><label>Global Privacy Control</label><input id="s-global_privacy_control" type="checkbox" /></div>
    <div class="field"><label>Blokir cookie pihak ketiga</label><input id="s-block_third_party_cookies" type="checkbox" /></div>
    <div class="field"><label>JavaScript aktif</label><input id="s-javascript_enabled" type="checkbox" /></div>
  </section>
  <section><h2>Tampilan</h2>
    <div class="field"><label>Posisi address bar</label>
      <select id="s-address_bar_position">
        <option value="top">Atas</option>
        <option value="bottom">Bawah</option>
      </select></div>
    <div class="field"><label>Sembunyikan skema URL<span class="desc">Tampilkan tanpa https:// di address bar.</span></label><input id="s-strip_url_scheme" type="checkbox" /></div>
    <div class="field"><label>Tampilkan tombol Beranda</label><input id="s-show_home_button" type="checkbox" /></div>
  </section>
  <section><h2>Unduhan</h2>
    <div class="field"><label>Folder unduhan</label><input id="s-download_dir" type="text" style="width:260px" /></div>
    <div class="field"><label>Unduhan bersamaan (maks)</label><input id="s-download_concurrent_limit" type="number" min="1" max="10" style="width:80px" /></div>
  </section>
  <section><h2>Quiver Guard (adblock)</h2>
    <div class="field"><label>Quiver Guard aktif<span class="desc" id="adblock-status"></span></label><input id="s-adblock_enabled" type="checkbox" /></div>
    <div class="toolbar-row">
      <button class="btn" id="adblock-update">Perbarui daftar filter</button>
    </div>
    <div id="adblock-lists"></div>
    <h2 style="margin-top:16px">Pengecualian situs</h2>
    <p class="note">Quiver Guard tidak aktif di situs-situs ini.</p>
    <div id="adblock-exceptions"></div>
  </section>
  <section><h2>Tentang</h2>
    <p class="note">Alder Browser 0.1.0 — port ClintBrowser (GPLv3) ke Windows, Tauri 2 + WebView2. Lihat Attribution.md.</p>
  </section>`;

  const set = (id: string, value: string | boolean) => {
    const elx = document.getElementById(id) as HTMLInputElement | HTMLSelectElement;
    if (elx instanceof HTMLInputElement && elx.type === "checkbox") elx.checked = value as boolean;
    else elx.value = String(value);
  };
  set("s-search_engine", settings.search_engine);
  set("s-search_suggestions", settings.search_suggestions);
  set("s-homepage", settings.homepage);
  set("s-homepage_custom_url", settings.homepage_custom_url);
  set("s-https_only", settings.https_only);
  set("s-do_not_track", settings.do_not_track);
  set("s-global_privacy_control", settings.global_privacy_control);
  set("s-block_third_party_cookies", settings.block_third_party_cookies);
  set("s-javascript_enabled", settings.javascript_enabled);
  set("s-address_bar_position", settings.address_bar_position);
  set("s-strip_url_scheme", settings.strip_url_scheme);
  set("s-show_home_button", settings.show_home_button);
  set("s-download_dir", settings.download_dir);
  set("s-download_concurrent_limit", String(settings.download_concurrent_limit));
  set("s-adblock_enabled", settings.adblock_enabled);

  const bind = (id: string, key: string) => {
    const elx = document.getElementById(id) as HTMLInputElement | HTMLSelectElement;
    elx.addEventListener("change", () => {
      const v = elx instanceof HTMLInputElement && elx.type === "checkbox" ? String(elx.checked) : elx.value;
      void api.setSetting(key, v);
    });
  };
  for (const [id, key] of [
    ["s-search_engine", "search_engine"], ["s-search_suggestions", "search_suggestions"],
    ["s-homepage", "homepage"], ["s-homepage_custom_url", "homepage_custom_url"],
    ["s-https_only", "https_only"], ["s-do_not_track", "do_not_track"],
    ["s-global_privacy_control", "global_privacy_control"],
    ["s-block_third_party_cookies", "block_third_party_cookies"],
    ["s-javascript_enabled", "javascript_enabled"],
    ["s-address_bar_position", "address_bar_position"],
    ["s-strip_url_scheme", "strip_url_scheme"], ["s-show_home_button", "show_home_button"],
    ["s-download_dir", "download_dir"], ["s-download_concurrent_limit", "download_concurrent_limit"],
  ] as const) bind(id, key);

  (document.getElementById("s-adblock_enabled") as HTMLInputElement).addEventListener("change", (e) => {
    void api.setAdblockEnabled((e.target as HTMLInputElement).checked);
  });
  document.getElementById("adblock-status")!.textContent =
    adblock.engine_ready
      ? `Engine siap — ${adblock.rule_count.toLocaleString("id-ID")} aturan, ${adblock.blocked_total} diblokir.`
      : "Engine belum siap — daftar filter belum diunduh (fail-open). Tekan 'Perbarui daftar filter'.";
  document.getElementById("adblock-update")!.addEventListener("click", async (e) => {
    const btn = e.currentTarget as HTMLButtonElement;
    btn.disabled = true;
    btn.textContent = "Mengunduh…";
    try {
      const st = await api.updateFilterLists();
      window.alert(`Daftar filter diperbarui — ${st.rule_count.toLocaleString("id-ID")} aturan aktif.`);
      await buildSettingsPanel();
    } catch (err) {
      window.alert(`Gagal memperbarui: ${String(err)}`);
      btn.disabled = false;
      btn.textContent = "Perbarui daftar filter";
    }
  });
  const listsEl = document.getElementById("adblock-lists")!;
  for (const l of adblock.lists) {
    const row = el(`<div class="field">
      <label>${esc(l.name)}<span class="desc">${esc(l.url)}${l.downloaded ? ` · ${l.rule_count.toLocaleString("id-ID")} aturan` : " · belum diunduh"}</span></label>
      <input type="checkbox" ${l.enabled ? "checked" : ""} />
    </div>`);
    row.querySelector("input")!.addEventListener("change", (e) => {
      void api.setFilterListEnabled(l.id, (e.target as HTMLInputElement).checked);
    });
    listsEl.appendChild(row);
  }
  const excEl = document.getElementById("adblock-exceptions")!;
  if (!exceptions.length) excEl.innerHTML = `<div class="empty">Tidak ada pengecualian.</div>`;
  for (const h of exceptions) {
    const row = el(`<div class="row">
      <div class="grow"><div class="title">${esc(h)}</div></div>
      <div class="actions"><button class="btn btn-sm danger">Hapus</button></div>
    </div>`);
    row.querySelector("button")!.addEventListener("click", async () => {
      await api.setSiteExcepted(h, false);
      await buildSettingsPanel();
    });
    excEl.appendChild(row);
  }
}

// ============================ ROUTER ============================

const label = getCurrentWebview().label;
if (label === "chrome") {
  buildChrome();
} else if (label.startsWith("panel-")) {
  const name = label.slice("panel-".length);
  if (name === "history") void buildHistoryPanel();
  else if (name === "bookmarks") void buildBookmarksPanel();
  else if (name === "downloads") void buildDownloadsPanel();
  else if (name === "profiles") void buildProfilesPanel();
  else if (name === "settings") void buildSettingsPanel();
  else {
    app.innerHTML = `<div style="padding:24px">Panel tidak dikenal: ${esc(name)}</div>`;
  }
} else {
  app.innerHTML = `<div style="padding:24px">Webview tidak dikenal: ${esc(label)}</div>`;
}
