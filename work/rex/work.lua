-- Work… on ⌘E (rex-mods work unit)
--
-- One key for the tab's work: categories only (Worktrees…, Files…, PR #912…
-- or PRs…, Issues…, Open in <editor>, Links…, Copy…), each a panel of the
-- same answer that opens on its first real row and ends with the back row.
-- `work now` builds all of it, Mac and phone wording included; this file
-- gathers the tab (IDs, screen, ports, the tabs to pick from), shows views,
-- confirms when told to and hands each row's action, with the tab it was
-- made for, to `work act`. Also the ⌘W guard: for a while after install, ⌘W asks
-- once before Rex's Close.
--
-- Loaded from ~/.config/rex/init.lua by the lines install.sh adds:
--   package.path = "<rex-mods>/?.lua;" .. package.path
--   require("work.rex.work").setup{ paths = "<rex-mods>/work/rex/paths.lua" }
local common = require("shared.rex.common")

local M = {}
local paths_file

local V = 1
local SCREEN_BYTES = 65536 -- the end of the scrollback work reads paths and URLs from
-- What `work act` knows; any other type is from a newer work than this file.
local ACTS = { open_url = true, open_file = true, edit_folder = true, view_md = true, rerun = true,
  wt_open = true, wt_create = true, open_all = true, copy_url = true, run_text = true,
  claude_ask = true, claude_start = true, codex_ask = true, codex_start = true, claude_do = true,
  wt_cleanup = true, wt_remove = true, log_failed = true, pr_create = true, wt_sync = true,
  rex_split = true, rex_tab = true, rex_session = true, rex_focus = true, rex_zoom = true }
-- The rows that hand the listing they came from, and the screen, to an agent.
local AGENT = { claude_ask = true, claude_start = true, codex_ask = true, codex_start = true, claude_do = true }

-- What `work now` answers (v V): the views to show and every row by id.
---@class work.Answer
---@field v integer
---@field error? string
---@field context? string
---@field target work.Target
---@field client work.Client
---@field loading? boolean
---@field repo? work.Repo
---@field views table<string, work.View>
---@field rows table<string, work.Row>

-- The tab the rows act on.
---@class work.Target
---@field session_id? string
---@field window_id? string
---@field block_id? string
---@field label? string
---@field short? string
---@field cwd? string
---@field path? string
---@field repo_root? string
---@field branch? string

-- The app that asked.
---@class work.Repo
---@field slug? string
---@field name? string
---@field root? string
---@field linear? string
---@field editor? string

---@class work.Client
---@field id? string
---@field remote? boolean
---@field device? string

---@class work.View
---@field title string
---@field placeholder? string
---@field confirm? string
---@field rows string[] row ids, in order

---@class work.Row
---@field title string
---@field subtitle? string
---@field detail? string
---@field icon? rex.Icon
---@field confirm? string
---@field action? work.Action

-- What picking a row does: view, back, noop and target_tab stay here; the
-- rest go to `work act` as they are.
---@class work.Action
---@field type string
---@field view? string
---@field mutates? boolean
---@field confirm? { title: string, subtitle?: string, always?: boolean, long?: boolean } always: asks on the Mac too
---@field session_id? string
---@field window_id? string
---@field block_id? string
---@field repo_root? string
---@field choice? string
---@field kind? string
---@field text? string
---@field two_step? boolean
---@field phase? string
---@field token? string
---@field level? string
---@field command? string
---@field cwd? string
---@field direction? string
---@field name? string
---@field label? string
---@field in_session_id? string
---@field in_window_id? string
---@field listing? work.Answer
---@field screen? string
---@field target? work.Target

-- What `work act` answers: done ({ ok = true }) or stale ({ stale = true }),
-- both with exit 0; else failed.
---@class work.Done
---@field ok? boolean
---@field stale? boolean
---@field error? string
---@field notice? string
---@field opened? string
---@field select? { session_id?: string, window_id?: string }

