-- quick-links' tab label updater: a long-running script, not part of
-- init.lua (Rex sends events only to scripts run with `rex do`):
--
--   rex --autostart=false do <rex-mods>/quick-links/rex/labels.lua --all paths=<…>/paths.lua
--
-- install.sh runs it from a LaunchAgent (com.rex-mods.labels), which starts
-- it again when it ends, so a server that isn't up yet is waited for, never
-- started. Every tab in a git repo gets "MOSS-438 · #1221 ✓ approved · ↑2 ±3"
-- (ql decides, and only relabels a tab whose name rex-mods gave it or Rex's
-- default; a name you typed stays). A session with activity in the last 5
-- minutes is "live": its PR/CI/Linear lookups follow short TTLs; others are
-- looked up at most every 5 minutes. Tabs on another host are skipped.
-- A tab whose PR starts failing, is asked for changes, becomes ready or is
-- merged gets a "● " in front of its label until you open it (ql decides; the
-- "notify" setting in config.json turns it off).
local args = rex.args or {}
local ok, p = pcall(dofile, args.paths or "")
if not ok or type(p) ~= "table" or not p.ql or not p.root then
  print("labels: paths= must name quick-links/rex/paths.lua (run install.sh)")
  rex.stop(1)
end
package.path = p.root .. "/?.lua;" .. package.path
local common = require("shared.rex.common")

-- Every line of labels.log says when (launchd adds no time).
local function log(msg) print(common.stamp(msg)) end

local LIVE_FOR = 300      -- seconds of quiet before a session counts as in the background
local MIN_GAP = 3         -- seconds between sweeps of one session
local FOLLOW_UP = 8       -- seconds after starting lookups to sweep again
local now = os.time

local host = (rex.call("server.status", {}) or {}).host_id
local active, pending, last_sweep, quiet_until = {}, {}, {}, {}
local follow_up
-- A sweep that got nothing from git (or timed out) makes the next wait longer
-- (ql decides how long: its backoff rule doubles to 2 minutes and a clean sweep
-- resets it). Labels keep their last value meanwhile.
local backoff, hold_until = 0, 0

local function env() return { PATH = p.path, REX_BIN = p.rex } end

