# Attribution — Alder Browser

Alder Browser adalah **port** dari proyek open-source berikut, dengan
perubahan besar (rewrite idiomatik ke Tauri 2 + WebView2). Lisensi hasil
port: **GNU General Public License v3.0** (lihat `LICENSE`).

## ClintBrowser (sumber utama)

- **Proyek:** ClintBrowser — browser Android
- **Repo:** https://github.com/jhaiian/ClintBrowser
- **Pembuat:** jhaiian
- **Lisensi asli:** GPLv3
- **Versi yang di-port:** v1.2.7-r2 (commit `705404f`)
- Yang diadaptasi: perilaku tab, format penyimpanan history/bookmark/settings,
  model profil, download manager (Range/If-Range), dan arsitektur Quiver Guard
  (daftar filter, compile engine, cosmetic resources, scriptlet).
- **Nama "Clint", logo, dan aset branding ClintBrowser adalah trademark dan
  TIDAK dipakai** — produk ini memakai nama dan ikon sendiri (Alder, daun alder).

## QuiverGuard / adblock-rust

- Engine adblock memakai crate Rust **`adblock` 0.13.3** (Brave adblock-rust),
  versi yang sama dengan native QuiverGuard di ClintBrowser.
- **Daftar filter** (URL sama dengan ClintBrowser):
  EasyList, EasyPrivacy, Fanboy Annoyances, AdGuard Mobile/Base/Annoyances,
  uBlock filters (+ Privacy, Badware, Quick fixes, Unbreak), Peter Lowe's list.
  Daftar-daftar ini milik pembuatnya masing-masing; Alder hanya mengunduh dan
  mengompilasinya secara lokal di perangkat pengguna.

## Tauri

- Dibangun dengan [Tauri 2.13](https://v2.tauri.app/) + WebView2
  (Microsoft Edge WebView2 Runtime).
- Arsitektur multiwebview mengikuti pola Tauri 2.13 (`profile_identifier`,
  `add_child`, `WebviewBuilder`); template awal merujuk struktur proyek
  Kang-Muse (proyek Tauri 2 lain milik pembuat yang sama) — Kang-Muse
  **bukan** nama produk ini dan tidak ada hubungannya dengan Alder Browser.

## Ikon

Ikon daun alder dibuat baru untuk proyek ini (bukan logo Clint, Kang-Muse,
atau Omega).
