-- Links… (rex-mods quick-links unit)
--
-- A palette action for Rex: the focused terminal's PR (or its failing CI
-- run), Linear issue or project, preview, your links, the repo, the dev
-- servers the tab's terminals listen on and the URLs on its screen; re-run
-- failed checks, open the folder in your editor. A URL opens with macOS
-- open on this Mac, `rex open` in an app on another device (ql open). All
-- the rules live in ql; this file only gathers, asks and opens.
--
-- Loaded from ~/.config/rex/init.lua by the lines install.sh adds:
--   package.path = "<rex-mods>/?.lua;" .. package.path
--   require("quick-links.rex.quick-links").setup{ paths = "<rex-mods>/quick-links/rex/paths.lua" }
local common = require("shared.rex.common")

local M = {}
local paths_file

local function ql(args, timeout, stdin)
  return common.cli(common.load_paths(paths_file, "quick-links"), "ql", args, timeout, stdin)
end

local SCREEN_BYTES = 131072 -- the end of the scrollback searched for URLs

---@param ctx rex.Ctx
local function method(ctx, block_id, m, a)
  local ok, r = pcall(rex.call, "block.method", { session_id = ctx.session_id, block_id = block_id, method = m, args = a or {} })
  return ok and r or nil
end

-- The focused terminal's screen and the end of its scrollback, as text.
---@param ctx rex.Ctx
local function screen_text(ctx)
  local first = method(ctx, ctx.block_id, "format", { trim = true, unwrap = true, max_bytes = 4096 })
  if not first then return "" end
  if not first.id or not first.total then return first.content or "" end
  local from = math.max(0, first.total - SCREEN_BYTES)
  local rest = method(ctx, ctx.block_id, "blob_read", { id = first.id, offset = from, max_bytes = SCREEN_BYTES })
  return (rest and rest.data) or first.content or ""
end

-- The ports replies of every terminal in the tab.
---@param ctx rex.Ctx
---@param window_id string
local function tab_ports(ctx, window_id)
  local out = {}
  local ok, view = pcall(rex.call, "session.view", { session_id = ctx.session_id })
  for _, w in ipairs((ok and view and view.windows) or {}) do
    if w.window_id == window_id then
      for _, l in ipairs(w.layers or {}) do
        for _, b in ipairs(l.blocks or {}) do
          if b.creator_name == common.TERMINAL then
            local r = method(ctx, b.block_id, "ports")
            if r then out[#out + 1] = r end
          end
        end
      end
    end
  end
  return out
end

---@param ctx rex.Ctx
---@param args? table<string, any>
local function run(ctx, args)
  args = args or {}
  local cwd, window_id, tab = common.focused(ctx)
  cwd = args.cwd or cwd
  window_id = args.window_id or window_id
  if not cwd then error("Open it from a terminal", 0) end
  local lq = { "links", cwd, "--stdin" }
  -- The row that changes the tab (re-run) names it.
  if tab and tab ~= "" then lq[#lq + 1] = "--tab"; lq[#lq + 1] = tab end
  -- The app that asked (a key or palette press): on another device, no
  -- rows that only act on this Mac.
  if ctx.client_id and (ctx.origin == "key" or ctx.origin == "palette") then lq[#lq + 1] = "--client"; lq[#lq + 1] = ctx.client_id end
  local extra = { ports = window_id and tab_ports(ctx, window_id) or {}, screen = ctx.block_id and screen_text(ctx) or "" }
  if #extra.ports == 0 then extra.ports = nil end
  local r = ql(lq, 8, rex.json.encode(extra))
  local items, by, ids = {}, {}, {}
  for _, it in ipairs(r.items or {}) do
    by[it.id] = it
    ids[#ids + 1] = it.id
    items[#items + 1] = { id = it.id, title = it.title, subtitle = (it.subtitle ~= "" and it.subtitle) or nil,
      detail = (it.detail ~= "" and it.detail) or nil, icon = it.icon }
  end
  local picked = args.pick
  if not picked then
    -- Lookups for this folder still on their way: rows may be missing.
    -- On another device the title is the tab's label (Rex may have picked
    -- another tab than the phone shows), with a short placeholder: the
    -- phone's title chip gets what the placeholder leaves.
    local name = (r.remote and tab and tab ~= "") and tab or r.name or "Links…"
    local title = name .. (r.loading and " · loading" or "")
    picked = rex.ui.pick{ title = title, placeholder = r.remote and "Links" or "PR, issue, preview, dev server, …", confirm = "Open", items = items }
  end
  if picked == nil then return { ids = ids } end
  local it = by[picked]
  if not it then error("No link " .. tostring(picked), 0) end
  if it.url then
    -- The app that asked opens it; one that refuses gets it on its clipboard.
    local o = ql(common.for_asker(ctx, { "open", it.url }), 15)
    common.notice(o)
    return { picked = it.id, opened = it.url, how = o.how, ids = ids }
  end
  -- From another device: once more, naming the tab, before changing it.
  if it.action and it.action ~= "edit" and r.remote
    and not common.confirm(it.title .. "?", { title = it.title, subtitle = it.subtitle, icon = it.icon }, args.pick and (args.confirm or "yes")) then
    return { picked = it.id, cancelled = true, ids = ids }
  end
  if it.action == "rerun" then ql({ "rerun", cwd }, 25)
  elseif it.action == "edit" then ql({ "edit", cwd }, 15) end
  return { picked = it.id, action = it.action, ids = ids }
end

-- No key: ⌘E (work) is the key now, and this stays an action in the
-- command palette, its args as before. opts.key binds one here instead;
-- opts.paths: this unit's paths.lua (a chunk loaded from init.lua has no
-- file source to find it by).
function M.setup(opts)
  opts = opts or {}
  paths_file = opts.paths
  rex.action{
    name = "links_open",
    title = "Links…",
    description = "Open the focused terminal's PR, CI run, Linear issue, preview, repo, dev servers or a URL on screen; re-run failed checks",
    keywords = "links pr pull request ci checks linear issue preview github rerun dev server localhost port url screen",
    category = "Git",
    args = { cwd = "string?", window_id = "string?", pick = "string?", confirm = "string?" },
    run = run,
  }
  if opts.key then rex.bind(opts.key, "links_open") end
end

return M