-- The tab's terminal to read a folder from: the focused one, unless that's
-- on another host; else the first that qualifies.
local function source_block(w)
  local usable, by = {}, {}
  for _, l in ipairs(w.layers or {}) do
    for _, b in ipairs(l.blocks or {}) do
      if b.creator_name == common.TERMINAL and not (host and b.host_id and b.host_id ~= host) then
        usable[#usable + 1] = b.block_id
        by[b.block_id] = true
      end
    end
  end
  if w.focused_block_id and by[w.focused_block_id] then return w.focused_block_id end
  return usable[1]
end

-- The session's repo tabs, all its window IDs (nil when its view
-- couldn't be read), and the window you're on in it.
local function tabs_of(sid, live)
  local okv, view = pcall(rex.call, "session.view", { session_id = sid })
  if not okv or not view then return {}, nil, nil end
  local out, ids = {}, {}
  for _, w in ipairs(view.windows or {}) do
    ids[#ids + 1] = w.window_id
    local bid = source_block(w)
    local cwd = bid and common.block_cwd(bid, sid)
    if cwd then
      out[#out + 1] = { session_id = sid, window_id = w.window_id, label = w.label or "", cwd = cwd, live = live }
    end
  end
  return out, ids, view.active_window_id
end

-- every: sids is every session (read without a failure), so the windows
-- seen are all there are: tabs.json may forget the rest.
local function sweep(sids, every)
  if now() < hold_until then return end
  local tabs, alive, on = {}, {}, {}
  for _, sid in ipairs(sids) do
    last_sweep[sid] = now()
    local live = active[sid] ~= nil and now() - active[sid] < LIVE_FOR
    local list, ids, current = tabs_of(sid, live)
    -- The tab you're on in a session used in the last minute: no dot there, and its dot goes.
    if current and active[sid] ~= nil and now() - active[sid] < 60 then on[#on + 1] = current end
    for _, t in ipairs(list) do tabs[#tabs + 1] = t end
    if ids then for _, id in ipairs(ids) do alive[#alive + 1] = id end else every = false end
  end
  if #tabs == 0 then return end
  local LABELS_TIMEOUT = 30
  local input = { tabs = tabs, backoff = backoff, active = on }
  if every and #alive > 0 then input.alive = alive end
  local r, err = rex.exec({ p.ql, "labels", "--json" }, { stdin = rex.json.encode(input), timeout = LABELS_TIMEOUT, env = env() })
  if not r or not r.ok then
    log("labels: ql labels failed: " .. common.failure(r, err, LABELS_TIMEOUT))
    -- A timeout or a failure counts as an unclean sweep: ask ql's rule how long to wait.
    local b = rex.exec({ p.ql, "backoff", tostring(backoff), "unclean", "--json" }, { timeout = 5, env = env() })
    local nb = b and b.ok and rex.json.decode(b.stdout or "")
    backoff = type(nb) == "table" and tonumber(nb.backoff) or math.min(math.max(backoff, 5) * 2, 120)
    hold_until = now() + backoff
    return
  end
  local out = rex.json.decode(r.stdout or "")
  if type(out) ~= "table" then log("labels: ql labels gave no answer"); return end
  backoff = tonumber(out.backoff) or 0
  hold_until = now() + backoff
  if backoff > 0 then log("labels: waiting " .. tostring(backoff) .. "s before the next sweep") end
  if out.refreshing then log("labels: looking up " .. tostring(out.jobs) .. " (PR, CI, Linear)") end
  -- git didn't answer for these (ql kept their labels): say so, for the log.
  if (tonumber(out.unread) or 0) > 0 then log("labels: git didn't answer for " .. tostring(out.unread) .. " tab(s); kept their labels") end
  -- Lookups went out: look again once they're likely back.
  if type(out) == "table" and out.refreshing and not follow_up then
    follow_up = rex.after(FOLLOW_UP, function() follow_up = nil; sweep(sids) end)
  end
  local sent, views = {}, {}
  for _, t in ipairs(tabs) do sent[t.window_id] = t.label end
  for _, x in ipairs((type(out) == "table" and out.set) or {}) do
    -- Renamed while ql was thinking: that's your name now; leave it.
    if not views[x.session_id] then
      local okv, view = pcall(rex.call, "session.view", { session_id = x.session_id })
      views[x.session_id] = {}
      for _, w in ipairs((okv and view and view.windows) or {}) do views[x.session_id][w.window_id] = w.label or "" end
    end
    if views[x.session_id][x.window_id] == sent[x.window_id] then
      quiet_until[x.session_id] = now() + 2 -- our own change isn't activity
      -- rex.call returns nil and a message when the server refuses; pcall
      -- only catches what it raises (a method the server lacks).
      local okl, res, why = pcall(rex.call, "session.set_window_label", { session_id = x.session_id, window_id = x.window_id, label = x.label })
      if okl and res then log(string.format("labels: %s %q -> %q", x.window_id, sent[x.window_id] or "", x.label))
      else log(string.format("labels: couldn't relabel %s: %s", x.window_id, tostring(okl and why or res))) end
    else
      log(string.format("labels: skipped %s, renamed meanwhile", x.window_id))
    end
  end
end

-- The sessions to sweep, and whether that's every one the server has.
local function sessions(only_live)
  local okl, list = pcall(rex.call, "session.list", {})
  local out = {}
  for _, s in ipairs((okl and list and list.sessions) or {}) do
    if not only_live or (active[s.session_id] and now() - active[s.session_id] < LIVE_FOR) then out[#out + 1] = s.session_id end
  end
  return out, okl and list ~= nil and not only_live
end

-- Something happened in a session: sweep it soon (one timer per session,
-- at most every MIN_GAP seconds), and count it as live.
local function touch(sid, delay)
  if not sid then return end
  if quiet_until[sid] and now() <= quiet_until[sid] then return end
  active[sid] = now()
  if pending[sid] then return end
  local wait = math.max(delay, MIN_GAP - (now() - (last_sweep[sid] or 0)), 0)
  pending[sid] = rex.after(wait, function()
    pending[sid] = nil
    sweep({ sid })
  end)
end

for _, ev in ipairs({ "session_view_changed", "active_window_changed", "window_created", "terminal.pwd_changed", "terminal.program_status_changed" }) do
  rex.on(ev, function(ctx) touch(ctx.session_id, 1) end)
end
-- Commands starting and ending (git checkout, a push): a little slower.
rex.on("terminal.process_changed", function(ctx) touch(ctx.session_id, 3) end)
rex.on("session_created", function(_, ev) touch(ev.session and ev.session.session_id, 1) end)

rex.every(20, function() sweep(sessions(true)) end)
rex.every(60, function() sweep(sessions(false)) end) -- every session: tabs.json is pruned
sweep(sessions(false))
log("labels: listening")
