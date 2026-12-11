-- Open… (rex-mods open unit)
--
-- A palette action for Rex: the focused terminal's changed files, its
-- repo's markdown and the file paths printed in it; the pick opens in the
-- editor at its line (code) or the default app (markdown). All the rules
-- live in rxo; this file only asks and opens.
--
-- Loaded from ~/.config/rex/init.lua by the line install.sh adds:
--   package.path = "<rex-mods>/?.lua;" .. package.path
--   require("open.rex.open").setup{ paths = "<rex-mods>/open/rex/paths.lua" }
-- paths.lua (written by install.sh) has the absolute paths of rxo (a binary) and
-- rex, so nothing depends on the Rex server's PATH.

local M = {}

local TERMINAL = "com.superlogical.terminal"
local here = (debug.getinfo(1, "S").source:match("^@(.*/)") or "./")

local paths_file = here .. "paths.lua"

---@return rexmods.Paths
local function load_paths()
  local ok, p = pcall(dofile, paths_file)
  if not ok or type(p) ~= "table" or not p.rxo then
    error("rex-mods: run install.sh in the rex-mods folder first (open/rex/paths.lua is missing)", 0)
  end
  return p
end

-- Run rxo with --json; its answer as a table, or an error the palette shows.
---@param args string[]
---@param timeout? number
---@return table
local function rxo(args, timeout)
  local p = load_paths()
  local argv = { p.rxo }
  for _, a in ipairs(args) do argv[#argv + 1] = a end
  argv[#argv + 1] = "--json"
  local env = { PATH = p.path }
  if p.rex then env.REX_BIN = p.rex end
  local r, err = rex.exec(argv, { timeout = timeout or 10, env = env })
  if not r then error("rxo didn't start: " .. tostring(err), 0) end
  if r.timed_out then error("rxo " .. args[1] .. " took too long; try again", 0) end
  local out = rex.json.decode(r.stdout or "")
  if not r.ok then
    local msg = (type(out) == "table" and out.error) or (r.stderr ~= "" and r.stderr) or ("rxo " .. args[1] .. " failed")
    error(msg, 0)
  end
  if type(out) ~= "table" then error("rxo " .. args[1] .. " gave no answer", 0) end
  return out
end

local function from_url(p)
  if p and p:match("^file://") then
    p = p:gsub("^file://[^/]*", ""):gsub("%%(%x%x)", function(h) return string.char(tonumber(h, 16)) end)
  end
  return p
end

-- The focused terminal's folder; refuses a terminal on another host (its
-- files aren't on this machine).
---@param ctx rex.Ctx
local function focused_cwd(ctx)
  if not ctx.block_id then return nil end
  local view = rex.session.view{}
  local status = rex.call("server.status", {})
  if view and status and status.host_id then
    for _, w in ipairs(view.windows or {}) do
      for _, l in ipairs(w.layers or {}) do
        for _, b in ipairs(l.blocks or {}) do
          if b.block_id == ctx.block_id and b.host_id and b.host_id ~= status.host_id then
            error("This terminal is on another host; Open… works from a terminal on this machine", 0)
          end
        end
      end
    end
  end
  local pwd = rex.block.call(TERMINAL, "pwd", { block_id = ctx.block_id })
  if pwd and pwd.pwd and pwd.pwd ~= "" then return from_url(pwd.pwd) end
  local proc = rex.block.call(TERMINAL, "process", { block_id = ctx.block_id })
  if proc and proc.foreground and proc.foreground.cwd then return proc.foreground.cwd end
  return nil
end

-- The label of the tab holding the focused terminal, or nil.
---@param ctx rex.Ctx
local function tab_label(ctx)
  local ok, view = pcall(rex.session.view, {})
  for _, w in ipairs((ok and view and view.windows) or {}) do
    for _, l in ipairs(w.layers or {}) do
      for _, b in ipairs(l.blocks or {}) do
        if b.block_id == ctx.block_id then return w.label end
      end
    end
  end
  return nil
end

-- rex.ui.pick has no sections, so the sources are rows: the All view starts
-- with one row per source ("Changed  4"); picking one re-opens the pick
-- with only that source, under a "← All" row. All views come from the one
-- rxo list answer.
local SOURCES = {
  { kind = "changed", name = "Changed", icon = "branch" },
  { kind = "markdown", name = "Markdown", icon = "document" },
  { kind = "screen", name = "On screen", icon = "terminal" },
}

local function row(it)
  return { id = it.id, title = it.title, subtitle = (it.subtitle ~= "" and it.subtitle) or nil,
    detail = (it.detail ~= "" and it.detail) or nil, icon = it.icon }
end

-- A source row's subtitle: what it compares with, or what a pick does
-- (on another device, s.remote: it opens there, in whatever opens it).
function M.source_subtitle(s, kind)
  local there = s.remote and ("opens on " .. (s.device or "that device")) or nil
  local by = there or (s.editor and ("opens in " .. s.editor)) or "opens in its default app"
  if kind == "screen" then return (s.editor and not there) and (by .. " at the line") or by end
  if not s.root then return "not in a git repo" end
  if kind == "changed" then return (s.base and s.base.label) or by end
  return there or "opens in its default app"
end
local source_subtitle = M.source_subtitle

-- The rows of a view: "all", or one source's kind.
function M.view_items(s, view)
  local items = {}
  if view == "all" then
    for _, src in ipairs(SOURCES) do
      local n = (s.counts and s.counts[src.kind]) or 0
      items[#items + 1] = { id = "tab:" .. src.kind, title = src.name .. "  " .. n, subtitle = source_subtitle(s, src.kind), icon = src.icon }
    end
    for _, src in ipairs(SOURCES) do
      for _, it in ipairs(s.items or {}) do if it.kind == src.kind then items[#items + 1] = row(it) end end
    end
  else
    items[1] = { id = "tab:all", title = "← All", subtitle = "Changed, Markdown and On screen" }
    for _, it in ipairs(s.items or {}) do if it.kind == view then items[#items + 1] = row(it) end end
  end
  return items
end

-- Short, like ⌘W, the view first (the phone's title chip keeps only the
-- start): "main", "Changed · main"; "Open…" outside a repo. On another
-- device (s.remote) the tab's label instead of the folder: Rex acts on the
-- session's active tab, which may not be the one the phone shows.
function M.view_title(s, view, tab)
  local src_name
  for _, src in ipairs(SOURCES) do if src.kind == view then src_name = src.name end end
  local name = (s.remote and tab and tab ~= "") and tab or s.name
  if name then return src_name and (src_name .. " · " .. name) or name end
  return src_name or "Open…"
end
local view_title = M.view_title

-- Ask until a file is picked: its item, or nil when cancelled. args.picks
-- (ids, comma-separated) answers instead of a person, for tests; the views
-- shown are returned too.
local function choose(s, args, tab)
  local queue = {}
  if args.picks then for id in tostring(args.picks):gmatch("[^,]+") do queue[#queue + 1] = id end end
  local by_id = {}
  for _, it in ipairs(s.items or {}) do by_id[it.id] = it end
  local shown, view = {}, "all"
  while true do
    local items = M.view_items(s, view)
    local title = view_title(s, view, tab)
    local ids, sources = {}, {}
    for _, it in ipairs(items) do
      ids[#ids + 1] = it.id
      local src = it.id:match("^tab:(.+)$")
      if src and src ~= "all" then sources[src] = it.subtitle or "" end
    end
    shown[#shown + 1] = { title = title, ids = ids, sources = sources }
    local picked
    if args.picks then
      picked = table.remove(queue, 1)
    else
      picked = rex.ui.pick{ title = title, placeholder = s.remote and "Files" or "Filter files", confirm = "Open", items = items }
    end
    if picked == nil or type(picked) ~= "string" then return nil, shown end
    local src = picked:match("^tab:(.+)$")
    if not src then
      local it = by_id[picked]
      if not it then error("Nothing to open for " .. picked, 0) end
      return it, shown
    end
    view = src
  end
end

---@param ctx rex.Ctx
---@param args? table<string, any>
local function run(ctx, args)
  args = args or {}
  local cwd = args.cwd or focused_cwd(ctx) or os.getenv("HOME") or "/"
  local list = { "list", "--cwd", cwd }
  if ctx.session_id and ctx.block_id then
    list[#list + 1] = "--session"; list[#list + 1] = ctx.session_id
    list[#list + 1] = "--block"; list[#list + 1] = ctx.block_id
  end
  -- The app that asked (a key or palette press): another device's picks open there.
  local asked = ctx.client_id and (ctx.origin == "key" or ctx.origin == "palette")
  if asked then list[#list + 1] = "--client"; list[#list + 1] = ctx.client_id end
  local s = rxo(list, 9)
  local it, shown = choose(s, args, asked and tab_label(ctx) or nil)
  if not it then return { views = shown } end
  local open = { "open", it.path, "--kind", it.kind }
  if it.line then open[#open + 1] = "--line"; open[#open + 1] = tostring(math.floor(it.line)) end
  if it.col then open[#open + 1] = "--col"; open[#open + 1] = tostring(math.floor(it.col)) end
  if ctx.client_id then open[#open + 1] = "--client"; open[#open + 1] = ctx.client_id end
  if ctx.session_id and ctx.block_id then
    open[#open + 1] = "--session"; open[#open + 1] = ctx.session_id
    open[#open + 1] = "--block"; open[#open + 1] = ctx.block_id
  end
  local r = rxo(open, 12)
  -- The phone refused it: say it's in a pane (and how to close it).
  if not args.picks then require("shared.rex.common").notice(r, "document") end
  return { path = r.path, how = r.how, editor = r.editor, views = shown }
end

-- No key: ⌘E (work) is the key now, and this stays an action in the
-- command palette, its args as before. opts.key binds one here instead;
-- opts.paths: this unit's paths.lua (a chunk loaded from init.lua has no
-- file source to find it by).
function M.setup(opts)
  opts = opts or {}
  if opts.paths then paths_file = opts.paths end
  rex.action{
    name = "open_file",
    title = "Open…",
    description = "Open a changed file, a markdown file or a path printed in the terminal, in the editor at its line",
    keywords = "open file changed markdown md plan spec screen path editor zed",
    category = "Files",
    args = { cwd = "string?", picks = "string?" },
    run = run,
  }
  if opts.key then rex.bind(opts.key, "open_file") end
end

return M
