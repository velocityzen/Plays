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
---@field path string Its full path.
---@field type "file"|"folder"|"other" What it is; a link's, what it points at.

---@class plays.JsonOptions
---@field indent? boolean Indented by two spaces.

---The API of `plays do` scripts: Plays' commands, by id, and the rest.
---@class plays
---@field args table<string, any> `KEY=VALUE` typed as written, `n=2` a number, `on=true` true, `name=x` text; or `--args`' JSON.
---@field window_id string? The window `-w` names, else the one in front; nil where there's none.
---@field block_id string? The block `-b` names, else the one keys go to; nil where there's none.
---@field null lightuserdata null, to send one.
---@field app plays.app
---@field block plays.block
---@field cast plays.cast
---@field cli plays.cli
---@field output plays.output
---@field screen plays.screen
---@field window plays.window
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
---@overload fun(event: "app.command_run", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.command_run?, string?
---@overload fun(event: "app.client_connected", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.client_connected?, string?
---@overload fun(event: "app.client_left", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.client_left?, string?
---@overload fun(event: "app.ui.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.ui.on?, string?
---@overload fun(event: "app.ui.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.ui.off?, string?
---@overload fun(event: "app.controls.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.controls.on?, string?
---@overload fun(event: "app.controls.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.controls.off?, string?
---@overload fun(event: "app.top_bar.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.top_bar.on?, string?
---@overload fun(event: "app.top_bar.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.top_bar.off?, string?
---@overload fun(event: "app.track_switcher.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.track_switcher.on?, string?
---@overload fun(event: "app.track_switcher.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.track_switcher.off?, string?
---@overload fun(event: "app.notes.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.notes.on?, string?
---@overload fun(event: "app.notes.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.notes.off?, string?
---@overload fun(event: "app.quit", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.quit?, string?
---@overload fun(event: "window.created", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.created?, string?
---@overload fun(event: "window.closed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.closed?, string?
---@overload fun(event: "window.label_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.label_changed?, string?
---@overload fun(event: "window.active_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.active_changed?, string?
---@overload fun(event: "window.video_only.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.video_only.on?, string?
---@overload fun(event: "window.video_only.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.video_only.off?, string?
---@overload fun(event: "window.full_screen.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.full_screen.on?, string?
---@overload fun(event: "window.full_screen.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.full_screen.off?, string?
---@overload fun(event: "window.float_on_top.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top.on?, string?
---@overload fun(event: "window.float_on_top.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top.off?, string?
---@overload fun(event: "window.float_on_top_while_playing.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top_while_playing.on?, string?
---@overload fun(event: "window.float_on_top_while_playing.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top_while_playing.off?, string?
---@overload fun(event: "window.ui.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.ui.on?, string?
---@overload fun(event: "window.ui.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.ui.off?, string?
---@overload fun(event: "window.controls.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.controls.on?, string?
---@overload fun(event: "window.controls.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.controls.off?, string?
---@overload fun(event: "window.top_bar.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.top_bar.on?, string?
---@overload fun(event: "window.top_bar.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.top_bar.off?, string?
---@overload fun(event: "window.track_switcher.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.track_switcher.on?, string?
---@overload fun(event: "window.track_switcher.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.track_switcher.off?, string?
---@overload fun(event: "window.notes.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.notes.on?, string?
---@overload fun(event: "window.notes.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.notes.off?, string?
---@overload fun(event: "window.layout_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.layout_changed?, string?
---@overload fun(event: "block.created", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.created?, string?
---@overload fun(event: "block.moved", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.moved?, string?
---@overload fun(event: "block.closed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.closed?, string?
---@overload fun(event: "block.label_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.label_changed?, string?
---@overload fun(event: "block.active_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.active_changed?, string?
---@overload fun(event: "block.picture_in_picture.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.picture_in_picture.on?, string?
---@overload fun(event: "block.picture_in_picture.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.picture_in_picture.off?, string?
---@overload fun(event: "block.console.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.on?, string?
---@overload fun(event: "block.console.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.off?, string?
---@overload fun(event: "block.console.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.window.on?, string?
---@overload fun(event: "block.console.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.window.off?, string?
---@overload fun(event: "block.ui.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.ui.on?, string?
---@overload fun(event: "block.ui.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.ui.off?, string?
---@overload fun(event: "block.controls.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.controls.on?, string?
---@overload fun(event: "block.controls.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.controls.off?, string?
---@overload fun(event: "block.top_bar.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.top_bar.on?, string?
---@overload fun(event: "block.top_bar.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.top_bar.off?, string?
---@overload fun(event: "block.track_switcher.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.track_switcher.on?, string?
---@overload fun(event: "block.track_switcher.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.track_switcher.off?, string?
---@overload fun(event: "block.notes.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.notes.on?, string?
---@overload fun(event: "block.notes.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.notes.off?, string?
---@overload fun(event: "block.playback.loop.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.loop.on?, string?
---@overload fun(event: "block.playback.loop.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.loop.off?, string?
---@overload fun(event: "block.playback.opened", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.opened?, string?
---@overload fun(event: "block.playback.open_failed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.open_failed?, string?
---@overload fun(event: "block.playback.failed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.failed?, string?
---@overload fun(event: "block.playback.playing", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.playing?, string?
---@overload fun(event: "block.playback.paused", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.paused?, string?
---@overload fun(event: "block.playback.seeked", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.seeked?, string?
---@overload fun(event: "block.playback.ended", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ended?, string?
---@overload fun(event: "block.playback.position", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.position?, string?
---@overload fun(event: "block.playback.speed_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.speed_changed?, string?
---@overload fun(event: "block.playback.chapter_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.chapter_changed?, string?
---@overload fun(event: "block.playback.track_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.track_changed?, string?
---@overload fun(event: "block.playlist.changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.changed?, string?
---@overload fun(event: "block.playlist.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.window.on?, string?
---@overload fun(event: "block.playlist.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.window.off?, string?
---@overload fun(event: "block.audio.volume_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.volume_changed?, string?
---@overload fun(event: "block.audio.mute.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.mute.on?, string?
---@overload fun(event: "block.audio.mute.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.mute.off?, string?
---@overload fun(event: "block.subtitles.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.on?, string?
---@overload fun(event: "block.subtitles.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.off?, string?
---@overload fun(event: "block.subtitles.forced.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.on?, string?
---@overload fun(event: "block.subtitles.forced.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.off?, string?
---@overload fun(event: "block.video.deinterlace.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.on?, string?
---@overload fun(event: "block.video.deinterlace.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.off?, string?
---@overload fun(event: "cast.devices_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.devices_changed?, string?
---@overload fun(event: "cast.started", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.started?, string?
---@overload fun(event: "cast.ended", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.ended?, string?
---@overload fun(event: "output.devices_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.output.devices_changed?, string?
---@overload fun(event: "output.route_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.output.route_changed?, string?
---@overload fun(event: "app.settings.changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.settings.changed?, string?
---@overload fun(event: "app.settings.keymap_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.settings.keymap_changed?, string?
function plays.wait(event, filter, timeout, mark) end

---Now, for a wait to hear from: `plays.wait(event, filter, timeout, mark)`.
---@return integer? mark
---@return string? why
function plays.mark() end

---Runs `handler` for each event of that type, once the script's first run is over, one at a time; the script runs on.
---@param event plays.EventType Its type, or a cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, `…@+10s`.
---@param handler fun(ctx: plays.Context, event: table)
---@overload fun(event: "app.command_run", handler: fun(ctx: plays.Context, event: plays.Event.app.command_run))
---@overload fun(event: "app.client_connected", handler: fun(ctx: plays.Context, event: plays.Event.app.client_connected))
---@overload fun(event: "app.client_left", handler: fun(ctx: plays.Context, event: plays.Event.app.client_left))
---@overload fun(event: "app.ui.on", handler: fun(ctx: plays.Context, event: plays.Event.app.ui.on))
---@overload fun(event: "app.ui.off", handler: fun(ctx: plays.Context, event: plays.Event.app.ui.off))
---@overload fun(event: "app.controls.on", handler: fun(ctx: plays.Context, event: plays.Event.app.controls.on))
---@overload fun(event: "app.controls.off", handler: fun(ctx: plays.Context, event: plays.Event.app.controls.off))
---@overload fun(event: "app.top_bar.on", handler: fun(ctx: plays.Context, event: plays.Event.app.top_bar.on))
---@overload fun(event: "app.top_bar.off", handler: fun(ctx: plays.Context, event: plays.Event.app.top_bar.off))
---@overload fun(event: "app.track_switcher.on", handler: fun(ctx: plays.Context, event: plays.Event.app.track_switcher.on))
---@overload fun(event: "app.track_switcher.off", handler: fun(ctx: plays.Context, event: plays.Event.app.track_switcher.off))
---@overload fun(event: "app.notes.on", handler: fun(ctx: plays.Context, event: plays.Event.app.notes.on))
---@overload fun(event: "app.notes.off", handler: fun(ctx: plays.Context, event: plays.Event.app.notes.off))
---@overload fun(event: "app.quit", handler: fun(ctx: plays.Context, event: plays.Event.app.quit))
---@overload fun(event: "window.created", handler: fun(ctx: plays.Context, event: plays.Event.window.created))
---@overload fun(event: "window.closed", handler: fun(ctx: plays.Context, event: plays.Event.window.closed))
---@overload fun(event: "window.label_changed", handler: fun(ctx: plays.Context, event: plays.Event.window.label_changed))
---@overload fun(event: "window.active_changed", handler: fun(ctx: plays.Context, event: plays.Event.window.active_changed))
---@overload fun(event: "window.video_only.on", handler: fun(ctx: plays.Context, event: plays.Event.window.video_only.on))
---@overload fun(event: "window.video_only.off", handler: fun(ctx: plays.Context, event: plays.Event.window.video_only.off))
---@overload fun(event: "window.full_screen.on", handler: fun(ctx: plays.Context, event: plays.Event.window.full_screen.on))
---@overload fun(event: "window.full_screen.off", handler: fun(ctx: plays.Context, event: plays.Event.window.full_screen.off))
---@overload fun(event: "window.float_on_top.on", handler: fun(ctx: plays.Context, event: plays.Event.window.float_on_top.on))
---@overload fun(event: "window.float_on_top.off", handler: fun(ctx: plays.Context, event: plays.Event.window.float_on_top.off))
---@overload fun(event: "window.float_on_top_while_playing.on", handler: fun(ctx: plays.Context, event: plays.Event.window.float_on_top_while_playing.on))
---@overload fun(event: "window.float_on_top_while_playing.off", handler: fun(ctx: plays.Context, event: plays.Event.window.float_on_top_while_playing.off))
---@overload fun(event: "window.ui.on", handler: fun(ctx: plays.Context, event: plays.Event.window.ui.on))
---@overload fun(event: "window.ui.off", handler: fun(ctx: plays.Context, event: plays.Event.window.ui.off))
---@overload fun(event: "window.controls.on", handler: fun(ctx: plays.Context, event: plays.Event.window.controls.on))
---@overload fun(event: "window.controls.off", handler: fun(ctx: plays.Context, event: plays.Event.window.controls.off))
---@overload fun(event: "window.top_bar.on", handler: fun(ctx: plays.Context, event: plays.Event.window.top_bar.on))
---@overload fun(event: "window.top_bar.off", handler: fun(ctx: plays.Context, event: plays.Event.window.top_bar.off))
---@overload fun(event: "window.track_switcher.on", handler: fun(ctx: plays.Context, event: plays.Event.window.track_switcher.on))
---@overload fun(event: "window.track_switcher.off", handler: fun(ctx: plays.Context, event: plays.Event.window.track_switcher.off))
---@overload fun(event: "window.notes.on", handler: fun(ctx: plays.Context, event: plays.Event.window.notes.on))
---@overload fun(event: "window.notes.off", handler: fun(ctx: plays.Context, event: plays.Event.window.notes.off))
---@overload fun(event: "window.layout_changed", handler: fun(ctx: plays.Context, event: plays.Event.window.layout_changed))
---@overload fun(event: "block.created", handler: fun(ctx: plays.Context, event: plays.Event.block.created))
---@overload fun(event: "block.moved", handler: fun(ctx: plays.Context, event: plays.Event.block.moved))
---@overload fun(event: "block.closed", handler: fun(ctx: plays.Context, event: plays.Event.block.closed))
---@overload fun(event: "block.label_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.label_changed))
---@overload fun(event: "block.active_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.active_changed))
---@overload fun(event: "block.picture_in_picture.on", handler: fun(ctx: plays.Context, event: plays.Event.block.picture_in_picture.on))
---@overload fun(event: "block.picture_in_picture.off", handler: fun(ctx: plays.Context, event: plays.Event.block.picture_in_picture.off))
---@overload fun(event: "block.console.on", handler: fun(ctx: plays.Context, event: plays.Event.block.console.on))
---@overload fun(event: "block.console.off", handler: fun(ctx: plays.Context, event: plays.Event.block.console.off))
---@overload fun(event: "block.console.window.on", handler: fun(ctx: plays.Context, event: plays.Event.block.console.window.on))
---@overload fun(event: "block.console.window.off", handler: fun(ctx: plays.Context, event: plays.Event.block.console.window.off))
---@overload fun(event: "block.ui.on", handler: fun(ctx: plays.Context, event: plays.Event.block.ui.on))
---@overload fun(event: "block.ui.off", handler: fun(ctx: plays.Context, event: plays.Event.block.ui.off))
---@overload fun(event: "block.controls.on", handler: fun(ctx: plays.Context, event: plays.Event.block.controls.on))
---@overload fun(event: "block.controls.off", handler: fun(ctx: plays.Context, event: plays.Event.block.controls.off))
---@overload fun(event: "block.top_bar.on", handler: fun(ctx: plays.Context, event: plays.Event.block.top_bar.on))
---@overload fun(event: "block.top_bar.off", handler: fun(ctx: plays.Context, event: plays.Event.block.top_bar.off))
---@overload fun(event: "block.track_switcher.on", handler: fun(ctx: plays.Context, event: plays.Event.block.track_switcher.on))
---@overload fun(event: "block.track_switcher.off", handler: fun(ctx: plays.Context, event: plays.Event.block.track_switcher.off))
---@overload fun(event: "block.notes.on", handler: fun(ctx: plays.Context, event: plays.Event.block.notes.on))
---@overload fun(event: "block.notes.off", handler: fun(ctx: plays.Context, event: plays.Event.block.notes.off))
---@overload fun(event: "block.playback.loop.on", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.loop.on))
---@overload fun(event: "block.playback.loop.off", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.loop.off))
---@overload fun(event: "block.playback.opened", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.opened))
---@overload fun(event: "block.playback.open_failed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.open_failed))
---@overload fun(event: "block.playback.failed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.failed))
---@overload fun(event: "block.playback.playing", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.playing))
---@overload fun(event: "block.playback.paused", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.paused))
---@overload fun(event: "block.playback.seeked", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.seeked))
---@overload fun(event: "block.playback.ended", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.ended))
---@overload fun(event: "block.playback.position", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.position))
---@overload fun(event: "block.playback.speed_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.speed_changed))
---@overload fun(event: "block.playback.chapter_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.chapter_changed))
---@overload fun(event: "block.playback.track_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.track_changed))
---@overload fun(event: "block.playlist.changed", handler: fun(ctx: plays.Context, event: plays.Event.block.playlist.changed))
---@overload fun(event: "block.playlist.window.on", handler: fun(ctx: plays.Context, event: plays.Event.block.playlist.window.on))
---@overload fun(event: "block.playlist.window.off", handler: fun(ctx: plays.Context, event: plays.Event.block.playlist.window.off))
---@overload fun(event: "block.audio.volume_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.volume_changed))
---@overload fun(event: "block.audio.mute.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.mute.on))
---@overload fun(event: "block.audio.mute.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.mute.off))
---@overload fun(event: "block.subtitles.on", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.on))
---@overload fun(event: "block.subtitles.off", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.off))
---@overload fun(event: "block.subtitles.forced.on", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.forced.on))
---@overload fun(event: "block.subtitles.forced.off", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.forced.off))
---@overload fun(event: "block.video.deinterlace.on", handler: fun(ctx: plays.Context, event: plays.Event.block.video.deinterlace.on))
---@overload fun(event: "block.video.deinterlace.off", handler: fun(ctx: plays.Context, event: plays.Event.block.video.deinterlace.off))
---@overload fun(event: "cast.devices_changed", handler: fun(ctx: plays.Context, event: plays.Event.cast.devices_changed))
---@overload fun(event: "cast.started", handler: fun(ctx: plays.Context, event: plays.Event.cast.started))
---@overload fun(event: "cast.ended", handler: fun(ctx: plays.Context, event: plays.Event.cast.ended))
---@overload fun(event: "output.devices_changed", handler: fun(ctx: plays.Context, event: plays.Event.output.devices_changed))
---@overload fun(event: "output.route_changed", handler: fun(ctx: plays.Context, event: plays.Event.output.route_changed))
---@overload fun(event: "app.settings.changed", handler: fun(ctx: plays.Context, event: plays.Event.app.settings.changed))
---@overload fun(event: "app.settings.keymap_changed", handler: fun(ctx: plays.Context, event: plays.Event.app.settings.keymap_changed))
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

---@alias plays.CommandId
---| "app.inspect" # Inspect Plays
---| "app.formats" # List Formats
---| "app.open" # Open Paths or URLs
---| "app.clear_recent_files" # Clear Recent Files
---| "app.about" # About Plays
---| "app.default_player" # Make Plays the Default Player…
---| "app.check_for_updates" # Check for Updates…
---| "app.restart_to_update" # Restart to Update
---| "app.copy_version_info" # Copy Version Info
---| "app.copy_debug_info" # Copy Debug Info
---| "app.sponsor" # Sponsor Plays
---| "app.open_repository" # Plays on GitHub
---| "app.ui.toggle" # Show/Hide All in Every Window
---| "app.ui.on" # Show All in Every Window
---| "app.ui.off" # Hide All in Every Window
---| "app.controls.toggle" # Show/Hide Controls in Every Window
---| "app.controls.on" # Show Controls in Every Window
---| "app.controls.off" # Hide Controls in Every Window
---| "app.top_bar.toggle" # Show/Hide Top Bar in Every Window
---| "app.top_bar.on" # Show Top Bar in Every Window
---| "app.top_bar.off" # Hide Top Bar in Every Window
---| "app.track_switcher.toggle" # Show/Hide Switcher in Every Window
---| "app.track_switcher.on" # Show Switcher in Every Window
---| "app.track_switcher.off" # Hide Switcher in Every Window
---| "app.notes.toggle" # Show/Hide Notes in Every Window
---| "app.notes.on" # Show Notes in Every Window
---| "app.notes.off" # Hide Notes in Every Window
---| "app.quit" # Quit Plays
---| "app.fit" # Fit or Fill in Every Window
---| "app.fit.toggle" # Fit/Fill in Every Window
---| "app.next_episode_countdown.toggle" # Show/Hide Next Episode Countdown
---| "app.next_episode_countdown.on" # Show Next Episode Countdown
---| "app.next_episode_countdown.off" # Hide Next Episode Countdown
---| "window.ls" # List Windows
---| "window.inspect" # Inspect Window
---| "window.new" # New Window
---| "window.open_files" # Open…
---| "window.open_url" # Open URL…
---| "window.command_palette" # Command Palette…
---| "window.go_to" # Go to…
---| "window.close" # Close Window
---| "window.close_others" # Close Other Windows
---| "window.rename" # Rename Window…
---| "window.focus" # Go to Window
---| "window.next" # Next Window
---| "window.previous" # Previous Window
---| "window.back" # Go Back One Window
---| "window.recent" # Go to Recent Window
---| "window.move" # Move Window To
---| "window.move.backward" # Move Window Backward
---| "window.move.forward" # Move Window Forward
---| "window.full_screen.toggle" # Full Screen
---| "window.full_screen.on" # Enter Full Screen
---| "window.full_screen.off" # Exit Full Screen
---| "window.match_video_size" # Match Video Size
---| "window.float_on_top.toggle" # Float on Top
---| "window.float_on_top.on" # Start Floating on Top
---| "window.float_on_top.off" # Stop Floating on Top
---| "window.float_on_top_while_playing.toggle" # Float on Top While Playing
---| "window.float_on_top_while_playing.on" # Start Floating on Top While Playing
---| "window.float_on_top_while_playing.off" # Stop Floating on Top While Playing
---| "window.show_on_screen" # Show on Screen
---| "window.video_only.toggle" # Video Only
---| "window.video_only.on" # Show Video Only
---| "window.video_only.off" # Show More Than Video
---| "window.ui.toggle" # Show/Hide All in Window
---| "window.ui.on" # Show All in Window
---| "window.ui.off" # Hide All in Window
---| "window.set_ui" # Show Panels in Window
---| "window.controls.toggle" # Show/Hide Controls in Window
---| "window.controls.on" # Show Controls in Window
---| "window.controls.off" # Hide Controls in Window
---| "window.top_bar.toggle" # Show/Hide Top Bar in Window
---| "window.top_bar.on" # Show Top Bar in Window
---| "window.top_bar.off" # Hide Top Bar in Window
---| "window.track_switcher.toggle" # Show/Hide Switcher in Window
---| "window.track_switcher.on" # Show Switcher in Window
---| "window.track_switcher.off" # Hide Switcher in Window
---| "window.notes.toggle" # Show/Hide Notes in Window
---| "window.notes.on" # Show Notes in Window
---| "window.notes.off" # Hide Notes in Window
---| "window.fit" # Fit or Fill in Window
---| "window.fit.toggle" # Fit/Fill in Window
---| "block.ls" # List Blocks
---| "block.inspect" # Inspect Block
---| "block.focus" # Go to Block
---| "block.close" # Close Block
---| "block.close_all" # Close All Files
---| "block.close_others" # Close Other Files
---| "block.focus.left" # Focus Block to the Left
---| "block.focus.right" # Focus Block to the Right
---| "block.focus.up" # Focus Block Above
---| "block.focus.down" # Focus Block Below
---| "block.focus.previous" # Focus Previous Block
---| "block.focus.next" # Focus Next Block
---| "block.back" # Go Back One Block
---| "block.recent" # Go to Recent Block
---| "block.move.left" # Move Block Left
---| "block.move.right" # Move Block Right
---| "block.move.up" # Move Block Up
---| "block.move.down" # Move Block Down
---| "block.zoom" # Maximize Block
---| "block.rename" # Rename Block…
---| "block.move" # Move Block To
---| "block.place" # Put Block Beside
---| "block.swap" # Swap Block With
---| "block.move_to_window" # Move Block to Window
---| "block.move_to_new_window" # Move Block to New Window
---| "block.copy_path" # Copy File Path
---| "block.copy_time" # Copy Current Time
---| "block.picture_in_picture.toggle" # Picture in Picture
---| "block.picture_in_picture.on" # Enter Picture in Picture
---| "block.picture_in_picture.off" # Exit Picture in Picture
---| "block.ui.toggle" # Show/Hide All
---| "block.ui.on" # Show All
---| "block.ui.off" # Hide All
---| "block.set_ui" # Show Panels
---| "block.controls.toggle" # Show/Hide Controls
---| "block.controls.on" # Show Controls
---| "block.controls.off" # Hide Controls
---| "block.top_bar.toggle" # Show/Hide Top Bar
---| "block.top_bar.on" # Show Top Bar
---| "block.top_bar.off" # Hide Top Bar
---| "block.track_switcher.toggle" # Show/Hide Switcher
---| "block.track_switcher.on" # Show Switcher
---| "block.track_switcher.off" # Hide Switcher
---| "block.notes.toggle" # Show/Hide Notes
---| "block.notes.on" # Show Notes
---| "block.notes.off" # Hide Notes
---| "block.console.toggle" # Show/Hide Console
---| "block.console.on" # Show Console
---| "block.console.off" # Hide Console
---| "block.console.window.toggle" # Show/Hide Console Window
---| "block.console.window.on" # Show Console Window
---| "block.console.window.off" # Close Console Window
---| "block.fit" # Fit or Fill
---| "block.fit.toggle" # Fit/Fill
---| "block.playback.play_pause" # Play/Pause
---| "block.playback.play" # Play
---| "block.playback.pause" # Pause
---| "block.playback.seek" # Seek To
---| "block.playback.seek_forward" # Seek Forward
---| "block.playback.seek_backward" # Seek Backward
---| "block.playback.next_frame" # Next Frame
---| "block.playback.previous_frame" # Previous Frame
---| "block.playback.next_chapter" # Next Chapter
---| "block.playback.previous_chapter" # Previous Chapter
---| "block.playback.skip" # Skip Intro or Credits
---| "block.playback.stay" # Stay on This File
---| "block.playback.go_to_chapter" # Go to Chapter
---| "block.playback.restart" # Restart
---| "block.playback.go_live" # Go Live
---| "block.playback.previous_file" # Previous File
---| "block.playback.next_file" # Next File
---| "block.playback.play_file" # Play File Instead
---| "block.playback.loop.toggle" # Loop
---| "block.playback.loop.on" # Start Looping
---| "block.playback.loop.off" # Stop Looping
---| "block.playback.faster" # Faster
---| "block.playback.slower" # Slower
---| "block.playback.normal_speed" # Normal Speed
---| "block.playback.set_speed" # Speed
---| "block.playback.sync_all" # Sync All to This Block
---| "window.playback.play_pause" # Play/Pause in Window
---| "window.playback.play" # Play in Window
---| "window.playback.pause" # Pause in Window
---| "window.playback.seek" # Seek To in Window
---| "window.playback.seek_forward" # Seek Forward in Window
---| "window.playback.seek_backward" # Seek Backward in Window
---| "window.playback.next_frame" # Next Frame in Window
---| "window.playback.previous_frame" # Previous Frame in Window
---| "window.playback.next_chapter" # Next Chapter in Window
---| "window.playback.previous_chapter" # Previous Chapter in Window
---| "window.playback.go_to_chapter" # Go to Chapter in Window
---| "window.playback.restart" # Restart in Window
---| "window.playback.go_live" # Go Live in Window
---| "window.playback.previous_file" # Previous File in Window
---| "window.playback.next_file" # Next File in Window
---| "window.playback.play_file" # Play File Instead in Window
---| "window.playback.loop.toggle" # Loop in Window
---| "window.playback.loop.on" # Start Looping in Window
---| "window.playback.loop.off" # Stop Looping in Window
---| "window.playback.faster" # Faster in Window
---| "window.playback.slower" # Slower in Window
---| "window.playback.normal_speed" # Normal Speed in Window
---| "window.playback.set_speed" # Speed in Window
---| "app.playback.play_pause" # Play/Pause in Every Window
---| "app.playback.play" # Play in Every Window
---| "app.playback.pause" # Pause in Every Window
---| "app.playback.seek" # Seek To in Every Window
---| "app.playback.seek_forward" # Seek Forward in Every Window
---| "app.playback.seek_backward" # Seek Backward in Every Window
---| "app.playback.next_frame" # Next Frame in Every Window
---| "app.playback.previous_frame" # Previous Frame in Every Window
---| "app.playback.next_chapter" # Next Chapter in Every Window
---| "app.playback.previous_chapter" # Previous Chapter in Every Window
---| "app.playback.go_to_chapter" # Go to Chapter in Every Window
---| "app.playback.restart" # Restart in Every Window
---| "app.playback.go_live" # Go Live in Every Window
---| "app.playback.previous_file" # Previous File in Every Window
---| "app.playback.next_file" # Next File in Every Window
---| "app.playback.play_file" # Play File Instead in Every Window
---| "app.playback.loop.toggle" # Loop in Every Window
---| "app.playback.loop.on" # Start Looping in Every Window
---| "app.playback.loop.off" # Stop Looping in Every Window
---| "app.playback.faster" # Faster in Every Window
---| "app.playback.slower" # Slower in Every Window
---| "app.playback.normal_speed" # Normal Speed in Every Window
---| "app.playback.set_speed" # Speed in Every Window
---| "block.playlist.ls" # List Playlist
---| "block.playlist.window.toggle" # Show/Hide Playlist Window
---| "block.playlist.window.on" # Show Playlist Window
---| "block.playlist.window.off" # Close Playlist Window
---| "block.playlist.play" # Play from Playlist
---| "block.playlist.move" # Move in Playlist
---| "block.playlist.add" # Add to Playlist…
---| "block.playlist.remove" # Take Out of Playlist
---| "block.playlist.save" # Save Playlist…
---| "block.audio.volume_up" # Volume Up
---| "block.audio.volume_down" # Volume Down
---| "block.audio.set_volume" # Set Volume
---| "block.audio.mute.toggle" # Mute/Unmute
---| "block.audio.mute.on" # Mute
---| "block.audio.mute.off" # Unmute
---| "block.audio.next_track" # Next Audio Track
---| "block.audio.previous_track" # Previous Audio Track
---| "block.audio.select_track" # Pick Audio Track
---| "block.audio.add_file" # Add Audio File…
---| "block.audio.earlier" # Audio Earlier
---| "block.audio.later" # Audio Later
---| "block.audio.reset_delay" # Reset Audio Delay
---| "window.audio.volume_up" # Volume Up in Window
---| "window.audio.volume_down" # Volume Down in Window
---| "window.audio.set_volume" # Set Volume in Window
---| "window.audio.mute.toggle" # Mute/Unmute in Window
---| "window.audio.mute.on" # Mute in Window
---| "window.audio.mute.off" # Unmute in Window
---| "window.audio.next_track" # Next Audio Track in Window
---| "window.audio.previous_track" # Previous Audio Track in Window
---| "window.audio.select_track" # Pick Audio Track in Window
---| "window.audio.earlier" # Audio Earlier in Window
---| "window.audio.later" # Audio Later in Window
---| "window.audio.reset_delay" # Reset Audio Delay in Window
---| "app.audio.volume_up" # Volume Up in Every Window
---| "app.audio.volume_down" # Volume Down in Every Window
---| "app.audio.set_volume" # Set Volume in Every Window
---| "app.audio.mute.toggle" # Mute/Unmute in Every Window
---| "app.audio.mute.on" # Mute in Every Window
---| "app.audio.mute.off" # Unmute in Every Window
---| "app.audio.next_track" # Next Audio Track in Every Window
---| "app.audio.previous_track" # Previous Audio Track in Every Window
---| "app.audio.select_track" # Pick Audio Track in Every Window
---| "app.audio.earlier" # Audio Earlier in Every Window
---| "app.audio.later" # Audio Later in Every Window
---| "app.audio.reset_delay" # Reset Audio Delay in Every Window
---| "block.subtitles.next_track" # Next Subtitles
---| "block.subtitles.previous_track" # Previous Subtitles
---| "block.subtitles.select_track" # Pick Subtitles
---| "block.subtitles.add_file" # Add Subtitle File…
---| "block.subtitles.toggle" # Show/Hide Subtitles
---| "block.subtitles.on" # Show Subtitles
---| "block.subtitles.off" # Hide Subtitles
---| "block.subtitles.forced.toggle" # Forced Subtitles Only
---| "block.subtitles.forced.on" # Show Forced Subtitles Only
---| "block.subtitles.forced.off" # Show All Subtitles
---| "block.subtitles.bigger" # Bigger Subtitles
---| "block.subtitles.smaller" # Smaller Subtitles
---| "block.subtitles.up" # Move Subtitles Up
---| "block.subtitles.down" # Move Subtitles Down
---| "block.subtitles.earlier" # Subtitles Earlier
---| "block.subtitles.later" # Subtitles Later
---| "block.subtitles.reset_delay" # Reset Subtitle Delay
---| "block.subtitles.sync" # Sync Subtitles to Sound
---| "window.subtitles.next_track" # Next Subtitles in Window
---| "window.subtitles.previous_track" # Previous Subtitles in Window
---| "window.subtitles.select_track" # Pick Subtitles in Window
---| "window.subtitles.toggle" # Show/Hide Subtitles in Window
---| "window.subtitles.on" # Show Subtitles in Window
---| "window.subtitles.off" # Hide Subtitles in Window
---| "window.subtitles.forced.toggle" # Forced Subtitles Only in Window
---| "window.subtitles.forced.on" # Show Forced Subtitles Only in Window
---| "window.subtitles.forced.off" # Show All Subtitles in Window
---| "window.subtitles.earlier" # Subtitles Earlier in Window
---| "window.subtitles.later" # Subtitles Later in Window
---| "window.subtitles.reset_delay" # Reset Subtitle Delay in Window
---| "app.subtitles.next_track" # Next Subtitles in Every Window
---| "app.subtitles.previous_track" # Previous Subtitles in Every Window
---| "app.subtitles.select_track" # Pick Subtitles in Every Window
---| "app.subtitles.toggle" # Show/Hide Subtitles in Every Window
---| "app.subtitles.on" # Show Subtitles in Every Window
---| "app.subtitles.off" # Hide Subtitles in Every Window
---| "app.subtitles.forced.toggle" # Forced Subtitles Only in Every Window
---| "app.subtitles.forced.on" # Show Forced Subtitles Only in Every Window
---| "app.subtitles.forced.off" # Show All Subtitles in Every Window
---| "app.subtitles.earlier" # Subtitles Earlier in Every Window
---| "app.subtitles.later" # Subtitles Later in Every Window
---| "app.subtitles.reset_delay" # Reset Subtitle Delay in Every Window
---| "block.video.next_track" # Next Video Track
---| "block.video.previous_track" # Previous Video Track
---| "block.video.select_track" # Pick Video Track
---| "block.video.rotate_right" # Rotate Right
---| "block.video.rotate_left" # Rotate Left
---| "block.video.flip_horizontally" # Flip Horizontally
---| "block.video.flip_vertically" # Flip Vertically
---| "block.video.next_aspect_ratio" # Next Aspect Ratio
---| "block.video.previous_aspect_ratio" # Previous Aspect Ratio
---| "block.video.set_aspect_ratio" # Aspect Ratio
---| "block.video.next_crop" # Next Crop
---| "block.video.previous_crop" # Previous Crop
---| "block.video.set_crop" # Crop
---| "block.video.reset_picture" # Reset Picture
---| "block.video.take_screenshot" # Take Screenshot
---| "block.video.next_tone_mapping" # Next Tone Mapping
---| "block.video.previous_tone_mapping" # Previous Tone Mapping
---| "block.video.set_tone_mapping" # Tone Mapping
---| "block.video.next_upscaling" # Next Upscaling
---| "block.video.previous_upscaling" # Previous Upscaling
---| "block.video.set_upscaling" # Upscaling
---| "block.video.deinterlace.toggle" # Deinterlace
---| "block.video.deinterlace.on" # Start Deinterlacing
---| "block.video.deinterlace.off" # Stop Deinterlacing
---| "block.video.next_deblocking" # Next Deblocking
---| "block.video.previous_deblocking" # Previous Deblocking
---| "block.video.set_deblocking" # Deblocking
---| "window.video.next_track" # Next Video Track in Window
---| "window.video.previous_track" # Previous Video Track in Window
---| "window.video.select_track" # Pick Video Track in Window
---| "window.video.rotate_right" # Rotate Right in Window
---| "window.video.rotate_left" # Rotate Left in Window
---| "window.video.flip_horizontally" # Flip Horizontally in Window
---| "window.video.flip_vertically" # Flip Vertically in Window
---| "window.video.next_aspect_ratio" # Next Aspect Ratio in Window
---| "window.video.previous_aspect_ratio" # Previous Aspect Ratio in Window
---| "window.video.set_aspect_ratio" # Aspect Ratio in Window
---| "window.video.next_crop" # Next Crop in Window
---| "window.video.previous_crop" # Previous Crop in Window
---| "window.video.set_crop" # Crop in Window
---| "window.video.reset_picture" # Reset Picture in Window
---| "window.video.take_screenshot" # Take Screenshot in Window
---| "window.video.next_tone_mapping" # Next Tone Mapping in Window
---| "window.video.previous_tone_mapping" # Previous Tone Mapping in Window
---| "window.video.set_tone_mapping" # Tone Mapping in Window
---| "window.video.next_upscaling" # Next Upscaling in Window
---| "window.video.previous_upscaling" # Previous Upscaling in Window
---| "window.video.set_upscaling" # Upscaling in Window
---| "window.video.deinterlace.toggle" # Deinterlace in Window
---| "window.video.deinterlace.on" # Start Deinterlacing in Window
---| "window.video.deinterlace.off" # Stop Deinterlacing in Window
---| "window.video.next_deblocking" # Next Deblocking in Window
---| "window.video.previous_deblocking" # Previous Deblocking in Window
---| "window.video.set_deblocking" # Deblocking in Window
---| "app.video.next_track" # Next Video Track in Every Window
---| "app.video.previous_track" # Previous Video Track in Every Window
---| "app.video.select_track" # Pick Video Track in Every Window
---| "app.video.rotate_right" # Rotate Right in Every Window
---| "app.video.rotate_left" # Rotate Left in Every Window
---| "app.video.flip_horizontally" # Flip Horizontally in Every Window
---| "app.video.flip_vertically" # Flip Vertically in Every Window
---| "app.video.next_aspect_ratio" # Next Aspect Ratio in Every Window
---| "app.video.previous_aspect_ratio" # Previous Aspect Ratio in Every Window
---| "app.video.set_aspect_ratio" # Aspect Ratio in Every Window
---| "app.video.next_crop" # Next Crop in Every Window
---| "app.video.previous_crop" # Previous Crop in Every Window
---| "app.video.set_crop" # Crop in Every Window
---| "app.video.reset_picture" # Reset Picture in Every Window
---| "app.video.take_screenshot" # Take Screenshot in Every Window
---| "app.video.next_tone_mapping" # Next Tone Mapping in Every Window
---| "app.video.previous_tone_mapping" # Previous Tone Mapping in Every Window
---| "app.video.set_tone_mapping" # Tone Mapping in Every Window
---| "app.video.next_upscaling" # Next Upscaling in Every Window
---| "app.video.previous_upscaling" # Previous Upscaling in Every Window
---| "app.video.set_upscaling" # Upscaling in Every Window
---| "app.video.deinterlace.toggle" # Deinterlace in Every Window
---| "app.video.deinterlace.on" # Start Deinterlacing in Every Window
---| "app.video.deinterlace.off" # Stop Deinterlacing in Every Window
---| "app.video.next_deblocking" # Next Deblocking in Every Window
---| "app.video.previous_deblocking" # Previous Deblocking in Every Window
---| "app.video.set_deblocking" # Deblocking in Every Window
---| "cast.ls" # List Devices
---| "cast.to" # Play On
---| "cast.stop" # Play Here
---| "cast.pair" # Pair and Play On
---| "output.ls" # List Outputs
---| "output.set_device" # Output Device
---| "output.set_block_device" # Block Output Device
---| "screen.ls" # List Screens
---| "app.settings.open" # Settings…
---| "app.settings.ls" # List Settings
---| "app.settings.get" # Get Setting
---| "app.settings.keymap" # List Shortcuts
---| "app.settings.set" # Change Setting
---| "app.settings.reset" # Reset Setting
---| "app.settings.reveal_file" # Show Settings File
---| "app.settings.reload" # Reload Settings
---| "cli.install" # Install Command Line Tool

---@alias plays.EventType
---| "app.command_run" # A command is about to run: told before anything it changes.
---| "app.client_connected" # A client connected to the socket, as the command line does.
---| "app.client_left" # A client went from the socket.
---| "app.ui.on" # A panel showed over the video in every window, as Settings have them, where none did.
---| "app.ui.off" # Every panel over the video in every window, as Settings have them, hid.
---| "app.controls.on" # The seek bar and buttons at the bottom of every block, as Settings have them, showed.
---| "app.controls.off" # The seek bar and buttons at the bottom of every block, as Settings have them, hid.
---| "app.top_bar.on" # The file's name and buttons at the top of every block, as Settings have them, showed.
---| "app.top_bar.off" # The file's name and buttons at the top of every block, as Settings have them, hid.
---| "app.track_switcher.on" # Every block, as Settings have it, shows the reel as a shortcut rolls to what it picks.
---| "app.track_switcher.off" # Every block, as Settings have it, picks without the reel.
---| "app.notes.on" # Every block, as Settings have it, shows notes on what a shortcut changed.
---| "app.notes.off" # Every block, as Settings have it, shows no notes on what a shortcut changed.
---| "app.quit" # Plays is quitting: told last, after each window still open is told closing.
---| "window.created" # A player window opened.
---| "window.closed" # A player window closed: told after each of its blocks is told closed.
---| "window.label_changed" # A window was labeled, or its label taken away.
---| "window.active_changed" # Another player window came to the front, or none is in front: its `window_id` and `window_title` are none then.
---| "window.video_only.on" # A window began to show its video only, no panel over it nor its own buttons.
---| "window.video_only.off" # A window showed its panels and its own buttons as they're set to again, after its video only.
---| "window.full_screen.on" # A window went full screen.
---| "window.full_screen.off" # A window came back from full screen.
---| "window.float_on_top.on" # Player windows began to float above other apps' windows.
---| "window.float_on_top.off" # Player windows stopped floating above other apps' windows.
---| "window.float_on_top_while_playing.on" # Player windows began to float above other apps' windows while a file in them plays.
---| "window.float_on_top_while_playing.off" # Player windows stopped floating above other apps' windows while a file in them plays.
---| "window.ui.on" # A panel showed over the video in a window's blocks, and those opened in it, where none did.
---| "window.ui.off" # Every panel over the video in a window's blocks, and those opened in it, hid.
---| "window.controls.on" # The seek bar and buttons at the bottom of a window's blocks, and those opened in it, showed.
---| "window.controls.off" # The seek bar and buttons at the bottom of a window's blocks, and those opened in it, hid.
---| "window.top_bar.on" # The file's name and buttons at the top of a window's blocks, and those opened in it, showed.
---| "window.top_bar.off" # The file's name and buttons at the top of a window's blocks, and those opened in it, hid.
---| "window.track_switcher.on" # A window's blocks, and those opened in it, show the reel as a shortcut rolls to what it picks.
---| "window.track_switcher.off" # A window's blocks, and those opened in it, pick without the reel.
---| "window.notes.on" # A window's blocks, and those opened in it, show notes on what a shortcut changed.
---| "window.notes.off" # A window's blocks, and those opened in it, show no notes on what a shortcut changed.
---| "window.layout_changed" # Blocks came into a window, went, changed places or were put beside each other, or one filled it or stopped filling it.
---| "block.created" # A block came into a window, for a file to play in.
---| "block.moved" # A block moved to another window: those listening to the window it left hear it too.
---| "block.closed" # A block closed, and the file in it.
---| "block.label_changed" # A block was labeled, or its label taken away.
---| "block.active_changed" # Keys go to another block in a window, or to none.
---| "block.picture_in_picture.on" # A block began playing in a small window floating above every app's.
---| "block.picture_in_picture.off" # A block plays in its block again, not in the small window.
---| "block.console.on" # What a block's file is and how it plays showed over its picture.
---| "block.console.off" # What a block's file is and how it plays hid.
---| "block.console.window.on" # A block's console window opened.
---| "block.console.window.off" # A block's console window closed, while the block stays.
---| "block.ui.on" # A panel showed over a block's video, where none did.
---| "block.ui.off" # Every panel over a block's video hid.
---| "block.controls.on" # The seek bar and buttons at the bottom of a block showed.
---| "block.controls.off" # The seek bar and buttons at the bottom of a block hid.
---| "block.top_bar.on" # The file's name and buttons at the top of a block showed.
---| "block.top_bar.off" # The file's name and buttons at the top of a block hid.
---| "block.track_switcher.on" # A block shows the reel as a shortcut rolls to what it picks.
---| "block.track_switcher.off" # A block picks without the reel.
---| "block.notes.on" # A block shows notes on what a shortcut changed.
---| "block.notes.off" # A block shows no notes on what a shortcut changed; notes on what's wrong still show.
---| "block.playback.loop.on" # A block's file is set to play again from the start at its end.
---| "block.playback.loop.off" # A block's file is set to stop at its end.
---| "block.playback.opened" # A file opened in a block, paused at its start.
---| "block.playback.open_failed" # A file couldn't be opened.
---| "block.playback.failed" # A file stopped playing on an error.
---| "block.playback.playing" # A file began playing: told once it moves, not as it's set to play while what it plays from isn't there yet, as just after it opens or a seek.
---| "block.playback.paused" # A file paused.
---| "block.playback.seeked" # A file was sought to another time, here or on the device it's cast to: where it went.
---| "block.playback.ended" # A file played to its end, and stopped there.
---| "block.playback.position" # Where a file is as it plays: told only to those who ask for positions, at most once a second, and only once it has moved.
---| "block.playback.speed_changed" # A block's file plays faster or slower.
---| "block.playback.chapter_changed" # A file is in another chapter.
---| "block.playback.track_changed" # Another of a file's tracks plays, or none of its kind.
---| "block.playlist.changed" # A block's playlist changed: a file in it played, or one moved, added or taken out.
---| "block.playlist.window.on" # A block's playlist window opened.
---| "block.playlist.window.off" # A block's playlist window closed, while the block stays.
---| "block.audio.volume_changed" # A block's volume changed.
---| "block.audio.mute.on" # A block was muted.
---| "block.audio.mute.off" # A block was unmuted.
---| "block.subtitles.on" # A block's subtitles show: a subtitle track was picked where none was.
---| "block.subtitles.off" # A block's subtitles hid: no subtitle track is picked now.
---| "block.subtitles.forced.on" # A block's bitmap subtitles show their forced events alone.
---| "block.subtitles.forced.off" # A block's subtitles show all their events, where they showed their forced ones alone.
---| "block.video.deinterlace.on" # A block is set to show its video a frame each field.
---| "block.video.deinterlace.off" # A block is set to show each frame of its video as it is.
---| "cast.devices_changed" # TVs or speakers to cast to were found on the network, or went.
---| "cast.started" # A block began playing on a TV or speaker.
---| "cast.ended" # A block stopped playing on a TV or speaker.
---| "output.devices_changed" # Outputs were connected or disconnected.
---| "output.route_changed" # The app's sound goes elsewhere.
---| "app.settings.changed" # Settings changed.
---| "app.settings.keymap_changed" # The keys that run commands changed.
---| string # A cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, `…@-120f`, `…@+10s` or `…@+300f`.

do
  ---@class plays.app
  ---@field audio plays.app.audio
  ---@field controls plays.app.controls
  ---@field fit plays.app.fit
  ---@field next_episode_countdown plays.app.next_episode_countdown
  ---@field notes plays.app.notes
  ---@field playback plays.app.playback
  ---@field settings plays.app.settings
  ---@field subtitles plays.app.subtitles
  ---@field top_bar plays.app.top_bar
  ---@field track_switcher plays.app.track_switcher
  ---@field ui plays.app.ui
  ---@field video plays.app.video
  local node = {}

  ---**Inspect Plays**
  ---
  ---Say what Plays is: its version, its player windows, and where the sound goes.
  ---@return plays.app.inspect.Result? result {version, windows: [as window.ls], output: as output.ls}.
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**List Formats**
  ---
  ---List the formats Plays opens, video and audio.
  ---@return plays.app.formats.Item[]? result [{name, kind, extensions}]: what each is called, video or audio, and the extensions of its files, lowercase.
  ---@return string? why Why not, if it failed.
  function node.formats() end

  ---**Open Paths or URLs**
  ---
  ---Play files, the media files in folders, what playlist files list, and streams, in the window named, or the one in front, or a new one if none is open: each in a block, one after another in one, or each in a window of its own, as Settings say; a playlist file's one after another in one. The first opened in a window is in front there, keys going to it.
  ---@param args plays.app.open.Args
  ---@return plays.app.open.Result? result {window, blocks}: the ids of the window they open in and of the blocks made there, in order, none if nothing was found to open; once they're made.
  ---@return string? why Why not, if it failed.
  function node.open(args) end

  ---**Clear Recent Files**
  ---
  ---Forget the files played lately, which File → Open Recent and Go to… offer.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear_recent_files() end

  ---**About Plays**
  ---
  ---Show Plays' version, and what it's made with.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.about() end

  ---**Make Plays the Default Player…**
  ---
  ---Open Settings at Default Player, to pick the formats Plays opens when their files are opened: from Finder or a file manager, say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.default_player() end

  ---**Check for Updates…**
  ---
  ---Open Settings at About, and check for a newer Plays: one found downloads in the background, to install as Plays restarts or quits.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.check_for_updates() end

  ---**Restart to Update**
  ---
  ---Install the update downloaded, and start Plays again to run it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart_to_update() end

  ---**Copy Version Info**
  ---
  ---Copy Plays' version and the day it was built.
  ---@return any? result What it copied, such as Plays 0.1.0 (18 November 2026).
  ---@return string? why Why not, if it failed.
  function node.copy_version_info() end

  ---**Copy Debug Info**
  ---
  ---Copy what a bug report needs: Plays' version, the system, FFmpeg's version, where the sound goes, the windows and blocks, and the settings changed.
  ---@return any? result What it copied, a line for each thing.
  ---@return string? why Why not, if it failed.
  function node.copy_debug_info() end

  ---**Sponsor Plays**
  ---
  ---Open Plays' GitHub Sponsors page in the browser, to support its making.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sponsor() end

  ---**Plays on GitHub**
  ---
  ---Open Plays' repository in the browser: its code, issues and releases.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_repository() end

  ---**Quit Plays**
  ---
  ---Quit, keeping where each file got to and stopping the devices cast to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.quit() end
end

do
  ---@class plays.app.audio
  ---@field mute plays.app.audio.mute
  local node = {}

  ---**Volume Up in Every Window**
  ---
  ---Turn every file in every window up, each from its own volume, unmuting it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up() end

  ---**Volume Down in Every Window**
  ---
  ---Turn every file in every window down, each from its own volume.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down() end

  ---**Set Volume in Every Window**
  ---
  ---Set the volume of every file in every window, unmuting them unless it's none.
  ---@param args plays.app.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Every Window**
  ---
  ---Play the next audio track of every file in every window, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track in Every Window**
  ---
  ---Play the audio track before this one of every file in every window, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Audio Track in Every Window**
  ---
  ---Play an audio track of every file in every window that has it.
  ---@param args plays.app.audio.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Audio Earlier in Every Window**
  ---
  ---Play the sound of every file in every window a little earlier than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Audio Later in Every Window**
  ---
  ---Play the sound of every file in every window a little later than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Audio Delay in Every Window**
  ---
  ---Play the sound of every file in every window with its picture again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end
end

do
  ---@class plays.app.audio.mute
  local node = {}

  ---**Mute/Unmute in Every Window**
  ---
  ---Mute every file in every window if any plays its sound, else unmute them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Mute in Every Window**
  ---
  ---Mute every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Unmute in Every Window**
  ---
  ---Play the sound of every file in every window again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.controls
  local node = {}

  ---**Show/Hide Controls in Every Window**
  ---
  ---Show the seek bar and buttons at the bottom of every block in every window, and those opened later, or hide them, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Controls in Every Window**
  ---
  ---Show the seek bar and buttons at the bottom of every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Controls in Every Window**
  ---
  ---Hide the seek bar and buttons at the bottom of every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Fit or Fill in Every Window**
  ---
  ---Fit the whole picture of every file in every window in its block, or fill each block with it, cropping its edges.
  ---@class plays.app.fit
  ---@overload fun(args: plays.app.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Every Window**
  ---
  ---Fill every block in every window with its picture, cropping its edges, unless all do already; else show each whole.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.app.next_episode_countdown
  local node = {}

  ---**Show/Hide Next Episode Countdown**
  ---
  ---Count down a video's last seconds before its next episode, or the next file in its playlist, plays, or go on to it showing nothing, as Settings → Playback does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Next Episode Countdown**
  ---
  ---Count down a video's last seconds before its next episode, or the next file in its playlist, plays, as Settings → Playback does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Next Episode Countdown**
  ---
  ---Go on from a video to its next episode, or the next file in its playlist, showing nothing over its last seconds, as Settings → Playback does. Stay on This File still calls going on off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.notes
  local node = {}

  ---**Show/Hide Notes in Every Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over every block in every window, and those opened later, or not, as Settings → Appearance does. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes in Every Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes in Every Window**
  ---
  ---Hide notes on what a shortcut changed over every block in every window, and those opened later, as Settings → Appearance does. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.playback
  ---@field loop plays.app.playback.loop
  local node = {}

  ---**Play/Pause in Every Window**
  ---
  ---Pause every file in every window if any plays, else play them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause() end

  ---**Play in Every Window**
  ---
  ---Play every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play() end

  ---**Pause in Every Window**
  ---
  ---Pause every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause() end

  ---**Seek To in Every Window**
  ---
  ---Play every file in every window from a time in it.
  ---@param args plays.app.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek Forward in Every Window**
  ---
  ---Skip every file in every window ahead by the seek step.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward() end

  ---**Seek Backward in Every Window**
  ---
  ---Skip every file in every window back by the seek step.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_backward() end

  ---**Next Frame in Every Window**
  ---
  ---Pause every file in every window and show its next frame.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_frame() end

  ---**Previous Frame in Every Window**
  ---
  ---Pause every file in every window and show the frame before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_frame() end

  ---**Next Chapter in Every Window**
  ---
  ---Play every file in every window from the start of its next chapter.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_chapter() end

  ---**Previous Chapter in Every Window**
  ---
  ---Play every file in every window from the start of its chapter, or of the one before near its start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Go to Chapter in Every Window**
  ---
  ---Play every file in every window that has a chapter from its start.
  ---@param args plays.app.playback.go_to_chapter.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to_chapter(args) end

  ---**Restart in Every Window**
  ---
  ---Play every file in every window from the start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart() end

  ---**Go Live in Every Window**
  ---
  ---Play every live stream in every window from where it is now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live() end

  ---**Previous File in Every Window**
  ---
  ---Play the file before each of every file in every window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File in Every Window**
  ---
  ---Play the file after each of every file in every window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead in Every Window**
  ---
  ---Play another file instead of every file in every window, each at its volume, muted and looping as it is, in the languages picked in it and with its delays unless it has its own, and playing if it is.
  ---@param args plays.app.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Every Window**
  ---
  ---Play every file in every window at the next speed up from its own, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower in Every Window**
  ---
  ---Play every file in every window at the next speed down from its own, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.slower() end

  ---**Normal Speed in Every Window**
  ---
  ---Play every file in every window at its own speed again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.normal_speed() end

  ---**Speed in Every Window**
  ---
  ---Play every file in every window faster or slower, its sound at the same pitch.
  ---@param args plays.app.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.app.playback.loop
  local node = {}

  ---**Loop in Every Window**
  ---
  ---Play every file in every window again from the start at its end, unless all do already; else stop them all at their end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Looping in Every Window**
  ---
  ---Play every file in every window again from the start at its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Looping in Every Window**
  ---
  ---Stop every file in every window at its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.settings
  local node = {}

  ---**Settings…**
  ---
  ---Open the Settings window, or bring it to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open() end

  ---**List Settings**
  ---
  ---List every setting: its key, what Settings calls it and the pane it's on, what it takes, and its value.
  ---@return plays.app.settings.ls.Item[]? result [{key, title, pane, kind, value, default}], in the order Settings has them: kind is toggle, choice (with choices: [{value, label}]), number (with min and max), font, folder, output, screens (a choice for each, by its name: default, never or always), keys or languages (a list, by name or code, kept by code).
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Get Setting**
  ---
  ---Read a setting by its key, such as subtitles.size.
  ---@param args plays.app.settings.get.Args
  ---@return any? result Its value, as the settings file keeps it.
  ---@return string? why Why not, if it failed.
  function node.get(args) end

  ---**List Shortcuts**
  ---
  ---List each command keys can run, with the keys that run it now, as Settings → Hotkeys has them.
  ---@return plays.app.settings.keymap.Item[]? result [{command, title, keys, shown}]: each command's id and title, its keys as the settings file keeps them, and as the menus show them; none for a command with no keys.
  ---@return string? why Why not, if it failed.
  function node.keymap() end

  ---**Change Setting**
  ---
  ---Change a setting by its key, to a value Settings offers, and save it.
  ---@param args plays.app.settings.set.Args
  ---@return any? result Its value now.
  ---@return string? why Why not, if it failed.
  function node.set(args) end

  ---**Reset Setting**
  ---
  ---Put a setting back as Plays starts it out, and save it.
  ---@param args plays.app.settings.reset.Args
  ---@return any? result Its value now.
  ---@return string? why Why not, if it failed.
  function node.reset(args) end

  ---**Show Settings File**
  ---
  ---Show the settings file where the system shows files, saving it first if it isn't there yet.
  ---@return any? result The file's path.
  ---@return string? why Why not, if it failed.
  function node.reveal_file() end

  ---**Reload Settings**
  ---
  ---Read the settings file again, after it was changed by hand.
  ---@return any[]? result [key]: the settings the file changed.
  ---@return string? why Why not, if it failed.
  function node.reload() end
end

do
  ---@class plays.app.subtitles
  ---@field forced plays.app.subtitles.forced
  local node = {}

  ---**Next Subtitles in Every Window**
  ---
  ---Show the next subtitles of every file in every window, and none after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles in Every Window**
  ---
  ---Show the subtitles before these of every file in every window, the last after none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Subtitles in Every Window**
  ---
  ---Show subtitles of every file in every window that has them, or none.
  ---@param args? plays.app.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Every Window**
  ---
  ---Hide the subtitles of every file in every window if each that has some shows them, else show them in all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles in Every Window**
  ---
  ---Show the subtitles hidden, or the first, of every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Subtitles in Every Window**
  ---
  ---Hide the subtitles of every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Subtitles Earlier in Every Window**
  ---
  ---Show the subtitles of every file in every window a little earlier.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Subtitles Later in Every Window**
  ---
  ---Show the subtitles of every file in every window a little later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Subtitle Delay in Every Window**
  ---
  ---Show the subtitles of every file in every window at their own times again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end
end

do
  ---@class plays.app.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only in Every Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in every window if each shows all of them, else all of them in each.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only in Every Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles in Every Window**
  ---
  ---Show all the events of the bitmap subtitles showing in every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.top_bar
  local node = {}

  ---**Show/Hide Top Bar in Every Window**
  ---
  ---Show the file's name and buttons at the top of every block in every window, and those opened later, or hide them, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Top Bar in Every Window**
  ---
  ---Show the file's name and buttons at the top of every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Top Bar in Every Window**
  ---
  ---Hide the file's name and buttons at the top of every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.track_switcher
  local node = {}

  ---**Show/Hide Switcher in Every Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over every block in every window, and those opened later, or pick without it, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher in Every Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher in Every Window**
  ---
  ---Pick without the reel in every block in every window, and those opened later, as Settings → Appearance does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.ui
  local node = {}

  ---**Show/Hide All in Every Window**
  ---
  ---Hide every panel over the video in every window while Settings show any, else show them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show All in Every Window**
  ---
  ---Show every panel over the video in every window, and those opened later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide All in Every Window**
  ---
  ---Hide every panel over the video in every window, and those opened later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.video
  ---@field deinterlace plays.app.video.deinterlace
  local node = {}

  ---**Next Video Track in Every Window**
  ---
  ---Show the next video track of every file in every window, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track in Every Window**
  ---
  ---Show the video track before this one of every file in every window, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track in Every Window**
  ---
  ---Show a video track of every file in every window that has it.
  ---@param args plays.app.video.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Rotate Right in Every Window**
  ---
  ---Turn the picture of every file in every window a quarter turn clockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_right() end

  ---**Rotate Left in Every Window**
  ---
  ---Turn the picture of every file in every window a quarter turn counterclockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_left() end

  ---**Flip Horizontally in Every Window**
  ---
  ---Mirror the picture of every file in every window left to right.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_horizontally() end

  ---**Flip Vertically in Every Window**
  ---
  ---Turn the picture of every file in every window upside down, mirrored.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at its next aspect ratio, then as the file is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at the aspect ratio before its own, as the file is before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at an aspect ratio, or as the file is.
  ---@param args? plays.app.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to its next shape, then not at all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to the shape before its own, not at all before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to a shape, or not at all.
  ---@param args? plays.app.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Reset Picture in Every Window**
  ---
  ---Show the picture of every file in every window as the file is: not turned, flipped, reshaped or cropped, and fitted or filling its block as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Take Screenshot in Every Window**
  ---
  ---Save the frame showing in every file in every window as a file, and say where each went.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Next Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen by its next curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen by its curve before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen by its video's own curves, where it has them, or by one of Plays'.
  ---@param args plays.app.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Every Window**
  ---
  ---Scale the picture of every file in every window up its next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling in Every Window**
  ---
  ---Scale the picture of every file in every window up its way before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling in Every Window**
  ---
  ---Scale the picture of every file in every window up where it's drawn bigger than the video: smoothly, or each of its pixels a block.
  ---@param args plays.app.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks of every file's video in every window its next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks of every file's video in every window its way before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks of every file's video in every window, lightly or strongly, or not at all.
  ---@param args plays.app.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end
end

do
  ---@class plays.app.video.deinterlace
  local node = {}

  ---**Deinterlace in Every Window**
  ---
  ---Show the video of every file in every window a frame each field, unless all do already; else each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing in Every Window**
  ---
  ---Show the video of every file in every window a frame each field.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Deinterlacing in Every Window**
  ---
  ---Show each frame of the video of every file in every window as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.block
  ---@field audio plays.block.audio
  ---@field console plays.block.console
  ---@field controls plays.block.controls
  ---@field fit plays.block.fit
  ---@field focus plays.block.focus
  ---@field move plays.block.move
  ---@field notes plays.block.notes
  ---@field picture_in_picture plays.block.picture_in_picture
  ---@field playback plays.block.playback
  ---@field playlist plays.block.playlist
  ---@field subtitles plays.block.subtitles
  ---@field top_bar plays.block.top_bar
  ---@field track_switcher plays.block.track_switcher
  ---@field ui plays.block.ui
  ---@field video plays.block.video
  ---@overload fun(name?: plays.BlockName): plays.Block?, string?
  local node = {}

  ---**List Blocks**
  ---
  ---List the blocks in the window, in the grid's order.
  ---@param args? plays.OnWindow
  ---@return plays.block.ls.Item[]? result [{id, label, title, file, url, playing, opened, error, number, front}]: each block's id and label (or null), its file's name, the file's path or the stream's URL (without a user, password or query; the other null), whether it plays, whether its file has opened, why it couldn't open or play on (or null: still opening, if it hasn't opened), its place from 1, and whether keys go to it.
  ---@return string? why Why not, if it failed.
  function node.ls(args) end

  ---**Inspect Block**
  ---
  ---Say all about the block: what it plays, where it is, and how it's set to play.
  ---@param args? plays.OnBlock
  ---@return plays.block.inspect.Result? result {as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, volume, muted, looping, tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, subtitle_speed: {from, to} or null, picture: {turns, mirrored, aspect_ratio, crop, fit, upscaling, tone_mapping}, chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, stays}: its window's id and title, times in seconds (duration null for a live stream), frames a second (null for sound alone), whether it waits for data to play from (just opened or sought, or a stream run dry), volume from 0 to 100, tracks and chapters numbered from 1, the tracks picked and the chapter by number or null, whether the subtitles showing show their forced events alone, delays in seconds, the subtitles' speed by the frame rates they were timed for and the video's, null as they're timed, quarter turns clockwise, fit or fill as block.fit takes it, the upscaling as block.video.set_upscaling takes it, the tone mapping as block.video.set_tone_mapping takes its curve, the output it plays through of its own, the panels over its video it shows, of controls, top_bar, track_switcher and notes; Skip, as its button shows it and block.playback.skip does it: Skip Intro or Skip Credits, to play on from `to`, or Next Episode, with the seconds left of the countdown to it, or null while it doesn't count down; and whether going on to the next file is called off (block.playback.stay).
  ---@return string? why Why not, if it failed.
  function node.inspect(args) end

  ---**Close Block**
  ---
  ---Close the block's file. The window stays, empty after the last, unless Plays runs on with no window, as Settings say: then it closes with the last.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close(args) end

  ---**Close All Files**
  ---
  ---Close every file in the window. The window stays, empty, unless Plays runs on with no window, as Settings say: then it closes too.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_all(args) end

  ---**Close Other Files**
  ---
  ---Close every file in the window but the block's.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others(args) end

  ---**Go Back One Block**
  ---
  ---Send keys to the block clicked or gone to before the one they go to; again, the one before that, and so on, until something else is done.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back(args) end

  ---**Go to Recent Block**
  ---
  ---Send keys to the block clicked or gone to last but the one they go to; again, back to that one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent(args) end

  ---**Maximize Block**
  ---
  ---Fill the window with the block, or show every block again; a window's only block fills the screen instead.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom(args) end

  ---**Rename Block…**
  ---
  ---Label the block: its header shows the label in place of the file's name, and it can be named by it. A blank one takes the label away; with none given, the window asks for one.
  ---@param args? plays.block.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Put Block Beside**
  ---
  ---Put the block on a side of another, in its window or another, splitting that one's cell, as dragging it near that one's edge does. The blocks are arranged so from then on: a file opened in the window splits the last block's cell along its longer side, and the rest take a block's room once it's gone. Each block has a cell as big as every other's, at least, however often they're moved.
  ---@param args plays.block.place.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.place(args) end

  ---**Swap Block With**
  ---
  ---Put the block in another's place, and that one in its, in its window or another, as dragging it onto the middle of that one does.
  ---@param args plays.block.swap.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.swap(args) end

  ---**Move Block to Window**
  ---
  ---Move the block to another window, last there, where it plays on.
  ---@param args plays.block.move_to_window.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move_to_window(args) end

  ---**Move Block to New Window**
  ---
  ---Move the block to a window of its own beside this one, where it plays on.
  ---@param args? plays.OnBlock
  ---@return plays.block.move_to_new_window.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.move_to_new_window(args) end

  ---**Copy File Path**
  ---
  ---Copy the path of the block's file, or the URL of its stream; hands back what was copied.
  ---@param args? plays.OnBlock
  ---@return any? result The path or URL copied.
  ---@return string? why Why not, if it failed.
  function node.copy_path(args) end

  ---**Copy Current Time**
  ---
  ---Copy where the block's file is, as its bar shows it, such as 1:23:45; hands back what was copied.
  ---@param args? plays.OnBlock
  ---@return any? result The time copied, such as 1:23:45.
  ---@return string? why Why not, if it failed.
  function node.copy_time(args) end

  ---**Show Panels**
  ---
  ---Show the panels named over the block's video, and hide the rest.
  ---@param args plays.block.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

do
  ---@class plays.block.audio
  ---@field mute plays.block.audio.mute
  local node = {}

  ---**Volume Up**
  ---
  ---Turn the block's volume up, unmuting it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up(args) end

  ---**Volume Down**
  ---
  ---Turn the block's volume down.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down(args) end

  ---**Set Volume**
  ---
  ---Set the block's volume, unmuting it unless it's none.
  ---@param args plays.block.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track**
  ---
  ---Play the file's next audio track, the first after the last.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Audio Track**
  ---
  ---Play the file's audio track before this one, the last before the first.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Audio Track**
  ---
  ---Play one of the file's audio tracks.
  ---@param args plays.block.audio.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Add Audio File…**
  ---
  ---Play the sound of another file, wherever it is and whatever it's called, with the file's picture: a track of its own after the file's, picked. It's kept with the file, and added again as the file opens again. With no path, it asks for one.
  ---@param args? plays.block.audio.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Audio Earlier**
  ---
  ---Play the block's sound a little earlier than its picture.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier(args) end

  ---**Audio Later**
  ---
  ---Play the block's sound a little later than its picture.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later(args) end

  ---**Reset Audio Delay**
  ---
  ---Play the block's sound with its picture again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay(args) end
end

do
  ---@class plays.block.audio.mute
  local node = {}

  ---**Mute/Unmute**
  ---
  ---Mute the block, or play its sound again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Mute**
  ---
  ---Mute the block, unless it's muted already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Unmute**
  ---
  ---Play the block's sound again, unless it plays already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.console
  ---@field window plays.block.console.window
  local node = {}

  ---**Show/Hide Console**
  ---
  ---Show what the block's file is and how it plays, over its picture, or hide it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Console**
  ---
  ---Show what the block's file is and how it plays, over its picture, unless it shows already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Console**
  ---
  ---Hide what the block's file is and how it plays, unless it's hidden already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.console.window
  local node = {}

  ---**Show/Hide Console Window**
  ---
  ---Show what the block's file is and how it plays in a window of its own, beside the one it's in, where its tracks, picture and delays change too; or close it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Console Window**
  ---
  ---Show what the block's file is and how it plays in a window of its own, beside the one it's in, where its tracks, picture and delays change too; one open comes to the front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Close Console Window**
  ---
  ---Close the block's console window, unless it's closed already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.controls
  local node = {}

  ---**Show/Hide Controls**
  ---
  ---Show the seek bar and buttons at the bottom of the block, or hide them.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Controls**
  ---
  ---Show the seek bar and buttons at the bottom of the block, unless they show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Controls**
  ---
  ---Hide the seek bar and buttons at the bottom of the block, unless they're hidden already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---**Fit or Fill**
  ---
  ---Fit the whole picture in the block, or fill the block with it, cropping its edges.
  ---@class plays.block.fit
  ---@overload fun(args: plays.block.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill**
  ---
  ---Fill the block with the picture, cropping its edges, if it shows it whole; else show it whole.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end
end

do
  ---**Go to Block**
  ---
  ---Put the block in front, keys going to it, and bring its window to the front.
  ---@class plays.block.focus
  ---@overload fun(args?: plays.OnBlock): true?, string?
  local node = {}

  ---**Focus Block to the Left**
  ---
  ---Send keys to the block left of the one they go to.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left(args) end

  ---**Focus Block to the Right**
  ---
  ---Send keys to the block right of the one they go to.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right(args) end

  ---**Focus Block Above**
  ---
  ---Send keys to the block above the one they go to.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up(args) end

  ---**Focus Block Below**
  ---
  ---Send keys to the block below the one they go to.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down(args) end

  ---**Focus Previous Block**
  ---
  ---Send keys to the block before the one they go to, the last before the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous(args) end

  ---**Focus Next Block**
  ---
  ---Send keys to the block after the one they go to, the first after the last.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next(args) end
end

do
  ---**Move Block To**
  ---
  ---Put the block in another place in its window's grid, the blocks between moving over.
  ---@class plays.block.move
  ---@overload fun(args: plays.block.move.Args): true?, string?
  local node = {}

  ---**Move Block Left**
  ---
  ---Swap the block keys go to with the one to its left.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left(args) end

  ---**Move Block Right**
  ---
  ---Swap the block keys go to with the one to its right.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right(args) end

  ---**Move Block Up**
  ---
  ---Swap the block keys go to with the one above it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up(args) end

  ---**Move Block Down**
  ---
  ---Swap the block keys go to with the one below it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down(args) end
end

do
  ---@class plays.block.notes
  local node = {}

  ---**Show/Hide Notes**
  ---
  ---Show notes on what a shortcut changed, like the volume, over the block, or not. Notes on what's wrong still show.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Notes**
  ---
  ---Show notes on what a shortcut changed, like the volume, over the block, unless they show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Notes**
  ---
  ---Hide notes on what a shortcut changed over the block, unless they're hidden already. Notes on what's wrong still show.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.picture_in_picture
  local node = {}

  ---**Picture in Picture**
  ---
  ---Play the block in a small window floating above every app's, or in its block again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Enter Picture in Picture**
  ---
  ---Play the block in a small window floating above every app's, unless it does already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Exit Picture in Picture**
  ---
  ---Play the block in its block again, unless it does already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.playback
  ---@field loop plays.block.playback.loop
  local node = {}

  ---**Play/Pause**
  ---
  ---Pause the block if it plays, else play it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause(args) end

  ---**Play**
  ---
  ---Play the block, unless it plays already; from the start if it played to its end.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Pause**
  ---
  ---Pause the block, unless it's paused already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause(args) end

  ---**Seek To**
  ---
  ---Play from a time in the file, here or on the device it's cast to.
  ---@param args plays.block.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek Forward**
  ---
  ---Skip ahead by the seek step set in Settings.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward(args) end

  ---**Seek Backward**
  ---
  ---Skip back by the seek step set in Settings.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_backward(args) end

  ---**Next Frame**
  ---
  ---Pause and show the next frame.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_frame(args) end

  ---**Previous Frame**
  ---
  ---Pause and show the frame before.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_frame(args) end

  ---**Next Chapter**
  ---
  ---Play from the start of the next chapter.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_chapter(args) end

  ---**Previous Chapter**
  ---
  ---Play from the start of this chapter, or of the one before near its start.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter(args) end

  ---**Skip Intro or Credits**
  ---
  ---Play on past the intro or credits playing, as its chapters mark them; past credits a video ends with, or over its last seconds as the countdown to it shows, play its next episode instead: the file after it in its playlist, or else the one in its folder numbered one more.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.skip(args) end

  ---**Stay on This File**
  ---
  ---Stop at the end of the file rather than play on to the next in its playlist, or its next episode, as the cross on the countdown to it does: its last seconds show Next Episode to play it by hand instead. For this file only.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stay(args) end

  ---**Go to Chapter**
  ---
  ---Play from the start of a chapter.
  ---@param args plays.block.playback.go_to_chapter.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to_chapter(args) end

  ---**Restart**
  ---
  ---Play from the start.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart(args) end

  ---**Go Live**
  ---
  ---Play a live stream from where it is now, if it plays behind.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live(args) end

  ---**Previous File**
  ---
  ---Play the file before this one in its playlist, or else its folder, instead: in the languages picked in this one, and with its delays, unless it has its own.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file(args) end

  ---**Next File**
  ---
  ---Play the file after this one in its playlist, or else its folder, instead: in the languages picked in this one, and with its delays, unless it has its own.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file(args) end

  ---**Play File Instead**
  ---
  ---Play another file in the block instead, one in its folder say, at the same volume, muted and looping as this one is, in the languages picked in it and with its delays unless it has its own, and playing if it is.
  ---@param args plays.block.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster**
  ---
  ---Play the block at the next speed up, its sound at the same pitch.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster(args) end

  ---**Slower**
  ---
  ---Play the block at the next speed down, its sound at the same pitch.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.slower(args) end

  ---**Normal Speed**
  ---
  ---Play the block at its own speed again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.normal_speed(args) end

  ---**Speed**
  ---
  ---Play the block faster or slower, its sound at the same pitch.
  ---@param args plays.block.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end

  ---**Sync All to This Block**
  ---
  ---Bring every file in every window to where the block is, playing or paused as it is.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sync_all(args) end
end

do
  ---@class plays.block.playback.loop
  local node = {}

  ---**Loop**
  ---
  ---Play the file again from the start at its end, or stop at its end.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Looping**
  ---
  ---Play the file again from the start at its end, unless it does already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Looping**
  ---
  ---Stop the file at its end, unless it does already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.playlist
  ---@field window plays.block.playlist.window
  local node = {}

  ---**List Playlist**
  ---
  ---List the files the block plays one after another: its playlist, or the one it plays.
  ---@param args? plays.OnBlock
  ---@return plays.block.playlist.ls.Result? result {items: [{number, title, file, url}], playing, next}: the files in order, each by its place from 1, its name, and its path or its stream's URL (without a user, password or query; the other null); the place of the one it plays, null if it was taken out of it as it played; and the place of the one it plays next, null at its end. Without a playlist, the one it plays.
  ---@return string? why Why not, if it failed.
  function node.ls(args) end

  ---**Play from Playlist**
  ---
  ---Play the file at a place in the block's playlist instead, playing if this one is: in the languages picked in this one, and with its delays, unless it has its own. Nothing, if it plays it already.
  ---@param args plays.block.playlist.play.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Move in Playlist**
  ---
  ---Move a file in the block's playlist to another place.
  ---@param args plays.block.playlist.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Add to Playlist…**
  ---
  ---Add files to the block's playlist, the media files in folders and what playlist files list, and streams; a block playing one file alone plays them after it. With none, it asks for them.
  ---@param args? plays.block.playlist.add.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add(args) end

  ---**Take Out of Playlist**
  ---
  ---Take a file out of the block's playlist. The one it plays plays on, out of it, and the playlist goes on from where it was once it ends.
  ---@param args plays.block.playlist.remove.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.remove(args) end

  ---**Save Playlist…**
  ---
  ---Save the block's playlist, or the one it plays, as an M3U playlist file, to open later: each file by its path from the playlist's folder, where it's on the same disk, each stream by its URL. With no path, it asks where.
  ---@param args? plays.block.playlist.save.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.save(args) end
end

do
  ---@class plays.block.playlist.window
  local node = {}

  ---**Show/Hide Playlist Window**
  ---
  ---Show the files the block plays one after another in a window of its own, beside the one it's in, to play one, move them, add files, take them out and save them; or close it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Playlist Window**
  ---
  ---Show the files the block plays one after another in a window of its own, beside the one it's in; one open comes to the front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Close Playlist Window**
  ---
  ---Close the block's playlist window, unless it's closed already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.subtitles
  ---@field forced plays.block.subtitles.forced
  local node = {}

  ---**Next Subtitles**
  ---
  ---Show the file's next subtitles, and none after the last.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Subtitles**
  ---
  ---Show the file's subtitles before these, the last after none.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Subtitles**
  ---
  ---Show one of the file's subtitles, or none.
  ---@param args? plays.block.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Add Subtitle File…**
  ---
  ---Show the subtitles of another file, wherever it is and whatever it's called: a track of its own after the file's, picked, named as its name says, as those beside a file are. It's kept with the file, and added again as the file opens again. With no path, it asks for one.
  ---@param args? plays.block.subtitles.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Show/Hide Subtitles**
  ---
  ---Hide the subtitles showing, or show the ones hidden.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Subtitles**
  ---
  ---Show the subtitles hidden, or the file's first, unless some show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Subtitles**
  ---
  ---Hide the subtitles showing, unless none show.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Bigger Subtitles**
  ---
  ---Make every file's subtitles bigger.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.bigger(args) end

  ---**Smaller Subtitles**
  ---
  ---Make every file's subtitles smaller.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.smaller(args) end

  ---**Move Subtitles Up**
  ---
  ---Show every file's subtitles higher up.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up(args) end

  ---**Move Subtitles Down**
  ---
  ---Show every file's subtitles lower down.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down(args) end

  ---**Subtitles Earlier**
  ---
  ---Show the block's subtitles a little earlier.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier(args) end

  ---**Subtitles Later**
  ---
  ---Show the block's subtitles a little later.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later(args) end

  ---**Reset Subtitle Delay**
  ---
  ---Show the block's subtitles at their own times again, as they're timed and with no delay.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay(args) end

  ---**Sync Subtitles to Sound**
  ---
  ---Fit the block's subtitles showing to where people speak in its sound: sped up or slowed down where they were timed for a video of another frame rate, then as much later or earlier as they're off, as their delay. It hears all of the sound, which takes a while. A file's subtitles, not a stream's, and not captions. Reset Subtitle Delay puts them back.
  ---@param args? plays.OnBlock
  ---@return plays.block.subtitles.sync.Result? result {speed: {from, to} or null, delay}: where it shows them, once it's done: the frame rates they were timed for and the video's, or null as they're timed, and the delay in seconds.
  ---@return string? why Why not, if it failed.
  function node.sync(args) end
end

do
  ---@class plays.block.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles showing, such as a film's foreign lines, or all of them again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles showing, unless only those show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show All Subtitles**
  ---
  ---Show all the events of the bitmap subtitles showing, unless all show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.top_bar
  local node = {}

  ---**Show/Hide Top Bar**
  ---
  ---Show the file's name and buttons at the top of the block, or hide them.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Top Bar**
  ---
  ---Show the file's name and buttons at the top of the block, unless they show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Top Bar**
  ---
  ---Hide the file's name and buttons at the top of the block, unless they're hidden already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.track_switcher
  local node = {}

  ---**Show/Hide Switcher**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over the block, or pick without it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Switcher**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over the block, unless it shows already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Switcher**
  ---
  ---Pick without the reel over the block, unless it's hidden already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.ui
  local node = {}

  ---**Show/Hide All**
  ---
  ---Hide every panel over the block's video while any shows, else show them all.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show All**
  ---
  ---Show every panel over the block's video.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide All**
  ---
  ---Hide every panel over the block's video.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.video
  ---@field deinterlace plays.block.video.deinterlace
  local node = {}

  ---**Next Video Track**
  ---
  ---Show the file's next video track, the first after the last.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Video Track**
  ---
  ---Show the file's video track before this one, the last before the first.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Video Track**
  ---
  ---Show one of the file's video tracks.
  ---@param args plays.block.video.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Rotate Right**
  ---
  ---Turn the picture a quarter turn clockwise.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_right(args) end

  ---**Rotate Left**
  ---
  ---Turn the picture a quarter turn counterclockwise.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_left(args) end

  ---**Flip Horizontally**
  ---
  ---Mirror the picture left to right.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_horizontally(args) end

  ---**Flip Vertically**
  ---
  ---Turn the picture upside down, mirrored.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically(args) end

  ---**Next Aspect Ratio**
  ---
  ---Show the picture at the next aspect ratio, then as the file is.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio(args) end

  ---**Previous Aspect Ratio**
  ---
  ---Show the picture at the aspect ratio before this one, as the file is before the first.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio(args) end

  ---**Aspect Ratio**
  ---
  ---Show the picture at an aspect ratio, or as the file is.
  ---@param args? plays.block.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop**
  ---
  ---Crop the picture to the next shape, then not at all.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop(args) end

  ---**Previous Crop**
  ---
  ---Crop the picture to the shape before this one, not at all before the first.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop(args) end

  ---**Crop**
  ---
  ---Crop the picture to a shape, or not at all.
  ---@param args? plays.block.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Reset Picture**
  ---
  ---Show the picture as the file is: not turned, flipped, reshaped or cropped, and fitted or filling the block as Settings say.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture(args) end

  ---**Take Screenshot**
  ---
  ---Save the frame showing as a file, and say where it went.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot(args) end

  ---**Next Tone Mapping**
  ---
  ---Fit HDR to the screen by the next curve: Auto, then each of Plays' in turn.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping(args) end

  ---**Previous Tone Mapping**
  ---
  ---Fit HDR to the screen by the curve before: Plays' in turn back to Auto.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping(args) end

  ---**Tone Mapping**
  ---
  ---Fit HDR to the screen by the video's own curves, where it has them, or by one of Plays'.
  ---@param args plays.block.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling**
  ---
  ---Scale the picture up the next way where it's drawn bigger than the video: smooth, sharp, then nearest, smooth again after.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling(args) end

  ---**Previous Upscaling**
  ---
  ---Scale the picture up the way before where it's drawn bigger than the video: nearest, sharp, then smooth, nearest again after.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling(args) end

  ---**Upscaling**
  ---
  ---Scale the picture up where it's drawn bigger than the video: smoothly, or each of its pixels a block, as pixel art wants.
  ---@param args plays.block.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking**
  ---
  ---Smooth the edges of the video's blocks the next way: off, light, then strong, off again after.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking(args) end

  ---**Previous Deblocking**
  ---
  ---Smooth the edges of the video's blocks the way before: strong, light, then off, strong again after.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking(args) end

  ---**Deblocking**
  ---
  ---Smooth the edges of the blocks older video shows at low bitrates, lightly or strongly, or not at all.
  ---@param args plays.block.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end
end

do
  ---@class plays.block.video.deinterlace
  local node = {}

  ---**Deinterlace**
  ---
  ---Show video made for TV a frame each field, as it moves, without combed lines; or each frame as it is.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Deinterlacing**
  ---
  ---Show video made for TV a frame each field, unless it shows so already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Deinterlacing**
  ---
  ---Show each frame of the video as it is, unless it shows so already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.cast
  local node = {}

  ---**List Devices**
  ---
  ---List the TVs and speakers found on the network to play on, by how they're reached.
  ---@return plays.cast.ls.Result? result {Chromecast: [{id, name, shows}], AirPlay: […], DLNA: […]}: each protocol's devices found, by name, shows being video for a TV and sound for a speaker; a protocol with none found isn't there.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Play On**
  ---
  ---Play the block on a TV or speaker found on the network, from where it is.
  ---@param args plays.cast.to.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.to(args) end

  ---**Play Here**
  ---
  ---Stop casting the block, and play it here from where the device got to.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop(args) end

  ---**Pair and Play On**
  ---
  ---Pair with a TV that shows a PIN to type, such as an Apple TV, then play the block on it.
  ---@param args plays.cast.pair.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pair(args) end
end

do
  ---@class plays.cli
  local node = {}

  ---**Install Command Line Tool**
  ---
  ---Link plays into /usr/local/bin, so a terminal can run it: to open files, run commands and hear what changes.
  ---@return any? result The link's path.
  ---@return string? why Why not, if it failed.
  function node.install() end
end

do
  ---@class plays.output
  local node = {}

  ---**List Outputs**
  ---
  ---List the outputs connected, the one picked, and where the sound goes now.
  ---@return plays.output.ls.Result? result {outputs: [{id, name, kind}], device: {id, name} or null, route}: the outputs connected (kind AirPlay for a speaker on the network, else null), the one picked (null for the system's default), and the route: {playing: {device, rate, channels, instead_of}} (instead_of naming the one picked, when the system's default stands in for it), {waiting: name}, {opening: name} or {unavailable: why}.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Output Device**
  ---
  ---Play the app's sound through an output, or the system's default. A Bluetooth one paired and not connected is connected.
  ---@param args? plays.output.set_device.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_device(args) end

  ---**Block Output Device**
  ---
  ---Play the block's sound through an output of its own, or through the app's again.
  ---@param args? plays.output.set_block_device.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_block_device(args) end
end

do
  ---@class plays.screen
  local node = {}

  ---**List Screens**
  ---
  ---List the screens connected, in the system's order.
  ---@return plays.screen.ls.Item[]? result [{id, name, bounds: {x, y, width, height}}]: each screen's id, as window.show_on_screen and window.inspect have it, its name, and where it is, in points.
  ---@return string? why Why not, if it failed.
  function node.ls() end
end

do
  ---@class plays.window
  ---@field audio plays.window.audio
  ---@field controls plays.window.controls
  ---@field fit plays.window.fit
  ---@field float_on_top plays.window.float_on_top
  ---@field float_on_top_while_playing plays.window.float_on_top_while_playing
  ---@field full_screen plays.window.full_screen
  ---@field move plays.window.move
  ---@field notes plays.window.notes
  ---@field playback plays.window.playback
  ---@field subtitles plays.window.subtitles
  ---@field top_bar plays.window.top_bar
  ---@field track_switcher plays.window.track_switcher
  ---@field ui plays.window.ui
  ---@field video plays.window.video
  ---@field video_only plays.window.video_only
  ---@overload fun(name?: plays.WindowName): plays.Window?, string?
  local node = {}

  ---**List Windows**
  ---
  ---List the player windows, in the order ⌘1 to ⌘9 number them.
  ---@return plays.window.ls.Item[]? result [{id, label, title, number, front, blocks}]: each window's id, label (or null) and title, as its title bar shows it, its number from 1, whether it's in front, and how many blocks it has.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Inspect Window**
  ---
  ---Say all about the window: where it is, how it shows and its blocks.
  ---@param args? plays.OnWindow
  ---@return plays.window.inspect.Result? result {id, label, title, number, front, blocks: [as block.ls], arranged, bounds: {x, y, width, height}, screen, full_screen, video_only, on_top, visible}: as window.ls says, its blocks as block.ls lists them, how they were put beside each other (a block's id, {row: [...]} of those side by side or {column: [...]} of those one over another, null for room left; none while they're in rows as Settings' columns say), where it is in points, the id of the screen it's on, whether it's full screen, shows video only and floats on top, and the panels over the video it shows in blocks opened in it, of controls, top_bar, track_switcher and notes.
  ---@return string? why Why not, if it failed.
  function node.inspect(args) end

  ---**New Window**
  ---
  ---Open an empty player window, in front, numbered after the others.
  ---@return plays.window.new.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.new() end

  ---**Open…**
  ---
  ---Choose files or folders to play in the window, a new one if there's none.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_files(args) end

  ---**Open URL…**
  ---
  ---Type the URL of a stream to play in the window, a new one if there's none.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_url(args) end

  ---**Command Palette…**
  ---
  ---List every command that can run in the window, to find one by name and run it, picking or typing what it takes.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.command_palette(args) end

  ---**Go to…**
  ---
  ---List the windows, their blocks, the files in the front block's folder and those played lately, to find one by name and go there: bring it to the front, play the file in the block, or open it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to(args) end

  ---**Close Window**
  ---
  ---Close the window and the files in it; with none named, the window in front, Settings, About and a block's console window too.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close(args) end

  ---**Close Other Windows**
  ---
  ---Close every player window but this one, and the files in them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others(args) end

  ---**Rename Window…**
  ---
  ---Label the window: its title shows the label, and it can be named by it. A blank one takes the label away; with none given, the window asks for one.
  ---@param args? plays.window.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Go to Window**
  ---
  ---Bring the window to the front. ⌘1 to ⌘9 go to the first nine, by their numbers.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus(args) end

  ---**Next Window**
  ---
  ---Bring the window after the one in front to the front: the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next() end

  ---**Previous Window**
  ---
  ---Bring the window before the one in front to the front: the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous() end

  ---**Go Back One Window**
  ---
  ---Bring back the player window in front before this one; again, the one before that, and so on, until something else is done.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back() end

  ---**Go to Recent Window**
  ---
  ---Bring back the player window in front last; again, the one in front first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent() end

  ---**Match Video Size**
  ---
  ---Size the window for its videos to show at their own size, as far as the screen allows.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.match_video_size(args) end

  ---**Show on Screen**
  ---
  ---Show the window full screen on a screen, coming back where it was once it leaves full screen there.
  ---@param args plays.window.show_on_screen.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.show_on_screen(args) end

  ---**Show Panels in Window**
  ---
  ---Show the panels named over the video in each block in the window, and those opened in it, and hide the rest.
  ---@param args plays.window.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

do
  ---@class plays.window.audio
  ---@field mute plays.window.audio.mute
  local node = {}

  ---**Volume Up in Window**
  ---
  ---Turn every file in the window up, each from its own volume, unmuting it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up(args) end

  ---**Volume Down in Window**
  ---
  ---Turn every file in the window down, each from its own volume.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down(args) end

  ---**Set Volume in Window**
  ---
  ---Set the volume of every file in the window, unmuting them unless it's none.
  ---@param args plays.window.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Window**
  ---
  ---Play the next audio track of every file in the window, the first after the last.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Audio Track in Window**
  ---
  ---Play the audio track before this one of every file in the window, the last before the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Audio Track in Window**
  ---
  ---Play an audio track of every file in the window that has it.
  ---@param args plays.window.audio.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Audio Earlier in Window**
  ---
  ---Play the sound of every file in the window a little earlier than its picture.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier(args) end

  ---**Audio Later in Window**
  ---
  ---Play the sound of every file in the window a little later than its picture.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later(args) end

  ---**Reset Audio Delay in Window**
  ---
  ---Play the sound of every file in the window with its picture again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay(args) end
end

do
  ---@class plays.window.audio.mute
  local node = {}

  ---**Mute/Unmute in Window**
  ---
  ---Mute every file in the window if any plays its sound, else unmute them all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Mute in Window**
  ---
  ---Mute every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Unmute in Window**
  ---
  ---Play the sound of every file in the window again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.controls
  local node = {}

  ---**Show/Hide Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and those opened in it, or hide them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Controls in Window**
  ---
  ---Hide the seek bar and buttons at the bottom of each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---**Fit or Fill in Window**
  ---
  ---Fit the whole picture of every file in the window in its block, or fill each block with it, cropping its edges.
  ---@class plays.window.fit
  ---@overload fun(args: plays.window.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Window**
  ---
  ---Fill every block in the window with its picture, cropping its edges, unless all do already; else show each whole.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end
end

do
  ---@class plays.window.float_on_top
  local node = {}

  ---**Float on Top**
  ---
  ---Keep player windows above other apps' windows, or stop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Floating on Top**
  ---
  ---Keep player windows above other apps' windows, unless they are already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Floating on Top**
  ---
  ---Stop keeping player windows above other apps' windows, unless they float on top while playing.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.window.float_on_top_while_playing
  local node = {}

  ---**Float on Top While Playing**
  ---
  ---Keep player windows above other apps' windows while a file in them plays, or stop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Floating on Top While Playing**
  ---
  ---Keep player windows above other apps' windows while a file in them plays, unless they are already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Floating on Top While Playing**
  ---
  ---Stop keeping player windows above other apps' windows while a file in them plays, unless they float on top always.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.window.full_screen
  local node = {}

  ---**Full Screen**
  ---
  ---Show the window full screen, or as it was again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Enter Full Screen**
  ---
  ---Show the window full screen, unless it is already.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Exit Full Screen**
  ---
  ---Show the window as it was before it was full screen.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---**Move Window To**
  ---
  ---Give the window another number, from 1, which ⌘1 to ⌘9 go to it by: the windows between move up or down one.
  ---@class plays.window.move
  ---@overload fun(args: plays.window.move.Args): true?, string?
  local node = {}

  ---**Move Window Backward**
  ---
  ---Give the window the number before its own, the window there taking its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.backward(args) end

  ---**Move Window Forward**
  ---
  ---Give the window the number after its own, the window there taking its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.forward(args) end
end

do
  ---@class plays.window.notes
  local node = {}

  ---**Show/Hide Notes in Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over each block in the window, and those opened in it, or not. Notes on what's wrong still show.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Notes in Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Notes in Window**
  ---
  ---Hide notes on what a shortcut changed over each block in the window, and those opened in it. Notes on what's wrong still show.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.playback
  ---@field loop plays.window.playback.loop
  local node = {}

  ---**Play/Pause in Window**
  ---
  ---Pause every file in the window if any plays, else play them all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause(args) end

  ---**Play in Window**
  ---
  ---Play every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Pause in Window**
  ---
  ---Pause every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause(args) end

  ---**Seek To in Window**
  ---
  ---Play every file in the window from a time in it.
  ---@param args plays.window.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek Forward in Window**
  ---
  ---Skip every file in the window ahead by the seek step.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward(args) end

  ---**Seek Backward in Window**
  ---
  ---Skip every file in the window back by the seek step.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_backward(args) end

  ---**Next Frame in Window**
  ---
  ---Pause every file in the window and show its next frame.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_frame(args) end

  ---**Previous Frame in Window**
  ---
  ---Pause every file in the window and show the frame before.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_frame(args) end

  ---**Next Chapter in Window**
  ---
  ---Play every file in the window from the start of its next chapter.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_chapter(args) end

  ---**Previous Chapter in Window**
  ---
  ---Play every file in the window from the start of its chapter, or of the one before near its start.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter(args) end

  ---**Go to Chapter in Window**
  ---
  ---Play every file in the window that has a chapter from its start.
  ---@param args plays.window.playback.go_to_chapter.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to_chapter(args) end

  ---**Restart in Window**
  ---
  ---Play every file in the window from the start.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart(args) end

  ---**Go Live in Window**
  ---
  ---Play every live stream in the window from where it is now.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live(args) end

  ---**Previous File in Window**
  ---
  ---Play the file before each of every file in the window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file(args) end

  ---**Next File in Window**
  ---
  ---Play the file after each of every file in the window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file(args) end

  ---**Play File Instead in Window**
  ---
  ---Play another file instead of every file in the window, each at its volume, muted and looping as it is, in the languages picked in it and with its delays unless it has its own, and playing if it is.
  ---@param args plays.window.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Window**
  ---
  ---Play every file in the window at the next speed up from its own, its sound at the same pitch.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster(args) end

  ---**Slower in Window**
  ---
  ---Play every file in the window at the next speed down from its own, its sound at the same pitch.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.slower(args) end

  ---**Normal Speed in Window**
  ---
  ---Play every file in the window at its own speed again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.normal_speed(args) end

  ---**Speed in Window**
  ---
  ---Play every file in the window faster or slower, its sound at the same pitch.
  ---@param args plays.window.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.window.playback.loop
  local node = {}

  ---**Loop in Window**
  ---
  ---Play every file in the window again from the start at its end, unless all do already; else stop them all at their end.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Looping in Window**
  ---
  ---Play every file in the window again from the start at its end.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Looping in Window**
  ---
  ---Stop every file in the window at its end.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.subtitles
  ---@field forced plays.window.subtitles.forced
  local node = {}

  ---**Next Subtitles in Window**
  ---
  ---Show the next subtitles of every file in the window, and none after the last.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Subtitles in Window**
  ---
  ---Show the subtitles before these of every file in the window, the last after none.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Subtitles in Window**
  ---
  ---Show subtitles of every file in the window that has them, or none.
  ---@param args? plays.window.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Window**
  ---
  ---Hide the subtitles of every file in the window if each that has some shows them, else show them in all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Subtitles in Window**
  ---
  ---Show the subtitles hidden, or the first, of every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Subtitles in Window**
  ---
  ---Hide the subtitles of every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Subtitles Earlier in Window**
  ---
  ---Show the subtitles of every file in the window a little earlier.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier(args) end

  ---**Subtitles Later in Window**
  ---
  ---Show the subtitles of every file in the window a little later.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later(args) end

  ---**Reset Subtitle Delay in Window**
  ---
  ---Show the subtitles of every file in the window at their own times again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay(args) end
end

do
  ---@class plays.window.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in the window if each shows all of them, else all of them in each.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show All Subtitles in Window**
  ---
  ---Show all the events of the bitmap subtitles showing in every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.top_bar
  local node = {}

  ---**Show/Hide Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and those opened in it, or hide them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Top Bar in Window**
  ---
  ---Hide the file's name and buttons at the top of each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.track_switcher
  local node = {}

  ---**Show/Hide Switcher in Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over each block in the window, and those opened in it, or pick without it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Switcher in Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Switcher in Window**
  ---
  ---Pick without the reel in each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.ui
  local node = {}

  ---**Show/Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window while the window shows any, else show them all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show All in Window**
  ---
  ---Show every panel over the video in each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window, and those opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.video
  ---@field deinterlace plays.window.video.deinterlace
  local node = {}

  ---**Next Video Track in Window**
  ---
  ---Show the next video track of every file in the window, the first after the last.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Video Track in Window**
  ---
  ---Show the video track before this one of every file in the window, the last before the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Video Track in Window**
  ---
  ---Show a video track of every file in the window that has it.
  ---@param args plays.window.video.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Rotate Right in Window**
  ---
  ---Turn the picture of every file in the window a quarter turn clockwise.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_right(args) end

  ---**Rotate Left in Window**
  ---
  ---Turn the picture of every file in the window a quarter turn counterclockwise.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_left(args) end

  ---**Flip Horizontally in Window**
  ---
  ---Mirror the picture of every file in the window left to right.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_horizontally(args) end

  ---**Flip Vertically in Window**
  ---
  ---Turn the picture of every file in the window upside down, mirrored.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically(args) end

  ---**Next Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its next aspect ratio, then as the file is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio(args) end

  ---**Previous Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at the aspect ratio before its own, as the file is before the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio(args) end

  ---**Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at an aspect ratio, or as the file is.
  ---@param args? plays.window.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Window**
  ---
  ---Crop the picture of every file in the window to its next shape, then not at all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop(args) end

  ---**Previous Crop in Window**
  ---
  ---Crop the picture of every file in the window to the shape before its own, not at all before the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop(args) end

  ---**Crop in Window**
  ---
  ---Crop the picture of every file in the window to a shape, or not at all.
  ---@param args? plays.window.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Reset Picture in Window**
  ---
  ---Show the picture of every file in the window as the file is: not turned, flipped, reshaped or cropped, and fitted or filling its block as Settings say.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture(args) end

  ---**Take Screenshot in Window**
  ---
  ---Save the frame showing in every file in the window as a file, and say where each went.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot(args) end

  ---**Next Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its next curve.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping(args) end

  ---**Previous Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its curve before.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping(args) end

  ---**Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its video's own curves, where it has them, or by one of Plays'.
  ---@param args plays.window.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up its next way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling(args) end

  ---**Previous Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up its way before.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling(args) end

  ---**Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up where it's drawn bigger than the video: smoothly, or each of its pixels a block.
  ---@param args plays.window.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window its next way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking(args) end

  ---**Previous Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window its way before.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking(args) end

  ---**Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window, lightly or strongly, or not at all.
  ---@param args plays.window.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end
end

do
  ---@class plays.window.video.deinterlace
  local node = {}

  ---**Deinterlace in Window**
  ---
  ---Show the video of every file in the window a frame each field, unless all do already; else each frame as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Deinterlacing in Window**
  ---
  ---Show the video of every file in the window a frame each field.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Deinterlacing in Window**
  ---
  ---Show each frame of the video of every file in the window as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.video_only
  local node = {}

  ---**Video Only**
  ---
  ---Show the window's video and nothing else: no panel over it, nor the window's own buttons, whatever they're set to show, nor a toolbar, its height taken off the window where it's free to resize; or show them again, and give that height back.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Video Only**
  ---
  ---Show the window's video and nothing else, unless it does already: no panel over it, nor the window's own buttons, whatever they're set to show, nor a toolbar, its height taken off the window where it's free to resize.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show More Than Video**
  ---
  ---Show the panels over the window's video and its own buttons as they're set to show again, after Video Only, and a toolbar, giving back the height it took.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.Block.audio
  ---@field mute plays.Block.audio.mute
  local node = {}

  ---**Volume Up**
  ---
  ---Turn the block's volume up, unmuting it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up() end

  ---**Volume Down**
  ---
  ---Turn the block's volume down.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down() end

  ---**Set Volume**
  ---
  ---Set the block's volume, unmuting it unless it's none.
  ---@param args plays.Block.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track**
  ---
  ---Play the file's next audio track, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track**
  ---
  ---Play the file's audio track before this one, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Audio Track**
  ---
  ---Play one of the file's audio tracks.
  ---@param args plays.Block.audio.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Add Audio File…**
  ---
  ---Play the sound of another file, wherever it is and whatever it's called, with the file's picture: a track of its own after the file's, picked. It's kept with the file, and added again as the file opens again. With no path, it asks for one.
  ---@param args? plays.Block.audio.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Audio Earlier**
  ---
  ---Play the block's sound a little earlier than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Audio Later**
  ---
  ---Play the block's sound a little later than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Audio Delay**
  ---
  ---Play the block's sound with its picture again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end
end

do
  ---@class plays.Block.audio.mute
  local node = {}

  ---**Mute/Unmute**
  ---
  ---Mute the block, or play its sound again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Mute**
  ---
  ---Mute the block, unless it's muted already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Unmute**
  ---
  ---Play the block's sound again, unless it plays already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.cast
  local node = {}

  ---**Play On**
  ---
  ---Play the block on a TV or speaker found on the network, from where it is.
  ---@param args plays.Block.cast.to.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.to(args) end

  ---**Play Here**
  ---
  ---Stop casting the block, and play it here from where the device got to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop() end

  ---**Pair and Play On**
  ---
  ---Pair with a TV that shows a PIN to type, such as an Apple TV, then play the block on it.
  ---@param args plays.Block.cast.pair.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pair(args) end
end

do
  ---@class plays.Block.console
  ---@field window plays.Block.console.window
  local node = {}

  ---**Show/Hide Console**
  ---
  ---Show what the block's file is and how it plays, over its picture, or hide it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Console**
  ---
  ---Show what the block's file is and how it plays, over its picture, unless it shows already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Console**
  ---
  ---Hide what the block's file is and how it plays, unless it's hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.console.window
  local node = {}

  ---**Show/Hide Console Window**
  ---
  ---Show what the block's file is and how it plays in a window of its own, beside the one it's in, where its tracks, picture and delays change too; or close it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Console Window**
  ---
  ---Show what the block's file is and how it plays in a window of its own, beside the one it's in, where its tracks, picture and delays change too; one open comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Close Console Window**
  ---
  ---Close the block's console window, unless it's closed already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.controls
  local node = {}

  ---**Show/Hide Controls**
  ---
  ---Show the seek bar and buttons at the bottom of the block, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Controls**
  ---
  ---Show the seek bar and buttons at the bottom of the block, unless they show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Controls**
  ---
  ---Hide the seek bar and buttons at the bottom of the block, unless they're hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Fit or Fill**
  ---
  ---Fit the whole picture in the block, or fill the block with it, cropping its edges.
  ---@class plays.Block.fit
  ---@overload fun(args: plays.Block.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill**
  ---
  ---Fill the block with the picture, cropping its edges, if it shows it whole; else show it whole.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.Block.notes
  local node = {}

  ---**Show/Hide Notes**
  ---
  ---Show notes on what a shortcut changed, like the volume, over the block, or not. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes**
  ---
  ---Show notes on what a shortcut changed, like the volume, over the block, unless they show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes**
  ---
  ---Hide notes on what a shortcut changed over the block, unless they're hidden already. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.output
  local node = {}

  ---**Block Output Device**
  ---
  ---Play the block's sound through an output of its own, or through the app's again.
  ---@param args? plays.Block.output.set_block_device.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_block_device(args) end
end

do
  ---@class plays.Block.picture_in_picture
  local node = {}

  ---**Picture in Picture**
  ---
  ---Play the block in a small window floating above every app's, or in its block again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Enter Picture in Picture**
  ---
  ---Play the block in a small window floating above every app's, unless it does already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Exit Picture in Picture**
  ---
  ---Play the block in its block again, unless it does already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.playback
  ---@field loop plays.Block.playback.loop
  local node = {}

  ---**Play/Pause**
  ---
  ---Pause the block if it plays, else play it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause() end

  ---**Play**
  ---
  ---Play the block, unless it plays already; from the start if it played to its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play() end

  ---**Pause**
  ---
  ---Pause the block, unless it's paused already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause() end

  ---**Seek To**
  ---
  ---Play from a time in the file, here or on the device it's cast to.
  ---@param args plays.Block.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek Forward**
  ---
  ---Skip ahead by the seek step set in Settings.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward() end

  ---**Seek Backward**
  ---
  ---Skip back by the seek step set in Settings.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_backward() end

  ---**Next Frame**
  ---
  ---Pause and show the next frame.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_frame() end

  ---**Previous Frame**
  ---
  ---Pause and show the frame before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_frame() end

  ---**Next Chapter**
  ---
  ---Play from the start of the next chapter.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_chapter() end

  ---**Previous Chapter**
  ---
  ---Play from the start of this chapter, or of the one before near its start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Skip Intro or Credits**
  ---
  ---Play on past the intro or credits playing, as its chapters mark them; past credits a video ends with, or over its last seconds as the countdown to it shows, play its next episode instead: the file after it in its playlist, or else the one in its folder numbered one more.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.skip() end

  ---**Stay on This File**
  ---
  ---Stop at the end of the file rather than play on to the next in its playlist, or its next episode, as the cross on the countdown to it does: its last seconds show Next Episode to play it by hand instead. For this file only.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stay() end

  ---**Go to Chapter**
  ---
  ---Play from the start of a chapter.
  ---@param args plays.Block.playback.go_to_chapter.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to_chapter(args) end

  ---**Restart**
  ---
  ---Play from the start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart() end

  ---**Go Live**
  ---
  ---Play a live stream from where it is now, if it plays behind.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live() end

  ---**Previous File**
  ---
  ---Play the file before this one in its playlist, or else its folder, instead: in the languages picked in this one, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File**
  ---
  ---Play the file after this one in its playlist, or else its folder, instead: in the languages picked in this one, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead**
  ---
  ---Play another file in the block instead, one in its folder say, at the same volume, muted and looping as this one is, in the languages picked in it and with its delays unless it has its own, and playing if it is.
  ---@param args plays.Block.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster**
  ---
  ---Play the block at the next speed up, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower**
  ---
  ---Play the block at the next speed down, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.slower() end

  ---**Normal Speed**
  ---
  ---Play the block at its own speed again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.normal_speed() end

  ---**Speed**
  ---
  ---Play the block faster or slower, its sound at the same pitch.
  ---@param args plays.Block.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end

  ---**Sync All to This Block**
  ---
  ---Bring every file in every window to where the block is, playing or paused as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sync_all() end
end

do
  ---@class plays.Block.playback.loop
  local node = {}

  ---**Loop**
  ---
  ---Play the file again from the start at its end, or stop at its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Looping**
  ---
  ---Play the file again from the start at its end, unless it does already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Looping**
  ---
  ---Stop the file at its end, unless it does already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.playlist
  ---@field window plays.Block.playlist.window
  local node = {}

  ---**List Playlist**
  ---
  ---List the files the block plays one after another: its playlist, or the one it plays.
  ---@return plays.block.playlist.ls.Result? result {items: [{number, title, file, url}], playing, next}: the files in order, each by its place from 1, its name, and its path or its stream's URL (without a user, password or query; the other null); the place of the one it plays, null if it was taken out of it as it played; and the place of the one it plays next, null at its end. Without a playlist, the one it plays.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Play from Playlist**
  ---
  ---Play the file at a place in the block's playlist instead, playing if this one is: in the languages picked in this one, and with its delays, unless it has its own. Nothing, if it plays it already.
  ---@param args plays.Block.playlist.play.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Move in Playlist**
  ---
  ---Move a file in the block's playlist to another place.
  ---@param args plays.Block.playlist.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Add to Playlist…**
  ---
  ---Add files to the block's playlist, the media files in folders and what playlist files list, and streams; a block playing one file alone plays them after it. With none, it asks for them.
  ---@param args? plays.Block.playlist.add.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add(args) end

  ---**Take Out of Playlist**
  ---
  ---Take a file out of the block's playlist. The one it plays plays on, out of it, and the playlist goes on from where it was once it ends.
  ---@param args plays.Block.playlist.remove.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.remove(args) end

  ---**Save Playlist…**
  ---
  ---Save the block's playlist, or the one it plays, as an M3U playlist file, to open later: each file by its path from the playlist's folder, where it's on the same disk, each stream by its URL. With no path, it asks where.
  ---@param args? plays.Block.playlist.save.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.save(args) end
end

do
  ---@class plays.Block.playlist.window
  local node = {}

  ---**Show/Hide Playlist Window**
  ---
  ---Show the files the block plays one after another in a window of its own, beside the one it's in, to play one, move them, add files, take them out and save them; or close it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Playlist Window**
  ---
  ---Show the files the block plays one after another in a window of its own, beside the one it's in; one open comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Close Playlist Window**
  ---
  ---Close the block's playlist window, unless it's closed already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.subtitles
  ---@field forced plays.Block.subtitles.forced
  local node = {}

  ---**Next Subtitles**
  ---
  ---Show the file's next subtitles, and none after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles**
  ---
  ---Show the file's subtitles before these, the last after none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Subtitles**
  ---
  ---Show one of the file's subtitles, or none.
  ---@param args? plays.Block.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Add Subtitle File…**
  ---
  ---Show the subtitles of another file, wherever it is and whatever it's called: a track of its own after the file's, picked, named as its name says, as those beside a file are. It's kept with the file, and added again as the file opens again. With no path, it asks for one.
  ---@param args? plays.Block.subtitles.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Show/Hide Subtitles**
  ---
  ---Hide the subtitles showing, or show the ones hidden.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles**
  ---
  ---Show the subtitles hidden, or the file's first, unless some show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Subtitles**
  ---
  ---Hide the subtitles showing, unless none show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Bigger Subtitles**
  ---
  ---Make every file's subtitles bigger.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.bigger() end

  ---**Smaller Subtitles**
  ---
  ---Make every file's subtitles smaller.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.smaller() end

  ---**Move Subtitles Up**
  ---
  ---Show every file's subtitles higher up.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up() end

  ---**Move Subtitles Down**
  ---
  ---Show every file's subtitles lower down.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down() end

  ---**Subtitles Earlier**
  ---
  ---Show the block's subtitles a little earlier.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Subtitles Later**
  ---
  ---Show the block's subtitles a little later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Subtitle Delay**
  ---
  ---Show the block's subtitles at their own times again, as they're timed and with no delay.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end

  ---**Sync Subtitles to Sound**
  ---
  ---Fit the block's subtitles showing to where people speak in its sound: sped up or slowed down where they were timed for a video of another frame rate, then as much later or earlier as they're off, as their delay. It hears all of the sound, which takes a while. A file's subtitles, not a stream's, and not captions. Reset Subtitle Delay puts them back.
  ---@return plays.block.subtitles.sync.Result? result {speed: {from, to} or null, delay}: where it shows them, once it's done: the frame rates they were timed for and the video's, or null as they're timed, and the delay in seconds.
  ---@return string? why Why not, if it failed.
  function node.sync() end
end

do
  ---@class plays.Block.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles showing, such as a film's foreign lines, or all of them again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles showing, unless only those show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles**
  ---
  ---Show all the events of the bitmap subtitles showing, unless all show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.top_bar
  local node = {}

  ---**Show/Hide Top Bar**
  ---
  ---Show the file's name and buttons at the top of the block, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Top Bar**
  ---
  ---Show the file's name and buttons at the top of the block, unless they show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Top Bar**
  ---
  ---Hide the file's name and buttons at the top of the block, unless they're hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.track_switcher
  local node = {}

  ---**Show/Hide Switcher**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over the block, or pick without it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over the block, unless it shows already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher**
  ---
  ---Pick without the reel over the block, unless it's hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.ui
  local node = {}

  ---**Show/Hide All**
  ---
  ---Hide every panel over the block's video while any shows, else show them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show All**
  ---
  ---Show every panel over the block's video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide All**
  ---
  ---Hide every panel over the block's video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.video
  ---@field deinterlace plays.Block.video.deinterlace
  local node = {}

  ---**Next Video Track**
  ---
  ---Show the file's next video track, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track**
  ---
  ---Show the file's video track before this one, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track**
  ---
  ---Show one of the file's video tracks.
  ---@param args plays.Block.video.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Rotate Right**
  ---
  ---Turn the picture a quarter turn clockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_right() end

  ---**Rotate Left**
  ---
  ---Turn the picture a quarter turn counterclockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_left() end

  ---**Flip Horizontally**
  ---
  ---Mirror the picture left to right.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_horizontally() end

  ---**Flip Vertically**
  ---
  ---Turn the picture upside down, mirrored.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio**
  ---
  ---Show the picture at the next aspect ratio, then as the file is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio**
  ---
  ---Show the picture at the aspect ratio before this one, as the file is before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio**
  ---
  ---Show the picture at an aspect ratio, or as the file is.
  ---@param args? plays.Block.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop**
  ---
  ---Crop the picture to the next shape, then not at all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop**
  ---
  ---Crop the picture to the shape before this one, not at all before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop**
  ---
  ---Crop the picture to a shape, or not at all.
  ---@param args? plays.Block.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Reset Picture**
  ---
  ---Show the picture as the file is: not turned, flipped, reshaped or cropped, and fitted or filling the block as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Take Screenshot**
  ---
  ---Save the frame showing as a file, and say where it went.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Next Tone Mapping**
  ---
  ---Fit HDR to the screen by the next curve: Auto, then each of Plays' in turn.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping**
  ---
  ---Fit HDR to the screen by the curve before: Plays' in turn back to Auto.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping**
  ---
  ---Fit HDR to the screen by the video's own curves, where it has them, or by one of Plays'.
  ---@param args plays.Block.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling**
  ---
  ---Scale the picture up the next way where it's drawn bigger than the video: smooth, sharp, then nearest, smooth again after.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling**
  ---
  ---Scale the picture up the way before where it's drawn bigger than the video: nearest, sharp, then smooth, nearest again after.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling**
  ---
  ---Scale the picture up where it's drawn bigger than the video: smoothly, or each of its pixels a block, as pixel art wants.
  ---@param args plays.Block.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking**
  ---
  ---Smooth the edges of the video's blocks the next way: off, light, then strong, off again after.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking**
  ---
  ---Smooth the edges of the video's blocks the way before: strong, light, then off, strong again after.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking**
  ---
  ---Smooth the edges of the blocks older video shows at low bitrates, lightly or strongly, or not at all.
  ---@param args plays.Block.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end
end

do
  ---@class plays.Block.video.deinterlace
  local node = {}

  ---**Deinterlace**
  ---
  ---Show video made for TV a frame each field, as it moves, without combed lines; or each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing**
  ---
  ---Show video made for TV a frame each field, unless it shows so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Deinterlacing**
  ---
  ---Show each frame of the video as it is, unless it shows so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---A block, held by its id, as `plays.block(name)` hands it back.
  ---@class plays.Block
  ---@field id string Its id.
  ---@field audio plays.Block.audio
  ---@field cast plays.Block.cast
  ---@field console plays.Block.console
  ---@field controls plays.Block.controls
  ---@field fit plays.Block.fit
  ---@field notes plays.Block.notes
  ---@field output plays.Block.output
  ---@field picture_in_picture plays.Block.picture_in_picture
  ---@field playback plays.Block.playback
  ---@field playlist plays.Block.playlist
  ---@field subtitles plays.Block.subtitles
  ---@field top_bar plays.Block.top_bar
  ---@field track_switcher plays.Block.track_switcher
  ---@field ui plays.Block.ui
  ---@field video plays.Block.video
  local node = {}

  ---As `plays.wait`, for its events alone: by their names, as its commands are named, or in full.
  ---@param event plays.Block.EventType|plays.Block.EventType[]
  ---@param filter? plays.Filter
  ---@param timeout? number Seconds, then nil and "timeout"; none waits on.
  ---@param mark? integer `plays.mark()`'s, to hear from.
  ---@return table? event Its payload; nil if none came.
  ---@return string? why_or_type Why none came; with a list, the type that came.
  ---@overload fun(event: "created", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.created?, string?
  ---@overload fun(event: "moved", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.moved?, string?
  ---@overload fun(event: "closed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.closed?, string?
  ---@overload fun(event: "label_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.label_changed?, string?
  ---@overload fun(event: "active_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.active_changed?, string?
  ---@overload fun(event: "picture_in_picture.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.picture_in_picture.on?, string?
  ---@overload fun(event: "picture_in_picture.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.picture_in_picture.off?, string?
  ---@overload fun(event: "console.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.on?, string?
  ---@overload fun(event: "console.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.off?, string?
  ---@overload fun(event: "console.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.window.on?, string?
  ---@overload fun(event: "console.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.console.window.off?, string?
  ---@overload fun(event: "ui.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.ui.on?, string?
  ---@overload fun(event: "ui.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.ui.off?, string?
  ---@overload fun(event: "controls.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.controls.on?, string?
  ---@overload fun(event: "controls.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.controls.off?, string?
  ---@overload fun(event: "top_bar.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.top_bar.on?, string?
  ---@overload fun(event: "top_bar.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.top_bar.off?, string?
  ---@overload fun(event: "track_switcher.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.track_switcher.on?, string?
  ---@overload fun(event: "track_switcher.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.track_switcher.off?, string?
  ---@overload fun(event: "notes.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.notes.on?, string?
  ---@overload fun(event: "notes.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.notes.off?, string?
  ---@overload fun(event: "playback.loop.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.loop.on?, string?
  ---@overload fun(event: "playback.loop.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.loop.off?, string?
  ---@overload fun(event: "playback.opened", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.opened?, string?
  ---@overload fun(event: "playback.open_failed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.open_failed?, string?
  ---@overload fun(event: "playback.failed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.failed?, string?
  ---@overload fun(event: "playback.playing", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.playing?, string?
  ---@overload fun(event: "playback.paused", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.paused?, string?
  ---@overload fun(event: "playback.seeked", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.seeked?, string?
  ---@overload fun(event: "playback.ended", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ended?, string?
  ---@overload fun(event: "playback.position", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.position?, string?
  ---@overload fun(event: "playback.speed_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.speed_changed?, string?
  ---@overload fun(event: "playback.chapter_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.chapter_changed?, string?
  ---@overload fun(event: "playback.track_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.track_changed?, string?
  ---@overload fun(event: "playlist.changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.changed?, string?
  ---@overload fun(event: "playlist.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.window.on?, string?
  ---@overload fun(event: "playlist.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playlist.window.off?, string?
  ---@overload fun(event: "audio.volume_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.volume_changed?, string?
  ---@overload fun(event: "audio.mute.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.mute.on?, string?
  ---@overload fun(event: "audio.mute.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.mute.off?, string?
  ---@overload fun(event: "subtitles.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.on?, string?
  ---@overload fun(event: "subtitles.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.off?, string?
  ---@overload fun(event: "subtitles.forced.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.on?, string?
  ---@overload fun(event: "subtitles.forced.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.off?, string?
  ---@overload fun(event: "video.deinterlace.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.on?, string?
  ---@overload fun(event: "video.deinterlace.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.off?, string?
  function node.wait(event, filter, timeout, mark) end

  ---**Inspect Block**
  ---
  ---Say all about the block: what it plays, where it is, and how it's set to play.
  ---@return plays.block.inspect.Result? result {as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, volume, muted, looping, tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, subtitle_speed: {from, to} or null, picture: {turns, mirrored, aspect_ratio, crop, fit, upscaling, tone_mapping}, chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, stays}: its window's id and title, times in seconds (duration null for a live stream), frames a second (null for sound alone), whether it waits for data to play from (just opened or sought, or a stream run dry), volume from 0 to 100, tracks and chapters numbered from 1, the tracks picked and the chapter by number or null, whether the subtitles showing show their forced events alone, delays in seconds, the subtitles' speed by the frame rates they were timed for and the video's, null as they're timed, quarter turns clockwise, fit or fill as block.fit takes it, the upscaling as block.video.set_upscaling takes it, the tone mapping as block.video.set_tone_mapping takes its curve, the output it plays through of its own, the panels over its video it shows, of controls, top_bar, track_switcher and notes; Skip, as its button shows it and block.playback.skip does it: Skip Intro or Skip Credits, to play on from `to`, or Next Episode, with the seconds left of the countdown to it, or null while it doesn't count down; and whether going on to the next file is called off (block.playback.stay).
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**Go to Block**
  ---
  ---Put the block in front, keys going to it, and bring its window to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus() end

  ---**Close Block**
  ---
  ---Close the block's file. The window stays, empty after the last, unless Plays runs on with no window, as Settings say: then it closes with the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close() end

  ---**Close Other Files**
  ---
  ---Close every file in the window but the block's.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others() end

  ---**Maximize Block**
  ---
  ---Fill the window with the block, or show every block again; a window's only block fills the screen instead.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom() end

  ---**Rename Block…**
  ---
  ---Label the block: its header shows the label in place of the file's name, and it can be named by it. A blank one takes the label away; with none given, the window asks for one.
  ---@param args? plays.Block.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Move Block To**
  ---
  ---Put the block in another place in its window's grid, the blocks between moving over.
  ---@param args plays.Block.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Put Block Beside**
  ---
  ---Put the block on a side of another, in its window or another, splitting that one's cell, as dragging it near that one's edge does. The blocks are arranged so from then on: a file opened in the window splits the last block's cell along its longer side, and the rest take a block's room once it's gone. Each block has a cell as big as every other's, at least, however often they're moved.
  ---@param args plays.Block.place.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.place(args) end

  ---**Swap Block With**
  ---
  ---Put the block in another's place, and that one in its, in its window or another, as dragging it onto the middle of that one does.
  ---@param args plays.Block.swap.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.swap(args) end

  ---**Move Block to Window**
  ---
  ---Move the block to another window, last there, where it plays on.
  ---@param args plays.Block.move_to_window.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move_to_window(args) end

  ---**Move Block to New Window**
  ---
  ---Move the block to a window of its own beside this one, where it plays on.
  ---@return plays.block.move_to_new_window.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.move_to_new_window() end

  ---**Copy File Path**
  ---
  ---Copy the path of the block's file, or the URL of its stream; hands back what was copied.
  ---@return any? result The path or URL copied.
  ---@return string? why Why not, if it failed.
  function node.copy_path() end

  ---**Copy Current Time**
  ---
  ---Copy where the block's file is, as its bar shows it, such as 1:23:45; hands back what was copied.
  ---@return any? result The time copied, such as 1:23:45.
  ---@return string? why Why not, if it failed.
  function node.copy_time() end

  ---**Show Panels**
  ---
  ---Show the panels named over the block's video, and hide the rest.
  ---@param args plays.Block.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

---@alias plays.Block.EventType
---| "created"
---| "moved"
---| "closed"
---| "label_changed"
---| "active_changed"
---| "picture_in_picture.on"
---| "picture_in_picture.off"
---| "console.on"
---| "console.off"
---| "console.window.on"
---| "console.window.off"
---| "ui.on"
---| "ui.off"
---| "controls.on"
---| "controls.off"
---| "top_bar.on"
---| "top_bar.off"
---| "track_switcher.on"
---| "track_switcher.off"
---| "notes.on"
---| "notes.off"
---| "playback.loop.on"
---| "playback.loop.off"
---| "playback.opened"
---| "playback.open_failed"
---| "playback.failed"
---| "playback.playing"
---| "playback.paused"
---| "playback.seeked"
---| "playback.ended"
---| "playback.position"
---| "playback.speed_changed"
---| "playback.chapter_changed"
---| "playback.track_changed"
---| "playlist.changed"
---| "playlist.window.on"
---| "playlist.window.off"
---| "audio.volume_changed"
---| "audio.mute.on"
---| "audio.mute.off"
---| "subtitles.on"
---| "subtitles.off"
---| "subtitles.forced.on"
---| "subtitles.forced.off"
---| "video.deinterlace.on"
---| "video.deinterlace.off"
---| plays.EventType

do
  ---@class plays.Window.app
  local node = {}

  ---**Open Paths or URLs**
  ---
  ---Play files, the media files in folders, what playlist files list, and streams, in the window named, or the one in front, or a new one if none is open: each in a block, one after another in one, or each in a window of its own, as Settings say; a playlist file's one after another in one. The first opened in a window is in front there, keys going to it.
  ---@param args plays.Window.app.open.Args
  ---@return plays.app.open.Result? result {window, blocks}: the ids of the window they open in and of the blocks made there, in order, none if nothing was found to open; once they're made.
  ---@return string? why Why not, if it failed.
  function node.open(args) end
end

do
  ---@class plays.Window.audio
  ---@field mute plays.Window.audio.mute
  local node = {}

  ---**Volume Up in Window**
  ---
  ---Turn every file in the window up, each from its own volume, unmuting it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up() end

  ---**Volume Down in Window**
  ---
  ---Turn every file in the window down, each from its own volume.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down() end

  ---**Set Volume in Window**
  ---
  ---Set the volume of every file in the window, unmuting them unless it's none.
  ---@param args plays.Window.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Window**
  ---
  ---Play the next audio track of every file in the window, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track in Window**
  ---
  ---Play the audio track before this one of every file in the window, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Audio Track in Window**
  ---
  ---Play an audio track of every file in the window that has it.
  ---@param args plays.Window.audio.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Audio Earlier in Window**
  ---
  ---Play the sound of every file in the window a little earlier than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Audio Later in Window**
  ---
  ---Play the sound of every file in the window a little later than its picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Audio Delay in Window**
  ---
  ---Play the sound of every file in the window with its picture again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end
end

do
  ---@class plays.Window.audio.mute
  local node = {}

  ---**Mute/Unmute in Window**
  ---
  ---Mute every file in the window if any plays its sound, else unmute them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Mute in Window**
  ---
  ---Mute every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Unmute in Window**
  ---
  ---Play the sound of every file in the window again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.block
  ---@field focus plays.Window.block.focus
  ---@field move plays.Window.block.move
  local node = {}

  ---**List Blocks**
  ---
  ---List the blocks in the window, in the grid's order.
  ---@return plays.block.ls.Item[]? result [{id, label, title, file, url, playing, opened, error, number, front}]: each block's id and label (or null), its file's name, the file's path or the stream's URL (without a user, password or query; the other null), whether it plays, whether its file has opened, why it couldn't open or play on (or null: still opening, if it hasn't opened), its place from 1, and whether keys go to it.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Close All Files**
  ---
  ---Close every file in the window. The window stays, empty, unless Plays runs on with no window, as Settings say: then it closes too.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_all() end

  ---**Go Back One Block**
  ---
  ---Send keys to the block clicked or gone to before the one they go to; again, the one before that, and so on, until something else is done.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back() end

  ---**Go to Recent Block**
  ---
  ---Send keys to the block clicked or gone to last but the one they go to; again, back to that one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent() end
end

do
  ---@class plays.Window.block.focus
  local node = {}

  ---**Focus Block to the Left**
  ---
  ---Send keys to the block left of the one they go to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left() end

  ---**Focus Block to the Right**
  ---
  ---Send keys to the block right of the one they go to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right() end

  ---**Focus Block Above**
  ---
  ---Send keys to the block above the one they go to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up() end

  ---**Focus Block Below**
  ---
  ---Send keys to the block below the one they go to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down() end

  ---**Focus Previous Block**
  ---
  ---Send keys to the block before the one they go to, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous() end

  ---**Focus Next Block**
  ---
  ---Send keys to the block after the one they go to, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next() end
end

do
  ---@class plays.Window.block.move
  local node = {}

  ---**Move Block Left**
  ---
  ---Swap the block keys go to with the one to its left.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left() end

  ---**Move Block Right**
  ---
  ---Swap the block keys go to with the one to its right.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right() end

  ---**Move Block Up**
  ---
  ---Swap the block keys go to with the one above it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up() end

  ---**Move Block Down**
  ---
  ---Swap the block keys go to with the one below it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down() end
end

do
  ---@class plays.Window.controls
  local node = {}

  ---**Show/Hide Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and those opened in it, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Controls in Window**
  ---
  ---Hide the seek bar and buttons at the bottom of each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Fit or Fill in Window**
  ---
  ---Fit the whole picture of every file in the window in its block, or fill each block with it, cropping its edges.
  ---@class plays.Window.fit
  ---@overload fun(args: plays.Window.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Window**
  ---
  ---Fill every block in the window with its picture, cropping its edges, unless all do already; else show each whole.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.Window.full_screen
  local node = {}

  ---**Full Screen**
  ---
  ---Show the window full screen, or as it was again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Enter Full Screen**
  ---
  ---Show the window full screen, unless it is already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Exit Full Screen**
  ---
  ---Show the window as it was before it was full screen.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Move Window To**
  ---
  ---Give the window another number, from 1, which ⌘1 to ⌘9 go to it by: the windows between move up or down one.
  ---@class plays.Window.move
  ---@overload fun(args: plays.Window.move.Args): true?, string?
  local node = {}

  ---**Move Window Backward**
  ---
  ---Give the window the number before its own, the window there taking its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.backward() end

  ---**Move Window Forward**
  ---
  ---Give the window the number after its own, the window there taking its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.forward() end
end

do
  ---@class plays.Window.notes
  local node = {}

  ---**Show/Hide Notes in Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over each block in the window, and those opened in it, or not. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes in Window**
  ---
  ---Show notes on what a shortcut changed, like the volume, over each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes in Window**
  ---
  ---Hide notes on what a shortcut changed over each block in the window, and those opened in it. Notes on what's wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.playback
  ---@field loop plays.Window.playback.loop
  local node = {}

  ---**Play/Pause in Window**
  ---
  ---Pause every file in the window if any plays, else play them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause() end

  ---**Play in Window**
  ---
  ---Play every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play() end

  ---**Pause in Window**
  ---
  ---Pause every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause() end

  ---**Seek To in Window**
  ---
  ---Play every file in the window from a time in it.
  ---@param args plays.Window.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek Forward in Window**
  ---
  ---Skip every file in the window ahead by the seek step.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward() end

  ---**Seek Backward in Window**
  ---
  ---Skip every file in the window back by the seek step.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_backward() end

  ---**Next Frame in Window**
  ---
  ---Pause every file in the window and show its next frame.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_frame() end

  ---**Previous Frame in Window**
  ---
  ---Pause every file in the window and show the frame before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_frame() end

  ---**Next Chapter in Window**
  ---
  ---Play every file in the window from the start of its next chapter.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_chapter() end

  ---**Previous Chapter in Window**
  ---
  ---Play every file in the window from the start of its chapter, or of the one before near its start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Go to Chapter in Window**
  ---
  ---Play every file in the window that has a chapter from its start.
  ---@param args plays.Window.playback.go_to_chapter.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to_chapter(args) end

  ---**Restart in Window**
  ---
  ---Play every file in the window from the start.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart() end

  ---**Go Live in Window**
  ---
  ---Play every live stream in the window from where it is now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live() end

  ---**Previous File in Window**
  ---
  ---Play the file before each of every file in the window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File in Window**
  ---
  ---Play the file after each of every file in the window in its playlist, or else its folder, instead: each in the languages picked in the one it plays instead of, and with its delays, unless it has its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead in Window**
  ---
  ---Play another file instead of every file in the window, each at its volume, muted and looping as it is, in the languages picked in it and with its delays unless it has its own, and playing if it is.
  ---@param args plays.Window.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Window**
  ---
  ---Play every file in the window at the next speed up from its own, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower in Window**
  ---
  ---Play every file in the window at the next speed down from its own, its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.slower() end

  ---**Normal Speed in Window**
  ---
  ---Play every file in the window at its own speed again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.normal_speed() end

  ---**Speed in Window**
  ---
  ---Play every file in the window faster or slower, its sound at the same pitch.
  ---@param args plays.Window.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.Window.playback.loop
  local node = {}

  ---**Loop in Window**
  ---
  ---Play every file in the window again from the start at its end, unless all do already; else stop them all at their end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Looping in Window**
  ---
  ---Play every file in the window again from the start at its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Looping in Window**
  ---
  ---Stop every file in the window at its end.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.subtitles
  ---@field forced plays.Window.subtitles.forced
  local node = {}

  ---**Next Subtitles in Window**
  ---
  ---Show the next subtitles of every file in the window, and none after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles in Window**
  ---
  ---Show the subtitles before these of every file in the window, the last after none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Subtitles in Window**
  ---
  ---Show subtitles of every file in the window that has them, or none.
  ---@param args? plays.Window.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Window**
  ---
  ---Hide the subtitles of every file in the window if each that has some shows them, else show them in all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles in Window**
  ---
  ---Show the subtitles hidden, or the first, of every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Subtitles in Window**
  ---
  ---Hide the subtitles of every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Subtitles Earlier in Window**
  ---
  ---Show the subtitles of every file in the window a little earlier.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.earlier() end

  ---**Subtitles Later in Window**
  ---
  ---Show the subtitles of every file in the window a little later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.later() end

  ---**Reset Subtitle Delay in Window**
  ---
  ---Show the subtitles of every file in the window at their own times again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end
end

do
  ---@class plays.Window.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in the window if each shows all of them, else all of them in each.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles showing in every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles in Window**
  ---
  ---Show all the events of the bitmap subtitles showing in every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.top_bar
  local node = {}

  ---**Show/Hide Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and those opened in it, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Top Bar in Window**
  ---
  ---Hide the file's name and buttons at the top of each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.track_switcher
  local node = {}

  ---**Show/Hide Switcher in Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over each block in the window, and those opened in it, or pick without it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher in Window**
  ---
  ---Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone mapping picked, over each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher in Window**
  ---
  ---Pick without the reel in each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.ui
  local node = {}

  ---**Show/Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window while the window shows any, else show them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show All in Window**
  ---
  ---Show every panel over the video in each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window, and those opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.video
  ---@field deinterlace plays.Window.video.deinterlace
  local node = {}

  ---**Next Video Track in Window**
  ---
  ---Show the next video track of every file in the window, the first after the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track in Window**
  ---
  ---Show the video track before this one of every file in the window, the last before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track in Window**
  ---
  ---Show a video track of every file in the window that has it.
  ---@param args plays.Window.video.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Rotate Right in Window**
  ---
  ---Turn the picture of every file in the window a quarter turn clockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_right() end

  ---**Rotate Left in Window**
  ---
  ---Turn the picture of every file in the window a quarter turn counterclockwise.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rotate_left() end

  ---**Flip Horizontally in Window**
  ---
  ---Mirror the picture of every file in the window left to right.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_horizontally() end

  ---**Flip Vertically in Window**
  ---
  ---Turn the picture of every file in the window upside down, mirrored.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its next aspect ratio, then as the file is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at the aspect ratio before its own, as the file is before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at an aspect ratio, or as the file is.
  ---@param args? plays.Window.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Window**
  ---
  ---Crop the picture of every file in the window to its next shape, then not at all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop in Window**
  ---
  ---Crop the picture of every file in the window to the shape before its own, not at all before the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop in Window**
  ---
  ---Crop the picture of every file in the window to a shape, or not at all.
  ---@param args? plays.Window.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Reset Picture in Window**
  ---
  ---Show the picture of every file in the window as the file is: not turned, flipped, reshaped or cropped, and fitted or filling its block as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Take Screenshot in Window**
  ---
  ---Save the frame showing in every file in the window as a file, and say where each went.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Next Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its next curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its curve before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen by its video's own curves, where it has them, or by one of Plays'.
  ---@param args plays.Window.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up its next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up its way before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling in Window**
  ---
  ---Scale the picture of every file in the window up where it's drawn bigger than the video: smoothly, or each of its pixels a block.
  ---@param args plays.Window.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window its next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window its way before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking in Window**
  ---
  ---Smooth the edges of the blocks of every file's video in the window, lightly or strongly, or not at all.
  ---@param args plays.Window.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end
end

do
  ---@class plays.Window.video.deinterlace
  local node = {}

  ---**Deinterlace in Window**
  ---
  ---Show the video of every file in the window a frame each field, unless all do already; else each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing in Window**
  ---
  ---Show the video of every file in the window a frame each field.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Deinterlacing in Window**
  ---
  ---Show each frame of the video of every file in the window as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.video_only
  local node = {}

  ---**Video Only**
  ---
  ---Show the window's video and nothing else: no panel over it, nor the window's own buttons, whatever they're set to show, nor a toolbar, its height taken off the window where it's free to resize; or show them again, and give that height back.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Video Only**
  ---
  ---Show the window's video and nothing else, unless it does already: no panel over it, nor the window's own buttons, whatever they're set to show, nor a toolbar, its height taken off the window where it's free to resize.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show More Than Video**
  ---
  ---Show the panels over the window's video and its own buttons as they're set to show again, after Video Only, and a toolbar, giving back the height it took.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---A window, held by its id, as `plays.window(name)` hands it back.
  ---@class plays.Window
  ---@field id string Its id.
  ---@field app plays.Window.app
  ---@field audio plays.Window.audio
  ---@field block plays.Window.block
  ---@field controls plays.Window.controls
  ---@field fit plays.Window.fit
  ---@field full_screen plays.Window.full_screen
  ---@field move plays.Window.move
  ---@field notes plays.Window.notes
  ---@field playback plays.Window.playback
  ---@field subtitles plays.Window.subtitles
  ---@field top_bar plays.Window.top_bar
  ---@field track_switcher plays.Window.track_switcher
  ---@field ui plays.Window.ui
  ---@field video plays.Window.video
  ---@field video_only plays.Window.video_only
  local node = {}

  ---As `plays.wait`, for its events alone: by their names, as its commands are named, or in full.
  ---@param event plays.Window.EventType|plays.Window.EventType[]
  ---@param filter? plays.Filter
  ---@param timeout? number Seconds, then nil and "timeout"; none waits on.
  ---@param mark? integer `plays.mark()`'s, to hear from.
  ---@return table? event Its payload; nil if none came.
  ---@return string? why_or_type Why none came; with a list, the type that came.
  ---@overload fun(event: "created", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.created?, string?
  ---@overload fun(event: "closed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.closed?, string?
  ---@overload fun(event: "label_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.label_changed?, string?
  ---@overload fun(event: "active_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.active_changed?, string?
  ---@overload fun(event: "video_only.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.video_only.on?, string?
  ---@overload fun(event: "video_only.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.video_only.off?, string?
  ---@overload fun(event: "full_screen.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.full_screen.on?, string?
  ---@overload fun(event: "full_screen.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.full_screen.off?, string?
  ---@overload fun(event: "float_on_top.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top.on?, string?
  ---@overload fun(event: "float_on_top.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top.off?, string?
  ---@overload fun(event: "float_on_top_while_playing.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top_while_playing.on?, string?
  ---@overload fun(event: "float_on_top_while_playing.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.float_on_top_while_playing.off?, string?
  ---@overload fun(event: "ui.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.ui.on?, string?
  ---@overload fun(event: "ui.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.ui.off?, string?
  ---@overload fun(event: "controls.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.controls.on?, string?
  ---@overload fun(event: "controls.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.controls.off?, string?
  ---@overload fun(event: "top_bar.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.top_bar.on?, string?
  ---@overload fun(event: "top_bar.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.top_bar.off?, string?
  ---@overload fun(event: "track_switcher.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.track_switcher.on?, string?
  ---@overload fun(event: "track_switcher.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.track_switcher.off?, string?
  ---@overload fun(event: "notes.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.notes.on?, string?
  ---@overload fun(event: "notes.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.notes.off?, string?
  ---@overload fun(event: "layout_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.window.layout_changed?, string?
  function node.wait(event, filter, timeout, mark) end

  ---**Inspect Window**
  ---
  ---Say all about the window: where it is, how it shows and its blocks.
  ---@return plays.window.inspect.Result? result {id, label, title, number, front, blocks: [as block.ls], arranged, bounds: {x, y, width, height}, screen, full_screen, video_only, on_top, visible}: as window.ls says, its blocks as block.ls lists them, how they were put beside each other (a block's id, {row: [...]} of those side by side or {column: [...]} of those one over another, null for room left; none while they're in rows as Settings' columns say), where it is in points, the id of the screen it's on, whether it's full screen, shows video only and floats on top, and the panels over the video it shows in blocks opened in it, of controls, top_bar, track_switcher and notes.
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**Open…**
  ---
  ---Choose files or folders to play in the window, a new one if there's none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_files() end

  ---**Open URL…**
  ---
  ---Type the URL of a stream to play in the window, a new one if there's none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_url() end

  ---**Command Palette…**
  ---
  ---List every command that can run in the window, to find one by name and run it, picking or typing what it takes.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.command_palette() end

  ---**Go to…**
  ---
  ---List the windows, their blocks, the files in the front block's folder and those played lately, to find one by name and go there: bring it to the front, play the file in the block, or open it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to() end

  ---**Close Window**
  ---
  ---Close the window and the files in it; with none named, the window in front, Settings, About and a block's console window too.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close() end

  ---**Close Other Windows**
  ---
  ---Close every player window but this one, and the files in them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others() end

  ---**Rename Window…**
  ---
  ---Label the window: its title shows the label, and it can be named by it. A blank one takes the label away; with none given, the window asks for one.
  ---@param args? plays.Window.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Go to Window**
  ---
  ---Bring the window to the front. ⌘1 to ⌘9 go to the first nine, by their numbers.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus() end

  ---**Match Video Size**
  ---
  ---Size the window for its videos to show at their own size, as far as the screen allows.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.match_video_size() end

  ---**Show on Screen**
  ---
  ---Show the window full screen on a screen, coming back where it was once it leaves full screen there.
  ---@param args plays.Window.show_on_screen.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.show_on_screen(args) end

  ---**Show Panels in Window**
  ---
  ---Show the panels named over the video in each block in the window, and those opened in it, and hide the rest.
  ---@param args plays.Window.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

---@alias plays.Window.EventType
---| "created"
---| "closed"
---| "label_changed"
---| "active_changed"
---| "video_only.on"
---| "video_only.off"
---| "full_screen.on"
---| "full_screen.off"
---| "float_on_top.on"
---| "float_on_top.off"
---| "float_on_top_while_playing.on"
---| "float_on_top_while_playing.off"
---| "ui.on"
---| "ui.off"
---| "controls.on"
---| "controls.off"
---| "top_bar.on"
---| "top_bar.off"
---| "track_switcher.on"
---| "track_switcher.off"
---| "notes.on"
---| "notes.off"
---| "layout_changed"
---| plays.EventType

---@class plays.app.inspect.Result
---@field version any
---@field windows plays.window.ls.Item[]
---@field output plays.output.ls.Result

---@class plays.app.formats.Item
---@field name any
---@field kind any
---@field extensions any

---@class plays.app.open.Result
---@field window any
---@field blocks any

---@class plays.window.ls.Item
---@field id any
---@field label any
---@field title any
---@field number any
---@field front any
---@field blocks any

---@class plays.window.inspect.Result.bounds
---@field x any
---@field y any
---@field width any
---@field height any

---@class plays.window.inspect.Result
---@field id any
---@field label any
---@field title any
---@field number any
---@field front any
---@field blocks plays.block.ls.Item[]
---@field arranged any
---@field bounds plays.window.inspect.Result.bounds
---@field screen any
---@field full_screen any
---@field video_only any
---@field on_top any
---@field visible any

---@class plays.window.new.Result
---@field window any

---@class plays.block.ls.Item
---@field id any
---@field label any
---@field title any
---@field file any
---@field url any
---@field playing any
---@field opened any
---@field error any
---@field number any
---@field front any

---@class plays.block.inspect.Result.tracks.subtitles
---@field number any
---@field label any
---@field language any
---@field title any
---@field codec any
---@field format any
---@field default any
---@field forced any
---@field hearing_impaired any
---@field file any

---@class plays.block.inspect.Result.tracks
---@field video any
---@field audio any
---@field subtitles plays.block.inspect.Result.tracks.subtitles[]

---@class plays.block.inspect.Result.picked
---@field video any
---@field audio any
---@field subtitles any

---@class plays.block.inspect.Result.delays
---@field audio any
---@field subtitles any

---@class plays.block.inspect.Result.subtitle_speed
---@field from any
---@field to any

---@class plays.block.inspect.Result.picture
---@field turns any
---@field mirrored any
---@field aspect_ratio any
---@field crop any
---@field fit any
---@field upscaling any
---@field tone_mapping any

---@class plays.block.inspect.Result.chapters
---@field number any
---@field name any
---@field start any
---@field ["end"] any

---@class plays.block.inspect.Result.casting
---@field id any
---@field kind any
---@field name any

---@class plays.block.inspect.Result.output
---@field id any
---@field name any

---@class plays.block.inspect.Result.skip
---@field label any
---@field to? any
---@field countdown? any

---@class plays.block.inspect.Result: plays.block.ls.Item
---@field window any
---@field window_title any
---@field position any
---@field duration any
---@field frame_rate any
---@field ended any
---@field buffering any
---@field volume any
---@field muted any
---@field looping any
---@field tracks plays.block.inspect.Result.tracks
---@field picked plays.block.inspect.Result.picked
---@field forced_subtitles any
---@field delays plays.block.inspect.Result.delays
---@field subtitle_speed? plays.block.inspect.Result.subtitle_speed
---@field picture plays.block.inspect.Result.picture
---@field chapter any
---@field chapters plays.block.inspect.Result.chapters[]
---@field casting? plays.block.inspect.Result.casting
---@field output? plays.block.inspect.Result.output
---@field visible any
---@field skip? plays.block.inspect.Result.skip
---@field stays any

---@class plays.block.move_to_new_window.Result
---@field window any

---@class plays.block.playlist.ls.Result.items
---@field number any
---@field title any
---@field file any
---@field url any

---@class plays.block.playlist.ls.Result
---@field items plays.block.playlist.ls.Result.items[]
---@field playing any
---@field next any

---@class plays.block.subtitles.sync.Result.speed
---@field from any
---@field to any

---@class plays.block.subtitles.sync.Result
---@field speed? plays.block.subtitles.sync.Result.speed
---@field delay any

---@class plays.cast.ls.Result.Chromecast
---@field id any
---@field name any
---@field shows any

---@class plays.cast.ls.Result
---@field Chromecast plays.cast.ls.Result.Chromecast[]
---@field AirPlay plays.cast.ls.Result.Chromecast[]
---@field DLNA plays.cast.ls.Result.Chromecast[]

---@class plays.output.ls.Result.outputs
---@field id any
---@field name any
---@field kind any

---@class plays.output.ls.Result.device
---@field id any
---@field name any

---@class plays.output.ls.Result
---@field outputs plays.output.ls.Result.outputs[]
---@field device? plays.output.ls.Result.device
---@field route any

---@class plays.screen.ls.Item.bounds
---@field x any
---@field y any
---@field width any
---@field height any

---@class plays.screen.ls.Item
---@field id any
---@field name any
---@field bounds plays.screen.ls.Item.bounds

---@class plays.app.settings.ls.Item
---@field key any
---@field title any
---@field pane any
---@field kind any
---@field value any
---@field default any

---@class plays.app.settings.keymap.Item
---@field command any
---@field title any
---@field keys any
---@field shown any

---@class plays.Window.app.open.Args
---@field urls string[] Each a file's or folder's path, a file:// URL, or a stream's URL. From where the script runs, or from `~`.
---@field autoplay? boolean Whether each plays as it opens, or opens paused: as Settings say if not given.
---@field several_files? "together"|"playlist"|"windows" Several, or a folder's, each in a block of its own (together), in one playing them one after another (playlist), or each in a window of its own (windows): as Settings say if not given.
---@field kind? "video"|"audio" Only the video files in folders, or only the sound files: all their media files if not given.

---@class plays.app.open.Args: plays.Window.app.open.Args, plays.OnWindow

---@class plays.app.fit.Args
---@field fit "fit"|"fill" `fit` for the whole picture, `fill` to fill the block, cropping the picture's edges.

---@class plays.Window.rename.Args
---@field label? string What to call it; no two windows are called the same.

---@class plays.window.rename.Args: plays.Window.rename.Args, plays.OnWindow

---@class plays.Window.move.Args
---@field position integer Its number. At least 1.

---@class plays.window.move.Args: plays.Window.move.Args, plays.OnWindow

---@class plays.Window.show_on_screen.Args
---@field screen integer The screen's id. At least 0.

---@class plays.window.show_on_screen.Args: plays.Window.show_on_screen.Args, plays.OnWindow

---@class plays.Window.set_ui.Args
---@field visible ("controls"|"top_bar"|"track_switcher"|"notes")[] The panels to show; those not named hide.

---@class plays.window.set_ui.Args: plays.Window.set_ui.Args, plays.OnWindow

---@class plays.Window.fit.Args
---@field fit "fit"|"fill" `fit` for the whole picture, `fill` to fill the block, cropping the picture's edges.

---@class plays.window.fit.Args: plays.Window.fit.Args, plays.OnWindow

---@class plays.Block.rename.Args
---@field label? string What to call it; no two blocks are called the same, in whichever windows.

---@class plays.block.rename.Args: plays.Block.rename.Args, plays.OnBlock

---@class plays.Block.move.Args
---@field position integer Where, from 1, the first block's place. At least 1.

---@class plays.block.move.Args: plays.Block.move.Args, plays.OnBlock

---@class plays.Block.place.Args
---@field beside string The block: its id or label, in whichever window, or its place, from 1, in the window in front.
---@field side "left"|"right"|"above"|"below" Which side of it.

---@class plays.block.place.Args: plays.Block.place.Args, plays.OnBlock

---@class plays.Block.swap.Args
---@field with string The other block: its id or label, in whichever window, or its place, from 1, in the window in front.

---@class plays.block.swap.Args: plays.Block.swap.Args, plays.OnBlock

---@class plays.Block.move_to_window.Args
---@field window string The window's id, its label, or its number, from 1.

---@class plays.block.move_to_window.Args: plays.Block.move_to_window.Args, plays.OnBlock

---@class plays.Block.set_ui.Args
---@field visible ("controls"|"top_bar"|"track_switcher"|"notes")[] The panels to show; those not named hide.

---@class plays.block.set_ui.Args: plays.Block.set_ui.Args, plays.OnBlock

---@class plays.Block.fit.Args
---@field fit "fit"|"fill" `fit` for the whole picture, `fill` to fill the block, cropping the picture's edges.

---@class plays.block.fit.Args: plays.Block.fit.Args, plays.OnBlock

---@class plays.Block.playback.seek.Args
---@field time number Seconds from the start; past the end is the end. At least 0.

---@class plays.block.playback.seek.Args: plays.Block.playback.seek.Args, plays.OnBlock

---@class plays.Block.playback.go_to_chapter.Args
---@field number integer Which chapter, from 1. At least 1.

---@class plays.block.playback.go_to_chapter.Args: plays.Block.playback.go_to_chapter.Args, plays.OnBlock

---@class plays.Block.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.block.playback.play_file.Args: plays.Block.playback.play_file.Args, plays.OnBlock

---@class plays.Block.playback.set_speed.Args
---@field speed number How fast: 1 at its own speed, 2 twice as fast, 0.5 half. From 0.25 to 4.

---@class plays.block.playback.set_speed.Args: plays.Block.playback.set_speed.Args, plays.OnBlock

---@class plays.Window.playback.seek.Args
---@field time number Seconds from the start; past the end is the end. At least 0.

---@class plays.window.playback.seek.Args: plays.Window.playback.seek.Args, plays.OnWindow

---@class plays.Window.playback.go_to_chapter.Args
---@field number integer Which chapter, from 1. At least 1.

---@class plays.window.playback.go_to_chapter.Args: plays.Window.playback.go_to_chapter.Args, plays.OnWindow

---@class plays.Window.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.window.playback.play_file.Args: plays.Window.playback.play_file.Args, plays.OnWindow

---@class plays.Window.playback.set_speed.Args
---@field speed number How fast: 1 at its own speed, 2 twice as fast, 0.5 half. From 0.25 to 4.

---@class plays.window.playback.set_speed.Args: plays.Window.playback.set_speed.Args, plays.OnWindow

---@class plays.app.playback.seek.Args
---@field time number Seconds from the start; past the end is the end. At least 0.

---@class plays.app.playback.go_to_chapter.Args
---@field number integer Which chapter, from 1. At least 1.

---@class plays.app.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.app.playback.set_speed.Args
---@field speed number How fast: 1 at its own speed, 2 twice as fast, 0.5 half. From 0.25 to 4.

---@class plays.Block.playlist.play.Args
---@field number integer Its place, from 1. At least 1.

---@class plays.block.playlist.play.Args: plays.Block.playlist.play.Args, plays.OnBlock

---@class plays.Block.playlist.move.Args
---@field from integer Its place, from 1. At least 1.
---@field to integer The place it's to be in, from 1, once moved. At least 1.

---@class plays.block.playlist.move.Args: plays.Block.playlist.move.Args, plays.OnBlock

---@class plays.Block.playlist.add.Args
---@field paths? string[] Each a file's or folder's path, a file:// URL, or a stream's URL; none, to pick them in a dialog. From where the script runs, or from `~`.
---@field at? integer The place the first is to be in, from 1: after the rest if not given. At least 1.

---@class plays.block.playlist.add.Args: plays.Block.playlist.add.Args, plays.OnBlock

---@class plays.Block.playlist.remove.Args
---@field number integer Its place, from 1. At least 1.

---@class plays.block.playlist.remove.Args: plays.Block.playlist.remove.Args, plays.OnBlock

---@class plays.Block.playlist.save.Args
---@field path? string Where to save it, a `.m3u8` file's path; none, to pick it in a dialog. From where the script runs, or from `~`.

---@class plays.block.playlist.save.Args: plays.Block.playlist.save.Args, plays.OnBlock

---@class plays.Block.audio.set_volume.Args
---@field volume number How loud, from 0 to 100. From 0 to 100.

---@class plays.block.audio.set_volume.Args: plays.Block.audio.set_volume.Args, plays.OnBlock

---@class plays.Block.audio.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.block.audio.select_track.Args: plays.Block.audio.select_track.Args, plays.OnBlock

---@class plays.Block.audio.add_file.Args
---@field path? string The file's path; none, to pick it in a dialog. From where the script runs, or from `~`.

---@class plays.block.audio.add_file.Args: plays.Block.audio.add_file.Args, plays.OnBlock

---@class plays.Window.audio.set_volume.Args
---@field volume number How loud, from 0 to 100. From 0 to 100.

---@class plays.window.audio.set_volume.Args: plays.Window.audio.set_volume.Args, plays.OnWindow

---@class plays.Window.audio.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.window.audio.select_track.Args: plays.Window.audio.select_track.Args, plays.OnWindow

---@class plays.app.audio.set_volume.Args
---@field volume number How loud, from 0 to 100. From 0 to 100.

---@class plays.app.audio.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.Block.subtitles.select_track.Args
---@field number? integer Which, from 1, as the tracks menu lists them; none for no subtitles. At least 1.

---@class plays.block.subtitles.select_track.Args: plays.Block.subtitles.select_track.Args, plays.OnBlock

---@class plays.Block.subtitles.add_file.Args
---@field path? string The file's path; none, to pick it in a dialog. From where the script runs, or from `~`.

---@class plays.block.subtitles.add_file.Args: plays.Block.subtitles.add_file.Args, plays.OnBlock

---@class plays.Window.subtitles.select_track.Args
---@field number? integer Which, from 1, as the tracks menu lists them; none for no subtitles. At least 1.

---@class plays.window.subtitles.select_track.Args: plays.Window.subtitles.select_track.Args, plays.OnWindow

---@class plays.app.subtitles.select_track.Args
---@field number? integer Which, from 1, as the tracks menu lists them; none for no subtitles. At least 1.

---@class plays.Block.video.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.block.video.select_track.Args: plays.Block.video.select_track.Args, plays.OnBlock

---@class plays.Block.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio; none for the file's own.

---@class plays.block.video.set_aspect_ratio.Args: plays.Block.video.set_aspect_ratio.Args, plays.OnBlock

---@class plays.Block.video.set_crop.Args
---@field crop? "1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape; none for no crop.

---@class plays.block.video.set_crop.Args: plays.Block.video.set_crop.Args, plays.OnBlock

---@class plays.Block.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" `auto` for the video's own curves, Dolby Vision's or HDR10+'s, where it has them, else BT.2390's; or one of Plays' curves.

---@class plays.block.video.set_tone_mapping.Args: plays.Block.video.set_tone_mapping.Args, plays.OnBlock

---@class plays.Block.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` to mix the video's pixels softly, `sharp` for blocks edged over a screen pixel, so they look even at any size, `nearest` for hard-edged blocks.

---@class plays.block.video.set_upscaling.Args: plays.Block.video.set_upscaling.Args, plays.OnBlock

---@class plays.Block.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` to show the blocks' edges as they are, `light` to nudge the samples either side together, `strong` to average three either side where both are flat.

---@class plays.block.video.set_deblocking.Args: plays.Block.video.set_deblocking.Args, plays.OnBlock

---@class plays.Window.video.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.window.video.select_track.Args: plays.Window.video.select_track.Args, plays.OnWindow

---@class plays.Window.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio; none for the file's own.

---@class plays.window.video.set_aspect_ratio.Args: plays.Window.video.set_aspect_ratio.Args, plays.OnWindow

---@class plays.Window.video.set_crop.Args
---@field crop? "1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape; none for no crop.

---@class plays.window.video.set_crop.Args: plays.Window.video.set_crop.Args, plays.OnWindow

---@class plays.Window.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" `auto` for the video's own curves, Dolby Vision's or HDR10+'s, where it has them, else BT.2390's; or one of Plays' curves.

---@class plays.window.video.set_tone_mapping.Args: plays.Window.video.set_tone_mapping.Args, plays.OnWindow

---@class plays.Window.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` to mix the video's pixels softly, `sharp` for blocks edged over a screen pixel, so they look even at any size, `nearest` for hard-edged blocks.

---@class plays.window.video.set_upscaling.Args: plays.Window.video.set_upscaling.Args, plays.OnWindow

---@class plays.Window.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` to show the blocks' edges as they are, `light` to nudge the samples either side together, `strong` to average three either side where both are flat.

---@class plays.window.video.set_deblocking.Args: plays.Window.video.set_deblocking.Args, plays.OnWindow

---@class plays.app.video.select_track.Args
---@field number integer Which, from 1, as the tracks menu lists them. At least 1.

---@class plays.app.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio; none for the file's own.

---@class plays.app.video.set_crop.Args
---@field crop? "1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape; none for no crop.

---@class plays.app.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" `auto` for the video's own curves, Dolby Vision's or HDR10+'s, where it has them, else BT.2390's; or one of Plays' curves.

---@class plays.app.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` to mix the video's pixels softly, `sharp` for blocks edged over a screen pixel, so they look even at any size, `nearest` for hard-edged blocks.

---@class plays.app.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` to show the blocks' edges as they are, `light` to nudge the samples either side together, `strong` to average three either side where both are flat.

---@class plays.Block.cast.to.Args
---@field device string The device's id.
---@field kind? string How it's reached, such as Chromecast, AirPlay or DLNA, for an id two share.

---@class plays.cast.to.Args: plays.Block.cast.to.Args, plays.OnBlock

---@class plays.Block.cast.pair.Args
---@field device string The device's id.
---@field kind? string How it's reached, such as Chromecast, AirPlay or DLNA, for an id two share.

---@class plays.cast.pair.Args: plays.Block.cast.pair.Args, plays.OnBlock

---@class plays.output.set_device.Args
---@field id? string The output's id; none for the system's default, or for a block, the app's output.
---@field name? string What it's called, for an output not connected now, which is waited for.

---@class plays.Block.output.set_block_device.Args
---@field id? string The output's id; none for the system's default, or for a block, the app's output.
---@field name? string What it's called, for an output not connected now, which is waited for.

---@class plays.output.set_block_device.Args: plays.Block.output.set_block_device.Args, plays.OnBlock

---@class plays.app.settings.get.Args
---@field key string The setting's key, its path in the settings file: autoplay, subtitles.size.

---@class plays.app.settings.set.Args
---@field key string The setting's key, its path in the settings file: autoplay, subtitles.size.
---@field value any What to set it to, as the settings file keeps it: true, 0.5, "dark".

---@class plays.app.settings.reset.Args
---@field key string The setting's key, its path in the settings file: autoplay, subtitles.size.

---A command is about to run: told before anything it changes.
---@class plays.Event.app.command_run
---@field command any Its id.
---@field source any Where it was run from: action (a key, a menu item, or a control that sends one), ui (a control that runs it itself), palette, or cli.
---@field args? any The arguments it was given, if any.
---@field target? any The window and the block it was aimed at, by name, if either was.

---A client connected to the socket, as the command line does.
---@class plays.Event.app.client_connected
---@field client_id any A number for it, which its `app.client_left` has too.

---A client went from the socket.
---@class plays.Event.app.client_left
---@field client_id any The number its `app.client_connected` had.

---A panel showed over the video in every window, as Settings have them, where none did.
---@class plays.Event.app.ui.on

---Every panel over the video in every window, as Settings have them, hid.
---@class plays.Event.app.ui.off

---The seek bar and buttons at the bottom of every block, as Settings have them, showed.
---@class plays.Event.app.controls.on

---The seek bar and buttons at the bottom of every block, as Settings have them, hid.
---@class plays.Event.app.controls.off

---The file's name and buttons at the top of every block, as Settings have them, showed.
---@class plays.Event.app.top_bar.on

---The file's name and buttons at the top of every block, as Settings have them, hid.
---@class plays.Event.app.top_bar.off

---Every block, as Settings have it, shows the reel as a shortcut rolls to what it picks.
---@class plays.Event.app.track_switcher.on

---Every block, as Settings have it, picks without the reel.
---@class plays.Event.app.track_switcher.off

---Every block, as Settings have it, shows notes on what a shortcut changed.
---@class plays.Event.app.notes.on

---Every block, as Settings have it, shows no notes on what a shortcut changed.
---@class plays.Event.app.notes.off

---Plays is quitting: told last, after each window still open is told closing.
---@class plays.Event.app.quit

---A player window opened.
---@class plays.Event.window.created
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field label any Its label; none without one.

---A player window closed: told after each of its blocks is told closed.
---@class plays.Event.window.closed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window was labeled, or its label taken away.
---@class plays.Event.window.label_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field label any Its label; none once it's taken away.

---Another player window came to the front, or none is in front: its `window_id` and `window_title` are none then.
---@class plays.Event.window.active_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window began to show its video only, no panel over it nor its own buttons.
---@class plays.Event.window.video_only.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window showed its panels and its own buttons as they're set to again, after its video only.
---@class plays.Event.window.video_only.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window went full screen.
---@class plays.Event.window.full_screen.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window came back from full screen.
---@class plays.Event.window.full_screen.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---Player windows began to float above other apps' windows.
---@class plays.Event.window.float_on_top.on

---Player windows stopped floating above other apps' windows.
---@class plays.Event.window.float_on_top.off

---Player windows began to float above other apps' windows while a file in them plays.
---@class plays.Event.window.float_on_top_while_playing.on

---Player windows stopped floating above other apps' windows while a file in them plays.
---@class plays.Event.window.float_on_top_while_playing.off

---A panel showed over the video in a window's blocks, and those opened in it, where none did.
---@class plays.Event.window.ui.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---Every panel over the video in a window's blocks, and those opened in it, hid.
---@class plays.Event.window.ui.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The seek bar and buttons at the bottom of a window's blocks, and those opened in it, showed.
---@class plays.Event.window.controls.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The seek bar and buttons at the bottom of a window's blocks, and those opened in it, hid.
---@class plays.Event.window.controls.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The file's name and buttons at the top of a window's blocks, and those opened in it, showed.
---@class plays.Event.window.top_bar.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The file's name and buttons at the top of a window's blocks, and those opened in it, hid.
---@class plays.Event.window.top_bar.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and those opened in it, show the reel as a shortcut rolls to what it picks.
---@class plays.Event.window.track_switcher.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and those opened in it, pick without the reel.
---@class plays.Event.window.track_switcher.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and those opened in it, show notes on what a shortcut changed.
---@class plays.Event.window.notes.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and those opened in it, show no notes on what a shortcut changed.
---@class plays.Event.window.notes.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---Blocks came into a window, went, changed places or were put beside each other, or one filled it or stopped filling it.
---@class plays.Event.window.layout_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field blocks any The ids of its blocks, in the order its grid shows them.
---@field arranged any How they were put beside each other, as window.inspect says; none while they're in rows.
---@field maximized any The id of the block filling it; none if none does.

---A block came into a window, for a file to play in.
---@class plays.Event.block.created
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field label any Its label; none without one.

---A block moved to another window: those listening to the window it left hear it too.
---@class plays.Event.block.moved
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field from_window_id any The id of the window it left.
---@field from_window_title any That window's title.

---A block closed, and the file in it.
---@class plays.Event.block.closed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block was labeled, or its label taken away.
---@class plays.Event.block.label_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field label any Its label; none once it's taken away.

---Keys go to another block in a window, or to none.
---@class plays.Event.block.active_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id any The block's id; none if keys go to none.
---@field block_title any Its title, as its header shows it; none without a block.

---A block began playing in a small window floating above every app's.
---@class plays.Event.block.picture_in_picture.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays in its block again, not in the small window.
---@class plays.Event.block.picture_in_picture.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---What a block's file is and how it plays showed over its picture.
---@class plays.Event.block.console.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---What a block's file is and how it plays hid.
---@class plays.Event.block.console.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's console window opened.
---@class plays.Event.block.console.window.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's console window closed, while the block stays.
---@class plays.Event.block.console.window.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A panel showed over a block's video, where none did.
---@class plays.Event.block.ui.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---Every panel over a block's video hid.
---@class plays.Event.block.ui.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The seek bar and buttons at the bottom of a block showed.
---@class plays.Event.block.controls.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The seek bar and buttons at the bottom of a block hid.
---@class plays.Event.block.controls.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The file's name and buttons at the top of a block showed.
---@class plays.Event.block.top_bar.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The file's name and buttons at the top of a block hid.
---@class plays.Event.block.top_bar.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block shows the reel as a shortcut rolls to what it picks.
---@class plays.Event.block.track_switcher.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block picks without the reel.
---@class plays.Event.block.track_switcher.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block shows notes on what a shortcut changed.
---@class plays.Event.block.notes.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block shows no notes on what a shortcut changed; notes on what's wrong still show.
---@class plays.Event.block.notes.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's file is set to play again from the start at its end.
---@class plays.Event.block.playback.loop.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's file is set to stop at its end.
---@class plays.Event.block.playback.loop.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A file opened in a block, paused at its start.
---@class plays.Event.block.playback.opened
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field title any What its header shows without a label: the file's name, or the stream's.
---@field file any Its path; none for a stream.
---@field url any The stream's URL; none for a file.
---@field duration any How long it plays, in seconds; none for a live stream.

---A file couldn't be opened.
---@class plays.Event.block.playback.open_failed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field error any Why.

---A file stopped playing on an error.
---@class plays.Event.block.playback.failed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field error any Why.

---A file began playing: told once it moves, not as it's set to play while what it plays from isn't there yet, as just after it opens or a seek.
---@class plays.Event.block.playback.playing
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1; none while its duration isn't known, as a live stream's.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame showing then, from 0; none for sound alone.

---A file paused.
---@class plays.Event.block.playback.paused
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1; none while its duration isn't known, as a live stream's.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame showing then, from 0; none for sound alone.

---A file was sought to another time, here or on the device it's cast to: where it went.
---@class plays.Event.block.playback.seeked
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1; none while its duration isn't known, as a live stream's.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame showing then, from 0; none for sound alone.

---A file played to its end, and stopped there.
---@class plays.Event.block.playback.ended
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1; none while its duration isn't known, as a live stream's.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame showing then, from 0; none for sound alone.

---Where a file is as it plays: told only to those who ask for positions, at most once a second, and only once it has moved.
---@class plays.Event.block.playback.position
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1; none while its duration isn't known, as a live stream's.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame showing then, from 0; none for sound alone.
---@field duration any How long it plays, in seconds; none for a live stream.

---A block's file plays faster or slower.
---@class plays.Event.block.playback.speed_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field speed any How fast it plays: 1 at its own speed, as `block.playback.set_speed` takes it.

---A file is in another chapter.
---@class plays.Event.block.playback.chapter_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field chapter any The chapter, from 1; none before the first.

---Another of a file's tracks plays, or none of its kind.
---@class plays.Event.block.playback.track_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field kind any The track's: video, audio or subtitles.
---@field track any The one playing, from 1 among its kind's, as the tracks menu lists them; none for none.

---A block's playlist changed: a file in it played, or one moved, added or taken out.
---@class plays.Event.block.playlist.changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field items any Its files, as block.playlist.ls lists them.
---@field playing any The place of the one it plays, from 1, or null.
---@field next any The place of the one it plays next, or null.

---A block's playlist window opened.
---@class plays.Event.block.playlist.window.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's playlist window closed, while the block stays.
---@class plays.Event.block.playlist.window.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's volume changed.
---@class plays.Event.block.audio.volume_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field volume any Its volume, in percent, as `block.audio.set_volume` takes it.

---A block was muted.
---@class plays.Event.block.audio.mute.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block was unmuted.
---@class plays.Event.block.audio.mute.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles show: a subtitle track was picked where none was.
---@class plays.Event.block.subtitles.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles hid: no subtitle track is picked now.
---@class plays.Event.block.subtitles.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's bitmap subtitles show their forced events alone.
---@class plays.Event.block.subtitles.forced.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles show all their events, where they showed their forced ones alone.
---@class plays.Event.block.subtitles.forced.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block is set to show its video a frame each field.
---@class plays.Event.block.video.deinterlace.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block is set to show each frame of its video as it is.
---@class plays.Event.block.video.deinterlace.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---TVs or speakers to cast to were found on the network, or went.
---@class plays.Event.cast.devices_changed
---@field devices any Those found now, as `cast.ls` lists them.

---A block began playing on a TV or speaker.
---@class plays.Event.cast.started
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field device any The device: its id, kind and name.

---A block stopped playing on a TV or speaker.
---@class plays.Event.cast.ended
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field device any The device it played on: its id, kind and name.

---Outputs were connected or disconnected.
---@class plays.Event.output.devices_changed
---@field outputs any Those connected now, as `output.ls` lists them.

---The app's sound goes elsewhere.
---@class plays.Event.output.route_changed
---@field route any Where it goes now, as `output.ls` says.

---Settings changed.
---@class plays.Event.app.settings.changed
---@field keys any The keys of those that changed, as `app.settings.get` takes them.

---The keys that run commands changed.
---@class plays.Event.app.settings.keymap_changed
---@field commands any The ids of the commands whose keys changed.

