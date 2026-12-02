# Lua scripts

`plays do` runs a Lua 5.4 script, a client of the Plays running, as the
rest of the command line is: once, top to bottom, and it ends, unless it
has handlers, `plays.on`, or timers to run on with
([lua-events.md](lua-events.md)). Examples to run or start from are kept in
[`lua/`](../lua).

```lua
-- louder.lua: every block in the window louder by 10
for _, block in ipairs(plays.block.ls()) do
  local volume = plays.block.inspect{block_id = block.id}.volume
  plays.block.audio.set_volume{block_id = block.id, volume = math.min(volume + 10, 100)}
end
```

```bash
plays do louder.lua
plays -w Kitchen do louder.lua   # the window labeled Kitchen
```

## Running a script

```bash
plays do louder.lua                         # a file: ends in .lua, or has a slash
plays do -e 'return plays.window.ls()'      # code
echo 'print(plays.window_id)' | plays do -  # stdin
plays do solo.lua --for 10m --fail-fast     # 10m at most, end at a failure
plays do --check solo.lua                   # its mistakes, running nothing
```

- `plays.window_id`, `plays.block_id`: those `-w` and `-b` name, else the
  window in front and the block keys go to; nil where there's none.
- `require`: modules beside the script first, then Lua's own; never the
  folder it's run in, but a script's own there.
