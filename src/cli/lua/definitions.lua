---@meta plays

-- `plays`, the API of `plays do` scripts, for lua-language-server and the
-- editors that use it, written by `plays completions lua` from the
-- commands Plays has. Kept beside the scripts, or in a folder
-- `.luarc.json`'s `workspace.library` lists. docs/lua.md says more.

---A window, as `-w` names one: its id, its label, or its number from 1.
---@alias plays.WindowName string|integer

---A block, as `-b` names one: its id, its label, or its place in its window from 1.
---@alias plays.BlockName string|integer

---What a wait hears: the events whose fields equal the table's, numbers by their values, or that the function returns true for.
---@alias plays.Filter table|fun(event: table): boolean

---The window a command acts on, if not the script's.
---@class plays.OnWindow
---@field window_id? plays.WindowName The window to act on, by id, label or number; the script's if left out.

---The block a command acts on, if not the script's.
---@class plays.OnBlock: plays.OnWindow
---@field block_id? plays.BlockName The block to act on, by id, label or number; the script's if left out.

---Where a handler's event happened: calls in the handler act on it.
---@class plays.Context
---@field window_id string? The event's window.
---@field block_id string? The event's block.

do
  ---A timer, from `plays.after` or `plays.every`; dropped, it runs on.
  ---@class plays.Timer
  local Timer = {}

  ---Stops it.
  function Timer:cancel() end
end

---How a program ran.
---@class plays.Ran
---@field ok boolean Whether it ended with exit status 0, in time.
---@field code integer? Its exit status; nil if a signal ended it.
---@field stdout string What it wrote on stdout, unless a function took it.
---@field stderr string What it wrote on stderr, unless a function took it.

---@class plays.ExecOptions
---@field cwd? string Where it runs: from where the script runs, or from `~`.
---@field env? table<string, string|false> Its environment, as `{CI = "1"}`; false removes one.
---@field timeout? number Seconds, then it's killed.

---@class plays.StartOptions: plays.ExecOptions
---@field stdout? fun(output: string) Each piece of its stdout as it comes, not kept.
---@field stderr? fun(output: string) Each piece of its stderr as it comes, not kept.
---@field detach? boolean Stopped as the script ends, not as the part of it that started it does.

do
  ---A program `plays.exec.start` started.
  ---@class plays.Program
  local Program = {}

  ---Waits for it to end, as `plays.exec` does.
  ---@return plays.Ran? ran
  ---@return string? why
  function Program:wait() end
end

---What a folder has.
---@class plays.Entry
---@field name string Its name.
---@field path string Its full path, or its file:// URL if its name is not UTF-8.
---@field type "file"|"folder"|"other" What it is; a link's, what it points at.

---@class plays.JsonOptions
---@field indent? boolean Indented by two spaces.

---The API of `plays do` scripts: Plays' commands, by id, and the rest.
---@class plays
---@field args table<string, any> `KEY=VALUE` typed as written, `n=2` a number, `on=true` true, `name=x` text; or `--args`' JSON.
---@field window_id string? The window `-w` names, else the one in front; nil where there's none.
---@field block_id string? The block `-b` names, else the one keys go to; nil where there's none.
---@field null lightuserdata null, to send one.
--{namespaces}
plays = {}

---Runs the command `id`, as `plays.<id>(args)` does.
---@param id plays.CommandId
---@param args? table Its arguments; `window_id` and `block_id` name what it acts on.
---@return any result What it hands back; true from one that hands back nothing.
---@return string? why Why not, if it failed.
function plays.call(id, args) end

---Waits so many seconds.
---@param seconds number
function plays.sleep(seconds) end

---The payload of the next event of that type, or of any type in a list, then its type, that the filter matches. Heard from the start of the last call before it, or from `mark`.
---@param event plays.EventType|plays.EventType[] Its type, or a cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, `…@+10s`.
---@param filter? plays.Filter
---@param timeout? number Seconds, then nil and "timeout"; none waits on.
---@param mark? integer `plays.mark()`'s, to hear from.
---@return table? event Its payload; nil if none came.
---@return string? why_or_type Why none came; with a list, the type that came.
--{wait}
function plays.wait(event, filter, timeout, mark) end

---Now, for a wait to hear from: `plays.wait(event, filter, timeout, mark)`.
---@return integer? mark
---@return string? why
function plays.mark() end

---Runs `handler` for each event of that type, once the script's first run is over, one at a time; the script runs on.
---@param event plays.EventType Its type, or a cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, `…@+10s`.
---@param handler fun(ctx: plays.Context, event: table)
--{on}
function plays.on(event, handler) end

---Runs `fn` once as the script ends, however it ends, but not as Plays quits. The last given runs; nil runs none.
---@param fn? fun()
function plays.on_stop(fn) end

---Runs `fn` once the seconds are up, once the script's first run is over.
---@param seconds number
---@param fn fun()
---@return plays.Timer
function plays.after(seconds, fn) end

---Runs `fn` every so many seconds, once the script's first run is over.
---@param seconds number
---@param fn fun()
---@return plays.Timer
function plays.every(seconds, fn) end

---Ends the script at once, with that exit status, 0 if none.
---@param status? integer
function plays.stop(status) end

---A line on stderr.
---@param ... any
function plays.log(...) end

---Everything in a folder, hidden too, by name.
---@param folder string From where the script runs, or from `~`.
---@return plays.Entry[]? entries
---@return string? why Why it can't be read.
function plays.ls(folder) end

---JSON, as calls and what they hand back convert it.
---@class plays.json
plays.json = {}

---`value` as JSON text.
---@param value any
---@param options? plays.JsonOptions
---@return string? json
---@return string? why Why it can't be.
function plays.json.encode(value, options) end

---The value JSON text holds.
---@param text string
---@return any value
---@return string? why Why it can't be read.
function plays.json.decode(text) end

---Runs a program, with no shell, and waits for it: how it ran; nil and why only if it can't run.
---@class plays.exec
---@overload fun(argv: string[], options?: plays.ExecOptions): plays.Ran?, string?
plays.exec = {}

---Starts a program, with no shell; `:wait()` waits for it.
---@param argv string[] The program, then its arguments.
---@param options? plays.StartOptions
---@return plays.Program? program
---@return string? why Why it can't run.
function plays.exec.start(argv, options) end
