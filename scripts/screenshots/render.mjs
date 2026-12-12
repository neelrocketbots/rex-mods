// HTML for the screenshots: a palette (what rex.ui.pick was asked to show)
// drawn the way Rex's Mac command palette looks, and the hero: a Rex window
// with labelled tabs and the palette over its terminal.

// ◌ (CI running) is tiny in the system font: drawn in Menlo, which has it.
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c])
  .replace(/◌/g, '<span class="glyph">◌</span>');

// Rex's palette icons (custom-ui: document, folder, branch, …) as small line glyphs.
const ICONS = {
  document: '<path d="M4 1.75h5l3 3v9.5H4z"/><path d="M9 1.75v3h3M6 8.5h4M6 11h4"/>',
  folder: '<path d="M1.75 4.25a1 1 0 0 1 1-1h3.1l1.5 1.5h5.9a1 1 0 0 1 1 1v6.5a1 1 0 0 1-1 1H2.75a1 1 0 0 1-1-1z"/>',
  branch: '<circle cx="5" cy="3.5" r="1.5"/><circle cx="5" cy="12.5" r="1.5"/><circle cx="11" cy="5" r="1.5"/><path d="M5 5v6M11 6.5c0 3-6 2.5-6 4.5"/>',
  terminal: '<rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5"/><path d="M4.5 6.25 6.5 8l-2 1.75M8 10h3"/>',
  code: '<path d="M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5M9 3 7 13"/>',
  server: '<rect x="2" y="2.5" width="12" height="4.5" rx="1"/><rect x="2" y="9" width="12" height="4.5" rx="1"/><path d="M4.5 4.75h.01M4.5 11.25h.01"/>',
  database: '<ellipse cx="8" cy="3.75" rx="5" ry="1.75"/><path d="M3 3.75v8.5c0 1 2.25 1.75 5 1.75s5-.75 5-1.75v-8.5M3 8c0 1 2.25 1.75 5 1.75S13 9 13 8"/>',
  package: '<path d="M8 1.75 14 5v6l-6 3.25L2 11V5z"/><path d="M2 5l6 3.25L14 5M8 8.25v6"/>',
  globe: '<circle cx="8" cy="8" r="6"/><ellipse cx="8" cy="8" rx="2.5" ry="6"/><path d="M2 8h12"/>',
  link: '<path d="M6.75 9.25a2.75 2.75 0 0 0 3.9 0l2.1-2.1a2.75 2.75 0 0 0-3.9-3.9l-.7.7"/><path d="M9.25 6.75a2.75 2.75 0 0 0-3.9 0l-2.1 2.1a2.75 2.75 0 0 0 3.9 3.9l.7-.7"/>',
  person: '<circle cx="8" cy="5.25" r="2.75"/><path d="M2.75 14c.5-2.75 2.6-4.25 5.25-4.25S12.75 11.25 13.25 14"/>',
  tag: '<path d="M2 2.75v4.5l6.5 6.5 5-5L7 2.25H2.5z"/><circle cx="5" cy="5.25" r="1"/>',
  clock: '<circle cx="8" cy="8" r="6"/><path d="M8 4.75V8l2.25 1.5"/>',
  star: '<path d="m8 2 1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z"/>',
  gear: '<circle cx="8" cy="8" r="2.25"/><path d="M8 1.75v1.75M8 12.5v1.75M1.75 8H3.5M12.5 8h1.75M3.6 3.6l1.2 1.2M11.2 11.2l1.2 1.2M3.6 12.4l1.2-1.2M11.2 4.8l1.2-1.2"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
};
const icon = (name) => `<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">${ICONS[name] ?? ""}</svg>`;

const PAGE = (body, css) => `<!doctype html><meta charset="utf-8"><style>
html, body { margin: 0; background: transparent; }
body { font: 13px/1.25 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Helvetica Neue", sans-serif; -webkit-font-smoothing: antialiased; }
#shot { display: inline-block; padding: 28px; }
.glyph { font-family: Menlo, monospace; font-size: 1.15em; line-height: 1; }
${css}
</style><body><div id="shot">${body}</div>
<script>document.title = JSON.stringify([Math.ceil(document.getElementById("shot").getBoundingClientRect().width), Math.ceil(document.getElementById("shot").getBoundingClientRect().height)]);</script>`;