- Lua's standard library, without `debug`, `io.popen`, `os.execute` and C
  modules; [Programs](#programs) run programs. `os.exit` is `plays.stop`;
  `io.write` writes to stdout in order with `print`.
- `--for` (`90`, `90s`, `10m`, `1.5h`): from the script's start. Once
  it's up, the script ends at its next call, wait, sleep or program it
  waits for, wherever it is, with no `pcall` holding it: its
  `plays.on_stop` function runs, exit status 0.
- `--fail-fast`: see [lua-events.md](lua-events.md#failures).
- `--check`: runs nothing, needing no Plays. Each mistake it sees, a line
  `file:line:column: what`, exit status 1 if any: Lua that doesn't
  parse; a command Plays hasn't; an argument it doesn't take, needs or
  can't be; an event type or a cue that isn't one; on handles too. A
  table built elsewhere, or a name it can't follow, passes.

## In an editor

```bash
plays completions lua > plays.lua   # beside the scripts
```

- lua-language-server, and the editors that use it, complete and
  describe `plays` from it: commands, their arguments and what they hand
  back, handles, events and their payloads. And flag a command that
  isn't there, an argument left out or of the wrong type, a field that
  isn't.
- Beside the scripts, or in a folder `.luarc.json`'s `workspace.library`
  lists. [`lua/`](../lua) has it, and a `.luarc.json`.

## Arguments

```lua
-- seek.lua: every block in the window to a time
for _, block in ipairs(plays.block.ls()) do
  plays.block.playback.seek{block_id = block.id, time = plays.args.time or 0}
end
```

```bash
plays do seek.lua time=90
plays do seek.lua --args '{"time": 90}'
plays do seek.lua --args @args.json
```

- `plays.args`: `KEY=VALUE` typed as written: `n=2` a number, `on=true`
  true, `name=x` text.
- `--args`: JSON, or a file of it after `@`; for text that looks like a
  number, as `{"name": "2"}`, and for lists and objects.

## What it prints

```bash
plays do -e 'return plays.block.inspect().volume'  # 100.0
plays do -e 'return plays.block.inspect().title'   # "talk.mkv", JSON
plays do -e 'print(plays.block.inspect().title)'   # talk.mkv
```

- What it returns, as JSON (`--json` indented); nothing for nil.
- `print(...)`: a line on stdout. `plays.log(...)`: a line on stderr.
- An error: its message, exit status 1. `plays.stop(status)`: ends it at
  once, with that exit status, 0 if none. Ctrl-C: 130
  ([Stopping](#stopping)).
- Exit statuses as for other commands: 3 no such script, 4 no Plays to
  ask, 5 control from the command line off, 6 no answer in time.

## Calling Plays

```lua
plays.block.playback.seek{time = 90}            -- a command, by its id
plays.call("block.playback.seek", {time = 90})  -- the same
plays.block.playback.loop.on()                  -- looping, unless it is already
local block = plays.block.inspect()
print(block.title, block.position, block.duration)
```

- Every command in [commands.md](commands.md), its arguments a table.
- An id starts with what it acts on: `block.playback.pause` a block,
  `window.playback.pause` every block in a window, `app.playback.pause`
  every block in every window; the three have the same commands.
- On the script's window, or its block, as the command acts on one.
  `window_id` and `block_id` among its arguments name another, by id,
  label or number.
- Paths among them, as `app.open`'s `urls`: from where the script runs,
  or from `~`.
- What the command hands back, alone; `true` from one that hands back
  nothing, as Lua's own `os.remove` does. `plays.null`: null, to send one.
- Each feature turned on and off, as looping or full screen, has three:
  `<feature>.toggle`, `.on` and `.off`. `.on` and `.off` leave it as it
  is if it is already.
- One that fails hands back nil and why, and the script goes on, or
  `assert` ends it there. `plays.wait`, `plays.exec`, `plays.ls` and
  `plays.json` hand back the same way.

```lua
local window, why = plays.window.inspect{window_id = "Kitchen"}
if not window then plays.log(why) end  -- no window Kitchen
window = assert(plays.window.inspect{window_id = "Kitchen"})
assert(plays.window.rename{label = "Den"})  -- true, or ends it, saying why
```

## Holding a block or a window

```lua
local b = assert(plays.block(2))       -- the second block, held by its id
b.playback.loop.on()                   -- = plays.block.playback.loop.on{block_id = b.id}
b.audio.set_volume{volume = 40}
b.wait("position@+10s")                -- it plays 10 seconds more
b.wait("position@end")                 -- it plays to its last frame
local w = assert(plays.window())       -- the script's window
w.full_screen.on()
for _, block in ipairs(w.block.ls()) do print(block.title) end
```

- `plays.block(name)`, `plays.window(name)`: by id, label or number, as
  `-b` and `-w` name them; with none, the script's. nil and why if
  there's none. Held by its id then, so it stays that one as blocks are
  numbered anew: `h.id`.
- A block's: the commands that act on a block, under their ids,
  `block.` left off. A window's: those that act on a window or its
  blocks, `window.` left off: `w.playback.pause()`, `w.block.ls()`,
  `w.app.open{urls = {…}}`.
- `h.wait(event, filter, timeout, mark)`: as `plays.wait`, for its events
  alone, named as its commands are, `b.wait("playback.ended")`, or in
  full, `w.wait("block.created")`; a block's cues too,
  `b.wait("position@+300f")`.

## Sleeping and waiting

```lua
-- next.lua: once the block ends, the next file in its folder
plays.wait("block.playback.ended", {block_id = plays.block_id})
plays.block.playback.next_file()
```

```lua
-- each file opened, or why not, heard from before it was asked to open
local mark = plays.mark()
plays.app.open{urls = {"/films/a.mkv", "/films/b.mkv"}}
plays.window.set_ui{visible = {}}
for _ = 1, 2 do
  local event, kind = plays.wait({"block.playback.opened", "block.playback.open_failed"}, nil, 10, mark)
  print(kind, event and event.block_id)
end
```

- `plays.sleep(seconds)`: waits that long.
- `plays.wait(event, filter, timeout)`: the payload of the next event of
  that type whose fields equal the filter's, numbers by their values. A
  function filter matches when it returns true. Events and their fields
  are in [commands.md](commands.md#events).
- A list of types: whichever comes first, its payload, then its type.
- A cue's, `block.<block>.position@120.5s` or `…@345f`: the block
  reaching that time or frame; `…@end`, `…@-5s` or `…@-120f`, counted
  back from its end; `…@+10s` or `…@+300f`, playing so much more
  ([lua-events.md](lua-events.md#cues)). nil and why if the block closes
  first, and there's nothing else to wait for.
- nil and "timeout" once `timeout` seconds are up; nil and why if Plays
  goes. No timeout waits on.
- What it hears: what happens from the start of the last call before it,
  what that call does too; in a handler, the last in it. With none, from
  the wait's start, or in a handler from its event. Each event once, in
  order, those it passes over gone, for handlers too.
- `plays.mark()`: now, for a wait given it, `plays.wait(event, filter,
  timeout, mark)`, to hear from, not from the last call.
- Everything's events; with `-w`, that window's.

## Timers

```lua
local ticking = plays.every(5, function()
  plays.log(plays.block.inspect().position) -- where it is, every 5 seconds
end)
plays.after(60, function() ticking:cancel() end)
```

- `plays.after(seconds, fn)`: runs it once the seconds are up.
  `plays.every(seconds, fn)`: every so many.
- Each returns a timer, stopped by `:cancel()`; dropped, it runs on.
- Run once the first run is over, never at once with other Lua: one due
  as a handler runs waits for it, and a tick missed meanwhile runs once.
- Calls in one act on the script's window and block, though a handler
  started it.
- At most 1,024 going; more stops the script, exit status 1.

## Stopping

```lua
-- tidy.lua: the window's blocks paused, however the script ends
plays.on_stop(function()
  for _, block in ipairs(plays.block.ls()) do plays.block.playback.pause{block_id = block.id} end
end)
```

- `plays.on_stop(fn)`: runs it once as the script ends: at its end,
  `plays.stop`, an error, `--for` up, or Ctrl-C. Not as Plays quits.
- The last given runs; nil runs none.
- With one given, Ctrl-C stops the script where it is, exit status 130,
  and it runs. A second Ctrl-C, or one with none given, ends the script
  at once.
- One failing fails the script, exit status 1, unless `plays.stop` gave
  one.

## Programs

```lua
-- newest.lua: the newest file in the folder `folder` names, opened
local listed = plays.exec({"ls", "-t"}, {cwd = plays.args.folder})
local newest = listed and listed.ok and listed.stdout:match("[^\n]+")
if newest then plays.app.open{urls = {plays.args.folder .. "/" .. newest}} end
```

```lua
local counted = plays.exec{"sh", "-c", "ls *.mkv | wc -l"} -- a shell, to have one
plays.exec.start({"make"}, {stdout = io.write}):wait()     -- its output as it comes
```

- `plays.exec{program, arg...}`: runs it, with no shell, and waits: `ok`,
  `code` (nil if a signal ended it), `stdout`, `stderr`. nil and why only
  if it can't run; one that fails is `ok = false`.
- Options, a second table: `cwd`; `env`, as `{CI = "1"}`, `false`
  removing one; `timeout`, in seconds, then it's killed.
- `plays.exec.start`: starts it; `:wait()` waits as `plays.exec` does.
  Options too: `stdout`, `stderr`, a function each piece of output goes
  to as it comes, not kept; `detach`.
- Those functions run as the script waits for a program, or runs on;
  never at once with other Lua.
- Stopped as the part of the script that started it ends: its top level,
  a handler or a timer. Detached, as the script ends.

## Folders

```lua
-- videos.lua: the video files in the folder `folder` names, by name
local video = {}
for _, format in ipairs(plays.app.formats()) do
  for _, extension in ipairs(format.extensions) do video[extension] = format.kind == "video" end
end
local found = {}
for _, entry in ipairs(assert(plays.ls(plays.args.folder))) do
  local extension = entry.name:match("%.(%w+)$")
  if entry.type == "file" and extension and video[extension:lower()] then
    found[#found + 1] = entry.path
  end
end
return found
```

- `plays.ls(folder)`: everything in it, hidden too, by name: `name`,
  `path`, its full path, and `type`, `"file"`, `"folder"` or `"other"`, a
  link's what it points at. nil and why if it can't be read. The folder
  from where the script runs, or from `~`.
- `plays.app.formats()`: the formats Plays opens, each with its `kind`,
  `"video"` or `"audio"`, and its `extensions`.

## JSON and Lua

- As calls and what they hand back convert them, so do
  `plays.json.encode(value, {indent = true})`, indented by two spaces, and
  `plays.json.decode(text)`; nil and why if they can't.
- null is nil.
- An object or a list is a table. A list from Plays stays one, empty too;
  another table is a list if it has items from 1, else an object: `{}` is
  `{}`.
- Integers stay integers; other numbers are floats.

## Examples

```lua
-- same-time.lua: every block in the window to the same time, then where
-- each is
for _, block in ipairs(plays.block.ls()) do
  plays.block.playback.seek{block_id = block.id, time = plays.args.time}
end
local where = {}
for _, block in ipairs(plays.block.ls()) do
  where[#where + 1] = plays.block.inspect{block_id = block.id}.position
end
return where
```

```lua
-- where.lua: where each block is, as JSON in the file `to` names, now
-- and every 5 seconds
local function save()
  local where = {}
  for _, block in ipairs(plays.block.ls()) do
    local position = plays.block.inspect{block_id = block.id}.position
    where[#where + 1] = {title = block.title, position = position}
  end
  local file = assert(io.open(plays.args.to, "w"))
  file:write(plays.json.encode(where, {indent = true}))
  file:close()
end
save()
plays.every(5, save)
```

```bash
plays do same-time.lua time=90   # [90.0, 90.0], to the frame
plays do where.lua to=where.json
plays do newest.lua folder=$HOME/Downloads
```
