---@meta rex

-- The Rex Lua API (Rex 1.0, Lua 5.1), as rex-mods uses it, for
-- lua-language-server: `sh scripts/check.sh` checks every */rex/*.lua
-- against it. Written from https://www.superlogical.com/rex/docs/reference/lua,
-- `rex api describe <method>` and what a throwaway server returned. Nothing
-- here runs: Rex provides the real `rex` table.
--
-- Every call that reaches the server returns its result, or nil and an error
-- message; few raise. Where a function only works in the config file (init.lua)
-- or only in a script (`rex do`), its doc says so.

---@class rex.lib
rex = {}

-- Shared shapes ---------------------------------------------------------------

-- Where an action, key, event or timer ran. A field Rex doesn't know is absent.
---@class rex.Ctx
---@field session_id? string
---@field block_id? string the block the client named, else the session's focused one
---@field client_id? string the client that asked (absent for a key bound to a function from a script, events, timers)
---@field origin? string "key", "palette", "event" or "timer", and others for `rex do` and the API
---@field server? string

-- The icons the palette draws; any other name is ignored with a warning.
---@alias rex.Icon "document"|"folder"|"branch"|"terminal"|"code"|"server"|"database"|"package"|"globe"|"link"|"person"|"tag"|"clock"|"star"|"gear"|"plus"

-- Why a prompt has no answer. `failed` comes with a detail sentence; it is
-- also what a prompt shown under pcall, from a key's function, an event or
-- rex.invoke returns.
---@alias rex.PromptReason "cancelled"|"timeout"|"no_client"|"unsupported"|"busy"|"failed"

-- Actions and keys -------------------------------------------------------------

---@class rex.ActionSpec
---@field name string lowercase letters, digits and underscores
---@field title string shown in the command palette
---@field run fun(ctx: rex.Ctx, args: table<string, any>): any
---@field description? string
---@field category? string defaults to "Actions"
---@field keywords? string extra words for search
---@field args? table<string, string>|table argument types ("string", "number", "integer", "boolean", "object", "array", "any"; a trailing ? is optional) or a JSON Schema
---@field repeats? boolean run again while the key is held

-- Defines an action. Config at load, or a script at load.
---@param spec rex.ActionSpec
function rex.action(spec) end

---@class rex.KeyEvent
---@field keybinding string
---@field prefix? string[] the keys before it, for a sequence

-- Binds a key ("cmd+e", "ctrl+a>c", "mode/key") to an action by name, with
-- optional args, or to a function called as fn(ctx, ev) (return true when
-- handled; it can't show a prompt).
---@param key string
---@param action string|fun(ctx: rex.Ctx, ev: rex.KeyEvent): boolean?
---@param args? table
function rex.bind(key, action, args) end

---@class rex.Binding
---@field key string
---@field mode? string
---@field action? string
---@field fn? function
---@field args? table
---@field source string such as "keys.lua:3"

-- Removes a key's bindings (limited to target, an action name or function),
-- a whole mode ({ mode = name }), or one binding from rex.bindings. -> how
-- many of this file's bindings it removed.
---@param key string|rex.Binding|{ mode: string }
---@param target? string|function
---@return integer
function rex.unbind(key, target) end

-- Declares a mode. Config at load.
---@param name string
---@param options? { exclusive?: boolean }
function rex.mode(name, options) end

---@param filter? { key?: string, mode?: string, action?: string }
---@return rex.Binding[]
function rex.bindings(filter) end

---@return { name: string, exclusive: boolean, source: string }[]
function rex.modes() end

-- Runs an action by name. -> its result, or nil and an error message. An
-- action run this way can't show a prompt.
---@param name string
---@param args? table
---@return any result
---@return string? err
function rex.invoke(name, args) end

-- Custom UI (rex.ui) -----------------------------------------------------------

-- Only in an action's run and the functions it calls directly: NOT under
-- pcall or xpcall, a key's function, an event handler, rex.invoke or a
-- library callback such as a table.sort comparator. There both return nil,
-- "failed" without asking anyone. In `rex do` scripts: nil, "unsupported".
-- Every connected app is asked; the first answer wins.
---@class rex.ui
rex.ui = {}

---@class rex.InputOpts
---@field title string names the question
---@field placeholder? string the hint while the field is empty
---@field value? string the text the field starts with
---@field confirm? string the submit row's label
---@field timeout? number seconds to wait (default 300, at most 3600)

---@class rex.PickItem
---@field id string what rex.ui.pick returns; unique in the list
---@field title? string defaults to id
---@field subtitle? string a second, quieter line
---@field icon? rex.Icon
---@field detail? string short text at the far end of the row
---@field selected? boolean starts ticked (only with multiple)

---@class rex.PickOpts: rex.InputOpts
---@field items (rex.PickItem|string)[] at most 2,000; a string is both id and title
---@field multiple? boolean the result is then a list of ids (possibly empty)
---@field allow_other? boolean typed text answers as { text = "…" }; not with multiple

-- What an allow_other pick returns when the person typed instead of picking.
---@class rex.PickText
---@field text string

-- Asks for a line of text. -> the text exactly as typed (maybe ""), or nil,
-- a reason and (for "failed") a detail.
---@param opts rex.InputOpts
---@return string? text
---@return rex.PromptReason? reason
---@return string? detail
function rex.ui.input(opts) end

-- Shows a list. -> the picked item's id; with multiple, a list of ids; with
-- allow_other, { text = "…" } for typed text (check type(r)). nil, a reason
-- and (for "failed") a detail when there's no answer.
---@param opts rex.PickOpts
---@return string|string[]|rex.PickText|nil picked
---@return rex.PromptReason? reason
---@return string? detail
function rex.ui.pick(opts) end

-- Calling Rex --------------------------------------------------------------------

-- Calls any server method by its full name (`rex api ls`), filling in no IDs.
-- -> its result, or nil and an error message.
---@param method string
---@param args? table
---@return table? result
---@return string? err
function rex.call(method, args) end

---@class rex.Block
---@field block_id string
---@field label? string
---@field creator_name? string such as "com.superlogical.terminal"
---@field flavor? string such as "com.superlogical.terminal.shell"
---@field host_id? string the machine it runs on (compare with server.status's)
---@field owner? string the client that owns (sizes) it

---@class rex.Layer
---@field layer_id? string
---@field kind? string "tiled" or "floating"
---@field bounds? number[] [x, y, w, h] fractions of the window
---@field layout? table
---@field state? string
---@field blocks? rex.Block[]

---@class rex.Window
---@field window_id string
---@field label? string
---@field focused_block_id? string
---@field zoomed_block_id? string
---@field tiled_zoomed_block_id? string
---@field layers? rex.Layer[]

-- session.view's result.
---@class rex.SessionView
---@field session_id? string
---@field label string
---@field revision integer
---@field active_window_id? string
---@field windows? rex.Window[]

-- A layout node for new_window, new_split and new_layer (rex.layout builds them).
---@class rex.Layout
---@field block? { flavor: string, label?: string, options?: rex.TerminalOptions|table }
---@field split? { direction: "horizontal"|"vertical", ratio?: number, before: rex.Layout, after: rex.Layout }

---@class rex.TerminalOptions
---@field command? string[] the program and its arguments (else an interactive shell)
---@field shell? string the shell; "none" starts command directly
---@field login? boolean
---@field cwd? string
---@field env? table<string, string>
---@field initial_input? string
---@field exit? { on_completion?: boolean }
---@field theme? table

---@class rex.NewLayerArgs
---@field session_id? string filled in when left out
---@field window_id? string defaults to the active window
---@field bounds number[]|{ x: number, y: number, w: number, h: number } [x, y, w, h] fractions of the window
---@field layout rex.Layout
---@field focus? boolean make the window active and focus the first new block
---@field idempotency_key? string

-- Session methods: `session_id` is filled in when left out; other IDs aren't.
-- Each returns its result, or nil and an error message (`rex api describe
-- session.<name>` has the arguments). A name the server lacks raises.
---@class rex.session
---@field list_blocks fun(args?: table): table?, string?
---@field list_clients fun(args?: table): table?, string?
---@field describe_block fun(args: { block_id: string, session_id?: string }): table?, string?
---@field new_window fun(args: { layout: rex.Layout, label?: string, focus?: boolean, session_id?: string }|table): table?, string?
---@field new_split fun(args: table): table?, string?
---@field new_block fun(args: table): table?, string?
---@field new_layer fun(args: rex.NewLayerArgs): { layer_id: string, block_ids: string[], revision: integer }?, string?
---@field close_window fun(args: { window_id: string, session_id?: string }): table?, string?
---@field close_layer fun(args: { layer_id: string, session_id?: string }): table?, string?
---@field move_block fun(args: table): table?, string?
---@field swap_blocks fun(args: table): table?, string?
---@field detach_block fun(args: table): table?, string?
---@field float_block fun(args: table): table?, string?
---@field zoom_block fun(args: table): table?, string?
---@field resize_pane fun(args: table): table?, string?
---@field resize_layer fun(args: table): table?, string?
---@field set_layer_state fun(args: table): table?, string?
---@field raise_layer fun(args: table): table?, string?
---@field lower_layer fun(args: table): table?, string?
---@field move_window fun(args: table): table?, string?
---@field focus_block fun(args: { block_id: string|rex.BlockHandle, session_id?: string }): table?, string?
---@field focus_window fun(args: { window_id: string, session_id?: string }): table?, string?
---@field focus_direction fun(args: table): table?, string?
---@field focus_next_pane fun(args?: table): table?, string?
---@field focus_previous_pane fun(args?: table): table?, string?
---@field focus_next_window fun(args?: table): table?, string?
---@field focus_previous_window fun(args?: table): table?, string?
---@field set_label fun(args: { label: string, session_id?: string }): table?, string?
---@field set_window_label fun(args: { window_id: string, label?: string, session_id?: string }): table?, string?
---@field set_block_label fun(args: { block_id: string, label?: string, session_id?: string }): table?, string?
---@field own_block fun(args: table): table?, string?
---@field disown_block fun(args: table): table?, string?
---@field attach fun(args?: table): table?, string? scripts only
---@field detach fun(args?: table): table?, string? scripts only
---@field help fun(args?: table): table?, string?
rex.session = {}

-- The session's windows, layers and blocks.
---@param args { session_id?: string }
---@return rex.SessionView? view
---@return string? err
function rex.session.view(args) end

-- Client methods: `client_id` is filled in from ctx.client_id when left out.
-- A name the server lacks raises.
---@class rex.client
---@field action fun(args: table): table?, string?
---@field inspect fun(args?: { client_id?: string }): table?, string?
---@field key fun(args: table): table?, string?
---@field keymap fun(args?: table): table?, string?
---@field list fun(args?: table): table?, string?
---@field perform fun(args: { action: string, args?: table, client_id?: string }): table?, string?
---@field reply fun(args: table): table?, string?
---@field set_label fun(args: { label?: string }): table?, string?
---@field set_script fun(args: table): table?, string?
---@field undo_close fun(args?: table): table?, string?
rex.client = {}

-- Asks the client to perform one of its own actions ("session.select",
-- "client.close", "pane.zoom", …). In an action they run in order after run
-- returns (dropped if it fails); in a script at once. Raises when there is
-- no client to ask (config at load: always).
---@param name string
---@param args? table
function rex.client.queue(name, args) end

-- A handle on one block (rex.block(target)). Call its methods with a colon.
---@class rex.BlockHandle
---@field id string
---@field session_id string
---@field [string] fun(self: rex.BlockHandle, args?: table): table?, string?
local BlockHandle = {}

---@param args? table
---@return table? result
---@return string? err
function BlockHandle:close(args) end

---@param ev table such as { type = "paste", text = "hi" }
---@return boolean delivered
function BlockHandle:event(ev) end

---@param name string
---@param args? table
---@return table? result
---@return string? err
function BlockHandle:call(name, args) end

-- rex.block(target?, creator?) -> a handle on a block (default the current
-- one), or nil and an error message; rex.block.call calls one block method.
---@class rex.block
---@overload fun(target?: string, creator?: string): rex.BlockHandle?, string?
rex.block = {}

-- Calls a block's method (creator: its kind's full name, such as
-- "com.superlogical.terminal"; block_id defaults to the current block).
-- Terminal methods: format, process, pwd, title, size, write, input, reset,
-- clear, resize, set_theme, program_status, program_resume_records,
-- list_dir, ports, modes, input_mode, clipboard_read, blob_read,
-- upload_begin, download_begin. -> its result, or nil and an error message.
---@param creator string
---@param method string
---@param args? table
---@return table? result
---@return string? err
function rex.block.call(creator, method, args) end

-- Builds layout tables for new_window, new_split and new_layer.
---@class rex.layout
rex.layout = {}

---@param spec { flavor: string, label?: string, options?: rex.TerminalOptions|table }
---@return rex.Layout
function rex.layout.block(spec) end

---@param ratio number the share given to a, 0 to 1
---@param a rex.Layout
---@param b rex.Layout
---@return rex.Layout
function rex.layout.horizontal(ratio, a, b) end

---@param ratio number
---@param a rex.Layout
---@param b rex.Layout
---@return rex.Layout
function rex.layout.vertical(ratio, a, b) end

-- Running commands -------------------------------------------------------------

---@class rex.ExecOpts
---@field cwd? string defaults to Rex's own
---@field env? table<string, string|false> false removes one
---@field clear_env? boolean start from an empty environment
---@field stdin? string written to standard input
---@field timeout? number seconds until SIGTERM (then SIGKILL 2 s later)
---@field stdout? false discards it
---@field stderr? false discards it
---@field text? boolean false keeps \r\n on Windows

---@class rex.ExecResult
---@field code integer the exit status, or -1 when a signal ended it
---@field signal? string such as "SIGTERM"
---@field stdout string "" when it printed nothing
---@field stderr string
---@field timed_out boolean
---@field ok boolean code 0 and no timeout

---@class rex.ExecStartOpts
---@field cwd? string
---@field env? table<string, string|false>
---@field clear_env? boolean
---@field stdin? string|boolean true keeps it open for h:write
---@field timeout? number
---@field stdout? false|fun(chunk: string)
---@field stderr? false|fun(chunk: string)
---@field text? boolean
---@field detach? boolean outlive the work that started it

---@class rex.ExecHandle
---@field pid integer
local ExecHandle = {}

---@param seconds? number
---@return rex.ExecResult|nil result
---@return string? err "timeout"
function ExecHandle:wait(seconds) end

---@param data string
---@return true? ok
---@return string? err
function ExecHandle:write(data) end

function ExecHandle:close_stdin() end

---@param signal? string|integer default SIGTERM
function ExecHandle:kill(signal) end

---@return boolean
function ExecHandle:running() end

---@class rex.SessionExecOpts
---@field cwd? string defaults to your home directory
---@field block? string|rex.BlockHandle start in this terminal's folder
---@field env? table<string, string|false>
---@field interactive? boolean read interactive startup files
---@field timeout? number default 10
---@field max_bytes? integer

---@class rex.SessionExecResult
---@field code integer
---@field output string
---@field timed_out boolean
---@field truncated boolean
---@field ok boolean

-- rex.exec(argv, opts?) runs a command (no shell) and waits for it. -> a
-- result (a non-zero exit is still one: check ok), or nil and an error
-- message when it never ran.
---@class rex.exec
---@overload fun(argv: string[], opts?: rex.ExecOpts): rex.ExecResult?, string?
rex.exec = {}

-- Starts a command without waiting. -> a handle, or nil and an error message.
---@param argv string[]
---@param opts? rex.ExecStartOpts
---@return rex.ExecHandle? handle
---@return string? err
function rex.exec.start(argv, opts) end

-- Runs a command in a hidden terminal on the session's host.
---@param argv string[]
---@param opts? rex.SessionExecOpts
---@return rex.SessionExecResult? result
---@return string? err
function rex.exec.session(argv, opts) end

-- JSON ----------------------------------------------------------------------

---@class rex.json
rex.json = {}

-- -> JSON text, or nil and an error message. Keys 1..n make an array; any
-- other table (an empty one too) an object.
---@param value any
---@param opts? { indent?: boolean }
---@return string? text
---@return string? err
function rex.json.encode(value, opts) end

-- -> the value (null becomes nil), or nil and an error message.
---@param text string
---@return any value
---@return string? err
function rex.json.decode(text) end

-- Events, timers and scripts (`rex do` only) ------------------------------------

---@class rex.Timer
local Timer = {}
function Timer:cancel() end
---@return boolean
function Timer:active() end

-- Calls fn(ctx, ev) each time event happens ("session_view_changed",
-- "terminal.pwd_changed", "block_event", …). Scripts at load only.
---@param event string
---@param fn fun(ctx: rex.Ctx, ev: table)
function rex.on(event, fn) end

-- Blocks until event happens. -> ev and ctx, or nil and "timeout".
---@param event string
---@param filter? table|fun(ev: table, ctx: rex.Ctx): boolean
---@param timeout? number
---@return table|nil ev
---@return rex.Ctx|string ctx_or_err
function rex.wait(event, filter, timeout) end

-- Calls fn(ctx) once after seconds (0 or fractional is fine). Scripts only.
---@param seconds number
---@param fn fun(ctx: rex.Ctx)
---@return rex.Timer
function rex.after(seconds, fn) end

-- Calls fn(ctx) every seconds (> 0) until cancelled. Scripts only.
---@param seconds number
---@param fn fun(ctx: rex.Ctx)
---@return rex.Timer
function rex.every(seconds, fn) end

-- Scripts only.
---@param seconds number
function rex.sleep(seconds) end

-- Ends the script; `rex do` exits with code (default 0). Scripts only.
---@param code? integer
function rex.stop(code) end

-- Writes a log message; in a script it's printed. No effect in the config.
---@param level "debug"|"info"|"warn"|"error"
---@param message string
---@overload fun(message: string)
function rex.log(level, message) end

---@type table<string, string> the script's arguments (key=value); scripts only
rex.args = {}
---@type string? scripts only
rex.session_id = nil
---@type string? scripts only
rex.block_id = nil
---@type string? the client named with -C or REX_CLIENT; scripts only
rex.client_id = nil

-- Hosts, other servers and settings -------------------------------------------

-- Declares another server. Config at load.
---@param spec { label: string, endpoints?: string[], endpoint?: string, id?: string, icon?: string }
function rex.host(spec) end

---@return string[]
function rex.servers() end

-- A table with session, block and call for another server (raises for an
-- unknown label); its calls fill in no IDs.
---@param label string
---@return { session: rex.session, block: rex.block, call: fun(method: string, args?: table): table?, string? }
function rex.server(label) end

-- Sets a dotted setting, such as "resume.trust.claude.dir". Config at load.
---@param key string
---@param value boolean|number|string|table
function rex.set(key, value) end

-- Matchers for resume rules; each can also be called with { prefix = … }.
---@class rex.match
---@field uuid table|fun(opts?: { prefix?: string }): table
---@field id table|fun(opts?: { prefix?: string }): table
---@field name table|fun(opts?: { prefix?: string }): table
---@field any table
---@field under fun(dir: string): table
rex.match = {}
