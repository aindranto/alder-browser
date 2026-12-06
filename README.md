# Alder Browser

Browser desktop untuk **Windows 10/11 x64** — port [ClintBrowser](https://github.com/jhaiian/ClintBrowser)
(Android, GPLv3) ke **Tauri 2 + WebView2**, ditulis ulang secara idiomatik (TypeScript + Rust),
UI **Bahasa Indonesia** saja. Lisensi: **GPLv3** (lihat `LICENSE` + `Attribution.md`).

> **Nama:** Alder — pohon yang tumbuh cepat dan kuat. Nama "Clint"/logo Clint adalah
> trademark dan tidak dipakai. Nama-nama yang ditolak saat vetting: Omega Browser/OB,
> Vela, Zephyr, Wren, Meridian, Aether, Lumora, Kestrel, Corvus/Korvus, Vesper, Fathom.

## Fitur MVP Fase 1

1. **Multi-tab** — satu tab = satu child WebView (multiwebview Tauri 2.13), restore
   sesi lazy (hanya tab aktif langsung dimuat), tab tertutup maks 25 (bisa dibuka lagi),
   grup otomatis per host, pin tab.
2. **Address bar + navigasi + search** — format URL meniru Clint (domain → `https://`,
   IP → `http://`, sisanya pencarian DuckDuckGo/Google/Brave/Ecosia/kustom `{query}`),
   HTTPS-only default, strip parameter pelacak, back/forward/reload/stop/home.
3. **History + bookmark** — SQLite (URL disimpan di kolom `query`, meniru Clint),
   folder bookmark bersarang, impor/ekspor Netscape HTML.
4. **Multi-profile** — tiap profil = WebView2 named profile via Tauri 2.13
   `profile_identifier` (cookie/localStorage/IndexedDB terpisah per profil);
   profil sementara terhapus otomatis bila tak ada tab tersisa.
5. **Download dasar** — engine sendiri (reqwest + tokio): file `.part`, pause/resume
   via HTTP `Range` + `If-Range`, retry maks 5x, maks 3 bersamaan. Klik download di
   halaman ditangkap `on_download` dan dialihkan ke manager ini.
6. **Quiver Guard (adblock)** — engine Brave `adblock-rust` 0.13.3 langsung di Rust:
   EasyList + EasyPrivacy aktif default, 12 daftar bawaan, update otomatis,
   cosmetic hiding + scriptlet, pengecualian per situs, lapis jaringan WebView2
   `WebResourceRequested` (Windows-only).

## Yang BELUM ada (Fase 2, dicatat — jangan dikira sudah jadi)

Media capture HLS/DASH, userscripts, Website Blocker, tema 500 kombinasi,
multi-part download, speed limiter, download scheduler, `DownloadStarting`
natif (download file login-protected), find-in-page, translate, favicon.

Batasan yang dicatat di spesifikasi (`../files/Spesifikasi-Alder-Browser-MVP.md` §8):
adblock lapis-4 belum teruji di Windows; aturan `$redirect` berperilaku sebagai
blokir (tanpa resource bundle uBO); WebSocket tidak diblokir script kosmetik;
hapus cookie profil Default belum didukung (tidak ada API Tauri-nya di MVP);
download manager tidak memakai cookie WebView2.

## Menjalankan / build (Windows)

```powershell
npm install
npm run tauri dev          # mode dev
npm run tauri build -- --target x86_64-pc-windows-msvc --bundles msi,nsis
```

- Rust **1.92** (lihat `src-tauri/rust-toolchain.toml` + workflow CI — keduanya di-pin,
  karena action dtolnay mengabaikan `rust-toolchain.toml`).
- Node 22, npm.
- Installer MSI/NSIS mengunduh WebView2 Runtime bila belum ada
  (`webviewInstallMode` default Tauri).
- Build Windows **hanya lewat GitHub Actions** (`.github/workflows/build-windows.yml`,
  runner `windows-2025`): artefak MSI + NSIS diunggah tiap run.

## Verifikasi di Linux (VM ini)

```bash
cd src-tauri
cargo +1.92 check                                  # Linux
cargo +1.92 check --target x86_64-pc-windows-msvc # type-check Windows
cargo +1.92 test                                   # unit test (util, adblock, store)
cd .. && npm install && npm run build             # frontend (tsc + vite)
```

Hasil verifikasi terakhir: lihat
`../hidden_files/verification-2026-12-06.md`.

## Struktur

```
app/
  package.json            # alder-browser 0.1.0, @tauri-apps/api 2.13, vite 6, TS 5.9
  src/                    # frontend: main.ts (chrome + panel), api.ts, startpage.ts
  src-tauri/
    Cargo.toml            # tauri =2.13.0 (unstable), adblock =0.13.3, reqwest, tokio, rusqlite
    tauri.conf.json       # productName Alder, identifier com.agung.alder, msi+nsis
    src/
      lib.rs              # AppState, run(), setup, semua command, guard pemanggil
      tabs.rs             # multiwebview: chrome + tab-<id> + panel-*
      profiles.rs         # profile_identifier, remove_profile (Windows-only)
      adblock.rs          # engine + daftar filter + compile + cosmetic
      webview2_block.rs   # lapis jaringan (cfg windows)
      downloads.rs        # manager reqwest: Range/If-Range, retry, checkpoint
      cosmetic.rs         # script injeksi kosmetik per tab
      store.rs            # SQLite alder-browser.db (tabs/history/bookmark/dll)
      util.rs             # format_url, mesin pencari, profile_identifier_bytes
  .github/workflows/build-windows.yml
```

## Atribusi

Lihat `Attribution.md`.
