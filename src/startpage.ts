// Halaman awal Alder Browser (alder://beranda) — berjalan di webview tab.
// Command istimewa diizinkan karena URL halaman ini tauri://localhost/startpage.html
// (guard Rust: pemanggil halaman awal dianggap tepercaya).
import { invoke } from "@tauri-apps/api/core";

interface StartpageData {
  recent: { query: string; title: string }[];
  bookmarks: { url: string; title: string }[];
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c] ?? c));
}

function renderList(el: HTMLElement, items: { url: string; title: string }[]) {
  if (!items.length) {
    el.innerHTML = '<li class="empty">Belum ada.</li>';
    return;
  }
  el.innerHTML = items
    .map(
      (it) =>
        `<li><a href="#" data-url="${esc(it.url)}">${esc(it.title || it.url)}<small>${esc(it.url)}</small></a></li>`,
    )
    .join("");
  el.querySelectorAll("a").forEach((a) => {
    a.addEventListener("click", (e) => {
      e.preventDefault();
      void invoke("startpage_navigate", { input: (a as HTMLAnchorElement).dataset.url ?? "" });
    });
  });
}

const form = document.getElementById("search-form") as HTMLFormElement;
form.addEventListener("submit", (e) => {
  e.preventDefault();
  const q = (document.getElementById("q") as HTMLInputElement).value.trim();
  if (q) void invoke("startpage_navigate", { input: q });
});

document.querySelectorAll(".links button").forEach((b) => {
  b.addEventListener("click", () => {
    void invoke("startpage_navigate", { input: (b as HTMLButtonElement).dataset.url ?? "" });
  });
});

void invoke<StartpageData>("get_startpage_data", {}).then((data) => {
  renderList(
    document.getElementById("recent")!,
    (data?.recent ?? []).map((r) => ({ url: r.query, title: r.title || r.query })),
  );
  renderList(document.getElementById("bookmarks")!, data?.bookmarks ?? []);
});
