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
---@overload fun(event: "app.equalizer.presets_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.app.equalizer.presets_changed?, string?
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
---@overload fun(event: "block.float.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.float.on?, string?
---@overload fun(event: "block.float.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.float.off?, string?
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
---@overload fun(event: "block.playback.ab_loop.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop.on?, string?
---@overload fun(event: "block.playback.ab_loop.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop.off?, string?
---@overload fun(event: "block.playback.ab_loop_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop_changed?, string?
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
---@overload fun(event: "block.audio.night_mode.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.night_mode.on?, string?
---@overload fun(event: "block.audio.night_mode.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.night_mode.off?, string?
---@overload fun(event: "block.audio.dialogue_boost.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.dialogue_boost.on?, string?
---@overload fun(event: "block.audio.dialogue_boost.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.dialogue_boost.off?, string?
---@overload fun(event: "block.audio.same_loudness.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.same_loudness.on?, string?
---@overload fun(event: "block.audio.equalizer.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.on?, string?
---@overload fun(event: "block.audio.equalizer.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.off?, string?
---@overload fun(event: "block.audio.equalizer_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer_changed?, string?
---@overload fun(event: "block.audio.equalizer.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.window.on?, string?
---@overload fun(event: "block.audio.equalizer.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.window.off?, string?
---@overload fun(event: "block.audio.same_loudness.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.same_loudness.off?, string?
---@overload fun(event: "block.audio.skip_silence.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.skip_silence.on?, string?
---@overload fun(event: "block.audio.skip_silence.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.skip_silence.off?, string?
---@overload fun(event: "block.subtitles.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.on?, string?
---@overload fun(event: "block.subtitles.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.off?, string?
---@overload fun(event: "block.subtitles.forced.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.on?, string?
---@overload fun(event: "block.subtitles.forced.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.off?, string?
---@overload fun(event: "block.video.deinterlace.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.on?, string?
---@overload fun(event: "block.video.deinterlace.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.off?, string?
---@overload fun(event: "cast.devices_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.devices_changed?, string?
---@overload fun(event: "cast.started", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.started?, string?
---@overload fun(event: "cast.ended", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.ended?, string?
---@overload fun(event: "cast.receiving.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.receiving.on?, string?
---@overload fun(event: "cast.receiving.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.cast.receiving.off?, string?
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
---@overload fun(event: "app.equalizer.presets_changed", handler: fun(ctx: plays.Context, event: plays.Event.app.equalizer.presets_changed))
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
---@overload fun(event: "block.float.on", handler: fun(ctx: plays.Context, event: plays.Event.block.float.on))
---@overload fun(event: "block.float.off", handler: fun(ctx: plays.Context, event: plays.Event.block.float.off))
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
---@overload fun(event: "block.playback.ab_loop.on", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.ab_loop.on))
---@overload fun(event: "block.playback.ab_loop.off", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.ab_loop.off))
---@overload fun(event: "block.playback.ab_loop_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.playback.ab_loop_changed))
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
---@overload fun(event: "block.audio.night_mode.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.night_mode.on))
---@overload fun(event: "block.audio.night_mode.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.night_mode.off))
---@overload fun(event: "block.audio.dialogue_boost.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.dialogue_boost.on))
---@overload fun(event: "block.audio.dialogue_boost.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.dialogue_boost.off))
---@overload fun(event: "block.audio.same_loudness.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.same_loudness.on))
---@overload fun(event: "block.audio.equalizer.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.equalizer.on))
---@overload fun(event: "block.audio.equalizer.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.equalizer.off))
---@overload fun(event: "block.audio.equalizer_changed", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.equalizer_changed))
---@overload fun(event: "block.audio.equalizer.window.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.equalizer.window.on))
---@overload fun(event: "block.audio.equalizer.window.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.equalizer.window.off))
---@overload fun(event: "block.audio.same_loudness.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.same_loudness.off))
---@overload fun(event: "block.audio.skip_silence.on", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.skip_silence.on))
---@overload fun(event: "block.audio.skip_silence.off", handler: fun(ctx: plays.Context, event: plays.Event.block.audio.skip_silence.off))
---@overload fun(event: "block.subtitles.on", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.on))
---@overload fun(event: "block.subtitles.off", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.off))
---@overload fun(event: "block.subtitles.forced.on", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.forced.on))
---@overload fun(event: "block.subtitles.forced.off", handler: fun(ctx: plays.Context, event: plays.Event.block.subtitles.forced.off))
---@overload fun(event: "block.video.deinterlace.on", handler: fun(ctx: plays.Context, event: plays.Event.block.video.deinterlace.on))
---@overload fun(event: "block.video.deinterlace.off", handler: fun(ctx: plays.Context, event: plays.Event.block.video.deinterlace.off))
---@overload fun(event: "cast.devices_changed", handler: fun(ctx: plays.Context, event: plays.Event.cast.devices_changed))
---@overload fun(event: "cast.started", handler: fun(ctx: plays.Context, event: plays.Event.cast.started))
---@overload fun(event: "cast.ended", handler: fun(ctx: plays.Context, event: plays.Event.cast.ended))
---@overload fun(event: "cast.receiving.on", handler: fun(ctx: plays.Context, event: plays.Event.cast.receiving.on))
---@overload fun(event: "cast.receiving.off", handler: fun(ctx: plays.Context, event: plays.Event.cast.receiving.off))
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
---| "app.clear_saved_file_settings" # Clear Saved File Settings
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
---| "app.equalizer.save_preset" # Save Equalizer Preset of Settings
---| "app.equalizer.load_preset" # Add Equalizer Preset File
---| "app.equalizer.delete_preset" # Delete Equalizer Preset
---| "app.equalizer.add_default_presets" # Add Default Equalizer Presets
---| "app.equalizer.reveal_presets" # Show Equalizer Preset Files
---| "app.equalizer.ls" # List Equalizer Presets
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
---| "block.focus.number" # Focus Block by Number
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
---| "block.float.toggle" # Float Block
---| "block.float.on" # Start Floating Block
---| "block.float.off" # Stop Floating Block
---| "block.float.set_size" # Set Floating Block Size
---| "block.float.set_position" # Set Floating Block Position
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
---| "block.playback.seek_to_percent" # Seek to Percent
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
---| "block.playback.ab_loop.toggle" # A-B Loop
---| "block.playback.ab_loop.on" # Start A-B Loop
---| "block.playback.ab_loop.off" # Stop A-B Loop
---| "block.playback.ab_loop.set_a" # Set A-B Loop Start
---| "block.playback.ab_loop.set_b" # Set A-B Loop End
---| "block.playback.ab_loop.clear" # Clear A-B Loop
---| "block.playback.save_clip" # Save Clip…
---| "block.playback.stop_clip" # Stop Saving Clip
---| "block.playback.faster" # Faster
---| "block.playback.slower" # Slower
---| "block.playback.normal_speed" # Normal Speed
---| "block.playback.set_speed" # Speed
---| "block.playback.sync_all" # Sync All to This Block
---| "window.playback.play_pause" # Play/Pause in Window
---| "window.playback.play" # Play in Window
---| "window.playback.pause" # Pause in Window
---| "window.playback.seek" # Seek To in Window
---| "window.playback.seek_to_percent" # Seek to Percent in Window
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
---| "window.playback.ab_loop.toggle" # A-B Loop in Window
---| "window.playback.ab_loop.on" # Start A-B Loop in Window
---| "window.playback.ab_loop.off" # Stop A-B Loop in Window
---| "window.playback.ab_loop.set_a" # Set A-B Loop Start in Window
---| "window.playback.ab_loop.set_b" # Set A-B Loop End in Window
---| "window.playback.ab_loop.clear" # Clear A-B Loop in Window
---| "window.playback.faster" # Faster in Window
---| "window.playback.slower" # Slower in Window
---| "window.playback.normal_speed" # Normal Speed in Window
---| "window.playback.set_speed" # Speed in Window
---| "app.playback.play_pause" # Play/Pause in Every Window
---| "app.playback.play" # Play in Every Window
---| "app.playback.pause" # Pause in Every Window
---| "app.playback.seek" # Seek To in Every Window
---| "app.playback.seek_to_percent" # Seek to Percent in Every Window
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
---| "app.playback.ab_loop.toggle" # A-B Loop in Every Window
---| "app.playback.ab_loop.on" # Start A-B Loop in Every Window
---| "app.playback.ab_loop.off" # Stop A-B Loop in Every Window
---| "app.playback.ab_loop.set_a" # Set A-B Loop Start in Every Window
---| "app.playback.ab_loop.set_b" # Set A-B Loop End in Every Window
---| "app.playback.ab_loop.clear" # Clear A-B Loop in Every Window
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
---| "block.playlist.add_urls" # Add URLs to Playlist…
---| "block.playlist.remove" # Take Out of Playlist
---| "block.playlist.reveal" # Show Playlist Files
---| "block.playlist.copy" # Copy Playlist Paths and URLs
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
---| "block.audio.night_mode.toggle" # Night Mode
---| "block.audio.night_mode.on" # Start Night Mode
---| "block.audio.night_mode.off" # Stop Night Mode
---| "block.audio.dialogue_boost.toggle" # Dialogue Boost
---| "block.audio.dialogue_boost.on" # Start Dialogue Boost
---| "block.audio.dialogue_boost.off" # Stop Dialogue Boost
---| "block.audio.same_loudness.toggle" # Same Loudness
---| "block.audio.same_loudness.on" # Start Same Loudness
---| "block.audio.same_loudness.off" # Stop Same Loudness
---| "block.audio.skip_silence.toggle" # Skip Silence
---| "block.audio.skip_silence.on" # Start Skipping Silence
---| "block.audio.skip_silence.off" # Stop Skipping Silence
---| "block.audio.equalizer.toggle" # Equalizer
---| "block.audio.equalizer.on" # Start Equalizer
---| "block.audio.equalizer.off" # Stop Equalizer
---| "block.audio.equalizer.use_settings" # Equalizer as in Settings
---| "block.audio.equalizer.set_preset" # Equalizer Preset
---| "block.audio.equalizer.set_band" # Equalizer Band
---| "block.audio.equalizer.save_preset" # Save Equalizer Preset
---| "block.audio.equalizer.load_preset" # Load Equalizer Preset…
---| "block.audio.equalizer.window.toggle" # Show/Hide Equalizer Window
---| "block.audio.equalizer.window.on" # Show Equalizer Window
---| "block.audio.equalizer.window.off" # Close Equalizer Window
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
---| "window.audio.night_mode.toggle" # Night Mode in Window
---| "window.audio.night_mode.on" # Start Night Mode in Window
---| "window.audio.night_mode.off" # Stop Night Mode in Window
---| "window.audio.dialogue_boost.toggle" # Dialogue Boost in Window
---| "window.audio.dialogue_boost.on" # Start Dialogue Boost in Window
---| "window.audio.dialogue_boost.off" # Stop Dialogue Boost in Window
---| "window.audio.same_loudness.toggle" # Same Loudness in Window
---| "window.audio.same_loudness.on" # Start Same Loudness in Window
---| "window.audio.same_loudness.off" # Stop Same Loudness in Window
---| "window.audio.skip_silence.toggle" # Skip Silence in Window
---| "window.audio.skip_silence.on" # Start Skipping Silence in Window
---| "window.audio.skip_silence.off" # Stop Skipping Silence in Window
---| "window.audio.equalizer.toggle" # Equalizer in Window
---| "window.audio.equalizer.on" # Start Equalizer in Window
---| "window.audio.equalizer.off" # Stop Equalizer in Window
---| "window.audio.equalizer.use_settings" # Equalizer as in Settings in Window
---| "window.audio.equalizer.set_preset" # Equalizer Preset in Window
---| "window.audio.equalizer.set_band" # Equalizer Band in Window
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
---| "app.audio.night_mode.toggle" # Night Mode in Every Window
---| "app.audio.night_mode.on" # Start Night Mode in Every Window
---| "app.audio.night_mode.off" # Stop Night Mode in Every Window
---| "app.audio.dialogue_boost.toggle" # Dialogue Boost in Every Window
---| "app.audio.dialogue_boost.on" # Start Dialogue Boost in Every Window
---| "app.audio.dialogue_boost.off" # Stop Dialogue Boost in Every Window
---| "app.audio.same_loudness.toggle" # Same Loudness in Every Window
---| "app.audio.same_loudness.on" # Start Same Loudness in Every Window
---| "app.audio.same_loudness.off" # Stop Same Loudness in Every Window
---| "app.audio.skip_silence.toggle" # Skip Silence in Every Window
---| "app.audio.skip_silence.on" # Start Skipping Silence in Every Window
---| "app.audio.skip_silence.off" # Stop Skipping Silence in Every Window
---| "app.audio.equalizer.toggle" # Equalizer in Every Window
---| "app.audio.equalizer.on" # Start Equalizer in Every Window
---| "app.audio.equalizer.off" # Stop Equalizer in Every Window
---| "app.audio.equalizer.use_settings" # Equalizer as in Settings in Every Window
---| "app.audio.equalizer.set_preset" # Equalizer Preset in Every Window
---| "app.audio.equalizer.set_band" # Equalizer Band in Every Window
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
---| "block.video.next_projection" # Next Projection
---| "block.video.previous_projection" # Previous Projection
---| "block.video.set_projection" # Projection
---| "block.video.next_color_format" # Next Color Format
---| "block.video.previous_color_format" # Previous Color Format
---| "block.video.set_color_format" # Color Format
---| "block.video.reset_picture" # Reset Picture
---| "block.video.zoom_in" # Zoom In
---| "block.video.zoom_out" # Zoom Out
---| "block.video.set_zoom" # Zoom
---| "block.video.reset_zoom" # Reset Zoom
---| "block.video.look_left" # Look Left
---| "block.video.look_right" # Look Right
---| "block.video.look_up" # Look Up
---| "block.video.look_down" # Look Down
---| "block.video.look_to_front" # Look to the Front
---| "block.video.take_screenshot" # Take Screenshot
---| "block.video.copy_screenshot" # Copy Screenshot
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
---| "block.video.next_debanding" # Next Debanding
---| "block.video.previous_debanding" # Previous Debanding
---| "block.video.set_debanding" # Debanding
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
---| "window.video.next_projection" # Next Projection in Window
---| "window.video.previous_projection" # Previous Projection in Window
---| "window.video.set_projection" # Projection in Window
---| "window.video.next_color_format" # Next Color Format in Window
---| "window.video.previous_color_format" # Previous Color Format in Window
---| "window.video.set_color_format" # Color Format in Window
---| "window.video.reset_picture" # Reset Picture in Window
---| "window.video.zoom_in" # Zoom In in Window
---| "window.video.zoom_out" # Zoom Out in Window
---| "window.video.set_zoom" # Zoom in Window
---| "window.video.reset_zoom" # Reset Zoom in Window
---| "window.video.look_left" # Look Left in Window
---| "window.video.look_right" # Look Right in Window
---| "window.video.look_up" # Look Up in Window
---| "window.video.look_down" # Look Down in Window
---| "window.video.look_to_front" # Look to the Front in Window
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
---| "window.video.next_debanding" # Next Debanding in Window
---| "window.video.previous_debanding" # Previous Debanding in Window
---| "window.video.set_debanding" # Debanding in Window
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
---| "app.video.next_projection" # Next Projection in Every Window
---| "app.video.previous_projection" # Previous Projection in Every Window
---| "app.video.set_projection" # Projection in Every Window
---| "app.video.next_color_format" # Next Color Format in Every Window
---| "app.video.previous_color_format" # Previous Color Format in Every Window
---| "app.video.set_color_format" # Color Format in Every Window
---| "app.video.reset_picture" # Reset Picture in Every Window
---| "app.video.zoom_in" # Zoom In in Every Window
---| "app.video.zoom_out" # Zoom Out in Every Window
---| "app.video.set_zoom" # Zoom in Every Window
---| "app.video.reset_zoom" # Reset Zoom in Every Window
---| "app.video.look_left" # Look Left in Every Window
---| "app.video.look_right" # Look Right in Every Window
---| "app.video.look_up" # Look Up in Every Window
---| "app.video.look_down" # Look Down in Every Window
---| "app.video.look_to_front" # Look to the Front in Every Window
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
---| "app.video.next_debanding" # Next Debanding in Every Window
---| "app.video.previous_debanding" # Previous Debanding in Every Window
---| "app.video.set_debanding" # Debanding in Every Window
---| "cast.ls" # List Devices
---| "cast.to" # Play On
---| "cast.stop" # Play Here
---| "cast.pair" # Pair and Play On
---| "cast.trust" # Trust and Play On
---| "cast.receiving.toggle" # Let Other Plays Cast Here/Stop
---| "cast.receiving.on" # Let Other Plays Cast Here
---| "cast.receiving.off" # Stop Letting Other Plays Cast Here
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
---| "app.command_run" # A command is about to run. Plays sends this event before the command changes anything.
---| "app.client_connected" # A client, such as the command line, connected to the socket.
---| "app.client_left" # A client disconnected from the socket.
---| "app.ui.on" # A panel over the video showed in every window, as Settings set it. Before, no panel showed.
---| "app.ui.off" # Every panel over the video in every window hid, as Settings set them.
---| "app.controls.on" # The seek bar and buttons at the bottom of every block showed, as Settings set them.
---| "app.controls.off" # The seek bar and buttons at the bottom of every block hid, as Settings set them.
---| "app.top_bar.on" # The file's name and buttons at the top of every block showed, as Settings set them.
---| "app.top_bar.off" # The file's name and buttons at the top of every block hid, as Settings set them.
---| "app.track_switcher.on" # Every block now shows the reel that rolls to what a shortcut picks, as Settings set it.
---| "app.track_switcher.off" # Shortcuts in every block now pick without the reel, as Settings set it.
---| "app.notes.on" # Every block now shows notes on what a shortcut changed, as Settings set it.
---| "app.notes.off" # Every block now shows no notes on what a shortcut changed, as Settings set it.
---| "app.quit" # Plays is quitting. This event comes last, after the closing event of each window that is still open.
---| "app.equalizer.presets_changed" # The presets of the equalizer changed.
---| "window.created" # A player window opened.
---| "window.closed" # A player window closed. Plays tells this after it tells that each of its blocks closed.
---| "window.label_changed" # A window got a label, or lost its label.
---| "window.active_changed" # Another player window came to the front, or no window is in front. If no window is in front, its `window_id` and `window_title` are none.
---| "window.video_only.on" # A window began to show only its video, with no panel over it and without its own buttons.
---| "window.video_only.off" # A window showed its panels and its own buttons again, as they are set to show, after it showed only its video.
---| "window.full_screen.on" # A window went full screen.
---| "window.full_screen.off" # A window came back from full screen.
---| "window.float_on_top.on" # Player windows began to float above other apps' windows.
---| "window.float_on_top.off" # Player windows stopped floating above other apps' windows.
---| "window.float_on_top_while_playing.on" # Player windows began to float above other apps' windows while a file in them plays.
---| "window.float_on_top_while_playing.off" # Player windows stopped floating above other apps' windows while a file in them plays.
---| "window.ui.on" # A panel showed over the video in a window's blocks and blocks opened in it, which showed no panel before.
---| "window.ui.off" # Every panel over the video in a window's blocks, and in blocks opened in it, hid.
---| "window.controls.on" # The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, showed.
---| "window.controls.off" # The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, hid.
---| "window.top_bar.on" # The file's name and buttons at the top of a window's blocks, and of blocks opened in it, showed.
---| "window.top_bar.off" # The file's name and buttons at the top of a window's blocks, and of blocks opened in it, hid.
---| "window.track_switcher.on" # A window's blocks, and blocks opened in it, show the reel, which rolls to what a shortcut picks.
---| "window.track_switcher.off" # A window's blocks, and blocks opened in it, pick without the reel.
---| "window.notes.on" # A window's blocks, and blocks opened in it, show notes on what a shortcut changed.
---| "window.notes.off" # A window's blocks, and blocks opened in it, show no notes on what a shortcut changed.
---| "window.layout_changed" # Blocks came into a window, left it, changed places or moved beside each other. Or a block that floats over the others moved or changed size. Or one block filled the window or stopped filling it.
---| "block.created" # A block came into a window, for a file to play in.
---| "block.moved" # A block moved to another window. Those who listen to the window that it left also hear this event.
---| "block.closed" # A block closed, and the file in it closed too.
---| "block.label_changed" # A block got a label, or lost its label.
---| "block.active_changed" # Keys now go to another block in a window, or to no block.
---| "block.float.on" # A block began to float over the other blocks in its window.
---| "block.float.off" # A block floats no longer. It is among the other blocks in its window, or in another window.
---| "block.picture_in_picture.on" # A block began to play in a small window that floats above the windows of every app.
---| "block.picture_in_picture.off" # A block plays in its block again, not in the small window.
---| "block.console.on" # A block's console showed over its picture. The console tells what its file is and how it plays.
---| "block.console.off" # A block's console hid. The console tells what its file is and how it plays.
---| "block.console.window.on" # A block's console window opened.
---| "block.console.window.off" # A block's console window closed, but the block did not close.
---| "block.ui.on" # A panel showed over a block's video, which showed no panel before.
---| "block.ui.off" # Every panel over a block's video hid.
---| "block.controls.on" # The seek bar and buttons at the bottom of a block showed.
---| "block.controls.off" # The seek bar and buttons at the bottom of a block hid.
---| "block.top_bar.on" # The file's name and buttons at the top of a block showed.
---| "block.top_bar.off" # The file's name and buttons at the top of a block hid.
---| "block.track_switcher.on" # A block shows the reel, which rolls to what a shortcut picks.
---| "block.track_switcher.off" # A block picks without the reel.
---| "block.notes.on" # A block shows notes on what a shortcut changed.
---| "block.notes.off" # A block shows no notes on what a shortcut changed. Notes on what is wrong still show.
---| "block.playback.loop.on" # A block's file now plays again from the start at its end.
---| "block.playback.loop.off" # A block's file now stops at its end.
---| "block.playback.ab_loop.on" # The part between A and B of a block's file now repeats.
---| "block.playback.ab_loop.off" # A block's file now plays on past B.
---| "block.playback.ab_loop_changed" # A point of the A-B loop of a block changed. The part from A to B repeats while the loop is on.
---| "block.playback.opened" # A file opened in a block, and it is paused at its start.
---| "block.playback.open_failed" # A file failed to open.
---| "block.playback.failed" # A file stopped playing because of an error.
---| "block.playback.playing" # A file began to play. This event comes once the file moves. It does not come while the file is set to play but waits for data, such as just after it opens or after a seek.
---| "block.playback.paused" # A file paused.
---| "block.playback.seeked" # A seek moved a file to another time, here or on the device that it is cast to. The payload tells where it went.
---| "block.playback.ended" # A file played to its end, and stopped there.
---| "block.playback.position" # Where a file is as it plays. Only listeners who ask for positions get this event, at most once a second, and only after the file moves.
---| "block.playback.speed_changed" # A block's file plays faster or slower.
---| "block.playback.chapter_changed" # A file is now in another chapter.
---| "block.playback.track_changed" # Another track of a file plays, or no track of its kind plays.
---| "block.playlist.changed" # A block's playlist changed. A file in it played, or a file was moved, added or taken out.
---| "block.playlist.window.on" # A block's playlist window opened.
---| "block.playlist.window.off" # A block's playlist window closed, and the block stays open.
---| "block.audio.volume_changed" # A block's volume changed.
---| "block.audio.mute.on" # A block was muted.
---| "block.audio.mute.off" # A block was unmuted.
---| "block.audio.night_mode.on" # A block makes loud parts quieter and quiet parts louder.
---| "block.audio.night_mode.off" # A block plays loud and quiet parts as they are again.
---| "block.audio.dialogue_boost.on" # A block makes the center channel louder.
---| "block.audio.dialogue_boost.off" # A block plays the center channel as it is again.
---| "block.audio.same_loudness.on" # A block plays every file at the same loudness.
---| "block.audio.equalizer.on" # The equalizer of a block was turned on.
---| "block.audio.equalizer.off" # The equalizer of a block was turned off.
---| "block.audio.equalizer_changed" # The bands of a block's equalizer changed.
---| "block.audio.equalizer.window.on" # A block's equalizer window opened.
---| "block.audio.equalizer.window.off" # A block's equalizer window closed, but the block did not close.
---| "block.audio.same_loudness.off" # A block plays every file as loud as it is again.
---| "block.audio.skip_silence.on" # A block plays the pauses in its sound faster.
---| "block.audio.skip_silence.off" # A block plays the pauses in its sound as long as they are again.
---| "block.subtitles.on" # A block's subtitles show. Before, no subtitle track was picked, and now one is.
---| "block.subtitles.off" # A block's subtitles hid. No subtitle track is picked now.
---| "block.subtitles.forced.on" # A block's bitmap subtitles show only their forced events.
---| "block.subtitles.forced.off" # A block's subtitles show all their events. Before, they showed only their forced events.
---| "block.video.deinterlace.on" # A block starts to show its video as one frame for each field.
---| "block.video.deinterlace.off" # A block starts to show each frame of its video as it is.
---| "cast.devices_changed" # TVs or speakers to cast to appeared on the network, or left it.
---| "cast.started" # A block started to play on a TV or speaker.
---| "cast.ended" # A block stopped playing on a TV or speaker.
---| "cast.receiving.on" # Other Plays on the network began to be let cast here.
---| "cast.receiving.off" # Other Plays on the network stopped being let cast here.
---| "output.devices_changed" # Outputs were connected or disconnected.
---| "output.route_changed" # The sound of the app now goes somewhere else.
---| "app.settings.changed" # Settings changed.
---| "app.settings.keymap_changed" # The keys that run commands changed.
---| string # A cue: `block.<block>.position@120.5s`, `…@345f`, `…@end`, `…@-5s`, `…@-120f`, `…@+10s` or `…@+300f`.

do
  ---@class plays.app
  ---@field audio plays.app.audio
  ---@field controls plays.app.controls
  ---@field equalizer plays.app.equalizer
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
  ---Get the version of Plays, its player windows, and where the sound goes.
  ---@return plays.app.inspect.Result? result {version, windows: [as window.ls], output: as output.ls}.
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**List Formats**
  ---
  ---List the video and audio formats that Plays can open.
  ---@return plays.app.formats.Item[]? result [{name, kind, extensions}]: for each format, its name, its kind (video or audio), and the extensions of its files in lowercase.
  ---@return string? why Why not, if it failed.
  function node.formats() end

  ---**Open Paths or URLs**
  ---
  ---Play files, the media files in folders, the files that playlist files list, and streams, in the named window or the window in front. If no window is open, open a new one. If Settings say to open in a new window, open a new one unless that window is empty. As Settings say, each plays in its own block, all play one after another in one block, or each plays in its own window. The files of a playlist file play one after another in one block. The first one to open in a window is in front there, and keys go to it.
  ---@param args plays.app.open.Args
  ---@return plays.app.open.Result? result {window, blocks}: the id of the window that they open in, and the ids of the blocks made there, in order. If Plays found nothing to open, the list of blocks is empty. Plays sends this answer after it makes the blocks.
  ---@return string? why Why not, if it failed.
  function node.open(args) end

  ---**Clear Recent Files**
  ---
  ---Forget the recently played files and streams that File → Open Recent and Go to… list.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear_recent_files() end

  ---**Clear Saved File Settings**
  ---
  ---Forget what Plays saved for each file: where you left it, its tracks, its delays, its picture adjustments, and the files that you added to it. The files themselves do not change. A file that is open keeps what it has, and Plays saves it again.
  ---@return any? result The number of files that Plays forgot.
  ---@return string? why Why not, if it failed.
  function node.clear_saved_file_settings() end

  ---**About Plays**
  ---
  ---Show the version of Plays and what it is made with.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.about() end

  ---**Make Plays the Default Player…**
  ---
  ---Open Settings at Default Player to pick the formats that Plays opens for files that you open, for example from Finder or a file manager.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.default_player() end

  ---**Check for Updates…**
  ---
  ---Open Settings at About and check for a newer version of Plays. If there is one, it downloads in the background and installs when Plays restarts or quits.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.check_for_updates() end

  ---**Restart to Update**
  ---
  ---Install the downloaded update, and start Plays again to run it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.restart_to_update() end

  ---**Copy Version Info**
  ---
  ---Copy the version of Plays and the day it was built.
  ---@return any? result The text that it copied, for example Plays 0.1.0 (18 November 2026).
  ---@return string? why Why not, if it failed.
  function node.copy_version_info() end

  ---**Copy Debug Info**
  ---
  ---Copy what a bug report needs: the version of Plays, the system, the version of FFmpeg, where the sound goes, the windows and blocks, and the changed settings.
  ---@return any? result The text that it copied, with one line for each item.
  ---@return string? why Why not, if it failed.
  function node.copy_debug_info() end

  ---**Sponsor Plays**
  ---
  ---Open the GitHub Sponsors page of Plays in the browser, to support its development.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sponsor() end

  ---**Plays on GitHub**
  ---
  ---Open the repository of Plays in the browser, with its code, issues and releases.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_repository() end

  ---**Quit Plays**
  ---
  ---Quit Plays. It remembers how far each file played, and stops the devices that it casts to.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.quit() end
end

do
  ---@class plays.app.audio
  ---@field dialogue_boost plays.app.audio.dialogue_boost
  ---@field equalizer plays.app.audio.equalizer
  ---@field mute plays.app.audio.mute
  ---@field night_mode plays.app.audio.night_mode
  ---@field same_loudness plays.app.audio.same_loudness
  ---@field skip_silence plays.app.audio.skip_silence
  local node = {}

  ---**Volume Up in Every Window**
  ---
  ---Turn up the volume of every file in every window, and unmute each one. Each volume goes up from its own level.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up() end

  ---**Volume Down in Every Window**
  ---
  ---Turn down the volume of every file in every window. Each volume goes down from its own level.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down() end

  ---**Set Volume in Every Window**
  ---
  ---Set the volume of every file in every window. If the volume is more than 0, also unmute the files.
  ---@param args plays.app.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Every Window**
  ---
  ---Play the next audio track of every file in every window. From the last track, go to the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track in Every Window**
  ---
  ---Play the previous audio track of every file in every window. From the first track, go to the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Audio Track in Every Window**
  ---
  ---Play an audio track in every file in every window that has that track.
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
  ---@class plays.app.audio.dialogue_boost
  local node = {}

  ---**Dialogue Boost in Every Window**
  ---
  ---Make the center channel louder in every file in every window that has one, unless it is louder in all of them. If it is, play it as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Dialogue Boost in Every Window**
  ---
  ---Make the center channel louder in every file in every window that has one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Dialogue Boost in Every Window**
  ---
  ---Play the center channel of every file in every window as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.audio.equalizer
  local node = {}

  ---**Equalizer in Every Window**
  ---
  ---Turn on the equalizer of every file in every window, unless it is on for all of them. If it is, turn it off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Equalizer in Every Window**
  ---
  ---Change the sound of every file in every window as the bands of its equalizer say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Equalizer in Every Window**
  ---
  ---Play every file in every window without the equalizer.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Equalizer as in Settings in Every Window**
  ---
  ---Play every file in every window with the equalizer in Settings, and forget the bands of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.use_settings() end

  ---**Equalizer Preset in Every Window**
  ---
  ---Set all bands of the equalizer of every file in every window as a preset says, and turn each equalizer on.
  ---@param args plays.app.audio.equalizer.set_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_preset(args) end

  ---**Equalizer Band in Every Window**
  ---
  ---Make one band of the sound of every file in every window louder or quieter, and turn each equalizer on.
  ---@param args plays.app.audio.equalizer.set_band.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_band(args) end
end

do
  ---@class plays.app.audio.mute
  local node = {}

  ---**Mute/Unmute in Every Window**
  ---
  ---If any of the files in every window plays its sound, mute them all. If not, unmute them all.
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
  ---@class plays.app.audio.night_mode
  local node = {}

  ---**Night Mode in Every Window**
  ---
  ---Turn on night mode for every file in every window, unless it is on for all of them. If it is, turn it off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Night Mode in Every Window**
  ---
  ---Make the loud parts quieter and the quiet parts louder in every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Night Mode in Every Window**
  ---
  ---Play the loud and the quiet parts of every file in every window as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.audio.same_loudness
  local node = {}

  ---**Same Loudness in Every Window**
  ---
  ---Play every file in every window at the same loudness, unless all of them play so. If they do, play them as loud as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Same Loudness in Every Window**
  ---
  ---Play every file in every window at the same loudness.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Same Loudness in Every Window**
  ---
  ---Play every file in every window as loud as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.audio.skip_silence
  local node = {}

  ---**Skip Silence in Every Window**
  ---
  ---Play the pauses in the sound of every file in every window faster, unless they are faster in all of them. If they are, play them as long as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Skipping Silence in Every Window**
  ---
  ---Play the pauses in the sound of every file in every window faster.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Skipping Silence in Every Window**
  ---
  ---Play the pauses in the sound of every file in every window as long as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.controls
  local node = {}

  ---**Show/Hide Controls in Every Window**
  ---
  ---Show or hide the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Controls in Every Window**
  ---
  ---Show the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Controls in Every Window**
  ---
  ---Hide the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.equalizer
  local node = {}

  ---**Save Equalizer Preset of Settings**
  ---
  ---Save the bands of the equalizer in Settings as a preset. This replaces the preset with the same name.
  ---@param args plays.app.equalizer.save_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.save_preset(args) end

  ---**Add Equalizer Preset File**
  ---
  ---Copy the preset in a file to your presets. The file can be one of Equalizer APO, whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json).
  ---@param args plays.app.equalizer.load_preset.Args
  ---@return any? result The name of the preset: the name of the file, with a number if you have a different preset with that name.
  ---@return string? why Why not, if it failed.
  function node.load_preset(args) end

  ---**Delete Equalizer Preset**
  ---
  ---Delete an equalizer preset. The files that use it keep their bands.
  ---@param args plays.app.equalizer.delete_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.delete_preset(args) end

  ---**Add Default Equalizer Presets**
  ---
  ---Add the equalizer presets that Plays comes with and that are missing, for example because you deleted them. Your presets with the same names stay as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_default_presets() end

  ---**Show Equalizer Preset Files**
  ---
  ---Show the folder with your equalizer presets in the file manager of the system. Each preset is a text file of Equalizer APO, and each such file that you put there is a preset.
  ---@return any? result The path of the folder.
  ---@return string? why Why not, if it failed.
  function node.reveal_presets() end

  ---**List Equalizer Presets**
  ---
  ---List the presets of the equalizer.
  ---@return plays.app.equalizer.ls.Item[]? result [{name, bands}]: each preset, with the gain of each band in decibels from 31 Hz to 16 kHz.
  ---@return string? why Why not, if it failed.
  function node.ls() end
end

do
  ---**Fit or Fill in Every Window**
  ---
  ---Fit the whole picture of every file in every window in its block, or fill each block with its picture and crop the edges.
  ---@class plays.app.fit
  ---@overload fun(args: plays.app.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Every Window**
  ---
  ---Fill every block in every window with its picture and crop the edges, unless all blocks do so already. If they do, show each picture whole.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.app.next_episode_countdown
  local node = {}

  ---**Show/Hide Next Episode Countdown**
  ---
  ---Count down the last seconds of a video before its next episode, or the next file in its playlist, plays. Or go on to it with no countdown. Settings → Playback does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Next Episode Countdown**
  ---
  ---Count down the last seconds of a video before its next episode, or the next file in its playlist, plays. Settings → Playback does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Next Episode Countdown**
  ---
  ---Go on from a video to its next episode, or to the next file in its playlist, and show nothing over its last seconds. Settings → Playback does the same. Stay on This File still cancels going on.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.notes
  local node = {}

  ---**Show/Hide Notes in Every Window**
  ---
  ---Show or hide notes on what a shortcut changed, such as the volume. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes in Every Window**
  ---
  ---Show notes on what a shortcut changed, such as the volume. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes in Every Window**
  ---
  ---Hide notes on what a shortcut changed. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.playback
  ---@field ab_loop plays.app.playback.ab_loop
  ---@field loop plays.app.playback.loop
  local node = {}

  ---**Play/Pause in Every Window**
  ---
  ---If any of the files in every window plays, pause them all. If not, play them all.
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
  ---Play every file in every window from a time in the file.
  ---@param args plays.app.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek to Percent in Every Window**
  ---
  ---Play every file in every window from a part of the way through it. A stream of no known length shows a note and does not seek.
  ---@param args plays.app.playback.seek_to_percent.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_to_percent(args) end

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
  ---Play every file in every window from the start of its chapter. If a file is near the start of its chapter, play it from the start of the chapter before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Go to Chapter in Every Window**
  ---
  ---Play each file in every window that has the chapter, from the start of that chapter.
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
  ---For every file in every window, play the file before it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File in Every Window**
  ---
  ---For every file in every window, play the file after it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead in Every Window**
  ---
  ---Play another file instead of every file in every window. In each block, the new file plays at the volume of the old file, muted and looping as the old file is. It plays in the languages picked in the old file, and with the delays of the old file, unless it has delays of its own. If the old file plays, the new file plays too.
  ---@param args plays.app.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Every Window**
  ---
  ---Play every file in every window at the next higher speed from its current one, with its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower in Every Window**
  ---
  ---Play every file in every window at the next lower speed from its current one, with its sound at the same pitch.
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
  ---Play every file in every window faster or slower, with its sound at the same pitch.
  ---@param args plays.app.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.app.playback.ab_loop
  local node = {}

  ---**A-B Loop in Every Window**
  ---
  ---Repeat the part between A and B of every file in every window, unless all files with both points do so already. If they do, play them all on past B. A file without both points shows a note and does not repeat.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start A-B Loop in Every Window**
  ---
  ---Repeat the part between A and B of every file in every window. A file without both points shows a note and does not repeat.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop A-B Loop in Every Window**
  ---
  ---Play every file in every window on past B. The points stay.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Set A-B Loop Start in Every Window**
  ---
  ---Set where the part between A and B starts (A) in every file in every window. A file whose B is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.app.playback.ab_loop.set_a.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_a(args) end

  ---**Set A-B Loop End in Every Window**
  ---
  ---Set where the part between A and B ends (B) in every file in every window. A file whose A is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.app.playback.ab_loop.set_b.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_b(args) end

  ---**Clear A-B Loop in Every Window**
  ---
  ---Clear both points of the A-B loop of every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear() end
end

do
  ---@class plays.app.playback.loop
  local node = {}

  ---**Loop in Every Window**
  ---
  ---Play every file in every window again from the start at its end, unless all of them loop already. If they do, stop them all at their end.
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
  ---List every setting with its key, its name in Settings, its pane, the kind of value it takes, and its value.
  ---@return plays.app.settings.ls.Item[]? result [{key, title, pane, kind, value, default, choices?: [{value, label}], min?, max?}], in the order that Settings shows them. The kind is toggle, choice (with its choices), number (with its min and max), font, folder, output, screens, keys, languages, name or pattern. A screens setting has a choice for each screen, by its name: default, never or always. A languages setting is a list, by name or code, and Plays keeps it by code. A pattern setting is a line of text in which tags such as {title} stand for what a file says.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Get Setting**
  ---
  ---Read a setting by its key, such as subtitles.size.
  ---@param args plays.app.settings.get.Args
  ---@return any? result The value of the setting, as the settings file keeps it.
  ---@return string? why Why not, if it failed.
  function node.get(args) end

  ---**List Shortcuts**
  ---
  ---List each command that keys can run, with the keys that run it now, as Settings → Shortcuts shows them.
  ---@return plays.app.settings.keymap.Item[]? result [{command, title, keys, shown}]: the id and title of each command, its keys as the settings file keeps them, and its keys as the menus show them. For a command with no keys, both lists are empty.
  ---@return string? why Why not, if it failed.
  function node.keymap() end

  ---**Change Setting**
  ---
  ---Change a setting by its key to a value that Settings offers, and save it.
  ---@param args plays.app.settings.set.Args
  ---@return any? result The new value of the setting.
  ---@return string? why Why not, if it failed.
  function node.set(args) end

  ---**Reset Setting**
  ---
  ---Put a setting back to its default value, and save it.
  ---@param args plays.app.settings.reset.Args
  ---@return any? result The new value of the setting.
  ---@return string? why Why not, if it failed.
  function node.reset(args) end

  ---**Show Settings File**
  ---
  ---Show the settings file in the file manager of the system. If the file does not exist yet, save it first.
  ---@return any? result The path of the file.
  ---@return string? why Why not, if it failed.
  function node.reveal_file() end

  ---**Reload Settings**
  ---
  ---Read the settings file again, after you change it by hand.
  ---@return any[]? result [key]: the keys of the settings that the file changed.
  ---@return string? why Why not, if it failed.
  function node.reload() end
end

do
  ---@class plays.app.subtitles
  ---@field forced plays.app.subtitles.forced
  local node = {}

  ---**Next Subtitles in Every Window**
  ---
  ---Show the next subtitles of every file in every window. After the last subtitles, show none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles in Every Window**
  ---
  ---Show the previous subtitles of every file in every window. If none show, show the last subtitles.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Subtitles in Every Window**
  ---
  ---Show subtitles in every file in every window that has them, or show none.
  ---@param args? plays.app.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Every Window**
  ---
  ---If each of the files in every window that has subtitles shows them, hide the subtitles in all of them. If not, show the subtitles in all of them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles in Every Window**
  ---
  ---Show the hidden subtitles, or the first subtitles, of every file in every window.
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
  ---If each of the files in every window shows all events of its bitmap subtitles, show only the forced events in all of them. If not, show all events in each one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only in Every Window**
  ---
  ---Show only the forced events of the bitmap subtitles that show in every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles in Every Window**
  ---
  ---Show all events of the bitmap subtitles that show in every file in every window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.top_bar
  local node = {}

  ---**Show/Hide Top Bar in Every Window**
  ---
  ---Show or hide the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Top Bar in Every Window**
  ---
  ---Show the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Top Bar in Every Window**
  ---
  ---Hide the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.track_switcher
  local node = {}

  ---**Show/Hide Switcher in Every Window**
  ---
  ---Show or hide the reel that rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher in Every Window**
  ---
  ---Show the reel that rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher in Every Window**
  ---
  ---Hide the reel, so that shortcuts pick without it. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.app.ui
  local node = {}

  ---**Show/Hide All in Every Window**
  ---
  ---If Settings show any panel over the video, hide every panel in every window. If not, show them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show All in Every Window**
  ---
  ---Show every panel over the video in every window, and in windows that open later.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide All in Every Window**
  ---
  ---Hide every panel over the video in every window, and in windows that open later.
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
  ---Show the next video track of every file in every window. From the last track, go to the first track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track in Every Window**
  ---
  ---Show the previous video track of every file in every window. From the first track, go to the last track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track in Every Window**
  ---
  ---Show a video track in every file in every window that has that track.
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
  ---Turn the picture of every file in every window upside down as a mirror image.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at its next aspect ratio. From the last one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at its previous aspect ratio. From the first one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio in Every Window**
  ---
  ---Show the picture of every file in every window at an aspect ratio, or at the aspect ratio of the file.
  ---@param args? plays.app.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to its next shape. From the last shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to its previous shape. From the first shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop in Every Window**
  ---
  ---Crop the picture of every file in every window to a shape, or remove the crop.
  ---@param args? plays.app.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Next Projection in Every Window**
  ---
  ---Show the picture of every file in every window with its next projection of 360° video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_projection() end

  ---**Previous Projection in Every Window**
  ---
  ---Show the picture of every file in every window with its previous projection of 360° video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_projection() end

  ---**Projection in Every Window**
  ---
  ---Look around in every file in every window as 360° or 180° video, or show the pictures flat.
  ---@param args? plays.app.video.set_projection.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_projection(args) end

  ---**Next Color Format in Every Window**
  ---
  ---Read the colors of every video in every window as the next format.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_color_format() end

  ---**Previous Color Format in Every Window**
  ---
  ---Read the colors of every video in every window as the previous format.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_color_format() end

  ---**Color Format in Every Window**
  ---
  ---Say how the colors of every video in every window are coded, in place of what the files say.
  ---@param args? plays.app.video.set_color_format.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_color_format(args) end

  ---**Reset Picture in Every Window**
  ---
  ---Show the picture of every file in every window as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its block or fill the block, as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Zoom In in Every Window**
  ---
  ---Make the picture of every file in every window larger.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_in() end

  ---**Zoom Out in Every Window**
  ---
  ---Make each zoomed picture in every window smaller, until it fits its block again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_out() end

  ---**Zoom in Every Window**
  ---
  ---Set how large the picture of every file in every window is.
  ---@param args plays.app.video.set_zoom.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_zoom(args) end

  ---**Reset Zoom in Every Window**
  ---
  ---Show the picture of every file in every window without a zoom.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_zoom() end

  ---**Look Left in Every Window**
  ---
  ---Show more of each zoomed picture in every window towards the left, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_left() end

  ---**Look Right in Every Window**
  ---
  ---Show more of each zoomed picture in every window towards the right, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_right() end

  ---**Look Up in Every Window**
  ---
  ---Show more of each zoomed picture in every window towards the top, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_up() end

  ---**Look Down in Every Window**
  ---
  ---Show more of each zoomed picture in every window towards the bottom, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_down() end

  ---**Look to the Front in Every Window**
  ---
  ---Turn the view of every 360° video in every window back to the front, and show the middle of each zoomed picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_to_front() end

  ---**Take Screenshot in Every Window**
  ---
  ---Save the frame that shows now in every file in every window as a file, and tell where each file is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Next Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen with its next curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen with its previous curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping in Every Window**
  ---
  ---Fit the HDR of every file in every window to the screen. Use the curves that its video has, or one of the curves in Plays.
  ---@param args plays.app.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Every Window**
  ---
  ---Scale up the picture of every file in every window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling in Every Window**
  ---
  ---Scale up the picture of every file in every window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling in Every Window**
  ---
  ---When a picture in every window shows larger than its video, scale it up smoothly, or show each video pixel as a block.
  ---@param args plays.app.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in every window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in every window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking in Every Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in every window: lightly, strongly, or not at all.
  ---@param args plays.app.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end

  ---**Next Debanding in Every Window**
  ---
  ---Smooth the bands in the video of every file in every window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_debanding() end

  ---**Previous Debanding in Every Window**
  ---
  ---Smooth the bands in the video of every file in every window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_debanding() end

  ---**Debanding in Every Window**
  ---
  ---Smooth the bands in the video of every file in every window: lightly, strongly, or not at all.
  ---@param args plays.app.video.set_debanding.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_debanding(args) end
end

do
  ---@class plays.app.video.deinterlace
  local node = {}

  ---**Deinterlace in Every Window**
  ---
  ---Show the video of every file in every window as one frame for each field, unless all files show it that way already. If they do, show each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing in Every Window**
  ---
  ---Show the video of every file in every window as one frame for each field.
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
  ---@field float plays.block.float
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
  ---List the blocks in the window, in the order of the grid. Those that float come last.
  ---@param args? plays.OnWindow
  ---@return plays.block.ls.Item[]? result [{id, label, title, file, url, playing, opened, error, number, read, front, floating: {x, y, width, height} or null}]: for each block, its id, its label (or null) and the name of its file. Then the path of the file or the URL of the stream, and null for the other. The URL has no user, password or query. Then whether the block plays and whether its file opened. Then why it did not open or why it stopped playing, or null. If this is null and the file did not open yet, the file is still opening. Then its place from 1, its place from 1 as the blocks are read (as block.focus.number counts them), and whether keys go to it. Last, where it floats over the other blocks, or null. `x` and `y` are as block.float.set_position takes them, and `width` and `height` as block.float.set_size takes them. `height` is null for a block as tall as its picture.
  ---@return string? why Why not, if it failed.
  function node.ls(args) end

  ---**Inspect Block**
  ---
  ---Tell all about the block: what it plays, where it is, and how it is set to play.
  ---@param args? plays.OnBlock
  ---@return plays.block.inspect.Result? result {as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, volume, muted, speed, behind_live, looping, ab_loop: {a, b, on} or null, tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, subtitle_speed: {from, to} or null, effects: {night_mode, dialogue_boost, same_loudness, equalizer: {on, bands}, skip_silence}, picture: {turns, mirrored, aspect_ratio, crop, fit, zoom, center: {x, y}, projection, color_format, facing: {yaw, pitch}, upscaling, deinterlace, deblocking, debanding, tone_mapping}, chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, stays, saving_clip}: the fields of block.ls, and the id and title of its window. Times are in seconds, and the duration is null for a live stream. The frame rate is in frames a second, or null for sound alone. `buffering` tells whether the block waits for data to play from. It does so just after it opens or seeks, or after a stream runs out of data. The volume is in percent, from 0 to 200. The speed is 1 at the file's own speed, as block.playback.set_speed takes it. `behind_live` is how many seconds a live stream plays behind its live edge, and null for a file. `ab_loop` gives the points of the A-B loop, each null if it is not set, and whether the loop is on. Without points, it is null. Tracks and chapters have numbers from 1. `picked` and `chapter` give the picked tracks and the chapter by number, or null. `forced_subtitles` tells whether the subtitles on screen show only their forced events. Delays are in seconds. `subtitle_speed` gives the frame rate that the subtitles were timed for, and the frame rate of the video. It is null for subtitles that play as timed. `effects` tells which sound effects are on (block.audio.night_mode.on, block.audio.dialogue_boost.on, block.audio.same_loudness.on, block.audio.equalizer.on, block.audio.skip_silence.on), and gives the gain of each band of the equalizer in decibels, also while it is off. `turns` counts quarter turns clockwise. `fit` is fit or fill, as block.fit takes it. `zoom` is in percent, as block.video.set_zoom takes it, and `center` is the point of the picture in the middle of the block, in percent of the picture. `projection` is as block.video.set_projection takes it, from the file if the user set none. `color_format` is as block.video.set_color_format takes it, or null if the block uses the label of the file. `facing` is where the view of 360° video looks, in degrees to the right and up from the front. `upscaling` is as block.video.set_upscaling takes it. `deinterlace` tells whether the block deinterlaces its video (block.video.deinterlace.on), `deblocking` is as block.video.set_deblocking takes it, `debanding` is as block.video.set_debanding takes it, and `tone_mapping` is as block.video.set_tone_mapping takes its curve. `output` is the output of its own that the block plays through. `visible` lists the panels over its video that it shows, from controls, top_bar, track_switcher and notes. `skip` gives Skip as its button shows it and as block.playback.skip does it. Its label is Skip Intro or Skip Credits, which skip to `to`. The label can also be Next Episode, with the seconds left in the countdown to it. `countdown` is null while it does not count down. `stays` tells whether going on to the next file is canceled (block.playback.stay). `saving_clip` is how much of a clip came from its stream, or then how much is saved, from 0 to 1, or null if neither goes on (block.playback.save_clip).
  ---@return string? why Why not, if it failed.
  function node.inspect(args) end

  ---**Close Block**
  ---
  ---Close the block's file. The window stays open, and it is empty after its last file closes. If Settings let Plays keep running with no window open, the window closes with its last file. If the block is in front, the block that was in front or opened most recently before it comes in front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close(args) end

  ---**Close All Files**
  ---
  ---Close every file in the window. The window stays open and empty. If Settings let Plays keep running with no window open, the window closes too.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_all(args) end

  ---**Close Other Files**
  ---
  ---Close every file in the window except the block's file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others(args) end

  ---**Go Back One Block**
  ---
  ---Send keys to the block that you clicked or went to before the one that they go to now. Run it again to go to the one before that, and so on, until you do something else.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back(args) end

  ---**Go to Recent Block**
  ---
  ---Send keys to the last block that you clicked or went to before the one that they go to now. Run it again to switch back.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent(args) end

  ---**Maximize Block**
  ---
  ---Fill the window with the block, or show every block again. If the block is the only one in its window, it fills the screen instead.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom(args) end

  ---**Rename Block…**
  ---
  ---Label the block. Its header shows the label in place of the file's name, and you can name the block by it. A blank label removes the label, and no label at all makes the window ask for one.
  ---@param args? plays.block.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Put Block Beside**
  ---
  ---Put the block on one side of another block, in its window or another window. This splits the cell of that block, as dragging the block near an edge of that block does. From then on, the window keeps this arrangement: a file that opens in the window splits the cell of the last block along its longer side. After a block leaves, the other blocks take its room. Each block has a cell at least as big as every other block's cell, however often the blocks move. A block that floats then floats no longer, and none goes beside one that floats. If the block was the last in its window, that window closes.
  ---@param args plays.block.place.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.place(args) end

  ---**Swap Block With**
  ---
  ---Put the block in the place of another block, and that block in its place, in its window or another window. If one of them floats, the other one floats in its place. Dragging the block onto the middle of the other block does the same.
  ---@param args plays.block.swap.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.swap(args) end

  ---**Move Block to Window**
  ---
  ---Move the block to the last place in another window, where it continues to play. If the block was the last in its window, that window closes.
  ---@param args plays.block.move_to_window.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move_to_window(args) end

  ---**Move Block to New Window**
  ---
  ---Move the block to a window of its own beside this one, where it continues to play. If the block was the last in its window, that window closes.
  ---@param args? plays.OnBlock
  ---@return plays.block.move_to_new_window.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.move_to_new_window(args) end

  ---**Copy File Path**
  ---
  ---Copy the path of the block's file, or the URL of its stream, and return it.
  ---@param args? plays.OnBlock
  ---@return any? result The copied path or URL.
  ---@return string? why Why not, if it failed.
  function node.copy_path(args) end

  ---**Copy Current Time**
  ---
  ---Copy the time of the block's file as its bar shows it, such as 1:23:45, and return it.
  ---@param args? plays.OnBlock
  ---@return any? result The copied time, such as 1:23:45.
  ---@return string? why Why not, if it failed.
  function node.copy_time(args) end

  ---**Show Panels**
  ---
  ---Show the named panels over the block's video, and hide the other panels.
  ---@param args plays.block.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

do
  ---@class plays.block.audio
  ---@field dialogue_boost plays.block.audio.dialogue_boost
  ---@field equalizer plays.block.audio.equalizer
  ---@field mute plays.block.audio.mute
  ---@field night_mode plays.block.audio.night_mode
  ---@field same_loudness plays.block.audio.same_loudness
  ---@field skip_silence plays.block.audio.skip_silence
  local node = {}

  ---**Volume Up**
  ---
  ---Turn up the volume of the block, and unmute it. The volume goes up to the maximum volume, which you set in Settings. Above 100%, loud moments are limited so that they do not distort.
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
  ---Set the volume of the block. If the volume is more than the maximum volume, which you set in Settings, the block gets the maximum volume. If the volume is more than 0, also unmute the block.
  ---@param args plays.block.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track**
  ---
  ---Play the next audio track of the file. From the last track, go to the first.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Audio Track**
  ---
  ---Play the previous audio track of the file. From the first track, go to the last.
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
  ---Play the sound of another file with the picture of this file. The other file can have any name and be in any folder. Its sound is a new track after the tracks of the file, and Plays picks it. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.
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
  ---@class plays.block.audio.dialogue_boost
  local node = {}

  ---**Dialogue Boost**
  ---
  ---Make the center channel louder, where films have most of their dialogue, or play it as it is. This is for sound with a center channel, such as 5.1 or 7.1. Plays keeps this with the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Dialogue Boost**
  ---
  ---Make the center channel louder, where films have most of their dialogue, unless it is louder already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Dialogue Boost**
  ---
  ---Play the center channel as it is, unless it plays that way already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.audio.equalizer
  ---@field window plays.block.audio.equalizer.window
  local node = {}

  ---**Equalizer**
  ---
  ---Change the sound as the bands of the equalizer say, or play it as it is, also without the equalizer in Settings. Plays keeps the bands with the file, also while the equalizer is off.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Equalizer**
  ---
  ---Change the sound as the bands of the equalizer say, unless it is on already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Equalizer**
  ---
  ---Play the sound without the equalizer, unless it is off already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Equalizer as in Settings**
  ---
  ---Play the block with the equalizer in Settings, and forget the bands of its own. A block does so until you change its equalizer.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.use_settings(args) end

  ---**Equalizer Preset**
  ---
  ---Set all bands of the block's equalizer as a preset says, and turn it on. The block then no longer uses the equalizer in Settings.
  ---@param args plays.block.audio.equalizer.set_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_preset(args) end

  ---**Equalizer Band**
  ---
  ---Make one band of the sound louder or quieter, and turn the block's equalizer on. The block then no longer uses the equalizer in Settings.
  ---@param args plays.block.audio.equalizer.set_band.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_band(args) end

  ---**Save Equalizer Preset**
  ---
  ---Save the bands of the equalizer as a preset. This replaces the preset with the same name.
  ---@param args plays.block.audio.equalizer.save_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.save_preset(args) end

  ---**Load Equalizer Preset…**
  ---
  ---Copy the preset in a file to your presets, set all bands of the equalizer as it says, and turn the equalizer on. The file can be one of Equalizer APO, whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json). With no path, Plays asks for one.
  ---@param args? plays.block.audio.equalizer.load_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.load_preset(args) end
end

do
  ---@class plays.block.audio.equalizer.window
  local node = {}

  ---**Show/Hide Equalizer Window**
  ---
  ---Show the block's equalizer window beside the window that the block is in, or close it. There you can set each band, and pick, save, load and delete presets.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Equalizer Window**
  ---
  ---Show the block's equalizer window beside the window that the block is in. There you can set each band, and pick, save, load and delete presets. If it is open already, it comes to the front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Close Equalizer Window**
  ---
  ---Close the block's equalizer window, unless it is closed already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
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
  ---Mute the block, unless it is muted already.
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
  ---@class plays.block.audio.night_mode
  local node = {}

  ---**Night Mode**
  ---
  ---Make the loud parts of the sound quieter and the quiet parts louder, or play them as they are. Plays keeps this with the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Night Mode**
  ---
  ---Make the loud parts of the sound quieter and the quiet parts louder, unless they are already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Night Mode**
  ---
  ---Play the loud and the quiet parts of the sound as they are, unless they play that way already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.audio.same_loudness
  local node = {}

  ---**Same Loudness**
  ---
  ---Play every file at the same loudness, or as loud as it is. Plays takes the loudness from the ReplayGain or R128 tags of a file, or else measures it, and keeps this with the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Same Loudness**
  ---
  ---Play every file at the same loudness, unless they play so already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Same Loudness**
  ---
  ---Play every file as loud as it is, unless they play so already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.audio.skip_silence
  local node = {}

  ---**Skip Silence**
  ---
  ---Play the pauses in the sound at 4 times the speed, with the picture, or play them as long as they are. A pause is at least half a second long. This is not for live streams, and a cast device plays all pauses as long as they are. Plays keeps this with the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Skipping Silence**
  ---
  ---Play the pauses in the sound at 4 times the speed, with the picture, unless they play so already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Skipping Silence**
  ---
  ---Play the pauses in the sound as long as they are, unless they play so already.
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
  ---Show the console over the block's picture, or hide it. The console tells what the file is and how it plays.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Console**
  ---
  ---Show the console over the block's picture, unless it shows already. The console tells what the file is and how it plays.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Console**
  ---
  ---Hide the console, which tells what the block's file is and how it plays, unless it is hidden already.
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
  ---Show the block's console window beside the window that the block is in, or close it. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Console Window**
  ---
  ---Show the block's console window beside the window that the block is in. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays. If it is open already, it comes to the front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Close Console Window**
  ---
  ---Close the block's console window, unless it is closed already.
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
  ---Hide the seek bar and buttons at the bottom of the block, unless they are hidden already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---**Fit or Fill**
  ---
  ---Fit the whole picture in the block, or fill the block with the picture and crop its edges.
  ---@class plays.block.fit
  ---@overload fun(args: plays.block.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill**
  ---
  ---If the block shows the whole picture, fill the block with it and crop its edges. If not, show the whole picture.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end
end

do
  ---@class plays.block.float
  local node = {}

  ---**Float Block**
  ---
  ---Float the block over the other blocks in its window, or put it back among them. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Floating Block**
  ---
  ---Float the block over the other blocks in its window, unless it floats already. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Floating Block**
  ---
  ---Put the block back among the other blocks in its window, unless it is there already. It goes to the place it had if they did not move since.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Set Floating Block Size**
  ---
  ---Set how big the block floats, in percent of its window. A block that does not float starts to. It is at least 160 points wide and 90 points high.
  ---@param args plays.block.float.set_size.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_size(args) end

  ---**Set Floating Block Position**
  ---
  ---Set where the block floats in its window. A block that does not float starts to. A block in a corner stays in the corner as the window changes size.
  ---@param args plays.block.float.set_position.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_position(args) end
end

do
  ---**Go to Block**
  ---
  ---Put the block in front so that keys go to it, and bring its window to the front.
  ---@class plays.block.focus
  ---@overload fun(args?: plays.OnBlock): true?, string?
  local node = {}

  ---**Focus Block to the Left**
  ---
  ---Send keys to the block to the left of the one that they go to now.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left(args) end

  ---**Focus Block to the Right**
  ---
  ---Send keys to the block to the right of the one that they go to now.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right(args) end

  ---**Focus Block Above**
  ---
  ---Send keys to the block above the one that they go to now.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up(args) end

  ---**Focus Block Below**
  ---
  ---Send keys to the block below the one that they go to now.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down(args) end

  ---**Focus Previous Block**
  ---
  ---Send keys to the block before the one that they go to now. From the first block, keys go to the last one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous(args) end

  ---**Focus Next Block**
  ---
  ---Send keys to the block after the one that they go to now. From the last block, keys go to the first one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next(args) end

  ---**Focus Block by Number**
  ---
  ---Send keys to the block of a number, counted from 1 as the blocks are read: row by row from the top, each row from the left. ⌘1 to ⌘9 go to the first nine blocks.
  ---@param args plays.block.focus.number.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.number(args) end
end

do
  ---**Move Block To**
  ---
  ---Put the block in another place in its window's grid. The blocks between move over. A block that floats then floats no longer.
  ---@class plays.block.move
  ---@overload fun(args: plays.block.move.Args): true?, string?
  local node = {}

  ---**Move Block Left**
  ---
  ---Swap the block that keys go to with the one to its left. If it floats, move it to the middle of the window, or from there to the left edge.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left(args) end

  ---**Move Block Right**
  ---
  ---Swap the block that keys go to with the one to its right. If it floats, move it to the middle of the window, or from there to the right edge.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right(args) end

  ---**Move Block Up**
  ---
  ---Swap the block that keys go to with the one above it. If it floats, move it to the middle of the window, or from there to the top edge.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up(args) end

  ---**Move Block Down**
  ---
  ---Swap the block that keys go to with the one below it. If it floats, move it to the middle of the window, or from there to the bottom edge.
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
  ---Show notes on what a shortcut changed, such as the volume, over the block, or hide them. Notes on what is wrong still show.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Notes**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over the block, unless they show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Notes**
  ---
  ---Hide notes on what a shortcut changed over the block, unless they are hidden already. Notes on what is wrong still show.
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
  ---Play the block in a small window that floats above the windows of every app, or in its block again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Enter Picture in Picture**
  ---
  ---Play the block in a small window that floats above the windows of every app, unless it plays there already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Exit Picture in Picture**
  ---
  ---Play the block in its block again, unless it plays there already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.block.playback
  ---@field ab_loop plays.block.playback.ab_loop
  ---@field loop plays.block.playback.loop
  local node = {}

  ---**Play/Pause**
  ---
  ---If the block plays, pause it. If not, play it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause(args) end

  ---**Play**
  ---
  ---Play the block, unless it plays already. If it played to its end, play it from the start, or from A if its A-B loop is set.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Pause**
  ---
  ---Pause the block, unless it is paused already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause(args) end

  ---**Seek To**
  ---
  ---Play from a time in the file, here or on the device that it is cast to.
  ---@param args plays.block.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek to Percent**
  ---
  ---Play from a part of the way through the file, as its seek bar has it there, here or on the device that it is cast to. The keys 1 to 9 seek to 10% to 90%. A stream of no known length shows a note and does not seek.
  ---@param args plays.block.playback.seek_to_percent.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_to_percent(args) end

  ---**Seek Forward**
  ---
  ---Skip ahead by the seek step set in Settings.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward(args) end

  ---**Seek Backward**
  ---
  ---Skip back by the seek step set in Settings. If the subtitles are off, one or two skips back show them for twice that time, unless Settings say otherwise.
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
  ---Play from the start of this chapter. If the file is near the start of this chapter, play from the start of the chapter before.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter(args) end

  ---**Skip Intro or Credits**
  ---
  ---Skip past the intro or the credits that play, as the chapters mark them. In the credits that end a video, or in its last seconds while the countdown to it shows, play its next episode instead. That is the file after it in its playlist, or else the file in its folder with a number one higher.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.skip(args) end

  ---**Stay on This File**
  ---
  ---Stop at the end of the file instead of going on to the next file in its playlist or its next episode. The cross on the countdown does the same. In the last seconds, Next Episode shows instead, so that you can play it by hand. This applies to this file only.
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
  ---If a live stream plays behind, play it from where the stream is now.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live(args) end

  ---**Previous File**
  ---
  ---Play the file before this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file(args) end

  ---**Next File**
  ---
  ---Play the file after this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file(args) end

  ---**Play File Instead**
  ---
  ---Play another file in the block instead, for example a file in its folder. The new file plays at the same volume, muted and looping as this file is. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own. If this file plays, the new file plays too.
  ---@param args plays.block.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Save Clip…**
  ---
  ---Save the part of the file or the stream between A and B as a file of its own, with all its sound and subtitle tracks. The A-B loop can be on or off. A clip is a copy, or it is exact. A copy has the quality of the file, but its video can start only at certain frames, so it can start before A. An exact clip starts at A and ends at B, and has your changes to the picture. For that, Plays encodes its video again, which needs a hardware encoder. With no path, Plays asks for all that you do not give. Plays gets the part of a stream from its server again. Of a live stream, you can save what Plays recorded, or what the server keeps. It fails if a point is not set, if the server does not send the whole part, for a live stream that nobody keeps, and while another clip of the block is saved.
  ---@param args? plays.block.playback.save_clip.Args
  ---@return plays.block.playback.save_clip.Result? result {path, from, to, left_out} or null: the clip, which Plays sends once it is saved, or null if you cancel it. The times are in seconds from the start of the file, or from where a live stream was opened. `left_out` is the number of tracks that the format of the clip cannot hold.
  ---@return string? why Why not, if it failed.
  function node.save_clip(args) end

  ---**Stop Saving Clip**
  ---
  ---Stop saving the block's clip. Nothing is left of its file. It fails if no clip is being saved.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop_clip(args) end

  ---**Faster**
  ---
  ---Play the block at the next higher speed, with its sound at the same pitch.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster(args) end

  ---**Slower**
  ---
  ---Play the block at the next lower speed, with its sound at the same pitch.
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
  ---Play the block faster or slower, with its sound at the same pitch.
  ---@param args plays.block.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end

  ---**Sync All to This Block**
  ---
  ---Bring every file in every window to the same time as the block, and make each play or pause as the block does.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sync_all(args) end
end

do
  ---@class plays.block.playback.ab_loop
  local node = {}

  ---**A-B Loop**
  ---
  ---Repeat the part of the file between two points, A and B, or play on past B. The points stay either way. It fails if a point is not set, and for a live stream.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start A-B Loop**
  ---
  ---Repeat the part of the file between A and B, unless it repeats already. Each time the file plays to B, it goes back to A. A seek past B plays on from there, until the file is before B again. It fails if a point is not set, and for a live stream.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop A-B Loop**
  ---
  ---Play the file on past B, unless it does so already. The points stay.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Set A-B Loop Start**
  ---
  ---Set where the part between A and B starts (A). If A is then after B, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if A is less than 0.1 seconds from B, and for a cast of a live stream.
  ---@param args? plays.block.playback.ab_loop.set_a.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_a(args) end

  ---**Set A-B Loop End**
  ---
  ---Set where the part between A and B ends (B). If B is then before A, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if B is less than 0.1 seconds from A, and for a cast of a live stream.
  ---@param args? plays.block.playback.ab_loop.set_b.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_b(args) end

  ---**Clear A-B Loop**
  ---
  ---Clear both points of the A-B loop, which also turns it off. The file plays on from where it is.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear(args) end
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
  ---Play the file again from the start at its end, unless it loops already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Looping**
  ---
  ---Stop the file at its end, unless it stops there already.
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
  ---List the files that the block plays one after another. This is its playlist, or the one file that it plays.
  ---@param args? plays.OnBlock
  ---@return plays.block.playlist.ls.Result? result {items: [{number, title, file, url}], playing, next}: the files in order. Each item has its place from 1, its name, and its path or the URL of its stream, with null for the other. A URL has no user, password or query. The playing field is the place of the file that plays now. If that file was taken out of the playlist as it played, it is null. The next field is the place of the file that plays next, and it is null at the end. Without a playlist, items has only the file that plays.
  ---@return string? why Why not, if it failed.
  function node.ls(args) end

  ---**Play from Playlist**
  ---
  ---Play the file at a place in the block's playlist instead of this one. If this one plays, the new one plays too. It gets the languages picked in this one and the delays of this one, unless it has its own. If the block plays it already, nothing happens.
  ---@param args plays.block.playlist.play.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Move in Playlist**
  ---
  ---Move files in the block's playlist to another place. They go together and keep their order.
  ---@param args plays.block.playlist.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Add to Playlist…**
  ---
  ---Add files, the media files in folders, the files that playlist files list, and streams to the block's playlist. A block that plays one file alone plays them after it. With no paths, Plays asks for them.
  ---@param args? plays.block.playlist.add.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add(args) end

  ---**Add URLs to Playlist…**
  ---
  ---Type or paste what to add to the block's playlist, in a sheet over its playlist window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. The window opens if it is closed. To add them without the sheet, give them to block.playlist.add.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_urls(args) end

  ---**Take Out of Playlist**
  ---
  ---Take files out of the block's playlist. If one is the file that plays, it plays on outside the playlist. Once it ends, the playlist goes on from its first file.
  ---@param args plays.block.playlist.remove.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.remove(args) end

  ---**Show Playlist Files**
  ---
  ---Show files of the block's playlist in the file manager of the system. Streams have no file to show.
  ---@param args plays.block.playlist.reveal.Args
  ---@return any? result The paths of the files that it showed.
  ---@return string? why Why not, if it failed.
  function node.reveal(args) end

  ---**Copy Playlist Paths and URLs**
  ---
  ---Copy the path of each file and the URL of each stream in the block's playlist, one a line.
  ---@param args? plays.block.playlist.copy.Args
  ---@return any? result The text that it copied.
  ---@return string? why Why not, if it failed.
  function node.copy(args) end

  ---**Save Playlist…**
  ---
  ---Save the block's playlist, or the one file that it plays, as an M3U playlist file to open later. A file on the same disk is kept by its path from the folder of the playlist file. A stream is kept by its URL. With no path, Plays asks where to save it.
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
  ---Show the files that the block plays one after another in a separate window beside its own window, or close that window. There, you can play a file, move files, add files, take them out and save them.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Playlist Window**
  ---
  ---Show the files that the block plays one after another in a separate window beside its own window. If that window is open already, bring it to the front.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Close Playlist Window**
  ---
  ---Close the block's playlist window, unless it is closed already.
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
  ---Show the next subtitles of the file. After the last subtitles, show none.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Subtitles**
  ---
  ---Show the previous subtitles of the file. If none show, show the last subtitles.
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
  ---Show the subtitles of another file. The other file can have any name and be in any folder. Its subtitles are a new track after the tracks of the file, and Plays picks it. Plays names the track from the name of the file, as it does for subtitle files beside a file. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.
  ---@param args? plays.block.subtitles.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Show/Hide Subtitles**
  ---
  ---Hide the subtitles that show, or show the hidden ones.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Subtitles**
  ---
  ---Show the hidden subtitles, or the first subtitles of the file, unless some show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Subtitles**
  ---
  ---Hide the subtitles that show, unless none show.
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
  ---Show the block's subtitles at their own times again, as they are timed and with no delay.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay(args) end

  ---**Sync Subtitles to Sound**
  ---
  ---Fit the subtitles that show in the block to the speech in its sound. If they were timed for a video of another frame rate, Plays speeds them up or slows them down. Then Plays moves them later or earlier by as much as they are off, as their delay. Plays listens to all of the sound, which takes a while. This works for the subtitles of a file, not of a stream, and not for captions. Reset Subtitle Delay puts them back.
  ---@param args? plays.OnBlock
  ---@return plays.block.subtitles.sync.Result? result {speed: {from, to} or null, delay}: the new timing of the subtitles, which Plays sends once it is done. The speed has the frame rate that they were timed for and the frame rate of the video. It is null for subtitles shown as they are timed. The delay is in seconds.
  ---@return string? why Why not, if it failed.
  function node.sync(args) end
end

do
  ---@class plays.block.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles that show, such as the foreign lines of a film, or show all events again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles that show, unless only those show already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show All Subtitles**
  ---
  ---Show all events of the bitmap subtitles that show, unless all show already.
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
  ---Hide the file's name and buttons at the top of the block, unless they are hidden already.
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
  ---Show the reel over the block, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Switcher**
  ---
  ---Show the reel over the block, unless it shows already. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Switcher**
  ---
  ---Pick without the reel over the block, unless it is hidden already.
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
  ---If any panel shows over the block's video, hide every panel. If not, show every panel.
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
  ---Show the next video track of the file. From the last track, go to the first track.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Video Track**
  ---
  ---Show the previous video track of the file. From the first track, go to the last track.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Video Track**
  ---
  ---Show one of the video tracks of the file.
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
  ---Turn the picture upside down as a mirror image.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically(args) end

  ---**Next Aspect Ratio**
  ---
  ---Show the picture at the next aspect ratio. From the last one, go to the aspect ratio of the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio(args) end

  ---**Previous Aspect Ratio**
  ---
  ---Show the picture at the previous aspect ratio. From the first one, go to the aspect ratio of the file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio(args) end

  ---**Aspect Ratio**
  ---
  ---Show the picture at an aspect ratio, or at the aspect ratio of the file.
  ---@param args? plays.block.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop**
  ---
  ---Crop the picture to the next shape. From the last shape, remove the crop.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop(args) end

  ---**Previous Crop**
  ---
  ---Crop the picture to the previous shape. From the first shape, remove the crop.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop(args) end

  ---**Crop**
  ---
  ---Crop the picture to a shape, or remove the crop.
  ---@param args? plays.block.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Next Projection**
  ---
  ---Show the picture with the next projection of 360° video. From the last one, go to what the file says, then to a flat picture.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_projection(args) end

  ---**Previous Projection**
  ---
  ---Show the picture with the previous projection of 360° video. From a flat picture, go to what the file says, then to the last projection.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_projection(args) end

  ---**Projection**
  ---
  ---Look around in 360° or 180° video whose file does not name its projection, or show the picture flat. Drag the picture to turn the view. Plays keeps the projection with the file. A device that you cast to gets the file as it is, without the view.
  ---@param args? plays.block.video.set_projection.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_projection(args) end

  ---**Next Color Format**
  ---
  ---Read the colors of the video as the next format. From the last one, go to what the file says, then to SDR.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_color_format(args) end

  ---**Previous Color Format**
  ---
  ---Read the colors of the video as the previous format. From SDR, go to what the file says, then to the last format.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_color_format(args) end

  ---**Color Format**
  ---
  ---Say how the colors of the video are coded, if the file does not say it or is wrong. Use it for an HDR video that looks gray, or for an SDR video that looks too bright. The file does not change. Plays keeps the choice for the file.
  ---@param args? plays.block.video.set_color_format.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_color_format(args) end

  ---**Reset Picture**
  ---
  ---Show the picture as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in the block or fill the block, as Settings say.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture(args) end

  ---**Zoom In**
  ---
  ---Make the picture larger. The block shows the middle part of it.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_in(args) end

  ---**Zoom Out**
  ---
  ---Make a zoomed picture smaller, until it fits the block again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_out(args) end

  ---**Zoom**
  ---
  ---Set how large the picture is. The block shows the part that has room.
  ---@param args plays.block.video.set_zoom.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_zoom(args) end

  ---**Reset Zoom**
  ---
  ---Show the picture without a zoom.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_zoom(args) end

  ---**Look Left**
  ---
  ---While the picture is zoomed, show more of it towards the left. In 360° video, turn the view that way.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_left(args) end

  ---**Look Right**
  ---
  ---While the picture is zoomed, show more of it towards the right. In 360° video, turn the view that way.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_right(args) end

  ---**Look Up**
  ---
  ---While the picture is zoomed, show more of it towards the top. In 360° video, turn the view that way.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_up(args) end

  ---**Look Down**
  ---
  ---While the picture is zoomed, show more of it towards the bottom. In 360° video, turn the view that way.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_down(args) end

  ---**Look to the Front**
  ---
  ---Turn the view of 360° video back to the front. While a flat picture is zoomed, show its middle.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_to_front(args) end

  ---**Take Screenshot**
  ---
  ---Save the frame that shows now as a file, and tell where the file is.
  ---@param args? plays.OnBlock
  ---@return plays.block.video.take_screenshot.Result? result {path}: the path of the file, which Plays sends once it is saved.
  ---@return string? why Why not, if it failed.
  function node.take_screenshot(args) end

  ---**Copy Screenshot**
  ---
  ---Copy the frame that shows now to the clipboard, without saving a file.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.copy_screenshot(args) end

  ---**Next Tone Mapping**
  ---
  ---Fit HDR to the screen with the next curve: Auto, then each curve in Plays in turn.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping(args) end

  ---**Previous Tone Mapping**
  ---
  ---Fit HDR to the screen with the previous curve: each curve in Plays in reverse order, then Auto.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping(args) end

  ---**Tone Mapping**
  ---
  ---Fit HDR to the screen with the curves that the video has, or with one of the curves in Plays.
  ---@param args plays.block.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up the next way: smooth, sharp, then nearest, then smooth again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling(args) end

  ---**Previous Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up the previous way: nearest, sharp, then smooth, then nearest again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling(args) end

  ---**Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up smoothly, or show each video pixel as a block for pixel art.
  ---@param args plays.block.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking**
  ---
  ---Smooth the edges of the blocks in the video the next way: off, light, then strong, then off again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking(args) end

  ---**Previous Deblocking**
  ---
  ---Smooth the edges of the blocks in the video the previous way: strong, light, then off, then strong again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking(args) end

  ---**Deblocking**
  ---
  ---Smooth the edges of the blocks that older video shows at low bitrates: lightly, strongly, or not at all.
  ---@param args plays.block.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end

  ---**Next Debanding**
  ---
  ---Smooth the bands in flat areas of the video the next way: off, light, then strong, then off again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_debanding(args) end

  ---**Previous Debanding**
  ---
  ---Smooth the bands in flat areas of the video the previous way: strong, light, then off, then strong again.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_debanding(args) end

  ---**Debanding**
  ---
  ---Smooth the bands and patches that show in flat areas of the video, such as a sky: lightly, strongly, or not at all.
  ---@param args plays.block.video.set_debanding.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_debanding(args) end
end

do
  ---@class plays.block.video.deinterlace
  local node = {}

  ---**Deinterlace**
  ---
  ---Show video made for TV as one frame for each field, so that it moves without combed lines. Or show each frame as it is.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Deinterlacing**
  ---
  ---Show video made for TV as one frame for each field, unless it shows that way already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Deinterlacing**
  ---
  ---Show each frame of the video as it is, unless it shows that way already.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.cast
  ---@field receiving plays.cast.receiving
  local node = {}

  ---**List Devices**
  ---
  ---List the TVs and speakers that Plays found on the network to play on, by how Plays reaches them.
  ---@return plays.cast.ls.Result? result {Chromecast?: [{id, name, shows}], AirPlay?: […], DLNA?: […], Plays?: [{id, name, shows, capabilities?: {decodes, hdr, screen, channels}}], Roon?: […]}: the devices found for each protocol, in order of name. The shows field is video for a TV, sound for a speaker, and music for an output of a Roon Server, which plays songs but not the sound of a video. Another Plays has capabilities too: the video codecs its hardware decodes (ProRes by each kind, as "ProRes 422 HQ"), the HDR its screen shows (PQ, HLG), its largest screen as [width, height] and its sound's channels, the last two null where it does not say. A protocol with no devices found is not there.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Play On**
  ---
  ---Play the block on a TV or speaker that Plays found on the network, from its current position. A paused block starts to play there, and one that ended plays from its start. A Roon Server that Plays is not enabled in asks its user to enable Plays first.
  ---@param args plays.cast.to.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.to(args) end

  ---**Play Here**
  ---
  ---Stop casting the block, and play it here from the position that the device reached. A block that was paused before the cast stays paused if the device did not play it yet.
  ---@param args? plays.OnBlock
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop(args) end

  ---**Pair and Play On**
  ---
  ---Pair with a TV that shows a PIN for you to type, such as an Apple TV, or that asks for its password. Then play the block on it.
  ---@param args plays.cast.pair.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pair(args) end

  ---**Trust and Play On**
  ---
  ---Ask whether to trust a Chromecast or another Cast device that shows another certificate than when Plays last played on it. If you trust it, play the block on it.
  ---@param args plays.cast.trust.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.trust(args) end
end

do
  ---@class plays.cast.receiving
  local node = {}

  ---**Let Other Plays Cast Here/Stop**
  ---
  ---Let other Plays on the network cast here, or stop. What each casts plays in a window of its own, named after it, a block for each of its blocks. Settings → Plays on Plays does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Let Other Plays Cast Here**
  ---
  ---Let other Plays on the network find this one and cast to it. The first cast from each asks for a PIN that this one shows. What each casts plays in a window of its own, named after it, a block for each of its blocks. Settings → Plays on Plays does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Letting Other Plays Cast Here**
  ---
  ---Stop other Plays on the network from finding this one and casting to it. What they cast stops being driven by them, and its windows stay open. Settings → Plays on Plays does the same.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.cli
  local node = {}

  ---**Install Command Line Tool**
  ---
  ---Link plays into /usr/local/bin, so that a terminal can run it. Then you can open files, run commands and hear what changes.
  ---@return any? result The path of the link.
  ---@return string? why Why not, if it failed.
  function node.install() end
end

do
  ---@class plays.output
  local node = {}

  ---**List Outputs**
  ---
  ---List the connected outputs, the picked output, and where the sound goes now.
  ---@return plays.output.ls.Result? result {outputs: [{id, name, kind}], device: {id, name} or null, route}: the connected outputs, the picked output, and the route. The kind is AirPlay for a speaker on the network, and null for other outputs. The device is null for the default output of the system. The route is {playing: {device, rate, channels, instead_of}}, {waiting: name}, {opening: name} or {unavailable: why}. While the default output of the system plays in place of the picked output, instead_of names the picked output.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Output Device**
  ---
  ---Play the sound of the app through an output, or through the default output of the system. If a Bluetooth output is paired but not connected, Plays connects it.
  ---@param args? plays.output.set_device.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_device(args) end

  ---**Block Output Device**
  ---
  ---Play the sound of the block through its own output, or through the output of the app again.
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
  ---List the connected screens, in the order of the system.
  ---@return plays.screen.ls.Item[]? result [{id, name, bounds: {x, y, width, height}}]: for each screen, its id as window.show_on_screen and window.inspect use it, its name, and where it is, in points.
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
  ---List the player windows, in the order that ⌥⌘1 to ⌥⌘9 number them.
  ---@return plays.window.ls.Item[]? result [{id, label, title, number, front, blocks}]: for each window, its id, its label (or null), and its title as its title bar shows it. Then its number from 1, whether it is in front, and how many blocks it has.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Inspect Window**
  ---
  ---Tell all about the window: where it is, how it shows, and its blocks.
  ---@param args? plays.OnWindow
  ---@return plays.window.inspect.Result? result {id, label, title, number, front, blocks: [as block.ls], arranged, floating: [{block, x, y, width, height}], bounds: {x, y, width, height}, screen, full_screen, video_only, on_top, visible}: the fields of window.ls, and its blocks as block.ls lists them. `arranged` tells how you put the blocks beside each other. Each part is a block's id, {row: [...]} of blocks side by side, {column: [...]} of blocks one over another, or null for room left. It is none while the blocks are in rows, as Columns in Settings lays them out. `floating` lists the blocks that float over the others, the lowest first: each by its id, and where it floats, as block.ls tells it. Then where the window is in points, and the id of the screen that it is on. Then whether it is full screen, shows video only and floats on top. Last, the panels over the video that it shows in blocks opened in it, from controls, top_bar, track_switcher and notes.
  ---@return string? why Why not, if it failed.
  function node.inspect(args) end

  ---**New Window**
  ---
  ---Open an empty player window in front. Its number comes after the numbers of the other windows.
  ---@return plays.window.new.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.new() end

  ---**Open…**
  ---
  ---Choose files or folders to play in the window. If there is no window, they play in a new one. If Settings say to open in a new window, they play in a new one unless the window is empty.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_files(args) end

  ---**Open URL…**
  ---
  ---Type or paste what to play in the window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. If there is no window, they play in a new one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_url(args) end

  ---**Command Palette…**
  ---
  ---List every command that can run in the window, to find one by name and run it. You pick or type what it takes.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.command_palette(args) end

  ---**Go to…**
  ---
  ---List the windows, their blocks, the files in the front block's folder and the files played lately. Find one by name to go there: bring it to the front, play the file in the block, or open it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to(args) end

  ---**Close Window**
  ---
  ---Close the window and the files in it. If you name no window, close the window in front, which can also be Settings, About, or a block's console or equalizer window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close(args) end

  ---**Close Other Windows**
  ---
  ---Close every player window except this one, and the files in them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others(args) end

  ---**Rename Window…**
  ---
  ---Label the window. Its title shows the label, and you can name the window by it. A blank label removes the label, and no label at all makes the window ask for one.
  ---@param args? plays.window.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Go to Window**
  ---
  ---Bring the window to the front. ⌥⌘1 to ⌥⌘9 go to the first nine windows by their numbers.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus(args) end

  ---**Next Window**
  ---
  ---Bring the window after the one in front to the front. From the last window, the first one comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next() end

  ---**Previous Window**
  ---
  ---Bring the window before the one in front to the front. From the first window, the last one comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous() end

  ---**Go Back One Window**
  ---
  ---Bring back the player window that was in front before this one. Run it again to bring back the one before that, and so on, until you do something else.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back() end

  ---**Go to Recent Window**
  ---
  ---Bring back the last player window that was in front before this one. Run it again to switch back.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent() end

  ---**Match Video Size**
  ---
  ---Size the window so that its videos show at their own size, as far as the screen allows.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.match_video_size(args) end

  ---**Show on Screen**
  ---
  ---Show the window full screen on a screen. After it leaves full screen there, it comes back to where it was.
  ---@param args plays.window.show_on_screen.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.show_on_screen(args) end

  ---**Show Panels in Window**
  ---
  ---Show the named panels over the video in each block in the window, and in blocks opened in it. Hide the other panels.
  ---@param args plays.window.set_ui.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_ui(args) end
end

do
  ---@class plays.window.audio
  ---@field dialogue_boost plays.window.audio.dialogue_boost
  ---@field equalizer plays.window.audio.equalizer
  ---@field mute plays.window.audio.mute
  ---@field night_mode plays.window.audio.night_mode
  ---@field same_loudness plays.window.audio.same_loudness
  ---@field skip_silence plays.window.audio.skip_silence
  local node = {}

  ---**Volume Up in Window**
  ---
  ---Turn up the volume of every file in the window, and unmute each one. Each volume goes up from its own level.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up(args) end

  ---**Volume Down in Window**
  ---
  ---Turn down the volume of every file in the window. Each volume goes down from its own level.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down(args) end

  ---**Set Volume in Window**
  ---
  ---Set the volume of every file in the window. If the volume is more than 0, also unmute the files.
  ---@param args plays.window.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Window**
  ---
  ---Play the next audio track of every file in the window. From the last track, go to the first.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Audio Track in Window**
  ---
  ---Play the previous audio track of every file in the window. From the first track, go to the last.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Audio Track in Window**
  ---
  ---Play an audio track in every file in the window that has that track.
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
  ---@class plays.window.audio.dialogue_boost
  local node = {}

  ---**Dialogue Boost in Window**
  ---
  ---Make the center channel louder in every file in the window that has one, unless it is louder in all of them. If it is, play it as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Dialogue Boost in Window**
  ---
  ---Make the center channel louder in every file in the window that has one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Dialogue Boost in Window**
  ---
  ---Play the center channel of every file in the window as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.audio.equalizer
  local node = {}

  ---**Equalizer in Window**
  ---
  ---Turn on the equalizer of every file in the window, unless it is on for all of them. If it is, turn it off.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Equalizer in Window**
  ---
  ---Change the sound of every file in the window as the bands of its equalizer say.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Equalizer in Window**
  ---
  ---Play every file in the window without the equalizer.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Equalizer as in Settings in Window**
  ---
  ---Play every file in the window with the equalizer in Settings, and forget the bands of its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.use_settings(args) end

  ---**Equalizer Preset in Window**
  ---
  ---Set all bands of the equalizer of every file in the window as a preset says, and turn each equalizer on.
  ---@param args plays.window.audio.equalizer.set_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_preset(args) end

  ---**Equalizer Band in Window**
  ---
  ---Make one band of the sound of every file in the window louder or quieter, and turn each equalizer on.
  ---@param args plays.window.audio.equalizer.set_band.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_band(args) end
end

do
  ---@class plays.window.audio.mute
  local node = {}

  ---**Mute/Unmute in Window**
  ---
  ---If any of the files in the window plays its sound, mute them all. If not, unmute them all.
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
  ---@class plays.window.audio.night_mode
  local node = {}

  ---**Night Mode in Window**
  ---
  ---Turn on night mode for every file in the window, unless it is on for all of them. If it is, turn it off.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Night Mode in Window**
  ---
  ---Make the loud parts quieter and the quiet parts louder in every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Night Mode in Window**
  ---
  ---Play the loud and the quiet parts of every file in the window as they are.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.audio.same_loudness
  local node = {}

  ---**Same Loudness in Window**
  ---
  ---Play every file in the window at the same loudness, unless all of them play so. If they do, play them as loud as they are.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Same Loudness in Window**
  ---
  ---Play every file in the window at the same loudness.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Same Loudness in Window**
  ---
  ---Play every file in the window as loud as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.audio.skip_silence
  local node = {}

  ---**Skip Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window faster, unless they are faster in all of them. If they are, play them as long as they are.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Skipping Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window faster.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop Skipping Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window as long as they are.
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
  ---Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it, or hide them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Controls in Window**
  ---
  ---Hide the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---**Fit or Fill in Window**
  ---
  ---Fit the whole picture of every file in the window in its block, or fill each block with its picture and crop the edges.
  ---@class plays.window.fit
  ---@overload fun(args: plays.window.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Window**
  ---
  ---Fill every block in the window with its picture and crop the edges, unless all blocks do so already. If they do, show each picture whole.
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
  ---Keep player windows above other apps' windows, unless they float on top already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Floating on Top**
  ---
  ---Stop keeping player windows above other apps' windows, unless they float on top while a file in them plays.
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
  ---Keep player windows above other apps' windows while a file in them plays, unless they do so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Floating on Top While Playing**
  ---
  ---Stop keeping player windows above other apps' windows while a file in them plays, unless they always float on top.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.window.full_screen
  local node = {}

  ---**Full Screen**
  ---
  ---Show the window full screen, or show it as it was before.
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
  ---Give the window another number, from 1. ⌥⌘1 to ⌥⌘9 go to windows by these numbers, and the windows between move up or down by one.
  ---@class plays.window.move
  ---@overload fun(args: plays.window.move.Args): true?, string?
  local node = {}

  ---**Move Window Backward**
  ---
  ---Give the window the number before its own. The window with that number takes its old number.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.backward(args) end

  ---**Move Window Forward**
  ---
  ---Give the window the number after its own. The window with that number takes its old number.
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
  ---Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it, or hide them. Notes on what is wrong still show.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Notes in Window**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Notes in Window**
  ---
  ---Hide notes on what a shortcut changed over each block in the window and blocks opened in it. Notes on what is wrong still show.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.window.playback
  ---@field ab_loop plays.window.playback.ab_loop
  ---@field loop plays.window.playback.loop
  local node = {}

  ---**Play/Pause in Window**
  ---
  ---If any of the files in the window plays, pause them all. If not, play them all.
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
  ---Play every file in the window from a time in the file.
  ---@param args plays.window.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek to Percent in Window**
  ---
  ---Play every file in the window from a part of the way through it. A stream of no known length shows a note and does not seek.
  ---@param args plays.window.playback.seek_to_percent.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_to_percent(args) end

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
  ---Play every file in the window from the start of its chapter. If a file is near the start of its chapter, play it from the start of the chapter before.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter(args) end

  ---**Go to Chapter in Window**
  ---
  ---Play each file in the window that has the chapter, from the start of that chapter.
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
  ---For every file in the window, play the file before it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file(args) end

  ---**Next File in Window**
  ---
  ---For every file in the window, play the file after it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file(args) end

  ---**Play File Instead in Window**
  ---
  ---Play another file instead of every file in the window. In each block, the new file plays at the volume of the old file, muted and looping as the old file is. It plays in the languages picked in the old file, and with the delays of the old file, unless it has delays of its own. If the old file plays, the new file plays too.
  ---@param args plays.window.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Window**
  ---
  ---Play every file in the window at the next higher speed from its current one, with its sound at the same pitch.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster(args) end

  ---**Slower in Window**
  ---
  ---Play every file in the window at the next lower speed from its current one, with its sound at the same pitch.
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
  ---Play every file in the window faster or slower, with its sound at the same pitch.
  ---@param args plays.window.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.window.playback.ab_loop
  local node = {}

  ---**A-B Loop in Window**
  ---
  ---Repeat the part between A and B of every file in the window, unless all files with both points do so already. If they do, play them all on past B. A file without both points shows a note and does not repeat.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start A-B Loop in Window**
  ---
  ---Repeat the part between A and B of every file in the window. A file without both points shows a note and does not repeat.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Stop A-B Loop in Window**
  ---
  ---Play every file in the window on past B. The points stay.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end

  ---**Set A-B Loop Start in Window**
  ---
  ---Set where the part between A and B starts (A) in every file in the window. A file whose B is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.window.playback.ab_loop.set_a.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_a(args) end

  ---**Set A-B Loop End in Window**
  ---
  ---Set where the part between A and B ends (B) in every file in the window. A file whose A is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.window.playback.ab_loop.set_b.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_b(args) end

  ---**Clear A-B Loop in Window**
  ---
  ---Clear both points of the A-B loop of every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear(args) end
end

do
  ---@class plays.window.playback.loop
  local node = {}

  ---**Loop in Window**
  ---
  ---Play every file in the window again from the start at its end, unless all of them loop already. If they do, stop them all at their end.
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
  ---Show the next subtitles of every file in the window. After the last subtitles, show none.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Subtitles in Window**
  ---
  ---Show the previous subtitles of every file in the window. If none show, show the last subtitles.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Subtitles in Window**
  ---
  ---Show subtitles in every file in the window that has them, or show none.
  ---@param args? plays.window.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Window**
  ---
  ---If each of the files in the window that has subtitles shows them, hide the subtitles in all of them. If not, show the subtitles in all of them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Subtitles in Window**
  ---
  ---Show the hidden subtitles, or the first subtitles, of every file in the window.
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
  ---If each of the files in the window shows all events of its bitmap subtitles, show only the forced events in all of them. If not, show all events in each one.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles that show in every file in the window.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show All Subtitles in Window**
  ---
  ---Show all events of the bitmap subtitles that show in every file in the window.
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
  ---Show the file's name and buttons at the top of each block in the window, and of blocks opened in it, or hide them.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and of blocks opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Top Bar in Window**
  ---
  ---Hide the file's name and buttons at the top of each block in the window, and of blocks opened in it.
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
  ---Show the reel over each block in the window, and over blocks opened in it, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Switcher in Window**
  ---
  ---Show the reel over each block in the window, and over blocks opened in it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide Switcher in Window**
  ---
  ---Pick without the reel in each block in the window, and in blocks opened in it.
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
  ---If the window shows any panel over the video, hide every panel over the video in each of its blocks. If not, show them all.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show All in Window**
  ---
  ---Show every panel over the video in each block in the window, and in blocks opened in it.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window, and in blocks opened in it.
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
  ---Show the next video track of every file in the window. From the last track, go to the first track.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track(args) end

  ---**Previous Video Track in Window**
  ---
  ---Show the previous video track of every file in the window. From the first track, go to the last track.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track(args) end

  ---**Pick Video Track in Window**
  ---
  ---Show a video track in every file in the window that has that track.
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
  ---Turn the picture of every file in the window upside down as a mirror image.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically(args) end

  ---**Next Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its next aspect ratio. From the last one, go to the aspect ratio of the file.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio(args) end

  ---**Previous Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its previous aspect ratio. From the first one, go to the aspect ratio of the file.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio(args) end

  ---**Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at an aspect ratio, or at the aspect ratio of the file.
  ---@param args? plays.window.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Window**
  ---
  ---Crop the picture of every file in the window to its next shape. From the last shape, remove the crop.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop(args) end

  ---**Previous Crop in Window**
  ---
  ---Crop the picture of every file in the window to its previous shape. From the first shape, remove the crop.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop(args) end

  ---**Crop in Window**
  ---
  ---Crop the picture of every file in the window to a shape, or remove the crop.
  ---@param args? plays.window.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Next Projection in Window**
  ---
  ---Show the picture of every file in the window with its next projection of 360° video.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_projection(args) end

  ---**Previous Projection in Window**
  ---
  ---Show the picture of every file in the window with its previous projection of 360° video.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_projection(args) end

  ---**Projection in Window**
  ---
  ---Look around in every file in the window as 360° or 180° video, or show the pictures flat.
  ---@param args? plays.window.video.set_projection.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_projection(args) end

  ---**Next Color Format in Window**
  ---
  ---Read the colors of every video in the window as the next format.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_color_format(args) end

  ---**Previous Color Format in Window**
  ---
  ---Read the colors of every video in the window as the previous format.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_color_format(args) end

  ---**Color Format in Window**
  ---
  ---Say how the colors of every video in the window are coded, in place of what the files say.
  ---@param args? plays.window.video.set_color_format.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_color_format(args) end

  ---**Reset Picture in Window**
  ---
  ---Show the picture of every file in the window as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its block or fill the block, as Settings say.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture(args) end

  ---**Zoom In in Window**
  ---
  ---Make the picture of every file in the window larger.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_in(args) end

  ---**Zoom Out in Window**
  ---
  ---Make each zoomed picture in the window smaller, until it fits its block again.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_out(args) end

  ---**Zoom in Window**
  ---
  ---Set how large the picture of every file in the window is.
  ---@param args plays.window.video.set_zoom.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_zoom(args) end

  ---**Reset Zoom in Window**
  ---
  ---Show the picture of every file in the window without a zoom.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_zoom(args) end

  ---**Look Left in Window**
  ---
  ---Show more of each zoomed picture in the window towards the left, and turn the view of 360° video that way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_left(args) end

  ---**Look Right in Window**
  ---
  ---Show more of each zoomed picture in the window towards the right, and turn the view of 360° video that way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_right(args) end

  ---**Look Up in Window**
  ---
  ---Show more of each zoomed picture in the window towards the top, and turn the view of 360° video that way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_up(args) end

  ---**Look Down in Window**
  ---
  ---Show more of each zoomed picture in the window towards the bottom, and turn the view of 360° video that way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_down(args) end

  ---**Look to the Front in Window**
  ---
  ---Turn the view of every 360° video in the window back to the front, and show the middle of each zoomed picture.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_to_front(args) end

  ---**Take Screenshot in Window**
  ---
  ---Save the frame that shows now in every file in the window as a file, and tell where each file is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot(args) end

  ---**Next Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen with its next curve.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping(args) end

  ---**Previous Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen with its previous curve.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping(args) end

  ---**Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen. Use the curves that its video has, or one of the curves in Plays.
  ---@param args plays.window.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Window**
  ---
  ---Scale up the picture of every file in the window the next way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling(args) end

  ---**Previous Upscaling in Window**
  ---
  ---Scale up the picture of every file in the window the previous way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling(args) end

  ---**Upscaling in Window**
  ---
  ---When a picture in the window shows larger than its video, scale it up smoothly, or show each video pixel as a block.
  ---@param args plays.window.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window the next way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking(args) end

  ---**Previous Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window the previous way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking(args) end

  ---**Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window: lightly, strongly, or not at all.
  ---@param args plays.window.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end

  ---**Next Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window the next way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_debanding(args) end

  ---**Previous Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window the previous way.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_debanding(args) end

  ---**Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window: lightly, strongly, or not at all.
  ---@param args plays.window.video.set_debanding.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_debanding(args) end
end

do
  ---@class plays.window.video.deinterlace
  local node = {}

  ---**Deinterlace in Window**
  ---
  ---Show the video of every file in the window as one frame for each field, unless all files show it that way already. If they do, show each frame as it is.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Start Deinterlacing in Window**
  ---
  ---Show the video of every file in the window as one frame for each field.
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
  ---Show only the window's video, or show the rest again. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar, and gets that height back with the rest.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle(args) end

  ---**Show Video Only**
  ---
  ---Show only the window's video, unless it does so already. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on(args) end

  ---**Show More Than Video**
  ---
  ---After Video Only, show the panels over the window's video, its own buttons as they are set to show, and any toolbar again. The window gets back the height that the toolbar took.
  ---@param args? plays.OnWindow
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off(args) end
end

do
  ---@class plays.Block.audio
  ---@field dialogue_boost plays.Block.audio.dialogue_boost
  ---@field equalizer plays.Block.audio.equalizer
  ---@field mute plays.Block.audio.mute
  ---@field night_mode plays.Block.audio.night_mode
  ---@field same_loudness plays.Block.audio.same_loudness
  ---@field skip_silence plays.Block.audio.skip_silence
  local node = {}

  ---**Volume Up**
  ---
  ---Turn up the volume of the block, and unmute it. The volume goes up to the maximum volume, which you set in Settings. Above 100%, loud moments are limited so that they do not distort.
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
  ---Set the volume of the block. If the volume is more than the maximum volume, which you set in Settings, the block gets the maximum volume. If the volume is more than 0, also unmute the block.
  ---@param args plays.Block.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track**
  ---
  ---Play the next audio track of the file. From the last track, go to the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track**
  ---
  ---Play the previous audio track of the file. From the first track, go to the last.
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
  ---Play the sound of another file with the picture of this file. The other file can have any name and be in any folder. Its sound is a new track after the tracks of the file, and Plays picks it. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.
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
  ---@class plays.Block.audio.dialogue_boost
  local node = {}

  ---**Dialogue Boost**
  ---
  ---Make the center channel louder, where films have most of their dialogue, or play it as it is. This is for sound with a center channel, such as 5.1 or 7.1. Plays keeps this with the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Dialogue Boost**
  ---
  ---Make the center channel louder, where films have most of their dialogue, unless it is louder already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Dialogue Boost**
  ---
  ---Play the center channel as it is, unless it plays that way already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.audio.equalizer
  ---@field window plays.Block.audio.equalizer.window
  local node = {}

  ---**Equalizer**
  ---
  ---Change the sound as the bands of the equalizer say, or play it as it is, also without the equalizer in Settings. Plays keeps the bands with the file, also while the equalizer is off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Equalizer**
  ---
  ---Change the sound as the bands of the equalizer say, unless it is on already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Equalizer**
  ---
  ---Play the sound without the equalizer, unless it is off already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Equalizer as in Settings**
  ---
  ---Play the block with the equalizer in Settings, and forget the bands of its own. A block does so until you change its equalizer.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.use_settings() end

  ---**Equalizer Preset**
  ---
  ---Set all bands of the block's equalizer as a preset says, and turn it on. The block then no longer uses the equalizer in Settings.
  ---@param args plays.Block.audio.equalizer.set_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_preset(args) end

  ---**Equalizer Band**
  ---
  ---Make one band of the sound louder or quieter, and turn the block's equalizer on. The block then no longer uses the equalizer in Settings.
  ---@param args plays.Block.audio.equalizer.set_band.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_band(args) end

  ---**Save Equalizer Preset**
  ---
  ---Save the bands of the equalizer as a preset. This replaces the preset with the same name.
  ---@param args plays.Block.audio.equalizer.save_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.save_preset(args) end

  ---**Load Equalizer Preset…**
  ---
  ---Copy the preset in a file to your presets, set all bands of the equalizer as it says, and turn the equalizer on. The file can be one of Equalizer APO, whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json). With no path, Plays asks for one.
  ---@param args? plays.Block.audio.equalizer.load_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.load_preset(args) end
end

do
  ---@class plays.Block.audio.equalizer.window
  local node = {}

  ---**Show/Hide Equalizer Window**
  ---
  ---Show the block's equalizer window beside the window that the block is in, or close it. There you can set each band, and pick, save, load and delete presets.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Equalizer Window**
  ---
  ---Show the block's equalizer window beside the window that the block is in. There you can set each band, and pick, save, load and delete presets. If it is open already, it comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Close Equalizer Window**
  ---
  ---Close the block's equalizer window, unless it is closed already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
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
  ---Mute the block, unless it is muted already.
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
  ---@class plays.Block.audio.night_mode
  local node = {}

  ---**Night Mode**
  ---
  ---Make the loud parts of the sound quieter and the quiet parts louder, or play them as they are. Plays keeps this with the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Night Mode**
  ---
  ---Make the loud parts of the sound quieter and the quiet parts louder, unless they are already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Night Mode**
  ---
  ---Play the loud and the quiet parts of the sound as they are, unless they play that way already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.audio.same_loudness
  local node = {}

  ---**Same Loudness**
  ---
  ---Play every file at the same loudness, or as loud as it is. Plays takes the loudness from the ReplayGain or R128 tags of a file, or else measures it, and keeps this with the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Same Loudness**
  ---
  ---Play every file at the same loudness, unless they play so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Same Loudness**
  ---
  ---Play every file as loud as it is, unless they play so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.audio.skip_silence
  local node = {}

  ---**Skip Silence**
  ---
  ---Play the pauses in the sound at 4 times the speed, with the picture, or play them as long as they are. A pause is at least half a second long. This is not for live streams, and a cast device plays all pauses as long as they are. Plays keeps this with the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Skipping Silence**
  ---
  ---Play the pauses in the sound at 4 times the speed, with the picture, unless they play so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Skipping Silence**
  ---
  ---Play the pauses in the sound as long as they are, unless they play so already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.cast
  local node = {}

  ---**Play On**
  ---
  ---Play the block on a TV or speaker that Plays found on the network, from its current position. A paused block starts to play there, and one that ended plays from its start. A Roon Server that Plays is not enabled in asks its user to enable Plays first.
  ---@param args plays.Block.cast.to.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.to(args) end

  ---**Play Here**
  ---
  ---Stop casting the block, and play it here from the position that the device reached. A block that was paused before the cast stays paused if the device did not play it yet.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop() end

  ---**Pair and Play On**
  ---
  ---Pair with a TV that shows a PIN for you to type, such as an Apple TV, or that asks for its password. Then play the block on it.
  ---@param args plays.Block.cast.pair.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pair(args) end

  ---**Trust and Play On**
  ---
  ---Ask whether to trust a Chromecast or another Cast device that shows another certificate than when Plays last played on it. If you trust it, play the block on it.
  ---@param args plays.Block.cast.trust.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.trust(args) end
end

do
  ---@class plays.Block.console
  ---@field window plays.Block.console.window
  local node = {}

  ---**Show/Hide Console**
  ---
  ---Show the console over the block's picture, or hide it. The console tells what the file is and how it plays.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Console**
  ---
  ---Show the console over the block's picture, unless it shows already. The console tells what the file is and how it plays.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Console**
  ---
  ---Hide the console, which tells what the block's file is and how it plays, unless it is hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.console.window
  local node = {}

  ---**Show/Hide Console Window**
  ---
  ---Show the block's console window beside the window that the block is in, or close it. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Console Window**
  ---
  ---Show the block's console window beside the window that the block is in. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays. If it is open already, it comes to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Close Console Window**
  ---
  ---Close the block's console window, unless it is closed already.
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
  ---Hide the seek bar and buttons at the bottom of the block, unless they are hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Fit or Fill**
  ---
  ---Fit the whole picture in the block, or fill the block with the picture and crop its edges.
  ---@class plays.Block.fit
  ---@overload fun(args: plays.Block.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill**
  ---
  ---If the block shows the whole picture, fill the block with it and crop its edges. If not, show the whole picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.Block.float
  local node = {}

  ---**Float Block**
  ---
  ---Float the block over the other blocks in its window, or put it back among them. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Floating Block**
  ---
  ---Float the block over the other blocks in its window, unless it floats already. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Floating Block**
  ---
  ---Put the block back among the other blocks in its window, unless it is there already. It goes to the place it had if they did not move since.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Set Floating Block Size**
  ---
  ---Set how big the block floats, in percent of its window. A block that does not float starts to. It is at least 160 points wide and 90 points high.
  ---@param args plays.Block.float.set_size.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_size(args) end

  ---**Set Floating Block Position**
  ---
  ---Set where the block floats in its window. A block that does not float starts to. A block in a corner stays in the corner as the window changes size.
  ---@param args plays.Block.float.set_position.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_position(args) end
end

do
  ---@class plays.Block.notes
  local node = {}

  ---**Show/Hide Notes**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over the block, or hide them. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over the block, unless they show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes**
  ---
  ---Hide notes on what a shortcut changed over the block, unless they are hidden already. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.output
  local node = {}

  ---**Block Output Device**
  ---
  ---Play the sound of the block through its own output, or through the output of the app again.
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
  ---Play the block in a small window that floats above the windows of every app, or in its block again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Enter Picture in Picture**
  ---
  ---Play the block in a small window that floats above the windows of every app, unless it plays there already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Exit Picture in Picture**
  ---
  ---Play the block in its block again, unless it plays there already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.playback
  ---@field ab_loop plays.Block.playback.ab_loop
  ---@field loop plays.Block.playback.loop
  local node = {}

  ---**Play/Pause**
  ---
  ---If the block plays, pause it. If not, play it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_pause() end

  ---**Play**
  ---
  ---Play the block, unless it plays already. If it played to its end, play it from the start, or from A if its A-B loop is set.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play() end

  ---**Pause**
  ---
  ---Pause the block, unless it is paused already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.pause() end

  ---**Seek To**
  ---
  ---Play from a time in the file, here or on the device that it is cast to.
  ---@param args plays.Block.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek to Percent**
  ---
  ---Play from a part of the way through the file, as its seek bar has it there, here or on the device that it is cast to. The keys 1 to 9 seek to 10% to 90%. A stream of no known length shows a note and does not seek.
  ---@param args plays.Block.playback.seek_to_percent.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_to_percent(args) end

  ---**Seek Forward**
  ---
  ---Skip ahead by the seek step set in Settings.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_forward() end

  ---**Seek Backward**
  ---
  ---Skip back by the seek step set in Settings. If the subtitles are off, one or two skips back show them for twice that time, unless Settings say otherwise.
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
  ---Play from the start of this chapter. If the file is near the start of this chapter, play from the start of the chapter before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Skip Intro or Credits**
  ---
  ---Skip past the intro or the credits that play, as the chapters mark them. In the credits that end a video, or in its last seconds while the countdown to it shows, play its next episode instead. That is the file after it in its playlist, or else the file in its folder with a number one higher.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.skip() end

  ---**Stay on This File**
  ---
  ---Stop at the end of the file instead of going on to the next file in its playlist or its next episode. The cross on the countdown does the same. In the last seconds, Next Episode shows instead, so that you can play it by hand. This applies to this file only.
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
  ---If a live stream plays behind, play it from where the stream is now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_live() end

  ---**Previous File**
  ---
  ---Play the file before this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File**
  ---
  ---Play the file after this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead**
  ---
  ---Play another file in the block instead, for example a file in its folder. The new file plays at the same volume, muted and looping as this file is. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own. If this file plays, the new file plays too.
  ---@param args plays.Block.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Save Clip…**
  ---
  ---Save the part of the file or the stream between A and B as a file of its own, with all its sound and subtitle tracks. The A-B loop can be on or off. A clip is a copy, or it is exact. A copy has the quality of the file, but its video can start only at certain frames, so it can start before A. An exact clip starts at A and ends at B, and has your changes to the picture. For that, Plays encodes its video again, which needs a hardware encoder. With no path, Plays asks for all that you do not give. Plays gets the part of a stream from its server again. Of a live stream, you can save what Plays recorded, or what the server keeps. It fails if a point is not set, if the server does not send the whole part, for a live stream that nobody keeps, and while another clip of the block is saved.
  ---@param args? plays.Block.playback.save_clip.Args
  ---@return plays.block.playback.save_clip.Result? result {path, from, to, left_out} or null: the clip, which Plays sends once it is saved, or null if you cancel it. The times are in seconds from the start of the file, or from where a live stream was opened. `left_out` is the number of tracks that the format of the clip cannot hold.
  ---@return string? why Why not, if it failed.
  function node.save_clip(args) end

  ---**Stop Saving Clip**
  ---
  ---Stop saving the block's clip. Nothing is left of its file. It fails if no clip is being saved.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.stop_clip() end

  ---**Faster**
  ---
  ---Play the block at the next higher speed, with its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower**
  ---
  ---Play the block at the next lower speed, with its sound at the same pitch.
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
  ---Play the block faster or slower, with its sound at the same pitch.
  ---@param args plays.Block.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end

  ---**Sync All to This Block**
  ---
  ---Bring every file in every window to the same time as the block, and make each play or pause as the block does.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.sync_all() end
end

do
  ---@class plays.Block.playback.ab_loop
  local node = {}

  ---**A-B Loop**
  ---
  ---Repeat the part of the file between two points, A and B, or play on past B. The points stay either way. It fails if a point is not set, and for a live stream.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start A-B Loop**
  ---
  ---Repeat the part of the file between A and B, unless it repeats already. Each time the file plays to B, it goes back to A. A seek past B plays on from there, until the file is before B again. It fails if a point is not set, and for a live stream.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop A-B Loop**
  ---
  ---Play the file on past B, unless it does so already. The points stay.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Set A-B Loop Start**
  ---
  ---Set where the part between A and B starts (A). If A is then after B, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if A is less than 0.1 seconds from B, and for a cast of a live stream.
  ---@param args? plays.Block.playback.ab_loop.set_a.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_a(args) end

  ---**Set A-B Loop End**
  ---
  ---Set where the part between A and B ends (B). If B is then before A, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if B is less than 0.1 seconds from A, and for a cast of a live stream.
  ---@param args? plays.Block.playback.ab_loop.set_b.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_b(args) end

  ---**Clear A-B Loop**
  ---
  ---Clear both points of the A-B loop, which also turns it off. The file plays on from where it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear() end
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
  ---Play the file again from the start at its end, unless it loops already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Looping**
  ---
  ---Stop the file at its end, unless it stops there already.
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
  ---List the files that the block plays one after another. This is its playlist, or the one file that it plays.
  ---@return plays.block.playlist.ls.Result? result {items: [{number, title, file, url}], playing, next}: the files in order. Each item has its place from 1, its name, and its path or the URL of its stream, with null for the other. A URL has no user, password or query. The playing field is the place of the file that plays now. If that file was taken out of the playlist as it played, it is null. The next field is the place of the file that plays next, and it is null at the end. Without a playlist, items has only the file that plays.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Play from Playlist**
  ---
  ---Play the file at a place in the block's playlist instead of this one. If this one plays, the new one plays too. It gets the languages picked in this one and the delays of this one, unless it has its own. If the block plays it already, nothing happens.
  ---@param args plays.Block.playlist.play.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play(args) end

  ---**Move in Playlist**
  ---
  ---Move files in the block's playlist to another place. They go together and keep their order.
  ---@param args plays.Block.playlist.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Add to Playlist…**
  ---
  ---Add files, the media files in folders, the files that playlist files list, and streams to the block's playlist. A block that plays one file alone plays them after it. With no paths, Plays asks for them.
  ---@param args? plays.Block.playlist.add.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add(args) end

  ---**Add URLs to Playlist…**
  ---
  ---Type or paste what to add to the block's playlist, in a sheet over its playlist window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. The window opens if it is closed. To add them without the sheet, give them to block.playlist.add.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_urls() end

  ---**Take Out of Playlist**
  ---
  ---Take files out of the block's playlist. If one is the file that plays, it plays on outside the playlist. Once it ends, the playlist goes on from its first file.
  ---@param args plays.Block.playlist.remove.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.remove(args) end

  ---**Show Playlist Files**
  ---
  ---Show files of the block's playlist in the file manager of the system. Streams have no file to show.
  ---@param args plays.Block.playlist.reveal.Args
  ---@return any? result The paths of the files that it showed.
  ---@return string? why Why not, if it failed.
  function node.reveal(args) end

  ---**Copy Playlist Paths and URLs**
  ---
  ---Copy the path of each file and the URL of each stream in the block's playlist, one a line.
  ---@param args? plays.Block.playlist.copy.Args
  ---@return any? result The text that it copied.
  ---@return string? why Why not, if it failed.
  function node.copy(args) end

  ---**Save Playlist…**
  ---
  ---Save the block's playlist, or the one file that it plays, as an M3U playlist file to open later. A file on the same disk is kept by its path from the folder of the playlist file. A stream is kept by its URL. With no path, Plays asks where to save it.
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
  ---Show the files that the block plays one after another in a separate window beside its own window, or close that window. There, you can play a file, move files, add files, take them out and save them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Playlist Window**
  ---
  ---Show the files that the block plays one after another in a separate window beside its own window. If that window is open already, bring it to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Close Playlist Window**
  ---
  ---Close the block's playlist window, unless it is closed already.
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
  ---Show the next subtitles of the file. After the last subtitles, show none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles**
  ---
  ---Show the previous subtitles of the file. If none show, show the last subtitles.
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
  ---Show the subtitles of another file. The other file can have any name and be in any folder. Its subtitles are a new track after the tracks of the file, and Plays picks it. Plays names the track from the name of the file, as it does for subtitle files beside a file. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.
  ---@param args? plays.Block.subtitles.add_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.add_file(args) end

  ---**Show/Hide Subtitles**
  ---
  ---Hide the subtitles that show, or show the hidden ones.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles**
  ---
  ---Show the hidden subtitles, or the first subtitles of the file, unless some show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Subtitles**
  ---
  ---Hide the subtitles that show, unless none show.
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
  ---Show the block's subtitles at their own times again, as they are timed and with no delay.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_delay() end

  ---**Sync Subtitles to Sound**
  ---
  ---Fit the subtitles that show in the block to the speech in its sound. If they were timed for a video of another frame rate, Plays speeds them up or slows them down. Then Plays moves them later or earlier by as much as they are off, as their delay. Plays listens to all of the sound, which takes a while. This works for the subtitles of a file, not of a stream, and not for captions. Reset Subtitle Delay puts them back.
  ---@return plays.block.subtitles.sync.Result? result {speed: {from, to} or null, delay}: the new timing of the subtitles, which Plays sends once it is done. The speed has the frame rate that they were timed for and the frame rate of the video. It is null for subtitles shown as they are timed. The delay is in seconds.
  ---@return string? why Why not, if it failed.
  function node.sync() end
end

do
  ---@class plays.Block.subtitles.forced
  local node = {}

  ---**Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles that show, such as the foreign lines of a film, or show all events again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only**
  ---
  ---Show only the forced events of the bitmap subtitles that show, unless only those show already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles**
  ---
  ---Show all events of the bitmap subtitles that show, unless all show already.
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
  ---Hide the file's name and buttons at the top of the block, unless they are hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.track_switcher
  local node = {}

  ---**Show/Hide Switcher**
  ---
  ---Show the reel over the block, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher**
  ---
  ---Show the reel over the block, unless it shows already. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher**
  ---
  ---Pick without the reel over the block, unless it is hidden already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Block.ui
  local node = {}

  ---**Show/Hide All**
  ---
  ---If any panel shows over the block's video, hide every panel. If not, show every panel.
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
  ---Show the next video track of the file. From the last track, go to the first track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track**
  ---
  ---Show the previous video track of the file. From the first track, go to the last track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track**
  ---
  ---Show one of the video tracks of the file.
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
  ---Turn the picture upside down as a mirror image.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio**
  ---
  ---Show the picture at the next aspect ratio. From the last one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio**
  ---
  ---Show the picture at the previous aspect ratio. From the first one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio**
  ---
  ---Show the picture at an aspect ratio, or at the aspect ratio of the file.
  ---@param args? plays.Block.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop**
  ---
  ---Crop the picture to the next shape. From the last shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop**
  ---
  ---Crop the picture to the previous shape. From the first shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop**
  ---
  ---Crop the picture to a shape, or remove the crop.
  ---@param args? plays.Block.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Next Projection**
  ---
  ---Show the picture with the next projection of 360° video. From the last one, go to what the file says, then to a flat picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_projection() end

  ---**Previous Projection**
  ---
  ---Show the picture with the previous projection of 360° video. From a flat picture, go to what the file says, then to the last projection.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_projection() end

  ---**Projection**
  ---
  ---Look around in 360° or 180° video whose file does not name its projection, or show the picture flat. Drag the picture to turn the view. Plays keeps the projection with the file. A device that you cast to gets the file as it is, without the view.
  ---@param args? plays.Block.video.set_projection.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_projection(args) end

  ---**Next Color Format**
  ---
  ---Read the colors of the video as the next format. From the last one, go to what the file says, then to SDR.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_color_format() end

  ---**Previous Color Format**
  ---
  ---Read the colors of the video as the previous format. From SDR, go to what the file says, then to the last format.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_color_format() end

  ---**Color Format**
  ---
  ---Say how the colors of the video are coded, if the file does not say it or is wrong. Use it for an HDR video that looks gray, or for an SDR video that looks too bright. The file does not change. Plays keeps the choice for the file.
  ---@param args? plays.Block.video.set_color_format.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_color_format(args) end

  ---**Reset Picture**
  ---
  ---Show the picture as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in the block or fill the block, as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Zoom In**
  ---
  ---Make the picture larger. The block shows the middle part of it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_in() end

  ---**Zoom Out**
  ---
  ---Make a zoomed picture smaller, until it fits the block again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_out() end

  ---**Zoom**
  ---
  ---Set how large the picture is. The block shows the part that has room.
  ---@param args plays.Block.video.set_zoom.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_zoom(args) end

  ---**Reset Zoom**
  ---
  ---Show the picture without a zoom.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_zoom() end

  ---**Look Left**
  ---
  ---While the picture is zoomed, show more of it towards the left. In 360° video, turn the view that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_left() end

  ---**Look Right**
  ---
  ---While the picture is zoomed, show more of it towards the right. In 360° video, turn the view that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_right() end

  ---**Look Up**
  ---
  ---While the picture is zoomed, show more of it towards the top. In 360° video, turn the view that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_up() end

  ---**Look Down**
  ---
  ---While the picture is zoomed, show more of it towards the bottom. In 360° video, turn the view that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_down() end

  ---**Look to the Front**
  ---
  ---Turn the view of 360° video back to the front. While a flat picture is zoomed, show its middle.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_to_front() end

  ---**Take Screenshot**
  ---
  ---Save the frame that shows now as a file, and tell where the file is.
  ---@return plays.block.video.take_screenshot.Result? result {path}: the path of the file, which Plays sends once it is saved.
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Copy Screenshot**
  ---
  ---Copy the frame that shows now to the clipboard, without saving a file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.copy_screenshot() end

  ---**Next Tone Mapping**
  ---
  ---Fit HDR to the screen with the next curve: Auto, then each curve in Plays in turn.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping**
  ---
  ---Fit HDR to the screen with the previous curve: each curve in Plays in reverse order, then Auto.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping**
  ---
  ---Fit HDR to the screen with the curves that the video has, or with one of the curves in Plays.
  ---@param args plays.Block.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up the next way: smooth, sharp, then nearest, then smooth again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up the previous way: nearest, sharp, then smooth, then nearest again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling**
  ---
  ---When the picture shows larger than the video, scale it up smoothly, or show each video pixel as a block for pixel art.
  ---@param args plays.Block.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking**
  ---
  ---Smooth the edges of the blocks in the video the next way: off, light, then strong, then off again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking**
  ---
  ---Smooth the edges of the blocks in the video the previous way: strong, light, then off, then strong again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking**
  ---
  ---Smooth the edges of the blocks that older video shows at low bitrates: lightly, strongly, or not at all.
  ---@param args plays.Block.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end

  ---**Next Debanding**
  ---
  ---Smooth the bands in flat areas of the video the next way: off, light, then strong, then off again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_debanding() end

  ---**Previous Debanding**
  ---
  ---Smooth the bands in flat areas of the video the previous way: strong, light, then off, then strong again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_debanding() end

  ---**Debanding**
  ---
  ---Smooth the bands and patches that show in flat areas of the video, such as a sky: lightly, strongly, or not at all.
  ---@param args plays.Block.video.set_debanding.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_debanding(args) end
end

do
  ---@class plays.Block.video.deinterlace
  local node = {}

  ---**Deinterlace**
  ---
  ---Show video made for TV as one frame for each field, so that it moves without combed lines. Or show each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing**
  ---
  ---Show video made for TV as one frame for each field, unless it shows that way already.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Deinterlacing**
  ---
  ---Show each frame of the video as it is, unless it shows that way already.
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
  ---@field float plays.Block.float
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
  ---@overload fun(event: "float.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.float.on?, string?
  ---@overload fun(event: "float.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.float.off?, string?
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
  ---@overload fun(event: "playback.ab_loop.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop.on?, string?
  ---@overload fun(event: "playback.ab_loop.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop.off?, string?
  ---@overload fun(event: "playback.ab_loop_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.playback.ab_loop_changed?, string?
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
  ---@overload fun(event: "audio.night_mode.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.night_mode.on?, string?
  ---@overload fun(event: "audio.night_mode.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.night_mode.off?, string?
  ---@overload fun(event: "audio.dialogue_boost.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.dialogue_boost.on?, string?
  ---@overload fun(event: "audio.dialogue_boost.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.dialogue_boost.off?, string?
  ---@overload fun(event: "audio.same_loudness.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.same_loudness.on?, string?
  ---@overload fun(event: "audio.equalizer.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.on?, string?
  ---@overload fun(event: "audio.equalizer.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.off?, string?
  ---@overload fun(event: "audio.equalizer_changed", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer_changed?, string?
  ---@overload fun(event: "audio.equalizer.window.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.window.on?, string?
  ---@overload fun(event: "audio.equalizer.window.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.equalizer.window.off?, string?
  ---@overload fun(event: "audio.same_loudness.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.same_loudness.off?, string?
  ---@overload fun(event: "audio.skip_silence.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.skip_silence.on?, string?
  ---@overload fun(event: "audio.skip_silence.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.audio.skip_silence.off?, string?
  ---@overload fun(event: "subtitles.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.on?, string?
  ---@overload fun(event: "subtitles.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.off?, string?
  ---@overload fun(event: "subtitles.forced.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.on?, string?
  ---@overload fun(event: "subtitles.forced.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.subtitles.forced.off?, string?
  ---@overload fun(event: "video.deinterlace.on", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.on?, string?
  ---@overload fun(event: "video.deinterlace.off", filter?: plays.Filter, timeout?: number, mark?: integer): plays.Event.block.video.deinterlace.off?, string?
  function node.wait(event, filter, timeout, mark) end

  ---**Inspect Block**
  ---
  ---Tell all about the block: what it plays, where it is, and how it is set to play.
  ---@return plays.block.inspect.Result? result {as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, volume, muted, speed, behind_live, looping, ab_loop: {a, b, on} or null, tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, subtitle_speed: {from, to} or null, effects: {night_mode, dialogue_boost, same_loudness, equalizer: {on, bands}, skip_silence}, picture: {turns, mirrored, aspect_ratio, crop, fit, zoom, center: {x, y}, projection, color_format, facing: {yaw, pitch}, upscaling, deinterlace, deblocking, debanding, tone_mapping}, chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, stays, saving_clip}: the fields of block.ls, and the id and title of its window. Times are in seconds, and the duration is null for a live stream. The frame rate is in frames a second, or null for sound alone. `buffering` tells whether the block waits for data to play from. It does so just after it opens or seeks, or after a stream runs out of data. The volume is in percent, from 0 to 200. The speed is 1 at the file's own speed, as block.playback.set_speed takes it. `behind_live` is how many seconds a live stream plays behind its live edge, and null for a file. `ab_loop` gives the points of the A-B loop, each null if it is not set, and whether the loop is on. Without points, it is null. Tracks and chapters have numbers from 1. `picked` and `chapter` give the picked tracks and the chapter by number, or null. `forced_subtitles` tells whether the subtitles on screen show only their forced events. Delays are in seconds. `subtitle_speed` gives the frame rate that the subtitles were timed for, and the frame rate of the video. It is null for subtitles that play as timed. `effects` tells which sound effects are on (block.audio.night_mode.on, block.audio.dialogue_boost.on, block.audio.same_loudness.on, block.audio.equalizer.on, block.audio.skip_silence.on), and gives the gain of each band of the equalizer in decibels, also while it is off. `turns` counts quarter turns clockwise. `fit` is fit or fill, as block.fit takes it. `zoom` is in percent, as block.video.set_zoom takes it, and `center` is the point of the picture in the middle of the block, in percent of the picture. `projection` is as block.video.set_projection takes it, from the file if the user set none. `color_format` is as block.video.set_color_format takes it, or null if the block uses the label of the file. `facing` is where the view of 360° video looks, in degrees to the right and up from the front. `upscaling` is as block.video.set_upscaling takes it. `deinterlace` tells whether the block deinterlaces its video (block.video.deinterlace.on), `deblocking` is as block.video.set_deblocking takes it, `debanding` is as block.video.set_debanding takes it, and `tone_mapping` is as block.video.set_tone_mapping takes its curve. `output` is the output of its own that the block plays through. `visible` lists the panels over its video that it shows, from controls, top_bar, track_switcher and notes. `skip` gives Skip as its button shows it and as block.playback.skip does it. Its label is Skip Intro or Skip Credits, which skip to `to`. The label can also be Next Episode, with the seconds left in the countdown to it. `countdown` is null while it does not count down. `stays` tells whether going on to the next file is canceled (block.playback.stay). `saving_clip` is how much of a clip came from its stream, or then how much is saved, from 0 to 1, or null if neither goes on (block.playback.save_clip).
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**Go to Block**
  ---
  ---Put the block in front so that keys go to it, and bring its window to the front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus() end

  ---**Close Block**
  ---
  ---Close the block's file. The window stays open, and it is empty after its last file closes. If Settings let Plays keep running with no window open, the window closes with its last file. If the block is in front, the block that was in front or opened most recently before it comes in front.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close() end

  ---**Close Other Files**
  ---
  ---Close every file in the window except the block's file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others() end

  ---**Maximize Block**
  ---
  ---Fill the window with the block, or show every block again. If the block is the only one in its window, it fills the screen instead.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom() end

  ---**Rename Block…**
  ---
  ---Label the block. Its header shows the label in place of the file's name, and you can name the block by it. A blank label removes the label, and no label at all makes the window ask for one.
  ---@param args? plays.Block.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Move Block To**
  ---
  ---Put the block in another place in its window's grid. The blocks between move over. A block that floats then floats no longer.
  ---@param args plays.Block.move.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move(args) end

  ---**Put Block Beside**
  ---
  ---Put the block on one side of another block, in its window or another window. This splits the cell of that block, as dragging the block near an edge of that block does. From then on, the window keeps this arrangement: a file that opens in the window splits the cell of the last block along its longer side. After a block leaves, the other blocks take its room. Each block has a cell at least as big as every other block's cell, however often the blocks move. A block that floats then floats no longer, and none goes beside one that floats. If the block was the last in its window, that window closes.
  ---@param args plays.Block.place.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.place(args) end

  ---**Swap Block With**
  ---
  ---Put the block in the place of another block, and that block in its place, in its window or another window. If one of them floats, the other one floats in its place. Dragging the block onto the middle of the other block does the same.
  ---@param args plays.Block.swap.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.swap(args) end

  ---**Move Block to Window**
  ---
  ---Move the block to the last place in another window, where it continues to play. If the block was the last in its window, that window closes.
  ---@param args plays.Block.move_to_window.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.move_to_window(args) end

  ---**Move Block to New Window**
  ---
  ---Move the block to a window of its own beside this one, where it continues to play. If the block was the last in its window, that window closes.
  ---@return plays.block.move_to_new_window.Result? result {window}: the new window's id.
  ---@return string? why Why not, if it failed.
  function node.move_to_new_window() end

  ---**Copy File Path**
  ---
  ---Copy the path of the block's file, or the URL of its stream, and return it.
  ---@return any? result The copied path or URL.
  ---@return string? why Why not, if it failed.
  function node.copy_path() end

  ---**Copy Current Time**
  ---
  ---Copy the time of the block's file as its bar shows it, such as 1:23:45, and return it.
  ---@return any? result The copied time, such as 1:23:45.
  ---@return string? why Why not, if it failed.
  function node.copy_time() end

  ---**Show Panels**
  ---
  ---Show the named panels over the block's video, and hide the other panels.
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
---| "float.on"
---| "float.off"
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
---| "playback.ab_loop.on"
---| "playback.ab_loop.off"
---| "playback.ab_loop_changed"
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
---| "audio.night_mode.on"
---| "audio.night_mode.off"
---| "audio.dialogue_boost.on"
---| "audio.dialogue_boost.off"
---| "audio.same_loudness.on"
---| "audio.equalizer.on"
---| "audio.equalizer.off"
---| "audio.equalizer_changed"
---| "audio.equalizer.window.on"
---| "audio.equalizer.window.off"
---| "audio.same_loudness.off"
---| "audio.skip_silence.on"
---| "audio.skip_silence.off"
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
  ---Play files, the media files in folders, the files that playlist files list, and streams, in the named window or the window in front. If no window is open, open a new one. If Settings say to open in a new window, open a new one unless that window is empty. As Settings say, each plays in its own block, all play one after another in one block, or each plays in its own window. The files of a playlist file play one after another in one block. The first one to open in a window is in front there, and keys go to it.
  ---@param args plays.Window.app.open.Args
  ---@return plays.app.open.Result? result {window, blocks}: the id of the window that they open in, and the ids of the blocks made there, in order. If Plays found nothing to open, the list of blocks is empty. Plays sends this answer after it makes the blocks.
  ---@return string? why Why not, if it failed.
  function node.open(args) end
end

do
  ---@class plays.Window.audio
  ---@field dialogue_boost plays.Window.audio.dialogue_boost
  ---@field equalizer plays.Window.audio.equalizer
  ---@field mute plays.Window.audio.mute
  ---@field night_mode plays.Window.audio.night_mode
  ---@field same_loudness plays.Window.audio.same_loudness
  ---@field skip_silence plays.Window.audio.skip_silence
  local node = {}

  ---**Volume Up in Window**
  ---
  ---Turn up the volume of every file in the window, and unmute each one. Each volume goes up from its own level.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_up() end

  ---**Volume Down in Window**
  ---
  ---Turn down the volume of every file in the window. Each volume goes down from its own level.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.volume_down() end

  ---**Set Volume in Window**
  ---
  ---Set the volume of every file in the window. If the volume is more than 0, also unmute the files.
  ---@param args plays.Window.audio.set_volume.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_volume(args) end

  ---**Next Audio Track in Window**
  ---
  ---Play the next audio track of every file in the window. From the last track, go to the first.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Audio Track in Window**
  ---
  ---Play the previous audio track of every file in the window. From the first track, go to the last.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Audio Track in Window**
  ---
  ---Play an audio track in every file in the window that has that track.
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
  ---@class plays.Window.audio.dialogue_boost
  local node = {}

  ---**Dialogue Boost in Window**
  ---
  ---Make the center channel louder in every file in the window that has one, unless it is louder in all of them. If it is, play it as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Dialogue Boost in Window**
  ---
  ---Make the center channel louder in every file in the window that has one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Dialogue Boost in Window**
  ---
  ---Play the center channel of every file in the window as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.audio.equalizer
  local node = {}

  ---**Equalizer in Window**
  ---
  ---Turn on the equalizer of every file in the window, unless it is on for all of them. If it is, turn it off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Equalizer in Window**
  ---
  ---Change the sound of every file in the window as the bands of its equalizer say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Equalizer in Window**
  ---
  ---Play every file in the window without the equalizer.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Equalizer as in Settings in Window**
  ---
  ---Play every file in the window with the equalizer in Settings, and forget the bands of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.use_settings() end

  ---**Equalizer Preset in Window**
  ---
  ---Set all bands of the equalizer of every file in the window as a preset says, and turn each equalizer on.
  ---@param args plays.Window.audio.equalizer.set_preset.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_preset(args) end

  ---**Equalizer Band in Window**
  ---
  ---Make one band of the sound of every file in the window louder or quieter, and turn each equalizer on.
  ---@param args plays.Window.audio.equalizer.set_band.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_band(args) end
end

do
  ---@class plays.Window.audio.mute
  local node = {}

  ---**Mute/Unmute in Window**
  ---
  ---If any of the files in the window plays its sound, mute them all. If not, unmute them all.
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
  ---@class plays.Window.audio.night_mode
  local node = {}

  ---**Night Mode in Window**
  ---
  ---Turn on night mode for every file in the window, unless it is on for all of them. If it is, turn it off.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Night Mode in Window**
  ---
  ---Make the loud parts quieter and the quiet parts louder in every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Night Mode in Window**
  ---
  ---Play the loud and the quiet parts of every file in the window as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.audio.same_loudness
  local node = {}

  ---**Same Loudness in Window**
  ---
  ---Play every file in the window at the same loudness, unless all of them play so. If they do, play them as loud as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Same Loudness in Window**
  ---
  ---Play every file in the window at the same loudness.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Same Loudness in Window**
  ---
  ---Play every file in the window as loud as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.audio.skip_silence
  local node = {}

  ---**Skip Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window faster, unless they are faster in all of them. If they are, play them as long as they are.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Skipping Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window faster.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop Skipping Silence in Window**
  ---
  ---Play the pauses in the sound of every file in the window as long as they are.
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
  ---List the blocks in the window, in the order of the grid. Those that float come last.
  ---@return plays.block.ls.Item[]? result [{id, label, title, file, url, playing, opened, error, number, read, front, floating: {x, y, width, height} or null}]: for each block, its id, its label (or null) and the name of its file. Then the path of the file or the URL of the stream, and null for the other. The URL has no user, password or query. Then whether the block plays and whether its file opened. Then why it did not open or why it stopped playing, or null. If this is null and the file did not open yet, the file is still opening. Then its place from 1, its place from 1 as the blocks are read (as block.focus.number counts them), and whether keys go to it. Last, where it floats over the other blocks, or null. `x` and `y` are as block.float.set_position takes them, and `width` and `height` as block.float.set_size takes them. `height` is null for a block as tall as its picture.
  ---@return string? why Why not, if it failed.
  function node.ls() end

  ---**Close All Files**
  ---
  ---Close every file in the window. The window stays open and empty. If Settings let Plays keep running with no window open, the window closes too.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_all() end

  ---**Go Back One Block**
  ---
  ---Send keys to the block that you clicked or went to before the one that they go to now. Run it again to go to the one before that, and so on, until you do something else.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.back() end

  ---**Go to Recent Block**
  ---
  ---Send keys to the last block that you clicked or went to before the one that they go to now. Run it again to switch back.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.recent() end
end

do
  ---@class plays.Window.block.focus
  local node = {}

  ---**Focus Block to the Left**
  ---
  ---Send keys to the block to the left of the one that they go to now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left() end

  ---**Focus Block to the Right**
  ---
  ---Send keys to the block to the right of the one that they go to now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right() end

  ---**Focus Block Above**
  ---
  ---Send keys to the block above the one that they go to now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up() end

  ---**Focus Block Below**
  ---
  ---Send keys to the block below the one that they go to now.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down() end

  ---**Focus Previous Block**
  ---
  ---Send keys to the block before the one that they go to now. From the first block, keys go to the last one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous() end

  ---**Focus Next Block**
  ---
  ---Send keys to the block after the one that they go to now. From the last block, keys go to the first one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next() end

  ---**Focus Block by Number**
  ---
  ---Send keys to the block of a number, counted from 1 as the blocks are read: row by row from the top, each row from the left. ⌘1 to ⌘9 go to the first nine blocks.
  ---@param args plays.Window.block.focus.number.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.number(args) end
end

do
  ---@class plays.Window.block.move
  local node = {}

  ---**Move Block Left**
  ---
  ---Swap the block that keys go to with the one to its left. If it floats, move it to the middle of the window, or from there to the left edge.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.left() end

  ---**Move Block Right**
  ---
  ---Swap the block that keys go to with the one to its right. If it floats, move it to the middle of the window, or from there to the right edge.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.right() end

  ---**Move Block Up**
  ---
  ---Swap the block that keys go to with the one above it. If it floats, move it to the middle of the window, or from there to the top edge.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.up() end

  ---**Move Block Down**
  ---
  ---Swap the block that keys go to with the one below it. If it floats, move it to the middle of the window, or from there to the bottom edge.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.down() end
end

do
  ---@class plays.Window.controls
  local node = {}

  ---**Show/Hide Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Controls in Window**
  ---
  ---Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Controls in Window**
  ---
  ---Hide the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---**Fit or Fill in Window**
  ---
  ---Fit the whole picture of every file in the window in its block, or fill each block with its picture and crop the edges.
  ---@class plays.Window.fit
  ---@overload fun(args: plays.Window.fit.Args): true?, string?
  local node = {}

  ---**Fit/Fill in Window**
  ---
  ---Fill every block in the window with its picture and crop the edges, unless all blocks do so already. If they do, show each picture whole.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end
end

do
  ---@class plays.Window.full_screen
  local node = {}

  ---**Full Screen**
  ---
  ---Show the window full screen, or show it as it was before.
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
  ---Give the window another number, from 1. ⌥⌘1 to ⌥⌘9 go to windows by these numbers, and the windows between move up or down by one.
  ---@class plays.Window.move
  ---@overload fun(args: plays.Window.move.Args): true?, string?
  local node = {}

  ---**Move Window Backward**
  ---
  ---Give the window the number before its own. The window with that number takes its old number.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.backward() end

  ---**Move Window Forward**
  ---
  ---Give the window the number after its own. The window with that number takes its old number.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.forward() end
end

do
  ---@class plays.Window.notes
  local node = {}

  ---**Show/Hide Notes in Window**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it, or hide them. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Notes in Window**
  ---
  ---Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Notes in Window**
  ---
  ---Hide notes on what a shortcut changed over each block in the window and blocks opened in it. Notes on what is wrong still show.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.playback
  ---@field ab_loop plays.Window.playback.ab_loop
  ---@field loop plays.Window.playback.loop
  local node = {}

  ---**Play/Pause in Window**
  ---
  ---If any of the files in the window plays, pause them all. If not, play them all.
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
  ---Play every file in the window from a time in the file.
  ---@param args plays.Window.playback.seek.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek(args) end

  ---**Seek to Percent in Window**
  ---
  ---Play every file in the window from a part of the way through it. A stream of no known length shows a note and does not seek.
  ---@param args plays.Window.playback.seek_to_percent.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.seek_to_percent(args) end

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
  ---Play every file in the window from the start of its chapter. If a file is near the start of its chapter, play it from the start of the chapter before.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_chapter() end

  ---**Go to Chapter in Window**
  ---
  ---Play each file in the window that has the chapter, from the start of that chapter.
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
  ---For every file in the window, play the file before it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_file() end

  ---**Next File in Window**
  ---
  ---For every file in the window, play the file after it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_file() end

  ---**Play File Instead in Window**
  ---
  ---Play another file instead of every file in the window. In each block, the new file plays at the volume of the old file, muted and looping as the old file is. It plays in the languages picked in the old file, and with the delays of the old file, unless it has delays of its own. If the old file plays, the new file plays too.
  ---@param args plays.Window.playback.play_file.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.play_file(args) end

  ---**Faster in Window**
  ---
  ---Play every file in the window at the next higher speed from its current one, with its sound at the same pitch.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.faster() end

  ---**Slower in Window**
  ---
  ---Play every file in the window at the next lower speed from its current one, with its sound at the same pitch.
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
  ---Play every file in the window faster or slower, with its sound at the same pitch.
  ---@param args plays.Window.playback.set_speed.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_speed(args) end
end

do
  ---@class plays.Window.playback.ab_loop
  local node = {}

  ---**A-B Loop in Window**
  ---
  ---Repeat the part between A and B of every file in the window, unless all files with both points do so already. If they do, play them all on past B. A file without both points shows a note and does not repeat.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start A-B Loop in Window**
  ---
  ---Repeat the part between A and B of every file in the window. A file without both points shows a note and does not repeat.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Stop A-B Loop in Window**
  ---
  ---Play every file in the window on past B. The points stay.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end

  ---**Set A-B Loop Start in Window**
  ---
  ---Set where the part between A and B starts (A) in every file in the window. A file whose B is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.Window.playback.ab_loop.set_a.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_a(args) end

  ---**Set A-B Loop End in Window**
  ---
  ---Set where the part between A and B ends (B) in every file in the window. A file whose A is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.
  ---@param args? plays.Window.playback.ab_loop.set_b.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_b(args) end

  ---**Clear A-B Loop in Window**
  ---
  ---Clear both points of the A-B loop of every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.clear() end
end

do
  ---@class plays.Window.playback.loop
  local node = {}

  ---**Loop in Window**
  ---
  ---Play every file in the window again from the start at its end, unless all of them loop already. If they do, stop them all at their end.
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
  ---Show the next subtitles of every file in the window. After the last subtitles, show none.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Subtitles in Window**
  ---
  ---Show the previous subtitles of every file in the window. If none show, show the last subtitles.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Subtitles in Window**
  ---
  ---Show subtitles in every file in the window that has them, or show none.
  ---@param args? plays.Window.subtitles.select_track.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.select_track(args) end

  ---**Show/Hide Subtitles in Window**
  ---
  ---If each of the files in the window that has subtitles shows them, hide the subtitles in all of them. If not, show the subtitles in all of them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Subtitles in Window**
  ---
  ---Show the hidden subtitles, or the first subtitles, of every file in the window.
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
  ---If each of the files in the window shows all events of its bitmap subtitles, show only the forced events in all of them. If not, show all events in each one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Forced Subtitles Only in Window**
  ---
  ---Show only the forced events of the bitmap subtitles that show in every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show All Subtitles in Window**
  ---
  ---Show all events of the bitmap subtitles that show in every file in the window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.top_bar
  local node = {}

  ---**Show/Hide Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and of blocks opened in it, or hide them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Top Bar in Window**
  ---
  ---Show the file's name and buttons at the top of each block in the window, and of blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Top Bar in Window**
  ---
  ---Hide the file's name and buttons at the top of each block in the window, and of blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.track_switcher
  local node = {}

  ---**Show/Hide Switcher in Window**
  ---
  ---Show the reel over each block in the window, and over blocks opened in it, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Switcher in Window**
  ---
  ---Show the reel over each block in the window, and over blocks opened in it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide Switcher in Window**
  ---
  ---Pick without the reel in each block in the window, and in blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.off() end
end

do
  ---@class plays.Window.ui
  local node = {}

  ---**Show/Hide All in Window**
  ---
  ---If the window shows any panel over the video, hide every panel over the video in each of its blocks. If not, show them all.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show All in Window**
  ---
  ---Show every panel over the video in each block in the window, and in blocks opened in it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Hide All in Window**
  ---
  ---Hide every panel over the video in each block in the window, and in blocks opened in it.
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
  ---Show the next video track of every file in the window. From the last track, go to the first track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_track() end

  ---**Previous Video Track in Window**
  ---
  ---Show the previous video track of every file in the window. From the first track, go to the last track.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_track() end

  ---**Pick Video Track in Window**
  ---
  ---Show a video track in every file in the window that has that track.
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
  ---Turn the picture of every file in the window upside down as a mirror image.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.flip_vertically() end

  ---**Next Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its next aspect ratio. From the last one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_aspect_ratio() end

  ---**Previous Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at its previous aspect ratio. From the first one, go to the aspect ratio of the file.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_aspect_ratio() end

  ---**Aspect Ratio in Window**
  ---
  ---Show the picture of every file in the window at an aspect ratio, or at the aspect ratio of the file.
  ---@param args? plays.Window.video.set_aspect_ratio.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_aspect_ratio(args) end

  ---**Next Crop in Window**
  ---
  ---Crop the picture of every file in the window to its next shape. From the last shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_crop() end

  ---**Previous Crop in Window**
  ---
  ---Crop the picture of every file in the window to its previous shape. From the first shape, remove the crop.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_crop() end

  ---**Crop in Window**
  ---
  ---Crop the picture of every file in the window to a shape, or remove the crop.
  ---@param args? plays.Window.video.set_crop.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_crop(args) end

  ---**Next Projection in Window**
  ---
  ---Show the picture of every file in the window with its next projection of 360° video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_projection() end

  ---**Previous Projection in Window**
  ---
  ---Show the picture of every file in the window with its previous projection of 360° video.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_projection() end

  ---**Projection in Window**
  ---
  ---Look around in every file in the window as 360° or 180° video, or show the pictures flat.
  ---@param args? plays.Window.video.set_projection.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_projection(args) end

  ---**Next Color Format in Window**
  ---
  ---Read the colors of every video in the window as the next format.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_color_format() end

  ---**Previous Color Format in Window**
  ---
  ---Read the colors of every video in the window as the previous format.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_color_format() end

  ---**Color Format in Window**
  ---
  ---Say how the colors of every video in the window are coded, in place of what the files say.
  ---@param args? plays.Window.video.set_color_format.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_color_format(args) end

  ---**Reset Picture in Window**
  ---
  ---Show the picture of every file in the window as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its block or fill the block, as Settings say.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_picture() end

  ---**Zoom In in Window**
  ---
  ---Make the picture of every file in the window larger.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_in() end

  ---**Zoom Out in Window**
  ---
  ---Make each zoomed picture in the window smaller, until it fits its block again.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.zoom_out() end

  ---**Zoom in Window**
  ---
  ---Set how large the picture of every file in the window is.
  ---@param args plays.Window.video.set_zoom.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_zoom(args) end

  ---**Reset Zoom in Window**
  ---
  ---Show the picture of every file in the window without a zoom.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.reset_zoom() end

  ---**Look Left in Window**
  ---
  ---Show more of each zoomed picture in the window towards the left, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_left() end

  ---**Look Right in Window**
  ---
  ---Show more of each zoomed picture in the window towards the right, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_right() end

  ---**Look Up in Window**
  ---
  ---Show more of each zoomed picture in the window towards the top, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_up() end

  ---**Look Down in Window**
  ---
  ---Show more of each zoomed picture in the window towards the bottom, and turn the view of 360° video that way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_down() end

  ---**Look to the Front in Window**
  ---
  ---Turn the view of every 360° video in the window back to the front, and show the middle of each zoomed picture.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.look_to_front() end

  ---**Take Screenshot in Window**
  ---
  ---Save the frame that shows now in every file in the window as a file, and tell where each file is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.take_screenshot() end

  ---**Next Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen with its next curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_tone_mapping() end

  ---**Previous Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen with its previous curve.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_tone_mapping() end

  ---**Tone Mapping in Window**
  ---
  ---Fit the HDR of every file in the window to the screen. Use the curves that its video has, or one of the curves in Plays.
  ---@param args plays.Window.video.set_tone_mapping.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_tone_mapping(args) end

  ---**Next Upscaling in Window**
  ---
  ---Scale up the picture of every file in the window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_upscaling() end

  ---**Previous Upscaling in Window**
  ---
  ---Scale up the picture of every file in the window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_upscaling() end

  ---**Upscaling in Window**
  ---
  ---When a picture in the window shows larger than its video, scale it up smoothly, or show each video pixel as a block.
  ---@param args plays.Window.video.set_upscaling.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_upscaling(args) end

  ---**Next Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_deblocking() end

  ---**Previous Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_deblocking() end

  ---**Deblocking in Window**
  ---
  ---Smooth the edges of the blocks in the video of every file in the window: lightly, strongly, or not at all.
  ---@param args plays.Window.video.set_deblocking.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_deblocking(args) end

  ---**Next Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window the next way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.next_debanding() end

  ---**Previous Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window the previous way.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.previous_debanding() end

  ---**Debanding in Window**
  ---
  ---Smooth the bands in the video of every file in the window: lightly, strongly, or not at all.
  ---@param args plays.Window.video.set_debanding.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.set_debanding(args) end
end

do
  ---@class plays.Window.video.deinterlace
  local node = {}

  ---**Deinterlace in Window**
  ---
  ---Show the video of every file in the window as one frame for each field, unless all files show it that way already. If they do, show each frame as it is.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Start Deinterlacing in Window**
  ---
  ---Show the video of every file in the window as one frame for each field.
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
  ---Show only the window's video, or show the rest again. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar, and gets that height back with the rest.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.toggle() end

  ---**Show Video Only**
  ---
  ---Show only the window's video, unless it does so already. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.on() end

  ---**Show More Than Video**
  ---
  ---After Video Only, show the panels over the window's video, its own buttons as they are set to show, and any toolbar again. The window gets back the height that the toolbar took.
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
  ---Tell all about the window: where it is, how it shows, and its blocks.
  ---@return plays.window.inspect.Result? result {id, label, title, number, front, blocks: [as block.ls], arranged, floating: [{block, x, y, width, height}], bounds: {x, y, width, height}, screen, full_screen, video_only, on_top, visible}: the fields of window.ls, and its blocks as block.ls lists them. `arranged` tells how you put the blocks beside each other. Each part is a block's id, {row: [...]} of blocks side by side, {column: [...]} of blocks one over another, or null for room left. It is none while the blocks are in rows, as Columns in Settings lays them out. `floating` lists the blocks that float over the others, the lowest first: each by its id, and where it floats, as block.ls tells it. Then where the window is in points, and the id of the screen that it is on. Then whether it is full screen, shows video only and floats on top. Last, the panels over the video that it shows in blocks opened in it, from controls, top_bar, track_switcher and notes.
  ---@return string? why Why not, if it failed.
  function node.inspect() end

  ---**Open…**
  ---
  ---Choose files or folders to play in the window. If there is no window, they play in a new one. If Settings say to open in a new window, they play in a new one unless the window is empty.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_files() end

  ---**Open URL…**
  ---
  ---Type or paste what to play in the window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. If there is no window, they play in a new one.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.open_url() end

  ---**Command Palette…**
  ---
  ---List every command that can run in the window, to find one by name and run it. You pick or type what it takes.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.command_palette() end

  ---**Go to…**
  ---
  ---List the windows, their blocks, the files in the front block's folder and the files played lately. Find one by name to go there: bring it to the front, play the file in the block, or open it.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.go_to() end

  ---**Close Window**
  ---
  ---Close the window and the files in it. If you name no window, close the window in front, which can also be Settings, About, or a block's console or equalizer window.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close() end

  ---**Close Other Windows**
  ---
  ---Close every player window except this one, and the files in them.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.close_others() end

  ---**Rename Window…**
  ---
  ---Label the window. Its title shows the label, and you can name the window by it. A blank label removes the label, and no label at all makes the window ask for one.
  ---@param args? plays.Window.rename.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.rename(args) end

  ---**Go to Window**
  ---
  ---Bring the window to the front. ⌥⌘1 to ⌥⌘9 go to the first nine windows by their numbers.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.focus() end

  ---**Match Video Size**
  ---
  ---Size the window so that its videos show at their own size, as far as the screen allows.
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.match_video_size() end

  ---**Show on Screen**
  ---
  ---Show the window full screen on a screen. After it leaves full screen there, it comes back to where it was.
  ---@param args plays.Window.show_on_screen.Args
  ---@return true? ok
  ---@return string? why Why not, if it failed.
  function node.show_on_screen(args) end

  ---**Show Panels in Window**
  ---
  ---Show the named panels over the video in each block in the window, and in blocks opened in it. Hide the other panels.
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

---@class plays.app.equalizer.ls.Item
---@field name any
---@field bands any

---@class plays.window.ls.Item
---@field id any
---@field label any
---@field title any
---@field number any
---@field front any
---@field blocks any

---@class plays.window.inspect.Result.floating
---@field block any
---@field x any
---@field y any
---@field width any
---@field height any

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
---@field floating plays.window.inspect.Result.floating[]
---@field bounds plays.window.inspect.Result.bounds
---@field screen any
---@field full_screen any
---@field video_only any
---@field on_top any
---@field visible any

---@class plays.window.new.Result
---@field window any

---@class plays.block.ls.Item.floating
---@field x any
---@field y any
---@field width any
---@field height any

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
---@field read any
---@field front any
---@field floating? plays.block.ls.Item.floating

---@class plays.block.inspect.Result.ab_loop
---@field a any
---@field b any
---@field on any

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

---@class plays.block.inspect.Result.effects.equalizer
---@field on any
---@field bands any

---@class plays.block.inspect.Result.effects
---@field night_mode any
---@field dialogue_boost any
---@field same_loudness any
---@field equalizer plays.block.inspect.Result.effects.equalizer
---@field skip_silence any

---@class plays.block.inspect.Result.picture.center
---@field x any
---@field y any

---@class plays.block.inspect.Result.picture.facing
---@field yaw any
---@field pitch any

---@class plays.block.inspect.Result.picture
---@field turns any
---@field mirrored any
---@field aspect_ratio any
---@field crop any
---@field fit any
---@field zoom any
---@field center plays.block.inspect.Result.picture.center
---@field projection any
---@field color_format any
---@field facing plays.block.inspect.Result.picture.facing
---@field upscaling any
---@field deinterlace any
---@field deblocking any
---@field debanding any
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
---@field speed any
---@field behind_live any
---@field looping any
---@field ab_loop? plays.block.inspect.Result.ab_loop
---@field tracks plays.block.inspect.Result.tracks
---@field picked plays.block.inspect.Result.picked
---@field forced_subtitles any
---@field delays plays.block.inspect.Result.delays
---@field subtitle_speed? plays.block.inspect.Result.subtitle_speed
---@field effects plays.block.inspect.Result.effects
---@field picture plays.block.inspect.Result.picture
---@field chapter any
---@field chapters plays.block.inspect.Result.chapters[]
---@field casting? plays.block.inspect.Result.casting
---@field output? plays.block.inspect.Result.output
---@field visible any
---@field skip? plays.block.inspect.Result.skip
---@field stays any
---@field saving_clip any

---@class plays.block.move_to_new_window.Result
---@field window any

---@class plays.block.playback.save_clip.Result
---@field path any
---@field from any
---@field to any
---@field left_out any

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

---@class plays.block.video.take_screenshot.Result
---@field path any

---@class plays.cast.ls.Result.Chromecast
---@field id any
---@field name any
---@field shows any

---@class plays.cast.ls.Result.Plays.capabilities
---@field decodes any
---@field hdr any
---@field screen any
---@field channels any

---@class plays.cast.ls.Result.Plays
---@field id any
---@field name any
---@field shows any
---@field capabilities? plays.cast.ls.Result.Plays.capabilities

---@class plays.cast.ls.Result
---@field Chromecast? plays.cast.ls.Result.Chromecast[]
---@field AirPlay? plays.cast.ls.Result.Chromecast[]
---@field DLNA? plays.cast.ls.Result.Chromecast[]
---@field Plays? plays.cast.ls.Result.Plays[]
---@field Roon? plays.cast.ls.Result.Plays[]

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

---@class plays.app.settings.ls.Item.choices
---@field value any
---@field label any

---@class plays.app.settings.ls.Item
---@field key any
---@field title any
---@field pane any
---@field kind any
---@field value any
---@field default any
---@field choices? plays.app.settings.ls.Item.choices[]
---@field min? any
---@field max? any

---@class plays.app.settings.keymap.Item
---@field command any
---@field title any
---@field keys any
---@field shown any

---@class plays.Window.app.open.Args
---@field urls string[] Each is the path of a file or folder, a file:// URL, or the URL of a stream. From where the script runs, or from `~`.
---@field autoplay? boolean Whether each one plays as it opens, or opens paused. If it is not given, Settings decide.
---@field several_files? "together"|"playlist"|"windows" How to open several files, or the files of a folder: each in its own block (together), one after another in one block (playlist), or each in its own window (windows). If it is not given, Settings decide. More than 32 files always play one after another in one block.
---@field new_window? boolean Whether to open in a new window, unless the window it would open in is empty. If it is not given, Settings decide.
---@field kind? "video"|"audio" Open only the video files in folders, or only the sound files. If it is not given, open all their media files.

---@class plays.app.open.Args: plays.Window.app.open.Args, plays.OnWindow

---@class plays.app.fit.Args
---@field fit "fit"|"fill" `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.

---@class plays.app.equalizer.save_preset.Args
---@field name string The name for the preset.

---@class plays.app.equalizer.load_preset.Args
---@field path string The path of the file with the preset. From where the script runs, or from `~`.

---@class plays.app.equalizer.delete_preset.Args
---@field preset string The name of the preset, such as Bass Boost.

---@class plays.Window.rename.Args
---@field label? string The label, which no other window can have.

---@class plays.window.rename.Args: plays.Window.rename.Args, plays.OnWindow

---@class plays.Window.move.Args
---@field position integer The new number of the window. At least 1.

---@class plays.window.move.Args: plays.Window.move.Args, plays.OnWindow

---@class plays.Window.show_on_screen.Args
---@field screen integer The screen's id. At least 0.

---@class plays.window.show_on_screen.Args: plays.Window.show_on_screen.Args, plays.OnWindow

---@class plays.Window.set_ui.Args
---@field visible ("controls"|"top_bar"|"track_switcher"|"notes")[] The panels to show. The panels that you do not name hide.

---@class plays.window.set_ui.Args: plays.Window.set_ui.Args, plays.OnWindow

---@class plays.Window.fit.Args
---@field fit "fit"|"fill" `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.

---@class plays.window.fit.Args: plays.Window.fit.Args, plays.OnWindow

---@class plays.Window.block.focus.number.Args
---@field number integer The number of the block, from 1. At least 1.

---@class plays.block.focus.number.Args: plays.Window.block.focus.number.Args, plays.OnWindow

---@class plays.Block.rename.Args
---@field label? string The label, which no other block in any window can have.

---@class plays.block.rename.Args: plays.Block.rename.Args, plays.OnBlock

---@class plays.Block.move.Args
---@field position integer The place to put it, where 1 is the place of the first block. At least 1.

---@class plays.block.move.Args: plays.Block.move.Args, plays.OnBlock

---@class plays.Block.place.Args
---@field beside string The block, by its id or label in any window, or by its place from 1 in the window in front.
---@field side "left"|"right"|"above"|"below" The side of that block.

---@class plays.block.place.Args: plays.Block.place.Args, plays.OnBlock

---@class plays.Block.swap.Args
---@field with string The other block, by its id or label in any window, or by its place from 1 in the window in front.

---@class plays.block.swap.Args: plays.Block.swap.Args, plays.OnBlock

---@class plays.Block.float.set_size.Args
---@field width number How wide, in percent of the window's width. From 0 to 100.
---@field height? number How high, in percent of the window's height. Without it, the block is as high as its picture is at that width. From 0 to 100.

---@class plays.block.float.set_size.Args: plays.Block.float.set_size.Args, plays.OnBlock

---@class plays.Block.float.set_position.Args
---@field x number How far across: 0 is the left edge, 50 the middle and 100 the right edge. From 0 to 100.
---@field y number How far down: 0 is the top edge, 50 the middle and 100 the bottom edge. From 0 to 100.

---@class plays.block.float.set_position.Args: plays.Block.float.set_position.Args, plays.OnBlock

---@class plays.Block.move_to_window.Args
---@field window string The id or label of the window, or its number from 1.

---@class plays.block.move_to_window.Args: plays.Block.move_to_window.Args, plays.OnBlock

---@class plays.Block.set_ui.Args
---@field visible ("controls"|"top_bar"|"track_switcher"|"notes")[] The panels to show. The panels that you do not name hide.

---@class plays.block.set_ui.Args: plays.Block.set_ui.Args, plays.OnBlock

---@class plays.Block.fit.Args
---@field fit "fit"|"fill" `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.

---@class plays.block.fit.Args: plays.Block.fit.Args, plays.OnBlock

---@class plays.Block.playback.seek.Args
---@field time number Seconds from the start, where a time past the end means the end. At least 0.

---@class plays.block.playback.seek.Args: plays.Block.playback.seek.Args, plays.OnBlock

---@class plays.Block.playback.seek_to_percent.Args
---@field percent number How far through the file, from 0 at its start to 100 at its end. From 0 to 100.

---@class plays.block.playback.seek_to_percent.Args: plays.Block.playback.seek_to_percent.Args, plays.OnBlock

---@class plays.Block.playback.go_to_chapter.Args
---@field number integer The number of the chapter, from 1. At least 1.

---@class plays.block.playback.go_to_chapter.Args: plays.Block.playback.go_to_chapter.Args, plays.OnBlock

---@class plays.Block.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.block.playback.play_file.Args: plays.Block.playback.play_file.Args, plays.OnBlock

---@class plays.Block.playback.ab_loop.set_a.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.block.playback.ab_loop.set_a.Args: plays.Block.playback.ab_loop.set_a.Args, plays.OnBlock

---@class plays.Block.playback.ab_loop.set_b.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.block.playback.ab_loop.set_b.Args: plays.Block.playback.ab_loop.set_b.Args, plays.OnBlock

---@class plays.Block.playback.save_clip.Args
---@field path? string The full path of the new file. Its extension is the format: `.mp4`, `.mov` or `.mkv`, or `.m4a` or `.mka` for sound. With no extension, Plays adds that of the format that holds most tracks. If there is a file at the path, the command fails. With no path, you pick it in a dialog. From where the script runs, or from `~`.
---@field exact? boolean True for an exact clip, and false for a copy. If it is not given, a clip with a path is a copy, and Plays asks for one without.

---@class plays.block.playback.save_clip.Args: plays.Block.playback.save_clip.Args, plays.OnBlock

---@class plays.Block.playback.set_speed.Args
---@field speed number How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast. From 0.25 to 4.

---@class plays.block.playback.set_speed.Args: plays.Block.playback.set_speed.Args, plays.OnBlock

---@class plays.Window.playback.seek.Args
---@field time number Seconds from the start, where a time past the end means the end. At least 0.

---@class plays.window.playback.seek.Args: plays.Window.playback.seek.Args, plays.OnWindow

---@class plays.Window.playback.seek_to_percent.Args
---@field percent number How far through the file, from 0 at its start to 100 at its end. From 0 to 100.

---@class plays.window.playback.seek_to_percent.Args: plays.Window.playback.seek_to_percent.Args, plays.OnWindow

---@class plays.Window.playback.go_to_chapter.Args
---@field number integer The number of the chapter, from 1. At least 1.

---@class plays.window.playback.go_to_chapter.Args: plays.Window.playback.go_to_chapter.Args, plays.OnWindow

---@class plays.Window.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.window.playback.play_file.Args: plays.Window.playback.play_file.Args, plays.OnWindow

---@class plays.Window.playback.ab_loop.set_a.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.window.playback.ab_loop.set_a.Args: plays.Window.playback.ab_loop.set_a.Args, plays.OnWindow

---@class plays.Window.playback.ab_loop.set_b.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.window.playback.ab_loop.set_b.Args: plays.Window.playback.ab_loop.set_b.Args, plays.OnWindow

---@class plays.Window.playback.set_speed.Args
---@field speed number How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast. From 0.25 to 4.

---@class plays.window.playback.set_speed.Args: plays.Window.playback.set_speed.Args, plays.OnWindow

---@class plays.app.playback.seek.Args
---@field time number Seconds from the start, where a time past the end means the end. At least 0.

---@class plays.app.playback.seek_to_percent.Args
---@field percent number How far through the file, from 0 at its start to 100 at its end. From 0 to 100.

---@class plays.app.playback.go_to_chapter.Args
---@field number integer The number of the chapter, from 1. At least 1.

---@class plays.app.playback.play_file.Args
---@field path string The file's full path, or its file:// URL. From where the script runs, or from `~`.

---@class plays.app.playback.ab_loop.set_a.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.app.playback.ab_loop.set_b.Args
---@field time? number Seconds from the start, where a time past the end means the end. Without it, the point is where the file is. At least 0.

---@class plays.app.playback.set_speed.Args
---@field speed number How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast. From 0.25 to 4.

---@class plays.Block.playlist.play.Args
---@field number integer The place of the file, from 1. At least 1.

---@class plays.block.playlist.play.Args: plays.Block.playlist.play.Args, plays.OnBlock

---@class plays.Block.playlist.move.Args
---@field from integer[] The places of the files, from 1. Each at least 1.
---@field to integer The place of the first of them after the move, from 1. At least 1.

---@class plays.block.playlist.move.Args: plays.Block.playlist.move.Args, plays.OnBlock

---@class plays.Block.playlist.add.Args
---@field paths? string[] Each is the path of a file or folder, a file:// URL, or the URL of a stream. With none, you pick them in a dialog. From where the script runs, or from `~`.
---@field at? integer The place of the first one, from 1. If it is not given, they go after the other files. At least 1.

---@class plays.block.playlist.add.Args: plays.Block.playlist.add.Args, plays.OnBlock

---@class plays.Block.playlist.remove.Args
---@field numbers integer[] The places of the files, from 1. Each at least 1.

---@class plays.block.playlist.remove.Args: plays.Block.playlist.remove.Args, plays.OnBlock

---@class plays.Block.playlist.reveal.Args
---@field numbers integer[] The places of the files, from 1. Each at least 1.

---@class plays.block.playlist.reveal.Args: plays.Block.playlist.reveal.Args, plays.OnBlock

---@class plays.Block.playlist.copy.Args
---@field numbers? integer[] The places of the files, from 1. If it is not given, all of them are copied. Each at least 1.

---@class plays.block.playlist.copy.Args: plays.Block.playlist.copy.Args, plays.OnBlock

---@class plays.Block.playlist.save.Args
---@field path? string Where to save it, as the path of a `.m3u8` file. With none, you pick it in a dialog. From where the script runs, or from `~`.

---@class plays.block.playlist.save.Args: plays.Block.playlist.save.Args, plays.OnBlock

---@class plays.Block.audio.set_volume.Args
---@field volume number How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort. From 0 to 200.

---@class plays.block.audio.set_volume.Args: plays.Block.audio.set_volume.Args, plays.OnBlock

---@class plays.Block.audio.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.block.audio.select_track.Args: plays.Block.audio.select_track.Args, plays.OnBlock

---@class plays.Block.audio.add_file.Args
---@field path? string The path of the file. With none, you pick the file in a dialog. From where the script runs, or from `~`.

---@class plays.block.audio.add_file.Args: plays.Block.audio.add_file.Args, plays.OnBlock

---@class plays.Block.audio.equalizer.set_preset.Args
---@field preset string The name of the preset, such as Bass Boost.

---@class plays.block.audio.equalizer.set_preset.Args: plays.Block.audio.equalizer.set_preset.Args, plays.OnBlock

---@class plays.Block.audio.equalizer.set_band.Args
---@field band "31"|"62"|"125"|"250"|"500"|"1000"|"2000"|"4000"|"8000"|"16000" The band, by its frequency in Hz.
---@field gain number How much louder the band is, in decibels, from -12 to 12. From -12 to 12.

---@class plays.block.audio.equalizer.set_band.Args: plays.Block.audio.equalizer.set_band.Args, plays.OnBlock

---@class plays.Block.audio.equalizer.save_preset.Args
---@field name string The name for the preset.

---@class plays.block.audio.equalizer.save_preset.Args: plays.Block.audio.equalizer.save_preset.Args, plays.OnBlock

---@class plays.Block.audio.equalizer.load_preset.Args
---@field path? string The path of the file with the preset. With none, you pick the file in a dialog. From where the script runs, or from `~`.

---@class plays.block.audio.equalizer.load_preset.Args: plays.Block.audio.equalizer.load_preset.Args, plays.OnBlock

---@class plays.Window.audio.set_volume.Args
---@field volume number How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort. From 0 to 200.

---@class plays.window.audio.set_volume.Args: plays.Window.audio.set_volume.Args, plays.OnWindow

---@class plays.Window.audio.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.window.audio.select_track.Args: plays.Window.audio.select_track.Args, plays.OnWindow

---@class plays.Window.audio.equalizer.set_preset.Args
---@field preset string The name of the preset, such as Bass Boost.

---@class plays.window.audio.equalizer.set_preset.Args: plays.Window.audio.equalizer.set_preset.Args, plays.OnWindow

---@class plays.Window.audio.equalizer.set_band.Args
---@field band "31"|"62"|"125"|"250"|"500"|"1000"|"2000"|"4000"|"8000"|"16000" The band, by its frequency in Hz.
---@field gain number How much louder the band is, in decibels, from -12 to 12. From -12 to 12.

---@class plays.window.audio.equalizer.set_band.Args: plays.Window.audio.equalizer.set_band.Args, plays.OnWindow

---@class plays.app.audio.set_volume.Args
---@field volume number How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort. From 0 to 200.

---@class plays.app.audio.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.app.audio.equalizer.set_preset.Args
---@field preset string The name of the preset, such as Bass Boost.

---@class plays.app.audio.equalizer.set_band.Args
---@field band "31"|"62"|"125"|"250"|"500"|"1000"|"2000"|"4000"|"8000"|"16000" The band, by its frequency in Hz.
---@field gain number How much louder the band is, in decibels, from -12 to 12. From -12 to 12.

---@class plays.Block.subtitles.select_track.Args
---@field number? integer The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show. At least 1.

---@class plays.block.subtitles.select_track.Args: plays.Block.subtitles.select_track.Args, plays.OnBlock

---@class plays.Block.subtitles.add_file.Args
---@field path? string The path of the file. With none, you pick the file in a dialog. From where the script runs, or from `~`.

---@class plays.block.subtitles.add_file.Args: plays.Block.subtitles.add_file.Args, plays.OnBlock

---@class plays.Window.subtitles.select_track.Args
---@field number? integer The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show. At least 1.

---@class plays.window.subtitles.select_track.Args: plays.Window.subtitles.select_track.Args, plays.OnWindow

---@class plays.app.subtitles.select_track.Args
---@field number? integer The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show. At least 1.

---@class plays.Block.video.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.block.video.select_track.Args: plays.Block.video.select_track.Args, plays.OnBlock

---@class plays.Block.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio. With none, the picture has the aspect ratio of the file.

---@class plays.block.video.set_aspect_ratio.Args: plays.Block.video.set_aspect_ratio.Args, plays.OnBlock

---@class plays.Block.video.set_crop.Args
---@field crop? "Black Bars"|"1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape. With none, the picture has no crop.

---@class plays.block.video.set_crop.Args: plays.Block.video.set_crop.Args, plays.OnBlock

---@class plays.Block.video.set_projection.Args
---@field projection? "off"|"360"|"180"|"cube-map"|"fisheye" `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.

---@class plays.block.video.set_projection.Args: plays.Block.video.set_projection.Args, plays.OnBlock

---@class plays.Block.video.set_color_format.Args
---@field color_format? "sdr"|"hdr10"|"hdr-p3"|"hlg" `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.

---@class plays.block.video.set_color_format.Args: plays.Block.video.set_color_format.Args, plays.OnBlock

---@class plays.Block.video.set_zoom.Args
---@field zoom number The size in percent. 100 is the picture as it fits the block, or fills it. From 100 to 1600.

---@class plays.block.video.set_zoom.Args: plays.Block.video.set_zoom.Args, plays.OnBlock

---@class plays.Block.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.

---@class plays.block.video.set_tone_mapping.Args: plays.Block.video.set_tone_mapping.Args, plays.OnBlock

---@class plays.Block.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.

---@class plays.block.video.set_upscaling.Args: plays.Block.video.set_upscaling.Args, plays.OnBlock

---@class plays.Block.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.

---@class plays.block.video.set_deblocking.Args: plays.Block.video.set_deblocking.Args, plays.OnBlock

---@class plays.Block.video.set_debanding.Args
---@field debanding "off"|"light"|"strong" `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.

---@class plays.block.video.set_debanding.Args: plays.Block.video.set_debanding.Args, plays.OnBlock

---@class plays.Window.video.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.window.video.select_track.Args: plays.Window.video.select_track.Args, plays.OnWindow

---@class plays.Window.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio. With none, the picture has the aspect ratio of the file.

---@class plays.window.video.set_aspect_ratio.Args: plays.Window.video.set_aspect_ratio.Args, plays.OnWindow

---@class plays.Window.video.set_crop.Args
---@field crop? "Black Bars"|"1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape. With none, the picture has no crop.

---@class plays.window.video.set_crop.Args: plays.Window.video.set_crop.Args, plays.OnWindow

---@class plays.Window.video.set_projection.Args
---@field projection? "off"|"360"|"180"|"cube-map"|"fisheye" `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.

---@class plays.window.video.set_projection.Args: plays.Window.video.set_projection.Args, plays.OnWindow

---@class plays.Window.video.set_color_format.Args
---@field color_format? "sdr"|"hdr10"|"hdr-p3"|"hlg" `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.

---@class plays.window.video.set_color_format.Args: plays.Window.video.set_color_format.Args, plays.OnWindow

---@class plays.Window.video.set_zoom.Args
---@field zoom number The size in percent. 100 is the picture as it fits the block, or fills it. From 100 to 1600.

---@class plays.window.video.set_zoom.Args: plays.Window.video.set_zoom.Args, plays.OnWindow

---@class plays.Window.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.

---@class plays.window.video.set_tone_mapping.Args: plays.Window.video.set_tone_mapping.Args, plays.OnWindow

---@class plays.Window.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.

---@class plays.window.video.set_upscaling.Args: plays.Window.video.set_upscaling.Args, plays.OnWindow

---@class plays.Window.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.

---@class plays.window.video.set_deblocking.Args: plays.Window.video.set_deblocking.Args, plays.OnWindow

---@class plays.Window.video.set_debanding.Args
---@field debanding "off"|"light"|"strong" `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.

---@class plays.window.video.set_debanding.Args: plays.Window.video.set_debanding.Args, plays.OnWindow

---@class plays.app.video.select_track.Args
---@field number integer The number of the track, from 1, in the order of the tracks menu. At least 1.

---@class plays.app.video.set_aspect_ratio.Args
---@field ratio? "1:1"|"4:3"|"16:10"|"16:9"|"1.85:1"|"2.35:1" The aspect ratio. With none, the picture has the aspect ratio of the file.

---@class plays.app.video.set_crop.Args
---@field crop? "Black Bars"|"1:1"|"4:3"|"16:9"|"1.85:1"|"2.39:1" The shape. With none, the picture has no crop.

---@class plays.app.video.set_projection.Args
---@field projection? "off"|"360"|"180"|"cube-map"|"fisheye" `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.

---@class plays.app.video.set_color_format.Args
---@field color_format? "sdr"|"hdr10"|"hdr-p3"|"hlg" `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.

---@class plays.app.video.set_zoom.Args
---@field zoom number The size in percent. 100 is the picture as it fits the block, or fills it. From 100 to 1600.

---@class plays.app.video.set_tone_mapping.Args
---@field curve "auto"|"bt2390"|"dolby-static"|"dolby-static-203"|"reinhard" If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.

---@class plays.app.video.set_upscaling.Args
---@field upscaling "smooth"|"sharp"|"nearest" `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.

---@class plays.app.video.set_deblocking.Args
---@field deblocking "off"|"light"|"strong" `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.

---@class plays.app.video.set_debanding.Args
---@field debanding "off"|"light"|"strong" `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.

---@class plays.Block.cast.to.Args
---@field device string The id of the device.
---@field kind? string How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.

---@class plays.cast.to.Args: plays.Block.cast.to.Args, plays.OnBlock

---@class plays.Block.cast.pair.Args
---@field device string The id of the device.
---@field kind? string How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.

---@class plays.cast.pair.Args: plays.Block.cast.pair.Args, plays.OnBlock

---@class plays.Block.cast.trust.Args
---@field device string The id of the device.
---@field kind? string How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.

---@class plays.cast.trust.Args: plays.Block.cast.trust.Args, plays.OnBlock

---@class plays.output.set_device.Args
---@field id? string The id of the output. Without it, Plays uses the default output of the system, or for a block, the output of the app.
---@field name? string The name of the output. Give it for an output that is not connected now, and Plays waits for it.

---@class plays.Block.output.set_block_device.Args
---@field id? string The id of the output. Without it, Plays uses the default output of the system, or for a block, the output of the app.
---@field name? string The name of the output. Give it for an output that is not connected now, and Plays waits for it.

---@class plays.output.set_block_device.Args: plays.Block.output.set_block_device.Args, plays.OnBlock

---@class plays.app.settings.get.Args
---@field key string The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.

---@class plays.app.settings.set.Args
---@field key string The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.
---@field value any The new value, as the settings file keeps it, for example true, 0.5 or "dark".

---@class plays.app.settings.reset.Args
---@field key string The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.

---A command is about to run. Plays sends this event before the command changes anything.
---@class plays.Event.app.command_run
---@field command any The id of the command.
---@field source any Where the command was run from: action (a key, a menu item, or a control that sends an action), ui (a control that runs the command itself), palette, cli, applescript, shortcuts (an action in Shortcuts, in Spotlight or by Siri), speaker (an AirPlay speaker, by its buttons, its touch, Siri, or a remote), or system (the media keys, the buttons of headphones, or the media controls of the system).
---@field args? any The arguments that the command got. Without arguments, this field is not there.
---@field target? any The window and the block that the command was aimed at, by name. Without a window or a block, this field is not there.

---A client, such as the command line, connected to the socket.
---@class plays.Event.app.client_connected
---@field client_id any A number for the client. Its `app.client_left` event has the same number.

---A client disconnected from the socket.
---@class plays.Event.app.client_left
---@field client_id any The same number that its `app.client_connected` event had.

---A panel over the video showed in every window, as Settings set it. Before, no panel showed.
---@class plays.Event.app.ui.on

---Every panel over the video in every window hid, as Settings set them.
---@class plays.Event.app.ui.off

---The seek bar and buttons at the bottom of every block showed, as Settings set them.
---@class plays.Event.app.controls.on

---The seek bar and buttons at the bottom of every block hid, as Settings set them.
---@class plays.Event.app.controls.off

---The file's name and buttons at the top of every block showed, as Settings set them.
---@class plays.Event.app.top_bar.on

---The file's name and buttons at the top of every block hid, as Settings set them.
---@class plays.Event.app.top_bar.off

---Every block now shows the reel that rolls to what a shortcut picks, as Settings set it.
---@class plays.Event.app.track_switcher.on

---Shortcuts in every block now pick without the reel, as Settings set it.
---@class plays.Event.app.track_switcher.off

---Every block now shows notes on what a shortcut changed, as Settings set it.
---@class plays.Event.app.notes.on

---Every block now shows no notes on what a shortcut changed, as Settings set it.
---@class plays.Event.app.notes.off

---Plays is quitting. This event comes last, after the closing event of each window that is still open.
---@class plays.Event.app.quit

---The presets of the equalizer changed.
---@class plays.Event.app.equalizer.presets_changed
---@field presets any The names of all presets, in the order of the alphabet.

---A player window opened.
---@class plays.Event.window.created
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field label any Its label, or none for a window without one.

---A player window closed. Plays tells this after it tells that each of its blocks closed.
---@class plays.Event.window.closed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window got a label, or lost its label.
---@class plays.Event.window.label_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field label any Its label, or none after the window loses its label.

---Another player window came to the front, or no window is in front. If no window is in front, its `window_id` and `window_title` are none.
---@class plays.Event.window.active_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window began to show only its video, with no panel over it and without its own buttons.
---@class plays.Event.window.video_only.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window showed its panels and its own buttons again, as they are set to show, after it showed only its video.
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

---A panel showed over the video in a window's blocks and blocks opened in it, which showed no panel before.
---@class plays.Event.window.ui.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---Every panel over the video in a window's blocks, and in blocks opened in it, hid.
---@class plays.Event.window.ui.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, showed.
---@class plays.Event.window.controls.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, hid.
---@class plays.Event.window.controls.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The file's name and buttons at the top of a window's blocks, and of blocks opened in it, showed.
---@class plays.Event.window.top_bar.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---The file's name and buttons at the top of a window's blocks, and of blocks opened in it, hid.
---@class plays.Event.window.top_bar.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and blocks opened in it, show the reel, which rolls to what a shortcut picks.
---@class plays.Event.window.track_switcher.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and blocks opened in it, pick without the reel.
---@class plays.Event.window.track_switcher.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and blocks opened in it, show notes on what a shortcut changed.
---@class plays.Event.window.notes.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---A window's blocks, and blocks opened in it, show no notes on what a shortcut changed.
---@class plays.Event.window.notes.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.

---Blocks came into a window, left it, changed places or moved beside each other. Or a block that floats over the others moved or changed size. Or one block filled the window or stopped filling it.
---@class plays.Event.window.layout_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field blocks any The ids of its blocks, in the order that its grid shows them.
---@field arranged any How you put the blocks beside each other, as window.inspect tells it, or none while they are in rows.
---@field floating any The blocks that float over the others, the lowest first, as window.inspect tells them.
---@field maximized any The id of the block that fills it, or none.

---A block came into a window, for a file to play in.
---@class plays.Event.block.created
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field label any Its label, or none for a block without one.

---A block moved to another window. Those who listen to the window that it left also hear this event.
---@class plays.Event.block.moved
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field from_window_id any The id of the window that it left.
---@field from_window_title any The title of that window.

---A block closed, and the file in it closed too.
---@class plays.Event.block.closed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block got a label, or lost its label.
---@class plays.Event.block.label_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field label any Its label, or none after the block loses its label.

---Keys now go to another block in a window, or to no block.
---@class plays.Event.block.active_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id any The id of the block that keys go to, or none.
---@field block_title any Its title, as its header shows it, or none without a block.

---A block began to float over the other blocks in its window.
---@class plays.Event.block.float.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block floats no longer. It is among the other blocks in its window, or in another window.
---@class plays.Event.block.float.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block began to play in a small window that floats above the windows of every app.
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

---A block's console showed over its picture. The console tells what its file is and how it plays.
---@class plays.Event.block.console.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's console hid. The console tells what its file is and how it plays.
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

---A block's console window closed, but the block did not close.
---@class plays.Event.block.console.window.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A panel showed over a block's video, which showed no panel before.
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

---A block shows the reel, which rolls to what a shortcut picks.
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

---A block shows no notes on what a shortcut changed. Notes on what is wrong still show.
---@class plays.Event.block.notes.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's file now plays again from the start at its end.
---@class plays.Event.block.playback.loop.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's file now stops at its end.
---@class plays.Event.block.playback.loop.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The part between A and B of a block's file now repeats.
---@class plays.Event.block.playback.ab_loop.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's file now plays on past B.
---@class plays.Event.block.playback.ab_loop.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A point of the A-B loop of a block changed. The part from A to B repeats while the loop is on.
---@class plays.Event.block.playback.ab_loop_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field a any Where the part starts, in seconds, or none if A is not set.
---@field b any Where the part ends, in seconds, or none if B is not set.

---A file opened in a block, and it is paused at its start.
---@class plays.Event.block.playback.opened
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field title any What its header shows without a label: the name of the file or of the stream.
---@field file any Its path, or none for a stream.
---@field url any The URL of the stream, or none for a file.
---@field duration any How long it plays, in seconds, or none for a live stream.

---A file failed to open.
---@class plays.Event.block.playback.open_failed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field error any The reason.

---A file stopped playing because of an error.
---@class plays.Event.block.playback.failed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field error any The reason.

---A file began to play. This event comes once the file moves. It does not come while the file is set to play but waits for data, such as just after it opens or after a seek.
---@class plays.Event.block.playback.playing
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame that shows at that time, from 0, or none for sound alone.

---A file paused.
---@class plays.Event.block.playback.paused
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame that shows at that time, from 0, or none for sound alone.

---A seek moved a file to another time, here or on the device that it is cast to. The payload tells where it went.
---@class plays.Event.block.playback.seeked
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame that shows at that time, from 0, or none for sound alone.

---A file played to its end, and stopped there.
---@class plays.Event.block.playback.ended
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame that shows at that time, from 0, or none for sound alone.

---Where a file is as it plays. Only listeners who ask for positions get this event, at most once a second, and only after the file moves.
---@class plays.Event.block.playback.position
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field position any How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
---@field time any Where it is, in seconds.
---@field frame any The number of the frame that shows at that time, from 0, or none for sound alone.
---@field duration any How long it plays, in seconds, or none for a live stream.

---A block's file plays faster or slower.
---@class plays.Event.block.playback.speed_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field speed any How fast it plays, as `block.playback.set_speed` takes it, where 1 is its own speed.

---A file is now in another chapter.
---@class plays.Event.block.playback.chapter_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field chapter any The chapter, from 1, or none before the first chapter.

---Another track of a file plays, or no track of its kind plays.
---@class plays.Event.block.playback.track_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field kind any The kind of track: video, audio or subtitles.
---@field track any The track that plays, from 1 among the tracks of its kind as the tracks menu lists them, or none for no track.

---A block's playlist changed. A file in it played, or a file was moved, added or taken out.
---@class plays.Event.block.playlist.changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field items any The files in the playlist, as block.playlist.ls lists them.
---@field playing any The place of the file that plays now, from 1, or null.
---@field next any The place of the file that plays next, or null.

---A block's playlist window opened.
---@class plays.Event.block.playlist.window.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's playlist window closed, and the block stays open.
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
---@field volume any The volume of the block, in percent, as `block.audio.set_volume` takes it.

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

---A block makes loud parts quieter and quiet parts louder.
---@class plays.Event.block.audio.night_mode.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays loud and quiet parts as they are again.
---@class plays.Event.block.audio.night_mode.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block makes the center channel louder.
---@class plays.Event.block.audio.dialogue_boost.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays the center channel as it is again.
---@class plays.Event.block.audio.dialogue_boost.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays every file at the same loudness.
---@class plays.Event.block.audio.same_loudness.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The equalizer of a block was turned on.
---@class plays.Event.block.audio.equalizer.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The equalizer of a block was turned off.
---@class plays.Event.block.audio.equalizer.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---The bands of a block's equalizer changed.
---@class plays.Event.block.audio.equalizer_changed
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field bands any The gain of each band in decibels, from 31 Hz to 16 kHz.

---A block's equalizer window opened.
---@class plays.Event.block.audio.equalizer.window.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's equalizer window closed, but the block did not close.
---@class plays.Event.block.audio.equalizer.window.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays every file as loud as it is again.
---@class plays.Event.block.audio.same_loudness.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays the pauses in its sound faster.
---@class plays.Event.block.audio.skip_silence.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block plays the pauses in its sound as long as they are again.
---@class plays.Event.block.audio.skip_silence.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles show. Before, no subtitle track was picked, and now one is.
---@class plays.Event.block.subtitles.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles hid. No subtitle track is picked now.
---@class plays.Event.block.subtitles.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's bitmap subtitles show only their forced events.
---@class plays.Event.block.subtitles.forced.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block's subtitles show all their events. Before, they showed only their forced events.
---@class plays.Event.block.subtitles.forced.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block starts to show its video as one frame for each field.
---@class plays.Event.block.video.deinterlace.on
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---A block starts to show each frame of its video as it is.
---@class plays.Event.block.video.deinterlace.off
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.

---TVs or speakers to cast to appeared on the network, or left it.
---@class plays.Event.cast.devices_changed
---@field devices any The devices found now, as `cast.ls` lists them.

---A block started to play on a TV or speaker.
---@class plays.Event.cast.started
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field device any The device, with its id, kind and name.

---A block stopped playing on a TV or speaker.
---@class plays.Event.cast.ended
---@field window_id string Its window's id.
---@field window_title string Its window's title, as its title bar shows it.
---@field block_id string Its block's id.
---@field block_title string Its block's title, as its header shows it.
---@field device any The device that the block played on, with its id, kind and name.

---Other Plays on the network began to be let cast here.
---@class plays.Event.cast.receiving.on

---Other Plays on the network stopped being let cast here.
---@class plays.Event.cast.receiving.off

---Outputs were connected or disconnected.
---@class plays.Event.output.devices_changed
---@field outputs any The outputs connected now, as `output.ls` lists them.

---The sound of the app now goes somewhere else.
---@class plays.Event.output.route_changed
---@field route any Where the sound goes now, as `output.ls` says.

---Settings changed.
---@class plays.Event.app.settings.changed
---@field keys any The keys of the settings that changed, as `app.settings.get` takes them.

---The keys that run commands changed.
---@class plays.Event.app.settings.keymap_changed
---@field commands any The ids of the commands whose keys changed.

