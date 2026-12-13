# Events in Lua scripts

The handlers of a script run as things happen in Plays. Each handler runs
for the events of its type. Handlers run only after the first run of the
script is over ([lua.md](lua.md)).

```lua
-- solo.lua: as a block plays, the others in its window pause
plays.on("block.playback.playing", function(ctx, event)
  for _, block in ipairs(plays.block.ls()) do
    if block.id ~= ctx.block_id then
      plays.block.playback.pause{block_id = block.id}
    end
  end
end)
```

```bash
plays do solo.lua   # listening: 1 handler; Ctrl-C to stop
```

## Handlers

- `plays.on(event, function(ctx, event))`: it registers a handler during the
  first run of the script. `plays.on` in a handler is an error.
- Handlers run after the first run is over, one at a time. They run in order
  for each event that the script hears from its first call or wait. If there
  is no call or wait, they run for each event from the end of the first run.
- `ctx.window_id`, `ctx.block_id`: the window and the block of the event.
  Calls in a handler act on them. `event`: the payload of the event.
- A wait or a sleep in a handler holds back the other handlers. A timer does
  not (see [Timers in handlers](#timers-in-handlers)).

## Events

- Every event in [commands.md](commands.md#events), by its type, for example
  `block.playback.ended` or `window.closed`, with the fields of its payload.
- The `.on` and `.off` events of a feature, for example
  `window.full_screen.on`. Plays sends them as the feature turns on or off,
  whatever turned it: a command, a click, or Settings.
- A misspelled type gives no error. A handler for it never runs.
- `block.playback.position` tells where a file is as it plays. A script
  hears it at most once a second, and only from the time that a wait or a
  handler is for it.
- Cues, by their names. A cue is a block reaching a time or a frame (see
  [Cues](#cues)).
- A script hears all events. With `-w`, it hears only the events of that
  window.

## Cues

```lua
-- stop-at.lua: the block plays on to the frame `frame` names, and pauses
local cue = ("block.%s.position@%df"):format(plays.block_id, plays.args.frame)
plays.on(cue, function(ctx, event)
  plays.block.playback.pause()
  plays.log(("paused at frame %d, %.3fs"):format(event.frame, event.time))
end)
```

```bash
plays -b 2 do stop-at.lua frame=345
```

- `block.<block>.position@120.5s`, or `…@345f`: a block reaching a time, in
  seconds, or a frame. Frames count from 0, as `frame` counts them.
  `<block>` names the block by id, label, or number, as `-b` names it. A cue
  goes wherever an event type goes: `plays.wait`, `plays.on`, `plays wait`,
  `plays events --cue`.
- A script hears a cue once, in any window, as the block plays to it or past
  it. It also hears the cue as the block lands on it, to within a frame, by
  a seek, a step, or the next loop. A seek past it does not count. If the
  block is already past the cue as the script sets it, the cue waits. The
  script hears it after the block goes back before it and plays on to it.
- `…@end`, `…@-5s` or `…@-120f`: a time or a frame, counted back from the
  end of the file in the block. `…@end` and `…@-1f` are its last frame. The
  block reaches them each time around a loop, as it reaches a time or a
  frame.
- `…@+10s`, or `…@+300f`: the block playing that much more, from where it
  is as the script sets the cue. What the block plays counts. What a seek, a
  step, or a loop jumps over does not count.
- The payload of a cue is the payload of `block.playback.position`. Plays
  sends it as the block reaches the cue, not once a second.
- A handler for a cue runs once, and then it is gone. If its block closes
  before the handler runs, the handler is gone, and a line on stderr says
  so. If its block closes, a wait for a cue fails.
- Plays refuses a cue for a block that does not exist, for a frame in a file
  that has only sound, and for a place from the end in a live stream.

## Running on

- A script with handlers or timers continues to run after its first run is
  over. It runs until one of these things happens:
  - The script calls `plays.stop`.
  - The `--for` time is up, counted from the start of the script
    ([lua.md](lua.md#running-a-script)).
  - You press Ctrl-C (exit status 130).
  - The script has no handlers, and no timer is left.
  - The script has handlers, and Plays quits or the window that `-w` names
    closes.
- `plays.on_stop(fn)` runs as the script stops ([lua.md](lua.md#stopping)).
- The script says on stderr what it runs:
  `listening: 2 handlers, running: 1 timer; Ctrl-C to stop`.

```lua
-- failed.lua: at the first file that fails, why, and exit status 1
plays.on("block.playback.failed", function(ctx, event)
  plays.log(event.block_title .. ": " .. event.error)
  plays.stop(1)
end)
```

## Failures

- If a handler, a timer, or a function that gets the output of a program
  fails, the script says so on stderr and continues. With `--fail-fast`, the
  script ends with exit status 1.
- A call that fails is not such a failure. It returns nil and the reason
  ([lua.md](lua.md#calling-plays)).

## Handlers or waits

- `plays.wait`: one event, and the script continues from it. For example,
  open a file, then wait for its end.
- `plays.on`: every event of a type, for as long as the script continues to
  run.

## Timers in handlers

```lua
-- settled.lua: a window's blocks, once they've stopped moving for half
-- a second
local settling = {}
plays.on("window.layout_changed", function(ctx, event)
  if settling[ctx.window_id] then settling[ctx.window_id]:cancel() end
  settling[ctx.window_id] = plays.after(0.5, function()
    settling[ctx.window_id] = nil
    print(plays.json.encode(plays.block.ls{window_id = ctx.window_id}))
  end)
end)
```

- `plays.after` in a handler: the timer runs once the events settle, not at
  each event. The handler continues at once.
- Calls in a timer act on the window and the block of the script, even for a
  timer that a handler started. To act on the window or the block of the
  event, name it, for example `{window_id = ctx.window_id}`.

## Examples

```lua
-- opened.lua: each file opened, a line in the file `to` names
local log = assert(io.open(plays.args.to, "a"))
plays.on("block.playback.opened", function(ctx, event)
  log:write(os.date("%Y-%m-%d %H:%M:%S "), event.file or event.url, "\n")
  log:flush()
end)
```

```lua
-- ended.lua: on macOS, a notification as each file ends
plays.on("block.playback.ended", function(ctx, event)
  plays.exec{"osascript", "-e", "on run argv",
    "-e", 'display notification (item 1 of argv) with title "Plays"',
    "-e", "end run", event.block_title}
end)
```

```lua
-- clean.lua: nothing over the video while a window is full screen
plays.on("window.full_screen.on", function() plays.window.ui.off() end)
plays.on("window.full_screen.off", function() plays.window.ui.on() end)
```

```bash
plays do opened.lua to=$HOME/plays.log --for 8h
plays do ended.lua
plays do clean.lua
```