---@param args string[]
---@param stdin? string
---@param timeout? number
---@return table answer
---@return integer code
local function work(args, stdin, timeout)
  local p = common.load_paths(paths_file, "work")
  local argv = { p.work }
  for _, a in ipairs(args) do argv[#argv + 1] = a end
  local env = { PATH = p.path }
  if p.rex then env.REX_BIN = p.rex end
  local r, err = rex.exec(argv, { timeout = timeout or 10, env = env, stdin = stdin })
  if not r then error("work didn't start: " .. tostring(err), 0) end
  if r.timed_out then error("work " .. args[1] .. " took too long; try again", 0) end
  local out = rex.json.decode(r.stdout or "")
  if type(out) ~= "table" then error("work " .. args[1] .. " gave no answer" .. (r.stderr ~= "" and (": " .. r.stderr) or ""), 0) end
  return out, r.code
end

local function call(session_id, block_id, m, a)
  local ok, r = pcall(rex.call, "block.method", { session_id = session_id, block_id = block_id, method = m, args = a or {} })
  return ok and r or nil
end

-- The end of a terminal's scrollback, as text.
local function screen_text(t)
  local first = call(t.session_id, t.block_id, "format", { trim = true, unwrap = true, max_bytes = 4096 })
  if not first then return "" end
  if not first.id or not first.total then return first.content or "" end
  local from = math.max(0, first.total - SCREEN_BYTES)
  local rest = call(t.session_id, t.block_id, "blob_read", { id = first.id, offset = from, max_bytes = SCREEN_BYTES })
  return (rest and rest.data) or first.content or ""
end

local function views_of(session_id)
  local ok, view = pcall(rex.call, "session.view", { session_id = session_id })
  return (ok and view and view.windows) or {}
end

-- Every tab in every session: { session_id, session, window_id, block_id (its focused terminal), label }.
local function all_tabs()
  local out = {}
  local ok, list = pcall(rex.call, "session.list", {})
  for _, s in ipairs((ok and list and list.sessions) or {}) do
    for _, w in ipairs(views_of(s.session_id)) do
      local block = w.focused_block_id
      if not block then
        for _, l in ipairs(w.layers or {}) do for _, b in ipairs(l.blocks or {}) do block = block or b.block_id end end
      end
      out[#out + 1] = { session_id = s.session_id, session = s.label or s.name or "", window_id = w.window_id, block_id = block, label = w.label or "" }
    end
  end
  return out
end

-- The tab the rows act on: the asking terminal's, or a picked one's
-- ({ session_id, window_id, block_id }). Refuses a terminal on another host.
---@param ctx rex.Ctx
---@param picked? work.Action
---@return work.Target
local function target_of(ctx, picked)
  local t = { session_id = ctx.session_id, block_id = ctx.block_id }
  if picked then t = { session_id = picked.session_id, window_id = picked.window_id, block_id = picked.block_id } end
  if not t.block_id then return t end
  local host = (rex.call("server.status", {}) or {}).host_id
  for _, w in ipairs(views_of(t.session_id)) do
    for _, l in ipairs(w.layers or {}) do
      for _, b in ipairs(l.blocks or {}) do
        if b.block_id == t.block_id then
          t.window_id, t.label = w.window_id, w.label
          if host and b.host_id and b.host_id ~= host then
            error("This terminal is on another host; ⌘E works from a terminal on this machine", 0)
          end
        end
      end
    end
  end
  t.cwd = common.block_cwd(t.block_id, t.session_id)
  return t
end

-- The ports replies of every terminal in the tab (dev servers).
local function tab_ports(t)
  local out = {}
  for _, w in ipairs(views_of(t.session_id)) do
    if w.window_id == t.window_id then
      for _, l in ipairs(w.layers or {}) do
        for _, b in ipairs(l.blocks or {}) do
          if b.creator_name == common.TERMINAL then
            local r = call(t.session_id, b.block_id, "ports")
            if r then out[#out + 1] = r end
          end
        end
      end
    end
  end
  return out
end

-- The app that asked (a key or palette press): which device. args.remote
-- (tests) stands in for an app on another device.
---@param ctx rex.Ctx
---@return work.Client
local function asker(ctx, args)
  if args.remote == "yes" then return { id = ctx.client_id or "client:test", remote = true, device = "test phone" } end
  if not (ctx.client_id and (ctx.origin == "key" or ctx.origin == "palette")) then return {} end
  local c = { id = ctx.client_id }
  local ok, list = pcall(rex.call, "client.list", {})
  for _, x in ipairs((ok and list and list.clients) or {}) do
    if x.client_id == ctx.client_id then
      local transport = x.principal and x.principal.transport
      if transport then c.remote = transport ~= "unix" end
      c.device = x.info and (x.info.label or x.info.name) or nil
    end
  end
  return c
end

---@param ctx rex.Ctx
---@param client work.Client
---@param picked? work.Action
---@return work.Answer
local function ask(ctx, args, client, picked)
  local t = target_of(ctx, picked)
  local req = { v = V, target = t, client = client, tabs = all_tabs(),
    screen = t.block_id and screen_text(t) or "", ports = t.window_id and tab_ports(t) or {} }
  if args.cwd and not picked then req.target.cwd = args.cwd end
  local a = work({ "now" }, rex.json.encode(req), 9)
  if a.error then error(a.error, 0) end
  return a
end

-- A one-row palette saying something (not under pcall: Rex refuses to show
-- a prompt from inside one). -> true when its row is picked.
---@param title string
---@param row { title: string, subtitle?: string, icon?: rex.Icon, confirm?: string }
---@param test? string
---@return boolean
local function say(title, row, test)
  if test ~= nil then return test == "yes" end
  local picked = rex.ui.pick{ title = title, confirm = row.confirm or "OK", items = { { id = "ok", title = row.title, subtitle = row.subtitle, icon = row.icon or "terminal" } } }
  return picked == "ok"
end

-- A view's rows as palette items. The first real row comes first (the
-- back row is last): order is the lever, since Rex ignores `selected`
-- without `multiple`.
---@param a work.Answer
---@param view work.View
---@return rex.PickItem[]
local function items_of(a, view)
  local items = {}
  for _, id in ipairs(view.rows or {}) do
    local r = a.rows[id] or { title = id }
    items[#items + 1] = { id = id, title = r.title, subtitle = r.subtitle, detail = r.detail, icon = r.icon }
  end
  return items
end

-- Where a panel's back row goes ("menu" for a category, its panel for a
-- sub-panel such as Done… or Older docs…).
---@param a work.Answer
---@param view work.View
---@return string
local function parent_of(a, view)
  local rows = view.rows or {}
  local last = a.rows[rows[#rows] or ""]
  if last and last.action and last.action.type == "back" then return last.action.view or "menu" end
  return "menu"
end

---@param t work.Action
---@return work.Action
local function copy_action(t)
  local o = {}
  for k, v in pairs(t) do o[k] = v end
  return o
end

-- The tabs or sessions whose label starts with what Claude heard, from Rex
-- itself (target.complete), for the tab the answer was made for.
---@param a work.Answer
---@param name string
---@param kinds string[]
local function complete(a, name, kinds)
  local ok, res = pcall(rex.call, "target.complete", { kinds = kinds, prefix = name, context = { block_id = a.target.block_id } })
  local out = {}
  if not (ok and type(res) == "table") then return out end
  for _, c in ipairs(res.completions or {}) do
    local t = c.target
    if type(t) == "table" and (t.kind == "window" or t.kind == "session") then out[#out + 1] = t end
  end
  return out
end

-- One candidate: it. Several: a small pick of them. None: nil.
---@param a work.Answer
---@param name string
---@param kinds string[]
---@param queue? string[]
---@param args table
local function resolve(a, name, kinds, queue, args)
  local found = complete(a, name, kinds)
  if #found == 0 then return nil, "No tab or session starts with “" .. name .. "”" end
  if #found == 1 then return found[1] end
  if queue then return found[tonumber(args.which) or 1] end
  local items = {}
  for i, t in ipairs(found) do items[#items + 1] = { id = tostring(i), title = t.label ~= "" and t.label or "(unnamed)", subtitle = t.where, icon = "terminal" } end
  local picked = rex.ui.pick{ title = "Which tab? “" .. name .. "”", confirm = "Go", items = items }
  return picked and found[tonumber(picked)] or nil, nil
end

-- What Do chose, as the next row to run (and the confirm that always comes
-- first), or nil and a sentence saying why nothing runs.
---@param a work.Answer
---@param r table
---@param queue? string[]
---@param args table
local function do_next(a, r, queue, args)
  local p = r.pick
  local where = a.target.short or "this tab"
  local device = a.client.remote and (" · " .. (a.client.device or "your Mac")) or ""
  if r.none or type(p) ~= "table" then return nil, (r.why and r.why ~= "") and r.why or "Claude found no row for this" end
  if p.id then
    local row = a.rows[p.id]
    if not row or not row.action or not ACTS[row.action.type] or AGENT[row.action.type] then return nil, "Claude picked a row that isn't there" end
    return { id = p.id, row = row, forced = { title = "Claude picked: " .. row.title .. " · in " .. where, subtitle = (r.why or "") .. device } }
  end
  local x = p.rex
  local act = { type = "rex_" .. tostring(x), mutates = true, cwd = p.cwd, command = p.command, direction = p.direction, name = p.name, label = p.label,
    target = { session_id = a.target.session_id, window_id = a.target.window_id, block_id = a.target.block_id, path = a.target.path, branch = a.target.branch, label = where } }
  local title, sub, icon = nil, nil, "terminal"
  local folder = (p.cwd or ""):match("([^/]+)$") or ""
  local here = (p.cwd == a.target.path) and "in its folder" or ("in " .. folder)
  if x == "split" then
    act.direction = p.direction or "right"
    if p["in"] then
      local t, why = resolve(a, p["in"], { "window" }, queue, args)
      if not t then return nil, why or "Cancelled" end
      act.in_session_id, act.in_window_id = t.session_id, t.window_id
      sub = "new pane " .. act.direction .. " of " .. (t.label or "that tab") .. ", " .. here
    else
      sub = "new pane " .. act.direction .. " of " .. where .. ", " .. here
    end
    title = p.command or "New pane"
  elseif x == "tab" then
    if p.session then
      local t, why = resolve(a, p.session, { "session" }, queue, args)
      if not t then return nil, why or "Cancelled" end
      act.session_id = t.session_id
    end
    title = p.command or p.label or "New tab"
    sub = "new tab" .. (p.label and p.command and (" “" .. p.label .. "”") or "") .. ", " .. here
  elseif x == "session" then
    title = p.name
    sub = "a new session in " .. (p.cwd or "")
  elseif x == "focus" then
    local t, why = resolve(a, p.tab, { "window", "session" }, queue, args)
    if not t then return nil, why or "Cancelled" end
    act.session_id, act.window_id = t.session_id, t.window_id
    title = t.label ~= "" and t.label or p.tab
    sub = "switch to it" .. (t.where and (" · " .. t.where) or "")
    icon = "branch"
  elseif x == "zoom" then
    title, sub = "Zoom " .. where, "fills the window; again to undo"
  else
    return nil, "Not an action I know"
  end
  local row = { title = title, subtitle = sub, icon = icon, action = act }
  return { id = "do:" .. tostring(x), row = row, forced = { title = title, subtitle = sub .. device, plain = true } }
end

local BACK = { [".."] = true, ["-"] = true, back = true }

-- A command longer than a row's title: shown whole and editable, under a
-- title that names where it runs. -> the command to run, or nil (cancelled).
-- queue (tests and rex do): the title and command are recorded in asked and
-- args.confirm answers ("no" cancels).
---@param title string
---@param value string
---@param queue? string[]
---@param args table
---@param asked table[]
---@return string?
local function edit_long(title, value, queue, args, asked)
  if queue then
    asked[#asked + 1] = { title = title, value = value }
    if args.confirm == "no" then return nil end
    return value
  end
  local edited = rex.ui.input{ title = title, value = value, confirm = "Run" }
  if not edited or edited == "" then return nil end
  return edited
end

---@param ctx rex.Ctx
---@param args? table<string, any>
local function run(ctx, args)
  args = args or {}
  local queue
  if args.picks then
    queue = {}
    for id in tostring(args.picks):gmatch("[^,]+") do queue[#queue + 1] = id end
  end
  local client = asker(ctx, args)
  local a = ask(ctx, args, client)
  local shown, acted, asked = {}, {}, {}
  local view = args.view or "menu"
  local tab -- the tab Pick a tab… chose: every later list is for it
  local next_row -- what Do chose: { id, row, forced } runs next, after its confirm
  while true do
    if a.v ~= V then
      say("Update rex-mods", { title = "Work… answered v" .. tostring(a.v) .. ", this Lua speaks v" .. V, subtitle = "run install.sh again" }, args.picks and "no")
      return { update = true, views = shown }
    end
    local id, row, forced
    if next_row then
      id, row, forced, next_row = next_row.id, next_row.row, next_row.forced, nil
    else
    local v = a.views[view] or a.views.menu
    shown[#shown + 1] = { view = view, title = v.title, ids = v.rows }
    local picked, ended
    if queue then
      picked = table.remove(queue, 1)
      if picked and picked:match("^text:") then picked = { text = picked:sub(6) } end
    else
      -- Typed text is allowed everywhere. Esc closes (Rex reports Esc and a
      -- click outside the same way, so neither can mean back).
      picked, ended = rex.ui.pick{ title = v.title, placeholder = v.placeholder, confirm = v.confirm or "Go", items = items_of(a, v), allow_other = true }
    end
    if picked == nil then return { views = shown, acted = acted, closed = ended } end
    local typed = type(picked) == "table" and (picked.text or ""):match("^%s*(.-)%s*$") or nil
    if typed and BACK[typed:lower()] then
      -- ".." or "-" that matched no row: back, as the back row would.
      id, row = "nav:back", { title = "back", action = { type = "back", view = view == "menu" and "menu" or parent_of(a, v) } }
    elseif type(picked) == "table" then
      -- Typed text no row matched, in the menu or a panel: the free-text pick
      -- (matches from this answer, then actions by the text's shape).
      local text = (picked.text or ""):match("^%s*(.-)%s*$")
      if text == "" then
        id, row = "nav:same", { title = "", action = { type = "view", view = view } }
      else
        -- Typed again in the text panel (or Find… from it): back still goes
        -- where the first text panel's did, never to itself.
        local from = view
        if (view == "text" or view == "find") and a.views.text then from = parent_of(a, a.views.text) end
        local r = work({ "text" }, rex.json.encode({ v = V, text = text, from = from, answer = a }), 9)
        if r.error then error(r.error, 0) end
        for k, x in pairs(r.rows or {}) do a.rows[k] = x end
        a.views.text = r.view
        id, row = "nav:text", { title = "", action = { type = "view", view = "text" } }
      end
    else
      id, row = picked, a.rows[picked]
    end
    end
    if not row then error("No row " .. tostring(id), 0) end
    ---@type work.Action
    local act = row.action or {}
    if act.type == "view" then view = act.view
    elseif act.type == "back" then view = act.view or "menu"
    elseif act.type == "find" then
      -- Find…: a results pick from rg or git, gh and Linear, in the same grammar.
      local r = work({ "find" }, rex.json.encode({ v = V, kind = act.kind, text = act.text, from = view, target = a.target, repo = a.repo, client = a.client }), 12)
      if r.error then error(r.error, 0) end
      for k, x in pairs(r.rows or {}) do a.rows[k] = x end
      a.views.find = r.view
      view = "find"
    elseif act.type == "target_tab" then
      -- Pick a tab…: the rows are for that tab from now on.
      tab = act
      a = ask(ctx, args, client, tab)
      view = "menu"
    elseif not ACTS[act.type] then
      say("This row needs a newer rex-mods (" .. tostring(act.type) .. ")", { title = row.title, subtitle = "run install.sh again" }, queue and "no")
      return { views = shown, acted = acted, unknown = act.type }
    else
      -- Typed text always asks; a change asks on another device (work now
      -- gives those rows a confirm naming the tab).
      local c = act.confirm
      if forced then
        -- Do always confirms, on the Mac too: the command verbatim, where it goes.
        -- A command longer than a row's title is shown whole, editable, under a
        -- title naming where it runs as Do resolved it (that pane, tab or folder).
        local long = act.command and #act.command > 38
        if long then
          local edited = edit_long("Do · " .. (forced.subtitle or row.subtitle or "this tab"), act.command, queue, args, asked)
          if not edited then return { views = shown, acted = acted, cancelled = id, asked = asked } end
          act.command = edited
        elseif not common.confirm(forced.title, { title = row.title, subtitle = forced.subtitle, icon = row.icon }, queue and (args.confirm or "yes")) then
          return { views = shown, acted = acted, cancelled = id }
        end
      elseif c and (a.client.remote or c.always) then
        if c.long then
          -- A command longer than a title: shown in full, editable; Run is its button.
          local edited = edit_long("Run in a new pane below " .. (a.target.short or "this tab"), act.text, queue, args, asked)
          if not edited then return { views = shown, acted = acted, cancelled = id, asked = asked } end
          act.text = edited
        elseif not common.confirm(c.title, { title = row.title, subtitle = c.subtitle, icon = row.icon }, queue and (args.confirm or "yes")) then
          return { views = shown, acted = acted, cancelled = id }
        end
      end
      ---@type work.Done, integer
      if AGENT[act.type] then
        -- What the agent sees is what was shown: this answer, and the end of the screen.
        local with = {}
        for k, x in pairs(act) do with[k] = x end
        with.listing = a
        with.screen = a.target.block_id and screen_text(a.target) or ""
        act = with
      end
      local r, code
      if act.two_step then
        -- A plan first (nothing changes), then what would go is confirmed, on
        -- the Mac too; the second call carries the plan's token and the source
        -- refuses it when the plan changed.
        local plan_act = copy_action(act)
        plan_act.phase = "plan"
        local p, pc = work({ "act" }, rex.json.encode({ v = V, id = id, action = plan_act, client = client }), 45)
        if pc == 0 and p.ok == true and type(p.confirm) == "table" then
          local c2 = p.confirm
          if not common.confirm(c2.title, { title = c2.item, subtitle = c2.subtitle, icon = row.icon }, queue and (args.confirm or "yes")) then
            return { views = shown, acted = acted, cancelled = id, planned = p }
          end
          local run_act = copy_action(act)
          run_act.phase, run_act.token = "run", p.token
          r, code = work({ "act" }, rex.json.encode({ v = V, id = id, action = run_act, client = client }), 45)
        else
          r, code = p, pc
        end
      else
        r, code = work({ "act" }, rex.json.encode({ v = V, id = id, action = act, client = client }), 45)
      end
      acted[#acted + 1] = { id = id, result = r, code = code }
      -- Done is { ok = true } with exit 0, stale is { stale = true } with
      -- exit 0; anything else failed.
      if code ~= 0 or (r.ok ~= true and r.stale ~= true) then
        local why = (r.ok == false and r.error) or ("work act " .. tostring(act.type) .. " failed" .. (code ~= 0 and (" (exit " .. tostring(code) .. ")") or ""))
        error(why, 0)
      end
      if act.type == "claude_do" and not r.stale then
        local nx, why = do_next(a, r, queue, args)
        if nx then
          next_row = nx
        else
          if not queue then common.notice({ notice = why }, "star") end
          acted[#acted].nothing = why
          view = "text"
        end
      elseif r.stale then
        -- The tab changed since the list was made: say so, offer the list again.
        if say(r.error or "This row is out of date", { title = "Refresh", subtitle = "make the list again for " .. (a.target.short or "this tab"), icon = "clock", confirm = "Refresh" }, queue and (args.refresh or "no")) then
          a = ask(ctx, args, client, tab)
          view = "menu"
        else
          return { views = shown, acted = acted, stale = r.error }
        end
      else
        if type(r.select) == "table" and r.select.session_id then
          pcall(rex.client.queue, "session.select", { session_id = r.select.session_id, window_id = r.select.window_id })
        end
        if not queue then common.notice(r, row.icon) end
        return { views = shown, acted = acted, asked = asked }
      end
    end
  end
end

-- ⌘W for a while after install (args.until, written by install.sh): one
-- row asks before Rex's Close; from that date on it's Close at once.
-- args.answer (tests): the person's answer.
---@param args? table<string, any>
local function close_guard(_, args)
  args = args or {}
  local asked = false
  local until_ = args["until"]
  if type(until_) == "string" and os.date("%Y-%m-%d") < until_ then
    asked = true
    if not say("Close this pane?", { title = "Close this pane", subtitle = "Worktrees and links are on ⌘E now", icon = "terminal", confirm = "Close" }, args.answer) then
      return { closed = false, asked = true }
    end
  end
  rex.client.queue("client.close", {})
  return { closed = true, asked = asked }
end

-- install.sh binds the keys in init.lua (cmd+e, and cmd+w for the guard).
-- opts.paths: this unit's paths.lua (a chunk loaded from init.lua has no
-- file source to find it by).
function M.setup(opts)
  opts = opts or {}
  paths_file = opts.paths
  rex.action{
    name = "work_open",
    title = "Work…",
    description = "This tab's work in one menu: worktrees, files, the PR and its checks, issues, the editor, links and copying them",
    keywords = "work worktree branch pr pull request ci checks rerun issue linear changes files docs open editor zed links url copy",
    category = "Git",
    args = { view = "string?", picks = "string?", confirm = "string?", refresh = "string?", cwd = "string?", remote = "string?" },
    run = run,
  }
  rex.action{
    name = "close_guard",
    title = "Close (asks first for a while)",
    description = "Rex's Close, asking once first until the date install.sh wrote: ⌘W used to open worktrees",
    category = "Window",
    args = { ["until"] = "string?", answer = "string?" },
    run = close_guard,
  }
end

return M