const PALETTE_CSS = `
.panel.phone { width: 375px; }
.panel { width: 660px; background: rgba(32, 33, 37, 0.97); color: #e9e9ec; border-radius: 14px; overflow: hidden;
  border: 1px solid rgba(255, 255, 255, 0.09); box-shadow: 0 24px 60px rgba(0, 0, 0, 0.45), 0 2px 8px rgba(0, 0, 0, 0.3); }
.top { display: flex; align-items: center; gap: 10px; height: 50px; padding: 0 14px; border-bottom: 1px solid rgba(255, 255, 255, 0.07); }
.chip { flex: none; padding: 4px 10px; border-radius: 7px; background: rgba(255, 255, 255, 0.09); color: #d8d9de; font-size: 12px; font-weight: 500; }
.filter { color: #74777f; font-size: 14px; }
.rows { padding: 6px; }
.row { display: flex; align-items: center; gap: 11px; height: 44px; padding: 0 10px; border-radius: 8px; }
.row.on { background: rgb(35, 66, 122); }
.ic { flex: none; width: 18px; display: flex; justify-content: center; color: #9a9ea8; }
.row.on .ic { color: #c9d6f2; }
.text { min-width: 0; flex: 1 1 auto; display: flex; flex-direction: column; gap: 2px; }
.t, .s, .d { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.t { font-size: 13.5px; color: #ececf0; }
.s { font-size: 11.5px; color: #8a8e97; }
.row.on .s { color: #a9b6d1; }
.d { flex: 0 1 auto; max-width: 52%; font-size: 12px; color: #8a8e97; text-align: right; }
.row.on .d { color: #b9c5de; }
.foot { display: flex; justify-content: flex-end; gap: 14px; padding: 8px 14px; border-top: 1px solid rgba(255, 255, 255, 0.07); color: #7c8089; font-size: 11.5px; }
.key { display: inline-block; min-width: 16px; padding: 1px 5px; margin-left: 5px; border-radius: 4px; background: rgba(255, 255, 255, 0.08); color: #b8bbc3; text-align: center; }
`;

// pick: { title, placeholder, confirm, items: [{ icon, title, subtitle, detail }] };
// selected: the highlighted row's index; limit: the rows shown (the rest
// are below the fold); phone: the iPhone's narrow palette.
function panel(pick, { selected = 0, limit = Infinity, phone = false } = {}) {
  const rows = pick.items.slice(0, limit).map((it, i) => `<div class="row${i === selected ? " on" : ""}"><div class="ic">${icon(it.icon)}</div>
<div class="text"><div class="t">${esc(it.title)}</div>${it.subtitle ? `<div class="s">${esc(it.subtitle)}</div>` : ""}</div>
${it.detail ? `<div class="d">${esc(it.detail)}</div>` : ""}</div>`).join("\n");
  return `<div class="panel${phone ? " phone" : ""}"><div class="top"><span class="chip">${esc(pick.title)}</span><span class="filter">${esc(pick.placeholder ?? "Filter")}</span></div>
<div class="rows">${rows}</div><div class="foot"><span>${esc(pick.confirm ?? "Open")}<span class="key">↩</span></span><span>Close<span class="key">esc</span></span></div></div>`;
}

export const palette = (pick, opts) => PAGE(panel(pick, opts), PALETTE_CSS);

const HERO_CSS = `
.win { width: 1200px; border-radius: 12px; overflow: hidden; border: 1px solid rgba(255, 255, 255, 0.08); box-shadow: 0 18px 40px rgba(0, 0, 0, 0.35); }
.bar { display: flex; align-items: flex-end; gap: 2px; padding: 8px 10px 0; background: #18191c; }
.tab { padding: 9px 14px 10px; border-radius: 8px 8px 0 0; color: #8f939b; font-size: 12px; white-space: nowrap; background: rgba(255, 255, 255, 0.025); }
.tab.on { background: rgb(38, 39, 43); color: #f0f0f3; }
.term { position: relative; height: 520px; background: rgb(38, 39, 43); padding: 16px 18px; box-sizing: border-box;
  font: 12px/1.6 Menlo, monospace; color: #6f737c; white-space: pre; }
.term .p { color: #9aa0ab; } .term .x { color: #b0605c; }
.win .panel { position: absolute; left: 50%; top: 48px; transform: translateX(-50%); white-space: normal;
  font: 13px/1.25 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Helvetica Neue", sans-serif; }
`;

// The README's first picture: a Rex window whose tabs carry the labels, a
// terminal's last lines behind, and ⌘E's palette over it.
// labels: left to right, the first is the focused tab; lines: [text, class?].
export function hero(labels, lines, pick, opts) {
  const term = lines.map(([t, c]) => `<span class="${c ?? ""}">${esc(t)}</span>`).join("\n");
  return PAGE(`<div class="win"><div class="bar">${labels.map((l, i) => `<div class="tab${i === 0 ? " on" : ""}">${esc(l)}</div>`).join("")}</div>
<div class="term">${term}${panel(pick, opts)}</div></div>`, PALETTE_CSS + HERO_CSS);
}
