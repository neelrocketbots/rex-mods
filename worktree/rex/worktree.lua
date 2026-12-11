-- Worktree: New or Open… (rex-mods worktree unit)
--
-- A palette action for Rex: from the focused terminal's repo, pick one of
-- its worktrees, one of your Linear issues, an open PR, or type a branch
-- name; wt creates the worktree when needed and opens its tab in the repo's
-- Rex session (one session per repo, one tab per worktree), and the app
-- switches to it. All the rules live in wt; this file only asks and opens.
--
-- Loaded from ~/.config/rex/init.lua by the line install.sh adds:
--   package.path = "<rex-mods>/?.lua;" .. package.path
--   require("worktree.rex.worktree").setup{ paths = "<rex-mods>/worktree/rex/paths.lua" }
-- paths.lua (written by install.sh) has the absolute paths of wt (a binary) and
-- rex, so nothing depends on the Rex server's PATH. Its path is passed in:
-- a chunk loaded from init.lua has no file source to find it by.

local M = {}
local choose

local TERMINAL = "com.superlogical.terminal"
local here = (debug.getinfo(1, "S").source:match("^@(.*/)") or "./")

local paths_file = here .. "paths.lua"

---@return rexmods.Paths
local function load_paths()
  local ok, p = pcall(dofile, paths_file)
  if not ok or type(p) ~= "table" or not p.wt then
    error("rex-mods: run install.sh in the rex-mods folder first (worktree/rex/paths.lua is missing)", 0)
  end
  return p
end

