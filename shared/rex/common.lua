-- Shared by the rex-mods Lua: paths.lua, running a unit's CLI, and the
-- focused terminal's folder and tab.
local M = {}

M.TERMINAL = "com.superlogical.terminal"

-- paths.lua (written by install.sh): absolute paths of each CLI and rex,
-- and a PATH, so nothing depends on the Rex server's environment.
---@class rexmods.Paths
---@field root string the rex-mods folder
---@field path string the PATH the CLIs run with
---@field rex? string the rex CLI
---@field wt? string
---@field ql? string
---@field rxo? string
---@field work? string

---@param file? string
---@param unit string
---@return rexmods.Paths
function M.load_paths(file, unit)
  local ok, p = pcall(dofile, file or "")
  if not ok or type(p) ~= "table" then
    error("rex-mods: run install.sh in the rex-mods folder first (" .. unit .. "/rex/paths.lua is missing)", 0)
  end
  return p
end

-- Run a CLI with --json: its answer as a table, or an error the palette
-- shows. stdin: text for its standard input.
---@param p rexmods.Paths
---@param bin "wt"|"ql"|"rxo"|"work"
---@param args string[]
---@param timeout? number
---@param stdin? string
---@return table
function M.cli(p, bin, args, timeout, stdin)
  local argv = { p[bin] }
  for _, a in ipairs(args) do argv[#argv + 1] = a end
  argv[#argv + 1] = "--json"
  local env = { PATH = p.path }
  if p.rex then env.REX_BIN = p.rex end
  local r, err = rex.exec(argv, { timeout = timeout or 10, env = env, stdin = stdin })
  if not r then error(bin .. " didn't start: " .. tostring(err), 0) end
  if r.timed_out then error(bin .. " " .. args[1] .. " took too long; try again", 0) end
  local out = rex.json.decode(r.stdout or "")
  if not r.ok then
    error((type(out) == "table" and out.error) or (r.stderr ~= "" and r.stderr) or (bin .. " " .. args[1] .. " failed"), 0)
  end
  if type(out) ~= "table" then error(bin .. " " .. args[1] .. " gave no answer", 0) end
  return out
end

function M.from_url(p)
  if p and p:match("^file://") then
    p = p:gsub("^file://[^/]*", ""):gsub("%%(%x%x)", function(h) return string.char(tonumber(h, 16)) end)
  end
  return p
end

-- A terminal's folder: what its program reported (OSC 7), else its
-- foreground process's. session_id: for a block in another session.
function M.block_cwd(block_id, session_id)
  local call = function(m)
    local ok, r = pcall(rex.call, "block.method", { session_id = session_id, block_id = block_id, method = m, args = {} })
    return ok and r or nil
  end
  if not session_id then
    call = function(m) return rex.block.call(M.TERMINAL, m, { block_id = block_id }) end
  end
  local pwd = call("pwd")
  if pwd and pwd.pwd and pwd.pwd ~= "" then return M.from_url(pwd.pwd) end
  local proc = call("process")
  if proc and proc.foreground and proc.foreground.cwd then return proc.foreground.cwd end
  return nil
end

-- The focused terminal's folder, tab (window_id) and the tab's label;
-- refuses a terminal on another host. (From the iPhone this is the
-- session's active tab, which may not be the one the phone shows.)
---@param ctx rex.Ctx
---@return string? cwd
---@return string? window_id
---@return string? label
function M.focused(ctx)
  if not ctx.block_id then return nil, nil, nil end
  local view = rex.session.view{}
  local status = rex.call("server.status", {})
  local window_id, label
  for _, w in ipairs((view and view.windows) or {}) do
    for _, l in ipairs(w.layers or {}) do
      for _, b in ipairs(l.blocks or {}) do
        if b.block_id == ctx.block_id then
          window_id = w.window_id
          label = w.label
          if status and status.host_id and b.host_id and b.host_id ~= status.host_id then
            error("This terminal is on another host; open it from a terminal on this machine", 0)
          end
        end
      end
    end
  end
  return M.block_cwd(ctx.block_id), window_id, label
end

-- Before changing a tab for an app on another device: a one-row palette
-- naming it ("Re-run #912's failed checks?" · "in MOSS-438 · #912 ✕ 2/14").
-- Rex runs the phone's actions on the session's active tab, which may not
-- be the one the phone shows. -> true when the row is picked. answer: a
-- test's answer instead of a person's ("yes" or anything else).
---@param title string
---@param row { title: string, subtitle?: string, icon?: rex.Icon }
---@param answer? string
---@return boolean
function M.confirm(title, row, answer)
  if answer ~= nil then return answer == "yes" end
  local item = { id = "yes", title = row.title, subtitle = row.subtitle, icon = row.icon }
  -- Not through pcall: Rex refuses to show a prompt from inside one.
  local picked = rex.ui.pick({ title = title, confirm = "Go", items = { item } })
  return picked == "yes"
end

-- A log line: the local time first ("2026-12-10T18:20:01+0800 labels: …").
function M.stamp(msg)
  return os.date("%Y-%m-%dT%H:%M:%S%z") .. " " .. msg
end

-- Why a rex.exec run failed, never empty: its {"error"} or first line of
-- stderr (with the exit code), else a timeout, a signal or the exit code.
-- timeout: the seconds it was given.
function M.failure(r, err, timeout)
  if not r then return "didn't start: " .. tostring(err or "unknown") end
  if r.timed_out then return "timed out after " .. tostring(timeout or "?") .. " s" end
  local out = rex.json.decode(r.stdout or "")
  local msg = (type(out) == "table" and type(out.error) == "string" and out.error) or (r.stderr or ""):match("^%s*([^\n]*%S)")
  local how = (r.code == -1 and r.signal) and ("ended by " .. r.signal) or ("exit " .. tostring(r.code))
  if msg and msg ~= "" then return msg .. " (" .. how .. ")" end
  return how
end

-- `ql open` / `wt url` args for the app that asked (a key or palette press;
-- a script has no app): its client, and the terminal a refused link is
-- copied through.
---@param ctx rex.Ctx
---@param args string[]
---@return string[]
function M.for_asker(ctx, args)
  if ctx.client_id and (ctx.origin == "key" or ctx.origin == "palette") then
    args[#args + 1] = "--client"; args[#args + 1] = ctx.client_id
    if ctx.session_id and ctx.block_id then
      args[#args + 1] = "--session"; args[#args + 1] = ctx.session_id
      args[#args + 1] = "--block"; args[#args + 1] = ctx.block_id
    end
  end
  return args
end

-- When the link went on the clipboard instead, or a file into a pane
-- ({ notice, opened }), say so in the app that asked: a one-row palette
-- ("Copied link · couldn't open it on Alex's iPhone"), the only text an
-- action can show besides an error. icon: the row's (default link).
---@param r any a CLI's answer
---@param icon? rex.Icon
function M.notice(r, icon)
  if type(r) ~= "table" or type(r.notice) ~= "string" then return end
  -- Not through pcall: Rex refuses to show a prompt from inside one.
  rex.ui.pick({ title = r.notice, confirm = "OK", items = { { id = "ok", title = r.opened or "", icon = icon or "link" } } })
end

return M
