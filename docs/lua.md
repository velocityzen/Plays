# Lua scripts

`plays do` runs a Lua 5.4 script. Like the rest of the command line, the
script is a client of the running Plays app. It runs once, from top to
bottom, and then it ends. If it has handlers (`plays.on`) or timers, it
continues to run with them ([lua-events.md](lua-events.md)). The
[`lua/`](../lua) folder has examples that you can run or start from.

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

- `plays.window_id`, `plays.block_id`: the window and the block that `-w`
  and `-b` name. Without these flags, they are the window in front and the
  block that keys go to. If there is no such window or block, they are nil.
- `require`: it looks for modules beside the script first, then where Lua
  itself looks. It never looks in the folder that the script runs in, unless
  the script itself is in that folder.
- The script has the Lua standard library, without `debug`, `io.popen`,
  `os.execute` and C modules. The functions in [Programs](#programs) run
  programs. `os.exit` is the same as `plays.stop`. `io.write` writes to
  stdout, in order with `print`.
- `--for` (`90`, `90s`, `10m`, `1.5h`): the longest time that the script
  runs, counted from its start. When the time is up, the script ends at its
  next call, wait, sleep, or program that it waits for. It ends wherever it
  is, and no `pcall` can hold it back. Its `plays.on_stop` function runs,
  and the exit status is 0.
- `--fail-fast`: see [lua-events.md](lua-events.md#failures).
- `--check`: it runs nothing, so it does not need Plays. For each mistake
  that it finds, it prints a line `file:line:column: what`. If it finds a
  mistake, the exit status is 1. A table that the script builds elsewhere
  passes, and so does a name that it cannot follow. It finds these mistakes,
  on handles too:
  - Lua that does not parse.
  - A command that Plays does not have.
  - An argument that the command does not take, an argument that it needs
    and does not get, or an argument with a value that it cannot have.
  - An event type or a cue that does not exist.

## In an editor

```bash
plays completions lua > plays.lua   # beside the scripts
```

- lua-language-server, and the editors that use it, use `plays.lua` to
  complete and describe `plays`: the commands, their arguments and what they
  return, the handles, and the events and their payloads. They also flag a
  command or a field that does not exist, and an argument that is missing or
  of the wrong type.
- Put `plays.lua` beside the scripts, or in a folder that
  `workspace.library` in `.luarc.json` lists. The [`lua/`](../lua) folder
  has `plays.lua` and a `.luarc.json`.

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

- `plays.args`: the `KEY=VALUE` arguments, each typed as it is written.
  `n=2` gives a number, `on=true` gives true, and `name=x` gives text.
- `--args`: JSON, or a JSON file after `@`. Use it for text that looks like
  a number, for example `{"name": "2"}`, and for lists and objects.

## What it prints

```bash
plays do -e 'return plays.block.inspect().volume'  # 100.0
plays do -e 'return plays.block.inspect().title'   # "talk.mkv", JSON
plays do -e 'print(plays.block.inspect().title)'   # talk.mkv
```

- The value that the script returns, as JSON. With `--json`, the JSON is
  indented. If the value is nil, it prints nothing.
- `print(...)`: a line on stdout. `plays.log(...)`: a line on stderr.
- An error: `plays do` prints its message, and the exit status is 1.
  `plays.stop(status)`: it ends the script at once with that exit status.
  Without a status, the exit status is 0. Ctrl-C: the exit status is 130
  ([Stopping](#stopping)).
- The other exit statuses are the same as for other commands: 3 for no such
  script, 4 for no Plays to ask, 5 for control from the command line turned
  off, and 6 for no answer in time.

## Calling Plays

```lua
plays.block.playback.seek{time = 90}            -- a command, by its id
plays.call("block.playback.seek", {time = 90})  -- the same
plays.block.playback.loop.on()                  -- looping, unless it is already
plays.block.playback.ab_loop.set_a{time = 10}   -- the part from 0:10
plays.block.playback.ab_loop.set_b{time = 25}   -- to 0:25
plays.block.playback.ab_loop.on()               -- repeats
local block = plays.block.inspect()
print(block.title, block.position, block.duration)
```

- A script can call every command in [commands.md](commands.md). The
  arguments of a command are a table.
- A command id starts with what the command acts on. `block.playback.pause`
  acts on a block, `window.playback.pause` on every block in a window, and
  `app.playback.pause` on every block in every window. The three groups have
  the same commands.
- A command that acts on a window acts on the window of the script. A
  command that acts on a block acts on the block of the script. The
  `window_id` and `block_id` arguments name another one, by id, label, or
  number.
- A path in the arguments, for example in `urls` of `app.open`, starts from
  the folder that the script runs in, or from `~`.
- A call returns what the command returns, and nothing more. A command that
  returns nothing gives `true`, as the `os.remove` function of Lua does.
  `plays.null` is null, to send a null.
- Each feature that turns on and off, for example looping or full screen,
  has three commands: `<feature>.toggle`, `.on` and `.off`. If the feature
  is already on, `.on` leaves it as it is. If it is already off, `.off`
  leaves it as it is.
- A command that fails returns nil and the reason, and the script continues.
  With `assert`, the script ends there. `plays.wait`, `plays.exec`,
  `plays.ls` and `plays.json` return in the same way.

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

- `plays.block(name)`, `plays.window(name)`: they get a block or a window by
  id, label, or number, as `-b` and `-w` name them. Without a name, they get
  the block or the window of the script. If there is no such block or
  window, they return nil and the reason. The handle that they return holds
  the block or the window by its id, `h.id`. So it stays the same block or
  window, even as blocks get new numbers.
- A block handle has the commands that act on a block, under their ids
  without `block.`. A window handle has the commands that act on a window or
  on its blocks, under their ids without `window.`: `w.playback.pause()`,
  `w.block.ls()`, `w.app.open{urls = {…}}`.
- `h.wait(event, filter, timeout, mark)`: the same as `plays.wait`, but only
  for the events of its block or window. Name an event as the handle names
  its commands, for example `b.wait("playback.ended")`, or in full, for
  example `w.wait("block.created")`. A block handle also waits for the cues
  of its block, for example `b.wait("position@+300f")`.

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

- `plays.sleep(seconds)`: it waits for that number of seconds.
- `plays.wait(event, filter, timeout)`: it returns the payload of the next
  event of that type whose fields are equal to those of the filter. It
  compares numbers by their values. If the filter is a function, it matches
  the events for which the function returns true.
  [commands.md](commands.md#events) lists the events and their fields.
- A list of types: it waits for the type that comes first. It returns the
  payload of that event, then its type.
- A cue, `block.<block>.position@120.5s` or `…@345f`: it waits for the block
  to reach that time or frame. `…@end`, `…@-5s` or `…@-120f` count back from
  the end of the block. `…@+10s` or `…@+300f` wait for the block to play
  that much more ([lua-events.md](lua-events.md#cues)). If the block closes
  first and there is nothing else to wait for, it returns nil and the
  reason.
- After `timeout` seconds, it returns nil and "timeout". If Plays goes away,
  it returns nil and the reason. Without a timeout, it waits with no limit.
- What a wait hears: what happens from the start of the last call before it,
  and also what that call does. In a handler, this is the last call in the
  handler. If there is no such call, it hears from the start of the wait. In
  a handler, it then hears from the event of the handler. Each event comes
  once, in order. The events that a wait passes over are gone, and handlers
  do not get them either.
- `plays.mark()`: it marks the present moment. A wait that gets the mark,
  `plays.wait(event, filter, timeout, mark)`, hears from the mark, not from
  the last call.
- A script hears all events. With `-w`, it hears only the events of that
  window.

## Timers

```lua
local ticking = plays.every(5, function()
  plays.log(plays.block.inspect().position) -- where it is, every 5 seconds
end)
plays.after(60, function() ticking:cancel() end)
```

- `plays.after(seconds, fn)`: it runs `fn` after that number of seconds.
  `plays.every(seconds, fn)`: it runs `fn` again each time that number of
  seconds passes.
- Each returns a timer. `:cancel()` stops the timer. If the script drops the
  timer, the timer continues to run.
- Timers run after the first run of the script is over, and never at the
  same time as other Lua. If a timer is due while a handler runs, the timer
  waits for the handler. If the timer misses ticks in that time, it runs
  once for them.
- Calls in a timer act on the window and the block of the script, even for a
  timer that a handler started.
- A script can have at most 1,024 timers at a time. More than that stops the
  script, with exit status 1.

## Stopping

```lua
-- tidy.lua: the window's blocks paused, however the script ends
plays.on_stop(function()
  for _, block in ipairs(plays.block.ls()) do plays.block.playback.pause{block_id = block.id} end
end)
```

- `plays.on_stop(fn)`: it runs `fn` once as the script ends: at the end of
  the script, at `plays.stop`, at an error, after the `--for` time, or at
  Ctrl-C. If Plays quits, `fn` does not run.
- Only the last function that the script gives runs. If the script gives
  nil, no function runs.
- If the script gave a function, Ctrl-C stops the script where it is, with
  exit status 130, and the function runs. A second Ctrl-C ends the script at
  once. If the script gave no function, the first Ctrl-C ends it at once.
- If the function fails, the script fails, with exit status 1, unless
  `plays.stop` gave an exit status.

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

- `plays.exec{program, arg...}`: it runs the program without a shell and
  waits for it. It returns `ok`, `code`, `stdout` and `stderr`. If a signal
  ended the program, `code` is nil. It returns nil and the reason only for a
  program that cannot run. A program that fails gives `ok = false`.
- The options are in a second table: `cwd`, `env` and `timeout`. In `env`,
  for example `{CI = "1"}`, a value of `false` removes a variable. `timeout`
  is in seconds. After that time, the `plays` command kills the program.
- `plays.exec.start`: it starts the program. `:wait()` waits for it as
  `plays.exec` does. It has more options: `stdout`, `stderr` and `detach`.
  `stdout` and `stderr` are functions. Each piece of output goes to the
  function as it comes, and the script does not keep it.
- These functions run while the script waits for a program, or while it
  continues to run. They never run at the same time as other Lua.
- The script stops a program at the end of the part of the script that
  started it: the top level, a handler, or a timer. It stops a detached
  program at the end of the script.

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

- `plays.ls(folder)`: it returns everything in the folder, hidden entries
  too, sorted by name. Each entry has `name`, `path` (its full path, or its
  `file://` URL if its name is not UTF-8) and `type`. `type` is `"file"`, `"folder"` or `"other"`. For a link, `type` is
  the type of what the link points at. If it cannot read the folder, it
  returns nil and the reason. The path of the folder starts from the folder
  that the script runs in, or from `~`.
- `plays.app.formats()`: it returns the formats that Plays opens. Each
  format has its `kind`, `"video"` or `"audio"`, and its `extensions`.

## JSON and Lua

- `plays.json.encode(value, {indent = true})` and `plays.json.decode(text)`
  convert values in the same way as calls and their return values do. With
  `indent`, the JSON is indented by two spaces. If they cannot convert a
  value, they return nil and the reason.
- JSON null is nil.
- A JSON object or list is a Lua table. A list from Plays stays a list, even
  an empty one. If another table has items from index 1, it is a list. If it
  does not, it is an object, so an empty table, `{}`, is the object `{}`.
- Integers stay integers. Other numbers are floats.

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
-- corner.lua: the last block over the others, `width` percent of the
-- window wide, in its top right corner
local last = assert(plays.block(#plays.block.ls()))
last.float.set_size{width = plays.args.width}
last.float.set_position{x = 100, y = 0}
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
plays do corner.lua width=25
plays do where.lua to=where.json
plays do newest.lua folder=$HOME/Downloads
```