-- Run wt with --json; its answer as a table, or an error the palette shows.
---@param args string[]
---@param timeout? number
---@return table
local function wt(args, timeout)
  local p = load_paths()
  local argv = { p.wt }
  for _, a in ipairs(args) do argv[#argv + 1] = a end
  argv[#argv + 1] = "--json"
  local env = { PATH = p.path }
  if p.rex then env.REX_BIN = p.rex end
  local r, err = rex.exec(argv, { timeout = timeout or 10, env = env })
  if not r then error("wt didn't start: " .. tostring(err), 0) end
  if r.timed_out then error("wt " .. args[1] .. " took too long; try again", 0) end
  local out = rex.json.decode(r.stdout or "")
  if not r.ok then
    local msg = (type(out) == "table" and out.error) or (r.stderr ~= "" and r.stderr) or ("wt " .. args[1] .. " failed")
    error(msg, 0)
  end
  if type(out) ~= "table" then error("wt " .. args[1] .. " gave no answer", 0) end
  return out
end

local function from_url(p)
  if p and p:match("^file://") then
    p = p:gsub("^file://[^/]*", ""):gsub("%%(%x%x)", function(h) return string.char(tonumber(h, 16)) end)
  end
  return p
end

-- The focused terminal's folder; refuses a terminal on another host.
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
            error("This terminal is on another host; worktrees open from a terminal on this machine", 0)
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

-- rex.ui.pick has no sections, so the sources are rows: the All view starts
-- with one row per source ("Worktrees  10"); picking one re-opens the pick
-- with only that source, under a "← All" row. Every view takes typed text as
-- a new branch. All views come from the one suggest answer: re-opening
-- costs no wt call, and time spent picking doesn't count toward the
-- action's 30 s.
local SOURCES = {
  { kind = "worktree", name = "Worktrees", icon = "branch", what = "open its tab", confirm = "Open" },
  { kind = "issue", name = "Linear issues", icon = "tag", what = "yours, without a worktree; creates one", confirm = "Create", linear = true },
  { kind = "pr", name = "Pull requests", icon = "link", what = "yours and review requests, without a worktree; checks out the branch", confirm = "Check out", github = true },
  -- The same rows grouped by Linear project (s.projects), not repeated in All.
  { kind = "project", name = "Projects", icon = "tag", what = "worktrees grouped by Linear project", grouped = true, linear = true },
}

-- The sources this repo has: no Linear ones where it has no Linear (s.linear
-- false), no Pull requests where it has no GitHub origin (s.github false).
local function sources(s)
  local out = {}
  for _, src in ipairs(SOURCES) do
    if not (src.linear and s.linear == false) and not (src.github and s.github == false) then out[#out + 1] = src end
  end
  return out
end

local function row(it)
  return { id = it.id, title = it.title, subtitle = (it.subtitle ~= "" and it.subtitle) or nil,
    detail = (it.detail ~= "" and it.detail) or nil, icon = it.icon }
end

-- The folders of every local terminal, in any session (worktree tabs often
-- live in a session not named after the repo): { cwd, ... }.
local function terminal_cwds()
  local common = require("shared.rex.common")
  local cwds = {}
  local host = (rex.call("server.status", {}) or {}).host_id
  local ok, list = pcall(rex.call, "session.list", {})
  for _, sess in ipairs((ok and list and list.sessions) or {}) do
    local okv, view = pcall(rex.call, "session.view", { session_id = sess.session_id })
    for _, w in ipairs((okv and view and view.windows) or {}) do
      for _, l in ipairs(w.layers or {}) do
        for _, b in ipairs(l.blocks or {}) do
          if b.creator_name == TERMINAL and not (host and b.host_id and b.host_id ~= host) then
            local cwd = common.block_cwd(b.block_id, sess.session_id)
            if cwd then cwds[#cwds + 1] = cwd end
          end
        end
      end
    end
  end
  return cwds
end

local function inside(dir, path) return dir == path or dir:sub(1, #path + 1) == path .. "/" end

-- The terminals' folders, looked up once per suggest answer (every view
-- of one palette reuses them).
local function cwds_of(s)
  if not s._cwds then
    local ok, cwds = pcall(terminal_cwds)
    s._cwds = ok and cwds or {}
  end
  return s._cwds
end

-- Which of paths have a local terminal in them, in any session (a terminal
-- counts for the deepest of paths holding it, so the main checkout isn't
-- open because a worktree under it is): { [path] = true }. cwds: from
-- terminal_cwds (s's, looked up once, when not given).
function M.open_paths(s, paths, cwds)
  cwds = cwds or cwds_of(s)
  local out = {}
  for _, cwd in ipairs(cwds) do
    local best
    for _, path in ipairs(paths) do
      if inside(cwd, path) and (not best or #path > #best) then best = path end
    end
    if best then out[best] = true end
  end
  return out
end

-- Worktree rows, those with a tab marked ("tab · …") and first: here, then
-- open ones, then the rest, finished ones (done, merged) last.
function M.order_worktrees(rows, open)
  local rank = function(it)
    if it.here then return 0 end
    if it.done then return open[it.path] and 3 or 4 end
    return open[it.path] and 1 or 2
  end
  local out = {}
  for i, it in ipairs(rows) do
    local r = it
    if open[it.path] and not it.here then
      r = {}
      for k, v in pairs(it) do r[k] = v end
      r.detail = (it.detail and it.detail ~= "") and ("tab · " .. it.detail) or "tab"
    end
    out[#out + 1] = { it = r, rank = rank(it), i = i }
  end
  table.sort(out, function(a, b) if a.rank ~= b.rank then return a.rank < b.rank end return a.i < b.i end)
  local list = {}
  for _, x in ipairs(out) do list[#list + 1] = x.it end
  return list
end

-- Rows ordered and marked by which have a tab (M.order_worktrees): the
-- worktree rows among them, in their place; other rows (issues) after.
local function marked(s, list)
  local rows, paths, rest = {}, {}, {}
  for _, it in ipairs(list or {}) do
    if it.kind == "worktree" and it.path then rows[#rows + 1] = it; paths[#paths + 1] = it.path else rest[#rest + 1] = it end
  end
  local ok, open = pcall(M.open_paths, s, paths)
  local out = M.order_worktrees(rows, ok and open or {})
  for _, it in ipairs(rest) do out[#out + 1] = it end
  return out
end

-- The worktree rows of s, ordered and marked by which have a tab (looked up
-- once per suggest answer).
local function worktree_rows(s)
  if not s._ordered then
    local rows = {}
    for _, it in ipairs(s.items or {}) do if it.kind == "worktree" then rows[#rows + 1] = it end end
    s._ordered = marked(s, rows)
  end
  return s._ordered
end

-- A project's worktrees without a tab, finished ones (done, merged) left
-- out: [{ label, path }], and how many finished ones were left out.
function M.not_open(s, key)
  local v = s.projects and s.projects.views and s.projects.views[key]
  if not v or #(v.worktrees or {}) == 0 then return {}, 0 end
  local paths = {}
  for _, w in ipairs(v.worktrees) do paths[#paths + 1] = w.path end
  local open, out, done = M.open_paths(s, paths), {}, 0
  for _, w in ipairs(v.worktrees) do
    if not open[w.path] then
      if w.done then done = done + 1 else out[#out + 1] = w end
    end
  end
  return out, done
end

-- A project's view (proj:<key>): back, Open all (what isn't open and isn't
-- finished), Linear, its rows (marked and ordered as in All).
local function project_items(s, key, missing, done)
  local v = (s.projects and s.projects.views and s.projects.views[key]) or { items = {} }
  local items = { { id = "tab:project", title = "← Projects" } }
  if #missing > 0 then
    local labels = {}
    for _, w in ipairs(missing) do labels[#labels + 1] = w.label end
    -- Which tabs it opens, in the subtitle (the phone's palette cuts a
    -- detail at its start): "opens KITE-44 · 2 done not shown".
    local skipped = (done or 0) > 0 and (" · " .. done .. " done not shown") or ""
    items[#items + 1] = { id = "openall:" .. key, title = "Open all worktrees",
      subtitle = "opens " .. table.concat(labels, ", ") .. skipped, icon = "plus" }
  end
  if v.url then items[#items + 1] = { id = "linear:" .. key, title = "Open project in Linear", icon = "link" } end
  for _, it in ipairs(marked(s, v.items)) do items[#items + 1] = row(it) end
  return items
end

-- The Projects list: each project's row, then its rows marked and ordered.
local function projects_list(s)
  local out, group = {}, {}
  local function flush()
    for _, it in ipairs(marked(s, group)) do out[#out + 1] = row(it) end
    group = {}
  end
  for _, it in ipairs((s.projects and s.projects.items) or {}) do
    if it.kind == "project" then flush(); out[#out + 1] = row(it) else group[#group + 1] = it end
  end
  flush()
  return out
end

-- The rows of a view: "all", one source's kind, or a project (proj:<key>;
-- missing: its worktrees without a tab, done: finished ones left out).
function M.view_items(s, view, missing, done)
  local key = view:match("^proj:(.+)$")
  if key then return project_items(s, key, missing or {}, done) end
  if view == "project" then
    local items = { { id = "tab:all", title = "← All", subtitle = "Worktrees, Linear issues, pull requests and projects" } }
    for _, it in ipairs(projects_list(s)) do items[#items + 1] = it end
    return items
  end
  local items = {}
  local function add(it) items[#items + 1] = row(it) end
  local function of_kind(kind)
    if kind == "worktree" then for _, it in ipairs(worktree_rows(s)) do add(it) end return end
    for _, it in ipairs(s.items or {}) do if it.kind == kind then add(it) end end
  end
  if view == "all" then
    for _, src in ipairs(sources(s)) do
      -- Why it's empty or old (no key, GitHub unreachable), else what it is.
      local note = s.notes and s.notes[src.kind]
      if s.loading and s.loading[src.kind] then
        -- No answer yet (a cold cache): picking it looks again.
        items[#items + 1] = { id = "tab:" .. src.kind, title = src.name, subtitle = note or src.what, detail = "loading…", icon = "clock" }
      else
        local n = (s.counts and s.counts[src.kind]) or 0
        items[#items + 1] = { id = "tab:" .. src.kind, title = src.name .. "  " .. n, subtitle = note or src.what, icon = src.icon }
      end
    end
    for _, src in ipairs(sources(s)) do
      if not src.grouped then of_kind(src.kind) end
    end
  else
    items[1] = { id = "tab:all", title = "← All", subtitle = "Worktrees, Linear issues, pull requests and projects" }
    of_kind(view)
  end
  return items
end

local function view_title(s, view)
  local title = s.repo.name
  local key = view:match("^proj:(.+)$")
  local v = key and s.projects and s.projects.views and s.projects.views[key]
  if v then title = v.title end
  -- The view first: the phone's title chip keeps only the start.
  for _, src in ipairs(SOURCES) do
    if src.kind == view then title = src.name .. " · " .. s.repo.name end
  end
  -- A refresh is running over answers that are old (or missing): what's
  -- shown is about to change.
  if s.updating and (s.stale or s.stale == nil) then title = title .. " · updating" end
  return title
end

-- The pick's confirm button: what picking a row does. A view mixing
-- worktrees, issues and PRs (All, Projects) says Go: one pick there opens,
-- another creates or checks out.
function M.confirm_of(view)
  for _, src in ipairs(SOURCES) do if src.kind == view and src.confirm then return src.confirm end end
  return "Go"
end

-- Ask until a worktree, issue, PR or typed name is chosen: its id
-- (new:<text> for typed text), or nil when cancelled. args.picks (ids,
-- comma-separated) answers instead of a person, for tests; the views shown
-- are returned too.
---@return string? choice
---@return table shown
---@return table? used the suggest answer the pick was made from
choose = function(s, args, again)
  local queue = {}
  if args.picks then for id in tostring(args.picks):gmatch("[^,]+") do queue[#queue + 1] = id end end
  local shown, view = {}, "all"
  while true do
    local key = view:match("^proj:(.+)$")
    local missing, done
    if key then missing, done = M.not_open(s, key) end
    local items = M.view_items(s, view, missing, done)
    local title = view_title(s, view)
    local ids, details = {}, {}
    for _, it in ipairs(items) do ids[#ids + 1] = it.id; details[#details + 1] = it.detail or "" end
    shown[#shown + 1] = { title = title, ids = ids, details = details }
    local picked
    if args.picks then
      picked = table.remove(queue, 1)
      if picked and picked:match("^text:") then picked = { text = picked:sub(6) } end
    else
      picked = rex.ui.pick{ title = title, placeholder = "Issue, #PR or branch", confirm = M.confirm_of(view), items = items, allow_other = true }
    end
    if picked == nil then return nil, shown end
    if type(picked) == "table" then
      if not picked.text or picked.text:match("^%s*$") then return nil, shown end
      return "new:" .. picked.text, shown
    end
    local tab = picked:match("^tab:(.+)$")
    if not tab then return picked, shown, s end
    -- A source that was still loading (or anything while updating): ask
    -- again, from the cache the refresh has filled in since.
    if again and ((s.loading and s.loading[tab]) or s.updating) then s = again() or s end
    view = tab
  end
end

---@param ctx rex.Ctx
---@param args? table<string, any>
local function run(ctx, args)
  args = args or {}
  local cwd = args.cwd or focused_cwd(ctx) or os.getenv("HOME") or "/"
  -- The app that asked (a key or palette press): another device (the
  -- phone) gets rows for its narrow palette.
  local client = {}
  if ctx.client_id and (ctx.origin == "key" or ctx.origin == "palette") then client = { "--client", ctx.client_id } end
  local function suggest(a)
    for _, x in ipairs(client) do a[#a + 1] = x end
    return wt(a, 8)
  end
  local s = suggest({ "suggest", "--cwd", cwd })
  if not s.repo then
    if #(s.repos or {}) == 0 then error("Open it from a terminal in a repo", 0) end
    local items = {}
    for _, r in ipairs(s.repos) do items[#items + 1] = { id = r.root, title = r.name, subtitle = r.root, icon = "folder" } end
    local root = args.repo or rex.ui.pick{ title = "Worktree: which repo?", placeholder = "Filter repos", items = items }
    if root == nil then return end
    s = suggest({ "suggest", "--repo", root })
  end

  local choice, shown = args.choice, nil
  if not choice then
    local used
    choice, shown, used = choose(s, args, function()
      local ok, fresh = pcall(suggest, { "suggest", "--repo", s.repo.root, "--cwd", cwd })
      return ok and fresh or nil
    end)
    if choice == nil then return { views = shown } end
    -- The answer the pick was made from (re-asked when it was loading).
    s = used or s
  end

  -- A project's Open all: its existing worktrees without a tab, through
  -- wt open (never creating one); the app shows the first.
  local key = choice:match("^openall:(.+)$")
  if key then
    -- From another device: once more, naming the tabs, before opening them.
    if s.remote then
      local labels = {}
      for _, w in ipairs((M.not_open(s, key))) do labels[#labels + 1] = w.label end
      local common = require("shared.rex.common")
      if not common.confirm("Open " .. #labels .. " tab" .. (#labels == 1 and "" or "s") .. "?",
        { title = "Open all worktrees", subtitle = "opens " .. table.concat(labels, ", "), icon = "plus" }, args.picks and (args.confirm or "yes")) then
        return { cancelled = true, views = shown }
      end
    end
    local opened, first = {}, nil
    for _, w in ipairs((M.not_open(s, key))) do
      local o = wt({ "open", w.label, "--repo", s.repo.root }, 10)
      opened[#opened + 1] = w.label
      first = first or o
    end
    if first and first.session_id then pcall(rex.client.queue, "session.select", { session_id = first.session_id, window_id = first.window_id }) end
    return { opened = opened, views = shown }
  end
  key = choice:match("^linear:(.+)$")
  if key then
    local url = s.projects.views[key].url
    -- The app that asked opens it; one that refuses gets it on its clipboard.
    local common = require("shared.rex.common")
    local r = wt(common.for_asker(ctx, { "url", url }), 15)
    common.notice(r)
    return { url = url, how = type(r) == "table" and r.how or nil, views = shown }
  end

  -- create only fetches and adds the worktree, within a 20 s budget; setup
  -- and the agent run in the new tab. The pick's wait doesn't count toward
  -- the action's 30 s, so suggest (≤ 8 s) + create stays under it.
  local r = wt({ "create", choice, "--repo", s.repo.root, "--open", "--budget", "18" }, 21)
  local where = r.rex or {}
  if where.session_id then
    local ok = pcall(rex.client.queue, "session.select", { session_id = where.session_id, window_id = where.window_id })
    if not ok then
      return { path = r.path, created = r.created, note = (r.created and "Created " or "Opened ") .. r.label .. " - Cmd-K to go to it" }
    end
  end
  return { path = r.path, created = r.created, session_id = where.session_id, window_id = where.window_id, views = shown }
end

-- No key: ⌘E (work) is the key now, and this stays an action in the
-- command palette, its args as before. opts.key binds one here instead;
-- opts.paths: this unit's paths.lua (a chunk loaded from init.lua has no
-- file source to find it by).
function M.setup(opts)
  opts = opts or {}
  if opts.paths then paths_file = opts.paths end
  rex.action{
    name = "worktree_open",
    title = "Worktree: New or Open…",
    description = "Create or open the git worktree for a Linear issue, a PR or a branch, in its tab in the repo's session",
    keywords = "git worktree branch issue linear pr pull request",
    category = "Git",
    args = { cwd = "string?", repo = "string?", choice = "string?", picks = "string?", confirm = "string?" },
    run = run,
  }
  if opts.key then rex.bind(opts.key, "worktree_open") end
end

return M
