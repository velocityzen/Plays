# Commands and events

This page lists every command that Plays has and every event that it sends, grouped by topic. `plays actions --markdown` writes this page.

## Contents

- [Commands](#commands) and [Events](#events): how to run commands and how to hear events
- [Playback](#playback): [in a block](#playback-in-a-block), [in a window](#playback-in-a-window), [in every window](#playback-in-every-window), [events](#playback-events)
- [Audio](#audio): [in a block](#audio-in-a-block), [in a window](#audio-in-a-window), [in every window](#audio-in-every-window), [events](#audio-events)
- [Subtitles](#subtitles): [in a block](#subtitles-in-a-block), [in a window](#subtitles-in-a-window), [in every window](#subtitles-in-every-window), [events](#subtitles-events)
- [Video](#video): [in a block](#video-in-a-block), [in a window](#video-in-a-window), [in every window](#video-in-every-window), [events](#video-events)
- [Interface](#interface): [in a block](#interface-in-a-block), [in a window](#interface-in-a-window), [in every window](#interface-in-every-window), [events](#interface-events)
- [Blocks](#blocks): [commands](#block-commands), [events](#block-events)
- [Windows](#windows): [commands](#window-commands), [events](#window-events)
- [Casting](#casting): [commands](#casting-commands), [events](#casting-events)
- [Audio output](#audio-output): [commands](#audio-output-commands), [events](#audio-output-events)
- [Screens](#screens): [commands](#screen-commands)
- [Settings](#settings): [commands](#settings-commands), [events](#settings-events)
- [App](#app): [commands](#app-commands), [events](#app-events)
- [Command line](#command-line): [commands](#command-line-commands)

## Commands

To run a command in a terminal, use `plays do ID [KEY=VALUE…]`. To name the window or the block that the command acts on, use `-w` and `-b`. If a command has keys, the keys also run it. You can change the keys in Settings → Shortcuts. The keys on this page are the macOS keys. On other systems, Ctrl stands for ⌘, and Alt stands for ⌥. A command for a window, or for every window, does to each block in it what the command for a block does. The title of such a command ends in Window, or in Every Window. Each command lists its arguments, which you give as `KEY=VALUE`. You can give a path from the folder where you run the command, or from `~`. Each command also lists what it returns, as `plays api call` prints it, and the events that it causes.

## Events

Events tell what changes in Plays, in its windows, and in their blocks. `plays events` prints each event as it comes, and `plays wait` waits for one. Each event is a JSON object, `{type, payload}`. For an event about a window, the payload starts with `window_id` and `window_title`. The title is the one that the title bar of the window shows. For an event about a block, the payload starts with these two fields and with `block_id` and `block_title`. This title is the one that the header of the block shows. A listener hears the events of the app, the events of one window, or all events. Readers ignore events and fields that they do not know. You hear an event, but you do not run it. An event has a payload, but no arguments and no return value. Each event lists who hears it, its payload, and what causes it.

A cue marks a time or a frame that a block reaches, for example `block.<block>.position@120.5s` or `…@345f`. You name the block by its id, its label, or its number. A cue can also count back from the end of the file: `…@end` is the last frame, and `…@-5s` and `…@-120f` count back from the end. The block reaches these cues each time round a loop. A cue can also be an amount of play from where the block is: `…@+10s` or `…@+300f`. What the block jumps over does not count. `plays wait` waits for a cue, and `plays events --cue` hears cues. Each cue comes once. Its type is the cue, and its payload is the payload of `block.playback.position`.

## Playback

### Playback in a block

#### Play/Pause

`block.playback.play_pause`: If the block plays, pause it. If not, play it.

- Acts on a block.
- Keys: Space, P
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying), [`block.playback.paused`](#blockplaybackpaused).

#### Play

`block.playback.play`: Play the block, unless it plays already. If it played to its end, play it from the start, or from A if its A-B loop is set.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying).

#### Pause

`block.playback.pause`: Pause the block, unless it is paused already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused).

#### Seek To

`block.playback.seek`: Play from a time in the file, here or on the device that it is cast to.

- Acts on a block.
- Arguments:
  - `time` (a number, at least 0): Seconds from the start, where a time past the end means the end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek to Percent

`block.playback.seek_to_percent`: Play from a part of the way through the file, as its seek bar has it there, here or on the device that it is cast to. The keys 1 to 9 seek to 10% to 90%. A stream of no known length shows a note and does not seek.

- Acts on a block.
- Arguments:
  - `percent` (a number from 0 to 100): How far through the file, from 0 at its start to 100 at its end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Forward

`block.playback.seek_forward`: Skip ahead by the seek step set in Settings.

- Acts on a block.
- Keys: →
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Backward

`block.playback.seek_backward`: Skip back by the seek step set in Settings. If the subtitles are off, one or two skips back show them for twice that time, unless Settings say otherwise.

- Acts on a block.
- Keys: ←
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed), [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson).

#### Next Frame

`block.playback.next_frame`: Pause and show the next frame.

- Acts on a block.
- Keys: ⌥→, ., >
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Previous Frame

`block.playback.previous_frame`: Pause and show the frame before.

- Acts on a block.
- Keys: ⌥←, ,, <
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Next Chapter

`block.playback.next_chapter`: Play from the start of the next chapter.

- Acts on a block.
- Keys: ⇟
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Previous Chapter

`block.playback.previous_chapter`: Play from the start of this chapter. If the file is near the start of this chapter, play from the start of the chapter before.

- Acts on a block.
- Keys: ⇞
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Skip Intro or Credits

`block.playback.skip`: Skip past the intro or the credits that play, as the chapters mark them. In the credits that end a video, or in its last seconds while the countdown to it shows, play its next episode instead. That is the file after it in its playlist, or else the file in its folder with a number one higher.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed), [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Stay on This File

`block.playback.stay`: Stop at the end of the file instead of going on to the next file in its playlist or its next episode. The cross on the countdown does the same. In the last seconds, Next Episode shows instead, so that you can play it by hand. This applies to this file only.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Go to Chapter

`block.playback.go_to_chapter`: Play from the start of a chapter.

- Acts on a block.
- Arguments:
  - `number` (a whole number, at least 1): The number of the chapter, from 1.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Restart

`block.playback.restart`: Play from the start.

- Acts on a block.
- Keys: ↖
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Go Live

`block.playback.go_live`: If a live stream plays behind, play it from where the stream is now.

- Acts on a block.
- Keys: ↘
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous File

`block.playback.previous_file`: Play the file before this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.

- Acts on a block.
- Keys: ⌘←
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Next File

`block.playback.next_file`: Play the file after this one in its playlist, or else in its folder, instead. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own.

- Acts on a block.
- Keys: ⌘→
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Play File Instead

`block.playback.play_file`: Play another file in the block instead, for example a file in its folder. The new file plays at the same volume, muted and looping as this file is. It plays in the languages picked in this file, and with the delays of this file, unless it has delays of its own. If this file plays, the new file plays too.

- Acts on a block.
- Arguments:
  - `path` (text): The file's full path, or its file:// URL.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Loop

`block.playback.loop.toggle`: Play the file again from the start at its end, or stop at its end.

- Acts on a block.
- Keys: L
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon), [`block.playback.loop.off`](#blockplaybackloopoff).

#### Start Looping

`block.playback.loop.on`: Play the file again from the start at its end, unless it loops already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon).

#### Stop Looping

`block.playback.loop.off`: Stop the file at its end, unless it stops there already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.off`](#blockplaybackloopoff).

#### A-B Loop

`block.playback.ab_loop.toggle`: Repeat the part of the file between two points, A and B, or play on past B. The points stay either way. It fails if a point is not set, and for a live stream.

- Acts on a block.
- Keys: ⇧L
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Start A-B Loop

`block.playback.ab_loop.on`: Repeat the part of the file between A and B, unless it repeats already. Each time the file plays to B, it goes back to A. A seek past B plays on from there, until the file is before B again. It fails if a point is not set, and for a live stream.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon).

#### Stop A-B Loop

`block.playback.ab_loop.off`: Play the file on past B, unless it does so already. The points stay.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Set A-B Loop Start

`block.playback.ab_loop.set_a`: Set where the part between A and B starts (A). If A is then after B, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if A is less than 0.1 seconds from B, and for a cast of a live stream.

- Acts on a block.
- Keys: ;
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Set A-B Loop End

`block.playback.ab_loop.set_b`: Set where the part between A and B ends (B). If B is then before A, the two change places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails if B is less than 0.1 seconds from A, and for a cast of a live stream.

- Acts on a block.
- Keys: '
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Clear A-B Loop

`block.playback.ab_loop.clear`: Clear both points of the A-B loop, which also turns it off. The file plays on from where it is.

- Acts on a block.
- Keys: ⌥⇧L
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Save Clip…

`block.playback.save_clip`: Save the part of the file or the stream between A and B as a file of its own, with all its sound and subtitle tracks. The A-B loop can be on or off. A clip is a copy, or it is exact. A copy has the quality of the file, but its video can start only at certain frames, so it can start before A. An exact clip starts at A and ends at B, and has your changes to the picture. For that, Plays encodes its video again, which needs a hardware encoder. With no path, Plays asks for all that you do not give. Plays gets the part of a stream from its server again. Of a live stream, you can save what Plays recorded, or what the server keeps. It fails if a point is not set, if the server does not send the whole part, for a live stream that nobody keeps, and while another clip of the block is saved.

- Acts on a block.
- Arguments:
  - `path` (text, optional): The full path of the new file. Its extension is the format: `.mp4`, `.mov` or `.mkv`, or `.m4a` or `.mka` for sound. With no extension, Plays adds that of the format that holds most tracks. If there is a file at the path, the command fails. With no path, you pick it in a dialog.
  - `exact` (true or false, optional): True for an exact clip, and false for a copy. If it is not given, a clip with a path is a copy, and Plays asks for one without.
- Returns: {path, from, to, left_out} or null: the clip, which Plays sends once it is saved, or null if you cancel it. The times are in seconds from the start of the file, or from where a live stream was opened. `left_out` is the number of tracks that the format of the clip cannot hold.
- Events: none.

#### Stop Saving Clip

`block.playback.stop_clip`: Stop saving the block's clip. Nothing is left of its file. It fails if no clip is being saved.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Faster

`block.playback.faster`: Play the block at the next higher speed, with its sound at the same pitch.

- Acts on a block.
- Keys: ]
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Slower

`block.playback.slower`: Play the block at the next lower speed, with its sound at the same pitch.

- Acts on a block.
- Keys: [
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Normal Speed

`block.playback.normal_speed`: Play the block at its own speed again.

- Acts on a block.
- Keys: ⌫
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Speed

`block.playback.set_speed`: Play the block faster or slower, with its sound at the same pitch.

- Acts on a block.
- Arguments:
  - `speed` (a number from 0.25 to 4): How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Sync All to This Block

`block.playback.sync_all`: Bring every file in every window to the same time as the block, and make each play or pause as the block does.

- Acts on a block.
- Keys: J
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.playing`](#blockplaybackplaying), [`block.playback.paused`](#blockplaybackpaused).

### Playback in a window

#### Play/Pause in Window

`window.playback.play_pause`: If any of the files in the window plays, pause them all. If not, play them all.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying), [`block.playback.paused`](#blockplaybackpaused).

#### Play in Window

`window.playback.play`: Play every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying).

#### Pause in Window

`window.playback.pause`: Pause every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused).

#### Seek To in Window

`window.playback.seek`: Play every file in the window from a time in the file.

- Acts on every block in a window.
- Arguments:
  - `time` (a number, at least 0): Seconds from the start, where a time past the end means the end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek to Percent in Window

`window.playback.seek_to_percent`: Play every file in the window from a part of the way through it. A stream of no known length shows a note and does not seek.

- Acts on every block in a window.
- Arguments:
  - `percent` (a number from 0 to 100): How far through the file, from 0 at its start to 100 at its end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Forward in Window

`window.playback.seek_forward`: Skip every file in the window ahead by the seek step.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Backward in Window

`window.playback.seek_backward`: Skip every file in the window back by the seek step.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed), [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson).

#### Next Frame in Window

`window.playback.next_frame`: Pause every file in the window and show its next frame.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Previous Frame in Window

`window.playback.previous_frame`: Pause every file in the window and show the frame before.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Next Chapter in Window

`window.playback.next_chapter`: Play every file in the window from the start of its next chapter.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Previous Chapter in Window

`window.playback.previous_chapter`: Play every file in the window from the start of its chapter. If a file is near the start of its chapter, play it from the start of the chapter before.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Go to Chapter in Window

`window.playback.go_to_chapter`: Play each file in the window that has the chapter, from the start of that chapter.

- Acts on every block in a window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the chapter, from 1.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Restart in Window

`window.playback.restart`: Play every file in the window from the start.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Go Live in Window

`window.playback.go_live`: Play every live stream in the window from where it is now.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous File in Window

`window.playback.previous_file`: For every file in the window, play the file before it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Next File in Window

`window.playback.next_file`: For every file in the window, play the file after it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Play File Instead in Window

`window.playback.play_file`: Play another file instead of every file in the window. In each block, the new file plays at the volume of the old file, muted and looping as the old file is. It plays in the languages picked in the old file, and with the delays of the old file, unless it has delays of its own. If the old file plays, the new file plays too.

- Acts on every block in a window.
- Arguments:
  - `path` (text): The file's full path, or its file:// URL.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Loop in Window

`window.playback.loop.toggle`: Play every file in the window again from the start at its end, unless all of them loop already. If they do, stop them all at their end.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon), [`block.playback.loop.off`](#blockplaybackloopoff).

#### Start Looping in Window

`window.playback.loop.on`: Play every file in the window again from the start at its end.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon).

#### Stop Looping in Window

`window.playback.loop.off`: Stop every file in the window at its end.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.off`](#blockplaybackloopoff).

#### A-B Loop in Window

`window.playback.ab_loop.toggle`: Repeat the part between A and B of every file in the window, unless all files with both points do so already. If they do, play them all on past B. A file without both points shows a note and does not repeat.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Start A-B Loop in Window

`window.playback.ab_loop.on`: Repeat the part between A and B of every file in the window. A file without both points shows a note and does not repeat.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon).

#### Stop A-B Loop in Window

`window.playback.ab_loop.off`: Play every file in the window on past B. The points stay.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Set A-B Loop Start in Window

`window.playback.ab_loop.set_a`: Set where the part between A and B starts (A) in every file in the window. A file whose B is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.

- Acts on every block in a window.
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Set A-B Loop End in Window

`window.playback.ab_loop.set_b`: Set where the part between A and B ends (B) in every file in the window. A file whose A is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.

- Acts on every block in a window.
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Clear A-B Loop in Window

`window.playback.ab_loop.clear`: Clear both points of the A-B loop of every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Faster in Window

`window.playback.faster`: Play every file in the window at the next higher speed from its current one, with its sound at the same pitch.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Slower in Window

`window.playback.slower`: Play every file in the window at the next lower speed from its current one, with its sound at the same pitch.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Normal Speed in Window

`window.playback.normal_speed`: Play every file in the window at its own speed again.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Speed in Window

`window.playback.set_speed`: Play every file in the window faster or slower, with its sound at the same pitch.

- Acts on every block in a window.
- Arguments:
  - `speed` (a number from 0.25 to 4): How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

### Playback in every window

#### Play/Pause in Every Window

`app.playback.play_pause`: If any of the files in every window plays, pause them all. If not, play them all.

- Acts on every block in every window.
- Keys: ⇧Space
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying), [`block.playback.paused`](#blockplaybackpaused).

#### Play in Every Window

`app.playback.play`: Play every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.playing`](#blockplaybackplaying).

#### Pause in Every Window

`app.playback.pause`: Pause every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused).

#### Seek To in Every Window

`app.playback.seek`: Play every file in every window from a time in the file.

- Acts on every block in every window.
- Arguments:
  - `time` (a number, at least 0): Seconds from the start, where a time past the end means the end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek to Percent in Every Window

`app.playback.seek_to_percent`: Play every file in every window from a part of the way through it. A stream of no known length shows a note and does not seek.

- Acts on every block in every window.
- Arguments:
  - `percent` (a number from 0 to 100): How far through the file, from 0 at its start to 100 at its end.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Forward in Every Window

`app.playback.seek_forward`: Skip every file in every window ahead by the seek step.

- Acts on every block in every window.
- Keys: ⇧→
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.ended`](#blockplaybackended), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Seek Backward in Every Window

`app.playback.seek_backward`: Skip every file in every window back by the seek step.

- Acts on every block in every window.
- Keys: ⇧←
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed), [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson).

#### Next Frame in Every Window

`app.playback.next_frame`: Pause every file in every window and show its next frame.

- Acts on every block in every window.
- Keys: ⌥⇧→
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Previous Frame in Every Window

`app.playback.previous_frame`: Pause every file in every window and show the frame before.

- Acts on every block in every window.
- Keys: ⌥⇧←
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.paused`](#blockplaybackpaused), [`block.playback.seeked`](#blockplaybackseeked).

#### Next Chapter in Every Window

`app.playback.next_chapter`: Play every file in every window from the start of its next chapter.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Previous Chapter in Every Window

`app.playback.previous_chapter`: Play every file in every window from the start of its chapter. If a file is near the start of its chapter, play it from the start of the chapter before.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Go to Chapter in Every Window

`app.playback.go_to_chapter`: Play each file in every window that has the chapter, from the start of that chapter.

- Acts on every block in every window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the chapter, from 1.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Restart in Every Window

`app.playback.restart`: Play every file in every window from the start.

- Acts on every block in every window.
- Keys: ⇧↖
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.seeked`](#blockplaybackseeked), [`block.playback.chapter_changed`](#blockplaybackchapter_changed).

#### Go Live in Every Window

`app.playback.go_live`: Play every live stream in every window from where it is now.

- Acts on every block in every window.
- Keys: ⇧↘
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous File in Every Window

`app.playback.previous_file`: For every file in every window, play the file before it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Next File in Every Window

`app.playback.next_file`: For every file in every window, play the file after it in its playlist, or else in its folder, instead. Each new file plays in the languages picked in the old file. It also takes the delays of the old file, unless it has delays of its own.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Play File Instead in Every Window

`app.playback.play_file`: Play another file instead of every file in every window. In each block, the new file plays at the volume of the old file, muted and looping as the old file is. It plays in the languages picked in the old file, and with the delays of the old file, unless it has delays of its own. If the old file plays, the new file plays too.

- Acts on every block in every window.
- Arguments:
  - `path` (text): The file's full path, or its file:// URL.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playback.playing`](#blockplaybackplaying).

#### Loop in Every Window

`app.playback.loop.toggle`: Play every file in every window again from the start at its end, unless all of them loop already. If they do, stop them all at their end.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon), [`block.playback.loop.off`](#blockplaybackloopoff).

#### Start Looping in Every Window

`app.playback.loop.on`: Play every file in every window again from the start at its end.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.on`](#blockplaybackloopon).

#### Stop Looping in Every Window

`app.playback.loop.off`: Stop every file in every window at its end.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.loop.off`](#blockplaybackloopoff).

#### A-B Loop in Every Window

`app.playback.ab_loop.toggle`: Repeat the part between A and B of every file in every window, unless all files with both points do so already. If they do, play them all on past B. A file without both points shows a note and does not repeat.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Start A-B Loop in Every Window

`app.playback.ab_loop.on`: Repeat the part between A and B of every file in every window. A file without both points shows a note and does not repeat.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.on`](#blockplaybackab_loopon).

#### Stop A-B Loop in Every Window

`app.playback.ab_loop.off`: Play every file in every window on past B. The points stay.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Set A-B Loop Start in Every Window

`app.playback.ab_loop.set_a`: Set where the part between A and B starts (A) in every file in every window. A file whose B is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.

- Acts on every block in every window.
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Set A-B Loop End in Every Window

`app.playback.ab_loop.set_b`: Set where the part between A and B ends (B) in every file in every window. A file whose A is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it is.

- Acts on every block in every window.
- Arguments:
  - `time` (a number, at least 0, optional): Seconds from the start, where a time past the end means the end. Without it, the point is where the file is.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed).

#### Clear A-B Loop in Every Window

`app.playback.ab_loop.clear`: Clear both points of the A-B loop of every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.ab_loop_changed`](#blockplaybackab_loop_changed), [`block.playback.ab_loop.off`](#blockplaybackab_loopoff).

#### Faster in Every Window

`app.playback.faster`: Play every file in every window at the next higher speed from its current one, with its sound at the same pitch.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Slower in Every Window

`app.playback.slower`: Play every file in every window at the next lower speed from its current one, with its sound at the same pitch.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Normal Speed in Every Window

`app.playback.normal_speed`: Play every file in every window at its own speed again.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

#### Speed in Every Window

`app.playback.set_speed`: Play every file in every window faster or slower, with its sound at the same pitch.

- Acts on every block in every window.
- Arguments:
  - `speed` (a number from 0.25 to 4): How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast.
- Returns: nothing.
- Events: [`block.playback.speed_changed`](#blockplaybackspeed_changed).

### Playback events

#### block.playback.loop.on

A block's file now plays again from the start at its end.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playback.loop.toggle`](#loop), [`block.playback.loop.on`](#start-looping), [`window.playback.loop.toggle`](#loop-in-window), [`window.playback.loop.on`](#start-looping-in-window), [`app.playback.loop.toggle`](#loop-in-every-window), or [`app.playback.loop.on`](#start-looping-in-every-window).

#### block.playback.loop.off

A block's file now stops at its end.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playback.loop.toggle`](#loop), [`block.playback.loop.off`](#stop-looping), [`window.playback.loop.toggle`](#loop-in-window), [`window.playback.loop.off`](#stop-looping-in-window), [`app.playback.loop.toggle`](#loop-in-every-window), or [`app.playback.loop.off`](#stop-looping-in-every-window).

#### block.playback.ab_loop.on

The part between A and B of a block's file now repeats.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playback.ab_loop.toggle`](#a-b-loop), [`block.playback.ab_loop.on`](#start-a-b-loop), [`window.playback.ab_loop.toggle`](#a-b-loop-in-window), [`window.playback.ab_loop.on`](#start-a-b-loop-in-window), [`app.playback.ab_loop.toggle`](#a-b-loop-in-every-window), or [`app.playback.ab_loop.on`](#start-a-b-loop-in-every-window).

#### block.playback.ab_loop.off

A block's file now plays on past B.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playback.ab_loop.toggle`](#a-b-loop), [`block.playback.ab_loop.off`](#stop-a-b-loop), [`block.playback.ab_loop.clear`](#clear-a-b-loop), [`window.playback.ab_loop.toggle`](#a-b-loop-in-window), [`window.playback.ab_loop.off`](#stop-a-b-loop-in-window), [`window.playback.ab_loop.clear`](#clear-a-b-loop-in-window), [`app.playback.ab_loop.toggle`](#a-b-loop-in-every-window), [`app.playback.ab_loop.off`](#stop-a-b-loop-in-every-window), [`app.playback.ab_loop.clear`](#clear-a-b-loop-in-every-window), or another file that opens in the block, which clears both points.

#### block.playback.ab_loop_changed

A point of the A-B loop of a block changed. The part from A to B repeats while the loop is on.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `a`: Where the part starts, in seconds, or none if A is not set.
  - `b`: Where the part ends, in seconds, or none if B is not set.
- Caused by: [`block.playback.ab_loop.set_a`](#set-a-b-loop-start), [`block.playback.ab_loop.set_b`](#set-a-b-loop-end), [`block.playback.ab_loop.clear`](#clear-a-b-loop), [`window.playback.ab_loop.set_a`](#set-a-b-loop-start-in-window), [`window.playback.ab_loop.set_b`](#set-a-b-loop-end-in-window), [`window.playback.ab_loop.clear`](#clear-a-b-loop-in-window), [`app.playback.ab_loop.set_a`](#set-a-b-loop-start-in-every-window), [`app.playback.ab_loop.set_b`](#set-a-b-loop-end-in-every-window), [`app.playback.ab_loop.clear`](#clear-a-b-loop-in-every-window), or another file that opens in the block, which clears both points.

#### block.playback.opened

A file opened in a block, and it is paused at its start.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `title`: What its header shows without a label: the name of the file or of the stream.
  - `file`: Its path, or none for a stream.
  - `url`: The URL of the stream, or none for a file.
  - `duration`: How long it plays, in seconds, or none for a live stream.
- Caused by: [`app.open`](#open-paths-or-urls), [`block.playback.skip`](#skip-intro-or-credits), [`block.playback.previous_file`](#previous-file), [`block.playback.next_file`](#next-file), [`block.playback.play_file`](#play-file-instead), [`window.playback.previous_file`](#previous-file-in-window), [`window.playback.next_file`](#next-file-in-window), [`window.playback.play_file`](#play-file-instead-in-window), [`app.playback.previous_file`](#previous-file-in-every-window), [`app.playback.next_file`](#next-file-in-every-window), [`app.playback.play_file`](#play-file-instead-in-every-window), [`block.playlist.play`](#play-from-playlist), files that you drop on a window or pick after `window.open_files` or `window.open_url` asks for them, or a playlist going on to its next file, or a folder going on to its next episode, after a file plays to its end.

#### block.playback.open_failed

A file failed to open.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `error`: The reason.
- Caused by: a file that Plays cannot play, or a stream that it cannot reach.

#### block.playback.failed

A file stopped playing because of an error.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `error`: The reason.
- Caused by: a damaged file, or a stream that went away.

#### block.playback.playing

A file began to play. This event comes once the file moves. It does not come while the file is set to play but waits for data, such as just after it opens or after a seek.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `position`: How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
  - `time`: Where it is, in seconds.
  - `frame`: The number of the frame that shows at that time, from 0, or none for sound alone.
- Caused by: [`block.playback.play_pause`](#playpause), [`block.playback.play`](#play), [`block.playback.skip`](#skip-intro-or-credits), [`block.playback.previous_file`](#previous-file), [`block.playback.next_file`](#next-file), [`block.playback.play_file`](#play-file-instead), [`block.playback.sync_all`](#sync-all-to-this-block), [`window.playback.play_pause`](#playpause-in-window), [`window.playback.play`](#play-in-window), [`window.playback.previous_file`](#previous-file-in-window), [`window.playback.next_file`](#next-file-in-window), [`window.playback.play_file`](#play-file-instead-in-window), [`app.playback.play_pause`](#playpause-in-every-window), [`app.playback.play`](#play-in-every-window), [`app.playback.previous_file`](#previous-file-in-every-window), [`app.playback.next_file`](#next-file-in-every-window), [`app.playback.play_file`](#play-file-instead-in-every-window), [`cast.to`](#play-on), a file that opens while Autoplay is on, or a playlist going on to its next file, or a folder going on to its next episode, after a file plays to its end.

#### block.playback.paused

A file paused.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `position`: How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
  - `time`: Where it is, in seconds.
  - `frame`: The number of the frame that shows at that time, from 0, or none for sound alone.
- Caused by: [`block.playback.play_pause`](#playpause), [`block.playback.pause`](#pause), [`block.playback.next_frame`](#next-frame), [`block.playback.previous_frame`](#previous-frame), [`block.playback.sync_all`](#sync-all-to-this-block), [`window.playback.play_pause`](#playpause-in-window), [`window.playback.pause`](#pause-in-window), [`window.playback.next_frame`](#next-frame-in-window), [`window.playback.previous_frame`](#previous-frame-in-window), [`app.playback.play_pause`](#playpause-in-every-window), [`app.playback.pause`](#pause-in-every-window), [`app.playback.next_frame`](#next-frame-in-every-window), [`app.playback.previous_frame`](#previous-frame-in-every-window), or [`cast.stop`](#play-here).

#### block.playback.seeked

A seek moved a file to another time, here or on the device that it is cast to. The payload tells where it went.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `position`: How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
  - `time`: Where it is, in seconds.
  - `frame`: The number of the frame that shows at that time, from 0, or none for sound alone.
- Caused by: [`block.playback.seek`](#seek-to), [`block.playback.seek_to_percent`](#seek-to-percent), [`block.playback.seek_forward`](#seek-forward), [`block.playback.seek_backward`](#seek-backward), [`block.playback.next_frame`](#next-frame), [`block.playback.previous_frame`](#previous-frame), [`block.playback.next_chapter`](#next-chapter), [`block.playback.previous_chapter`](#previous-chapter), [`block.playback.skip`](#skip-intro-or-credits), [`block.playback.go_to_chapter`](#go-to-chapter), [`block.playback.restart`](#restart), [`block.playback.sync_all`](#sync-all-to-this-block), [`window.playback.seek`](#seek-to-in-window), [`window.playback.seek_to_percent`](#seek-to-percent-in-window), [`window.playback.seek_forward`](#seek-forward-in-window), [`window.playback.seek_backward`](#seek-backward-in-window), [`window.playback.next_frame`](#next-frame-in-window), [`window.playback.previous_frame`](#previous-frame-in-window), [`window.playback.next_chapter`](#next-chapter-in-window), [`window.playback.previous_chapter`](#previous-chapter-in-window), [`window.playback.go_to_chapter`](#go-to-chapter-in-window), [`window.playback.restart`](#restart-in-window), [`app.playback.seek`](#seek-to-in-every-window), [`app.playback.seek_to_percent`](#seek-to-percent-in-every-window), [`app.playback.seek_forward`](#seek-forward-in-every-window), [`app.playback.seek_backward`](#seek-backward-in-every-window), [`app.playback.next_frame`](#next-frame-in-every-window), [`app.playback.previous_frame`](#previous-frame-in-every-window), [`app.playback.next_chapter`](#next-chapter-in-every-window), [`app.playback.previous_chapter`](#previous-chapter-in-every-window), [`app.playback.go_to_chapter`](#go-to-chapter-in-every-window), or [`app.playback.restart`](#restart-in-every-window).

#### block.playback.ended

A file played to its end, and stopped there.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `position`: How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
  - `time`: Where it is, in seconds.
  - `frame`: The number of the frame that shows at that time, from 0, or none for sound alone.
- Caused by: [`block.playback.seek`](#seek-to), [`block.playback.seek_to_percent`](#seek-to-percent), [`block.playback.seek_forward`](#seek-forward), [`window.playback.seek`](#seek-to-in-window), [`window.playback.seek_to_percent`](#seek-to-percent-in-window), [`window.playback.seek_forward`](#seek-forward-in-window), [`app.playback.seek`](#seek-to-in-every-window), [`app.playback.seek_to_percent`](#seek-to-percent-in-every-window), [`app.playback.seek_forward`](#seek-forward-in-every-window), or a file playing to its end.

#### block.playback.position

Where a file is as it plays. Only listeners who ask for positions get this event, at most once a second, and only after the file moves.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `position`: How far through the file it is, from 0 to 1. It is none while the duration is not known, as for a live stream.
  - `time`: Where it is, in seconds.
  - `frame`: The number of the frame that shows at that time, from 0, or none for sound alone.
  - `duration`: How long it plays, in seconds, or none for a live stream.
- Caused by: a file playing.

#### block.playback.speed_changed

A block's file plays faster or slower.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `speed`: How fast it plays, as `block.playback.set_speed` takes it, where 1 is its own speed.
- Caused by: [`block.playback.faster`](#faster), [`block.playback.slower`](#slower), [`block.playback.normal_speed`](#normal-speed), [`block.playback.set_speed`](#speed), [`window.playback.faster`](#faster-in-window), [`window.playback.slower`](#slower-in-window), [`window.playback.normal_speed`](#normal-speed-in-window), [`window.playback.set_speed`](#speed-in-window), [`app.playback.faster`](#faster-in-every-window), [`app.playback.slower`](#slower-in-every-window), [`app.playback.normal_speed`](#normal-speed-in-every-window), [`app.playback.set_speed`](#speed-in-every-window), or the start of a cast to a device that plays at its own speed, as all but another Plays do.

#### block.playback.chapter_changed

A file is now in another chapter.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `chapter`: The chapter, from 1, or none before the first chapter.
- Caused by: [`block.playback.seek`](#seek-to), [`block.playback.seek_to_percent`](#seek-to-percent), [`block.playback.seek_forward`](#seek-forward), [`block.playback.seek_backward`](#seek-backward), [`block.playback.next_chapter`](#next-chapter), [`block.playback.previous_chapter`](#previous-chapter), [`block.playback.skip`](#skip-intro-or-credits), [`block.playback.go_to_chapter`](#go-to-chapter), [`block.playback.restart`](#restart), [`window.playback.seek`](#seek-to-in-window), [`window.playback.seek_to_percent`](#seek-to-percent-in-window), [`window.playback.seek_forward`](#seek-forward-in-window), [`window.playback.seek_backward`](#seek-backward-in-window), [`window.playback.next_chapter`](#next-chapter-in-window), [`window.playback.previous_chapter`](#previous-chapter-in-window), [`window.playback.go_to_chapter`](#go-to-chapter-in-window), [`window.playback.restart`](#restart-in-window), [`app.playback.seek`](#seek-to-in-every-window), [`app.playback.seek_to_percent`](#seek-to-percent-in-every-window), [`app.playback.seek_forward`](#seek-forward-in-every-window), [`app.playback.seek_backward`](#seek-backward-in-every-window), [`app.playback.next_chapter`](#next-chapter-in-every-window), [`app.playback.previous_chapter`](#previous-chapter-in-every-window), [`app.playback.go_to_chapter`](#go-to-chapter-in-every-window), [`app.playback.restart`](#restart-in-every-window), or a file playing into its next chapter.

#### block.playback.track_changed

Another track of a file plays, or no track of its kind plays.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `kind`: The kind of track: video, audio or subtitles.
  - `track`: The track that plays, from 1 among the tracks of its kind as the tracks menu lists them, or none for no track.
- Caused by: [`block.playback.seek_backward`](#seek-backward), [`window.playback.seek_backward`](#seek-backward-in-window), [`app.playback.seek_backward`](#seek-backward-in-every-window), [`block.audio.next_track`](#next-audio-track), [`block.audio.previous_track`](#previous-audio-track), [`block.audio.select_track`](#pick-audio-track), [`block.audio.add_file`](#add-audio-file), [`window.audio.next_track`](#next-audio-track-in-window), [`window.audio.previous_track`](#previous-audio-track-in-window), [`window.audio.select_track`](#pick-audio-track-in-window), [`app.audio.next_track`](#next-audio-track-in-every-window), [`app.audio.previous_track`](#previous-audio-track-in-every-window), [`app.audio.select_track`](#pick-audio-track-in-every-window), [`block.subtitles.next_track`](#next-subtitles), [`block.subtitles.previous_track`](#previous-subtitles), [`block.subtitles.select_track`](#pick-subtitles), [`block.subtitles.add_file`](#add-subtitle-file), [`block.subtitles.toggle`](#showhide-subtitles), [`block.subtitles.on`](#show-subtitles), [`block.subtitles.off`](#hide-subtitles), [`window.subtitles.next_track`](#next-subtitles-in-window), [`window.subtitles.previous_track`](#previous-subtitles-in-window), [`window.subtitles.select_track`](#pick-subtitles-in-window), [`window.subtitles.toggle`](#showhide-subtitles-in-window), [`window.subtitles.on`](#show-subtitles-in-window), [`window.subtitles.off`](#hide-subtitles-in-window), [`app.subtitles.next_track`](#next-subtitles-in-every-window), [`app.subtitles.previous_track`](#previous-subtitles-in-every-window), [`app.subtitles.select_track`](#pick-subtitles-in-every-window), [`app.subtitles.toggle`](#showhide-subtitles-in-every-window), [`app.subtitles.on`](#show-subtitles-in-every-window), [`app.subtitles.off`](#hide-subtitles-in-every-window), [`block.video.next_track`](#next-video-track), [`block.video.previous_track`](#previous-video-track), [`block.video.select_track`](#pick-video-track), [`window.video.next_track`](#next-video-track-in-window), [`window.video.previous_track`](#previous-video-track-in-window), [`window.video.select_track`](#pick-video-track-in-window), [`app.video.next_track`](#next-video-track-in-every-window), [`app.video.previous_track`](#previous-video-track-in-every-window), or [`app.video.select_track`](#pick-video-track-in-every-window).

## Audio

### Audio in a block

#### Volume Up

`block.audio.volume_up`: Turn up the volume of the block, and unmute it. The volume goes up to the maximum volume, which you set in Settings. Above 100%, loud moments are limited so that they do not distort.

- Acts on a block.
- Keys: ↑
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Volume Down

`block.audio.volume_down`: Turn the block's volume down.

- Acts on a block.
- Keys: ↓
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Set Volume

`block.audio.set_volume`: Set the volume of the block. If the volume is more than the maximum volume, which you set in Settings, the block gets the maximum volume. If the volume is more than 0, also unmute the block.

- Acts on a block.
- Arguments:
  - `volume` (a number from 0 to 200): How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Mute/Unmute

`block.audio.mute.toggle`: Mute the block, or play its sound again.

- Acts on a block.
- Keys: M
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon), [`block.audio.mute.off`](#blockaudiomuteoff).

#### Mute

`block.audio.mute.on`: Mute the block, unless it is muted already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon).

#### Unmute

`block.audio.mute.off`: Play the block's sound again, unless it plays already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.off`](#blockaudiomuteoff).

#### Next Audio Track

`block.audio.next_track`: Play the next audio track of the file. From the last track, go to the first.

- Acts on a block.
- Keys: W
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Audio Track

`block.audio.previous_track`: Play the previous audio track of the file. From the first track, go to the last.

- Acts on a block.
- Keys: ⇧W
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Audio Track

`block.audio.select_track`: Play one of the file's audio tracks.

- Acts on a block.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Add Audio File…

`block.audio.add_file`: Play the sound of another file with the picture of this file. The other file can have any name and be in any folder. Its sound is a new track after the tracks of the file, and Plays picks it. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.

- Acts on a block.
- Arguments:
  - `path` (text, optional): The path of the file. With none, you pick the file in a dialog.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Audio Earlier

`block.audio.earlier`: Play the block's sound a little earlier than its picture.

- Acts on a block.
- Keys: Q
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Audio Later

`block.audio.later`: Play the block's sound a little later than its picture.

- Acts on a block.
- Keys: E
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Audio Delay

`block.audio.reset_delay`: Play the block's sound with its picture again.

- Acts on a block.
- Keys: ⌃⌫
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Night Mode

`block.audio.night_mode.toggle`: Make the loud parts of the sound quieter and the quiet parts louder, or play them as they are. Plays keeps this with the file.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon), [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Start Night Mode

`block.audio.night_mode.on`: Make the loud parts of the sound quieter and the quiet parts louder, unless they are already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon).

#### Stop Night Mode

`block.audio.night_mode.off`: Play the loud and the quiet parts of the sound as they are, unless they play that way already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Dialogue Boost

`block.audio.dialogue_boost.toggle`: Make the center channel louder, where films have most of their dialogue, or play it as it is. This is for sound with a center channel, such as 5.1 or 7.1. Plays keeps this with the file.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston), [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Start Dialogue Boost

`block.audio.dialogue_boost.on`: Make the center channel louder, where films have most of their dialogue, unless it is louder already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston).

#### Stop Dialogue Boost

`block.audio.dialogue_boost.off`: Play the center channel as it is, unless it plays that way already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Same Loudness

`block.audio.same_loudness.toggle`: Play every file at the same loudness, or as loud as it is. Plays takes the loudness from the ReplayGain or R128 tags of a file, or else measures it, and keeps this with the file.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson), [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Start Same Loudness

`block.audio.same_loudness.on`: Play every file at the same loudness, unless they play so already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson).

#### Stop Same Loudness

`block.audio.same_loudness.off`: Play every file as loud as it is, unless they play so already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Skip Silence

`block.audio.skip_silence.toggle`: Play the pauses in the sound at 4 times the speed, with the picture, or play them as long as they are. A pause is at least half a second long. This is not for live streams, and a cast device plays all pauses as long as they are. Plays keeps this with the file.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon), [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Start Skipping Silence

`block.audio.skip_silence.on`: Play the pauses in the sound at 4 times the speed, with the picture, unless they play so already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon).

#### Stop Skipping Silence

`block.audio.skip_silence.off`: Play the pauses in the sound as long as they are, unless they play so already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Equalizer

`block.audio.equalizer.toggle`: Change the sound as the bands of the equalizer say, or play it as it is, also without the equalizer in Settings. Plays keeps the bands with the file, also while the equalizer is off.

- Acts on a block.
- Keys: ⌥⌘E
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Start Equalizer

`block.audio.equalizer.on`: Change the sound as the bands of the equalizer say, unless it is on already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Stop Equalizer

`block.audio.equalizer.off`: Play the sound without the equalizer, unless it is off already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer as in Settings

`block.audio.equalizer.use_settings`: Play the block with the equalizer in Settings, and forget the bands of its own. A block does so until you change its equalizer.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer Preset

`block.audio.equalizer.set_preset`: Set all bands of the block's equalizer as a preset says, and turn it on. The block then no longer uses the equalizer in Settings.

- Acts on a block.
- Arguments:
  - `preset` (text): The name of the preset, such as Bass Boost.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Equalizer Band

`block.audio.equalizer.set_band`: Make one band of the sound louder or quieter, and turn the block's equalizer on. The block then no longer uses the equalizer in Settings.

- Acts on a block.
- Arguments:
  - `band` (one of 31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000): The band, by its frequency in Hz.
  - `gain` (a number from -12 to 12): How much louder the band is, in decibels, from -12 to 12.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Save Equalizer Preset

`block.audio.equalizer.save_preset`: Save the bands of the equalizer as a preset. This replaces the preset with the same name.

- Acts on a block.
- Arguments:
  - `name` (text): The name for the preset.
- Returns: nothing.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed).

#### Load Equalizer Preset…

`block.audio.equalizer.load_preset`: Copy the preset in a file to your presets, set all bands of the equalizer as it says, and turn the equalizer on. The file can be one of Equalizer APO, whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json). With no path, Plays asks for one.

- Acts on a block.
- Arguments:
  - `path` (text, optional): The path of the file with the preset. With none, you pick the file in a dialog.
- Returns: nothing.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed), [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Show/Hide Equalizer Window

`block.audio.equalizer.window.toggle`: Show the block's equalizer window beside the window that the block is in, or close it. There you can set each band, and pick, save, load and delete presets.

- Acts on a block.
- Keys: ⌘E
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.window.on`](#blockaudioequalizerwindowon), [`block.audio.equalizer.window.off`](#blockaudioequalizerwindowoff).

#### Show Equalizer Window

`block.audio.equalizer.window.on`: Show the block's equalizer window beside the window that the block is in. There you can set each band, and pick, save, load and delete presets. If it is open already, it comes to the front.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.window.on`](#blockaudioequalizerwindowon).

#### Close Equalizer Window

`block.audio.equalizer.window.off`: Close the block's equalizer window, unless it is closed already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.window.off`](#blockaudioequalizerwindowoff).

### Audio in a window

#### Volume Up in Window

`window.audio.volume_up`: Turn up the volume of every file in the window, and unmute each one. Each volume goes up from its own level.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Volume Down in Window

`window.audio.volume_down`: Turn down the volume of every file in the window. Each volume goes down from its own level.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Set Volume in Window

`window.audio.set_volume`: Set the volume of every file in the window. If the volume is more than 0, also unmute the files.

- Acts on every block in a window.
- Arguments:
  - `volume` (a number from 0 to 200): How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Mute/Unmute in Window

`window.audio.mute.toggle`: If any of the files in the window plays its sound, mute them all. If not, unmute them all.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon), [`block.audio.mute.off`](#blockaudiomuteoff).

#### Mute in Window

`window.audio.mute.on`: Mute every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon).

#### Unmute in Window

`window.audio.mute.off`: Play the sound of every file in the window again.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.off`](#blockaudiomuteoff).

#### Next Audio Track in Window

`window.audio.next_track`: Play the next audio track of every file in the window. From the last track, go to the first.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Audio Track in Window

`window.audio.previous_track`: Play the previous audio track of every file in the window. From the first track, go to the last.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Audio Track in Window

`window.audio.select_track`: Play an audio track in every file in the window that has that track.

- Acts on every block in a window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Audio Earlier in Window

`window.audio.earlier`: Play the sound of every file in the window a little earlier than its picture.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Audio Later in Window

`window.audio.later`: Play the sound of every file in the window a little later than its picture.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Audio Delay in Window

`window.audio.reset_delay`: Play the sound of every file in the window with its picture again.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Night Mode in Window

`window.audio.night_mode.toggle`: Turn on night mode for every file in the window, unless it is on for all of them. If it is, turn it off.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon), [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Start Night Mode in Window

`window.audio.night_mode.on`: Make the loud parts quieter and the quiet parts louder in every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon).

#### Stop Night Mode in Window

`window.audio.night_mode.off`: Play the loud and the quiet parts of every file in the window as they are.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Dialogue Boost in Window

`window.audio.dialogue_boost.toggle`: Make the center channel louder in every file in the window that has one, unless it is louder in all of them. If it is, play it as it is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston), [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Start Dialogue Boost in Window

`window.audio.dialogue_boost.on`: Make the center channel louder in every file in the window that has one.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston).

#### Stop Dialogue Boost in Window

`window.audio.dialogue_boost.off`: Play the center channel of every file in the window as it is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Same Loudness in Window

`window.audio.same_loudness.toggle`: Play every file in the window at the same loudness, unless all of them play so. If they do, play them as loud as they are.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson), [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Start Same Loudness in Window

`window.audio.same_loudness.on`: Play every file in the window at the same loudness.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson).

#### Stop Same Loudness in Window

`window.audio.same_loudness.off`: Play every file in the window as loud as it is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Skip Silence in Window

`window.audio.skip_silence.toggle`: Play the pauses in the sound of every file in the window faster, unless they are faster in all of them. If they are, play them as long as they are.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon), [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Start Skipping Silence in Window

`window.audio.skip_silence.on`: Play the pauses in the sound of every file in the window faster.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon).

#### Stop Skipping Silence in Window

`window.audio.skip_silence.off`: Play the pauses in the sound of every file in the window as long as they are.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Equalizer in Window

`window.audio.equalizer.toggle`: Turn on the equalizer of every file in the window, unless it is on for all of them. If it is, turn it off.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Start Equalizer in Window

`window.audio.equalizer.on`: Change the sound of every file in the window as the bands of its equalizer say.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Stop Equalizer in Window

`window.audio.equalizer.off`: Play every file in the window without the equalizer.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer as in Settings in Window

`window.audio.equalizer.use_settings`: Play every file in the window with the equalizer in Settings, and forget the bands of its own.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer Preset in Window

`window.audio.equalizer.set_preset`: Set all bands of the equalizer of every file in the window as a preset says, and turn each equalizer on.

- Acts on every block in a window.
- Arguments:
  - `preset` (text): The name of the preset, such as Bass Boost.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Equalizer Band in Window

`window.audio.equalizer.set_band`: Make one band of the sound of every file in the window louder or quieter, and turn each equalizer on.

- Acts on every block in a window.
- Arguments:
  - `band` (one of 31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000): The band, by its frequency in Hz.
  - `gain` (a number from -12 to 12): How much louder the band is, in decibels, from -12 to 12.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

### Audio in every window

#### Volume Up in Every Window

`app.audio.volume_up`: Turn up the volume of every file in every window, and unmute each one. Each volume goes up from its own level.

- Acts on every block in every window.
- Keys: ⇧↑
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Volume Down in Every Window

`app.audio.volume_down`: Turn down the volume of every file in every window. Each volume goes down from its own level.

- Acts on every block in every window.
- Keys: ⇧↓
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Set Volume in Every Window

`app.audio.set_volume`: Set the volume of every file in every window. If the volume is more than 0, also unmute the files.

- Acts on every block in every window.
- Arguments:
  - `volume` (a number from 0 to 200): How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are limited so that they do not distort.
- Returns: nothing.
- Events: [`block.audio.volume_changed`](#blockaudiovolume_changed).

#### Mute/Unmute in Every Window

`app.audio.mute.toggle`: If any of the files in every window plays its sound, mute them all. If not, unmute them all.

- Acts on every block in every window.
- Keys: ⇧M
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon), [`block.audio.mute.off`](#blockaudiomuteoff).

#### Mute in Every Window

`app.audio.mute.on`: Mute every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.on`](#blockaudiomuteon).

#### Unmute in Every Window

`app.audio.mute.off`: Play the sound of every file in every window again.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.mute.off`](#blockaudiomuteoff).

#### Next Audio Track in Every Window

`app.audio.next_track`: Play the next audio track of every file in every window. From the last track, go to the first.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Audio Track in Every Window

`app.audio.previous_track`: Play the previous audio track of every file in every window. From the first track, go to the last.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Audio Track in Every Window

`app.audio.select_track`: Play an audio track in every file in every window that has that track.

- Acts on every block in every window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Audio Earlier in Every Window

`app.audio.earlier`: Play the sound of every file in every window a little earlier than its picture.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Audio Later in Every Window

`app.audio.later`: Play the sound of every file in every window a little later than its picture.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Audio Delay in Every Window

`app.audio.reset_delay`: Play the sound of every file in every window with its picture again.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Night Mode in Every Window

`app.audio.night_mode.toggle`: Turn on night mode for every file in every window, unless it is on for all of them. If it is, turn it off.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon), [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Start Night Mode in Every Window

`app.audio.night_mode.on`: Make the loud parts quieter and the quiet parts louder in every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.on`](#blockaudionight_modeon).

#### Stop Night Mode in Every Window

`app.audio.night_mode.off`: Play the loud and the quiet parts of every file in every window as they are.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.night_mode.off`](#blockaudionight_modeoff).

#### Dialogue Boost in Every Window

`app.audio.dialogue_boost.toggle`: Make the center channel louder in every file in every window that has one, unless it is louder in all of them. If it is, play it as it is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston), [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Start Dialogue Boost in Every Window

`app.audio.dialogue_boost.on`: Make the center channel louder in every file in every window that has one.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.on`](#blockaudiodialogue_booston).

#### Stop Dialogue Boost in Every Window

`app.audio.dialogue_boost.off`: Play the center channel of every file in every window as it is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.dialogue_boost.off`](#blockaudiodialogue_boostoff).

#### Same Loudness in Every Window

`app.audio.same_loudness.toggle`: Play every file in every window at the same loudness, unless all of them play so. If they do, play them as loud as they are.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson), [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Start Same Loudness in Every Window

`app.audio.same_loudness.on`: Play every file in every window at the same loudness.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.on`](#blockaudiosame_loudnesson).

#### Stop Same Loudness in Every Window

`app.audio.same_loudness.off`: Play every file in every window as loud as it is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.same_loudness.off`](#blockaudiosame_loudnessoff).

#### Skip Silence in Every Window

`app.audio.skip_silence.toggle`: Play the pauses in the sound of every file in every window faster, unless they are faster in all of them. If they are, play them as long as they are.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon), [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Start Skipping Silence in Every Window

`app.audio.skip_silence.on`: Play the pauses in the sound of every file in every window faster.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.on`](#blockaudioskip_silenceon).

#### Stop Skipping Silence in Every Window

`app.audio.skip_silence.off`: Play the pauses in the sound of every file in every window as long as they are.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.skip_silence.off`](#blockaudioskip_silenceoff).

#### Equalizer in Every Window

`app.audio.equalizer.toggle`: Turn on the equalizer of every file in every window, unless it is on for all of them. If it is, turn it off.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Start Equalizer in Every Window

`app.audio.equalizer.on`: Change the sound of every file in every window as the bands of its equalizer say.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Stop Equalizer in Every Window

`app.audio.equalizer.off`: Play every file in every window without the equalizer.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer as in Settings in Every Window

`app.audio.equalizer.use_settings`: Play every file in every window with the equalizer in Settings, and forget the bands of its own.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron), [`block.audio.equalizer.off`](#blockaudioequalizeroff).

#### Equalizer Preset in Every Window

`app.audio.equalizer.set_preset`: Set all bands of the equalizer of every file in every window as a preset says, and turn each equalizer on.

- Acts on every block in every window.
- Arguments:
  - `preset` (text): The name of the preset, such as Bass Boost.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

#### Equalizer Band in Every Window

`app.audio.equalizer.set_band`: Make one band of the sound of every file in every window louder or quieter, and turn each equalizer on.

- Acts on every block in every window.
- Arguments:
  - `band` (one of 31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000): The band, by its frequency in Hz.
  - `gain` (a number from -12 to 12): How much louder the band is, in decibels, from -12 to 12.
- Returns: nothing.
- Events: [`block.audio.equalizer_changed`](#blockaudioequalizer_changed), [`block.audio.equalizer.on`](#blockaudioequalizeron).

### Audio events

#### block.audio.volume_changed

A block's volume changed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `volume`: The volume of the block, in percent, as `block.audio.set_volume` takes it.
- Caused by: [`block.audio.volume_up`](#volume-up), [`block.audio.volume_down`](#volume-down), [`block.audio.set_volume`](#set-volume), [`window.audio.volume_up`](#volume-up-in-window), [`window.audio.volume_down`](#volume-down-in-window), [`window.audio.set_volume`](#set-volume-in-window), [`app.audio.volume_up`](#volume-up-in-every-window), [`app.audio.volume_down`](#volume-down-in-every-window), [`app.audio.set_volume`](#set-volume-in-every-window), or a change of the maximum volume in Settings.

#### block.audio.mute.on

A block was muted.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.mute.toggle`](#muteunmute), [`block.audio.mute.on`](#mute), [`window.audio.mute.toggle`](#muteunmute-in-window), [`window.audio.mute.on`](#mute-in-window), [`app.audio.mute.toggle`](#muteunmute-in-every-window), or [`app.audio.mute.on`](#mute-in-every-window).

#### block.audio.mute.off

A block was unmuted.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.mute.toggle`](#muteunmute), [`block.audio.mute.off`](#unmute), [`window.audio.mute.toggle`](#muteunmute-in-window), [`window.audio.mute.off`](#unmute-in-window), [`app.audio.mute.toggle`](#muteunmute-in-every-window), [`app.audio.mute.off`](#unmute-in-every-window), or its volume going up.

#### block.audio.night_mode.on

A block makes loud parts quieter and quiet parts louder.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.night_mode.toggle`](#night-mode), [`block.audio.night_mode.on`](#start-night-mode), [`window.audio.night_mode.toggle`](#night-mode-in-window), [`window.audio.night_mode.on`](#start-night-mode-in-window), [`app.audio.night_mode.toggle`](#night-mode-in-every-window), or [`app.audio.night_mode.on`](#start-night-mode-in-every-window).

#### block.audio.night_mode.off

A block plays loud and quiet parts as they are again.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.night_mode.toggle`](#night-mode), [`block.audio.night_mode.off`](#stop-night-mode), [`window.audio.night_mode.toggle`](#night-mode-in-window), [`window.audio.night_mode.off`](#stop-night-mode-in-window), [`app.audio.night_mode.toggle`](#night-mode-in-every-window), or [`app.audio.night_mode.off`](#stop-night-mode-in-every-window).

#### block.audio.dialogue_boost.on

A block makes the center channel louder.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.dialogue_boost.toggle`](#dialogue-boost), [`block.audio.dialogue_boost.on`](#start-dialogue-boost), [`window.audio.dialogue_boost.toggle`](#dialogue-boost-in-window), [`window.audio.dialogue_boost.on`](#start-dialogue-boost-in-window), [`app.audio.dialogue_boost.toggle`](#dialogue-boost-in-every-window), or [`app.audio.dialogue_boost.on`](#start-dialogue-boost-in-every-window).

#### block.audio.dialogue_boost.off

A block plays the center channel as it is again.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.dialogue_boost.toggle`](#dialogue-boost), [`block.audio.dialogue_boost.off`](#stop-dialogue-boost), [`window.audio.dialogue_boost.toggle`](#dialogue-boost-in-window), [`window.audio.dialogue_boost.off`](#stop-dialogue-boost-in-window), [`app.audio.dialogue_boost.toggle`](#dialogue-boost-in-every-window), or [`app.audio.dialogue_boost.off`](#stop-dialogue-boost-in-every-window).

#### block.audio.same_loudness.on

A block plays every file at the same loudness.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.same_loudness.toggle`](#same-loudness), [`block.audio.same_loudness.on`](#start-same-loudness), [`window.audio.same_loudness.toggle`](#same-loudness-in-window), [`window.audio.same_loudness.on`](#start-same-loudness-in-window), [`app.audio.same_loudness.toggle`](#same-loudness-in-every-window), or [`app.audio.same_loudness.on`](#start-same-loudness-in-every-window).

#### block.audio.equalizer.on

The equalizer of a block was turned on.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.equalizer.toggle`](#equalizer), [`block.audio.equalizer.on`](#start-equalizer), [`block.audio.equalizer.use_settings`](#equalizer-as-in-settings), [`block.audio.equalizer.set_preset`](#equalizer-preset), [`block.audio.equalizer.set_band`](#equalizer-band), [`block.audio.equalizer.load_preset`](#load-equalizer-preset), [`window.audio.equalizer.toggle`](#equalizer-in-window), [`window.audio.equalizer.on`](#start-equalizer-in-window), [`window.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-window), [`window.audio.equalizer.set_preset`](#equalizer-preset-in-window), [`window.audio.equalizer.set_band`](#equalizer-band-in-window), [`app.audio.equalizer.toggle`](#equalizer-in-every-window), [`app.audio.equalizer.on`](#start-equalizer-in-every-window), [`app.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-every-window), [`app.audio.equalizer.set_preset`](#equalizer-preset-in-every-window), or [`app.audio.equalizer.set_band`](#equalizer-band-in-every-window).

#### block.audio.equalizer.off

The equalizer of a block was turned off.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.equalizer.toggle`](#equalizer), [`block.audio.equalizer.off`](#stop-equalizer), [`block.audio.equalizer.use_settings`](#equalizer-as-in-settings), [`window.audio.equalizer.toggle`](#equalizer-in-window), [`window.audio.equalizer.off`](#stop-equalizer-in-window), [`window.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-window), [`app.audio.equalizer.toggle`](#equalizer-in-every-window), [`app.audio.equalizer.off`](#stop-equalizer-in-every-window), or [`app.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-every-window).

#### block.audio.equalizer_changed

The bands of a block's equalizer changed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `bands`: The gain of each band in decibels, from 31 Hz to 16 kHz.
- Caused by: [`block.audio.equalizer.use_settings`](#equalizer-as-in-settings), [`block.audio.equalizer.set_preset`](#equalizer-preset), [`block.audio.equalizer.set_band`](#equalizer-band), [`block.audio.equalizer.load_preset`](#load-equalizer-preset), [`window.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-window), [`window.audio.equalizer.set_preset`](#equalizer-preset-in-window), [`window.audio.equalizer.set_band`](#equalizer-band-in-window), [`app.audio.equalizer.use_settings`](#equalizer-as-in-settings-in-every-window), [`app.audio.equalizer.set_preset`](#equalizer-preset-in-every-window), or [`app.audio.equalizer.set_band`](#equalizer-band-in-every-window).

#### block.audio.equalizer.window.on

A block's equalizer window opened.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.equalizer.window.toggle`](#showhide-equalizer-window), or [`block.audio.equalizer.window.on`](#show-equalizer-window).

#### block.audio.equalizer.window.off

A block's equalizer window closed, but the block did not close.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`window.close`](#close-window), [`block.audio.equalizer.window.toggle`](#showhide-equalizer-window), [`block.audio.equalizer.window.off`](#close-equalizer-window), or the window's own close button.

#### block.audio.same_loudness.off

A block plays every file as loud as it is again.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.same_loudness.toggle`](#same-loudness), [`block.audio.same_loudness.off`](#stop-same-loudness), [`window.audio.same_loudness.toggle`](#same-loudness-in-window), [`window.audio.same_loudness.off`](#stop-same-loudness-in-window), [`app.audio.same_loudness.toggle`](#same-loudness-in-every-window), or [`app.audio.same_loudness.off`](#stop-same-loudness-in-every-window).

#### block.audio.skip_silence.on

A block plays the pauses in its sound faster.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.skip_silence.toggle`](#skip-silence), [`block.audio.skip_silence.on`](#start-skipping-silence), [`window.audio.skip_silence.toggle`](#skip-silence-in-window), [`window.audio.skip_silence.on`](#start-skipping-silence-in-window), [`app.audio.skip_silence.toggle`](#skip-silence-in-every-window), or [`app.audio.skip_silence.on`](#start-skipping-silence-in-every-window).

#### block.audio.skip_silence.off

A block plays the pauses in its sound as long as they are again.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.audio.skip_silence.toggle`](#skip-silence), [`block.audio.skip_silence.off`](#stop-skipping-silence), [`window.audio.skip_silence.toggle`](#skip-silence-in-window), [`window.audio.skip_silence.off`](#stop-skipping-silence-in-window), [`app.audio.skip_silence.toggle`](#skip-silence-in-every-window), or [`app.audio.skip_silence.off`](#stop-skipping-silence-in-every-window).

## Subtitles

### Subtitles in a block

#### Next Subtitles

`block.subtitles.next_track`: Show the next subtitles of the file. After the last subtitles, show none.

- Acts on a block.
- Keys: S
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Previous Subtitles

`block.subtitles.previous_track`: Show the previous subtitles of the file. If none show, show the last subtitles.

- Acts on a block.
- Keys: ⇧S
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Pick Subtitles

`block.subtitles.select_track`: Show one of the file's subtitles, or none.

- Acts on a block.
- Arguments:
  - `number` (a whole number, at least 1, optional): The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Add Subtitle File…

`block.subtitles.add_file`: Show the subtitles of another file. The other file can have any name and be in any folder. Its subtitles are a new track after the tracks of the file, and Plays picks it. Plays names the track from the name of the file, as it does for subtitle files beside a file. Plays keeps it with the file, and adds it again each time the file opens. With no path, Plays asks for one.

- Acts on a block.
- Arguments:
  - `path` (text, optional): The path of the file. With none, you pick the file in a dialog.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson).

#### Show/Hide Subtitles

`block.subtitles.toggle`: Hide the subtitles that show, or show the hidden ones.

- Acts on a block.
- Keys: ⌘S
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Show Subtitles

`block.subtitles.on`: Show the hidden subtitles, or the first subtitles of the file, unless some show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Hide Subtitles

`block.subtitles.off`: Hide the subtitles that show, unless none show.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Forced Subtitles Only

`block.subtitles.forced.toggle`: Show only the forced events of the bitmap subtitles that show, such as the foreign lines of a film, or show all events again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon), [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Show Forced Subtitles Only

`block.subtitles.forced.on`: Show only the forced events of the bitmap subtitles that show, unless only those show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon).

#### Show All Subtitles

`block.subtitles.forced.off`: Show all events of the bitmap subtitles that show, unless all show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Bigger Subtitles

`block.subtitles.bigger`: Make every file's subtitles bigger.

- Acts on a block.
- Keys: =
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Smaller Subtitles

`block.subtitles.smaller`: Make every file's subtitles smaller.

- Acts on a block.
- Keys: -
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Move Subtitles Up

`block.subtitles.up`: Show every file's subtitles higher up.

- Acts on a block.
- Keys: R
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Move Subtitles Down

`block.subtitles.down`: Show every file's subtitles lower down.

- Acts on a block.
- Keys: F
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Subtitles Earlier

`block.subtitles.earlier`: Show the block's subtitles a little earlier.

- Acts on a block.
- Keys: A
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Subtitles Later

`block.subtitles.later`: Show the block's subtitles a little later.

- Acts on a block.
- Keys: D
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Subtitle Delay

`block.subtitles.reset_delay`: Show the block's subtitles at their own times again, as they are timed and with no delay.

- Acts on a block.
- Keys: ⇧⌫
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Sync Subtitles to Sound

`block.subtitles.sync`: Fit the subtitles that show in the block to the speech in its sound. If they were timed for a video of another frame rate, Plays speeds them up or slows them down. Then Plays moves them later or earlier by as much as they are off, as their delay. Plays listens to all of the sound, which takes a while. This works for the subtitles of a file, not of a stream, and not for captions. Reset Subtitle Delay puts them back.

- Acts on a block.
- Arguments: none.
- Returns: {speed: {from, to} or null, delay}: the new timing of the subtitles, which Plays sends once it is done. The speed has the frame rate that they were timed for and the frame rate of the video. It is null for subtitles shown as they are timed. The delay is in seconds.
- Events: none.

### Subtitles in a window

#### Next Subtitles in Window

`window.subtitles.next_track`: Show the next subtitles of every file in the window. After the last subtitles, show none.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Previous Subtitles in Window

`window.subtitles.previous_track`: Show the previous subtitles of every file in the window. If none show, show the last subtitles.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Pick Subtitles in Window

`window.subtitles.select_track`: Show subtitles in every file in the window that has them, or show none.

- Acts on every block in a window.
- Arguments:
  - `number` (a whole number, at least 1, optional): The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Show/Hide Subtitles in Window

`window.subtitles.toggle`: If each of the files in the window that has subtitles shows them, hide the subtitles in all of them. If not, show the subtitles in all of them.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Show Subtitles in Window

`window.subtitles.on`: Show the hidden subtitles, or the first subtitles, of every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Hide Subtitles in Window

`window.subtitles.off`: Hide the subtitles of every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Forced Subtitles Only in Window

`window.subtitles.forced.toggle`: If each of the files in the window shows all events of its bitmap subtitles, show only the forced events in all of them. If not, show all events in each one.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon), [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Show Forced Subtitles Only in Window

`window.subtitles.forced.on`: Show only the forced events of the bitmap subtitles that show in every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon).

#### Show All Subtitles in Window

`window.subtitles.forced.off`: Show all events of the bitmap subtitles that show in every file in the window.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Subtitles Earlier in Window

`window.subtitles.earlier`: Show the subtitles of every file in the window a little earlier.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Subtitles Later in Window

`window.subtitles.later`: Show the subtitles of every file in the window a little later.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Subtitle Delay in Window

`window.subtitles.reset_delay`: Show the subtitles of every file in the window at their own times again.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

### Subtitles in every window

#### Next Subtitles in Every Window

`app.subtitles.next_track`: Show the next subtitles of every file in every window. After the last subtitles, show none.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Previous Subtitles in Every Window

`app.subtitles.previous_track`: Show the previous subtitles of every file in every window. If none show, show the last subtitles.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Pick Subtitles in Every Window

`app.subtitles.select_track`: Show subtitles in every file in every window that has them, or show none.

- Acts on every block in every window.
- Arguments:
  - `number` (a whole number, at least 1, optional): The number of the track, from 1, in the order of the tracks menu. Without a number, no subtitles show.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed), [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff).

#### Show/Hide Subtitles in Every Window

`app.subtitles.toggle`: If each of the files in every window that has subtitles shows them, hide the subtitles in all of them. If not, show the subtitles in all of them.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Show Subtitles in Every Window

`app.subtitles.on`: Show the hidden subtitles, or the first subtitles, of every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.on`](#blocksubtitleson), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Hide Subtitles in Every Window

`app.subtitles.off`: Hide the subtitles of every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.off`](#blocksubtitlesoff), [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Forced Subtitles Only in Every Window

`app.subtitles.forced.toggle`: If each of the files in every window shows all events of its bitmap subtitles, show only the forced events in all of them. If not, show all events in each one.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon), [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Show Forced Subtitles Only in Every Window

`app.subtitles.forced.on`: Show only the forced events of the bitmap subtitles that show in every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.on`](#blocksubtitlesforcedon).

#### Show All Subtitles in Every Window

`app.subtitles.forced.off`: Show all events of the bitmap subtitles that show in every file in every window.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.subtitles.forced.off`](#blocksubtitlesforcedoff).

#### Subtitles Earlier in Every Window

`app.subtitles.earlier`: Show the subtitles of every file in every window a little earlier.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Subtitles Later in Every Window

`app.subtitles.later`: Show the subtitles of every file in every window a little later.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Reset Subtitle Delay in Every Window

`app.subtitles.reset_delay`: Show the subtitles of every file in every window at their own times again.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

### Subtitles events

#### block.subtitles.on

A block's subtitles show. Before, no subtitle track was picked, and now one is.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playback.seek_backward`](#seek-backward), [`window.playback.seek_backward`](#seek-backward-in-window), [`app.playback.seek_backward`](#seek-backward-in-every-window), [`block.subtitles.next_track`](#next-subtitles), [`block.subtitles.previous_track`](#previous-subtitles), [`block.subtitles.select_track`](#pick-subtitles), [`block.subtitles.add_file`](#add-subtitle-file), [`block.subtitles.toggle`](#showhide-subtitles), [`block.subtitles.on`](#show-subtitles), [`window.subtitles.next_track`](#next-subtitles-in-window), [`window.subtitles.previous_track`](#previous-subtitles-in-window), [`window.subtitles.select_track`](#pick-subtitles-in-window), [`window.subtitles.toggle`](#showhide-subtitles-in-window), [`window.subtitles.on`](#show-subtitles-in-window), [`app.subtitles.next_track`](#next-subtitles-in-every-window), [`app.subtitles.previous_track`](#previous-subtitles-in-every-window), [`app.subtitles.select_track`](#pick-subtitles-in-every-window), [`app.subtitles.toggle`](#showhide-subtitles-in-every-window), or [`app.subtitles.on`](#show-subtitles-in-every-window).

#### block.subtitles.off

A block's subtitles hid. No subtitle track is picked now.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.subtitles.next_track`](#next-subtitles), [`block.subtitles.previous_track`](#previous-subtitles), [`block.subtitles.select_track`](#pick-subtitles), [`block.subtitles.toggle`](#showhide-subtitles), [`block.subtitles.off`](#hide-subtitles), [`window.subtitles.next_track`](#next-subtitles-in-window), [`window.subtitles.previous_track`](#previous-subtitles-in-window), [`window.subtitles.select_track`](#pick-subtitles-in-window), [`window.subtitles.toggle`](#showhide-subtitles-in-window), [`window.subtitles.off`](#hide-subtitles-in-window), [`app.subtitles.next_track`](#next-subtitles-in-every-window), [`app.subtitles.previous_track`](#previous-subtitles-in-every-window), [`app.subtitles.select_track`](#pick-subtitles-in-every-window), [`app.subtitles.toggle`](#showhide-subtitles-in-every-window), or [`app.subtitles.off`](#hide-subtitles-in-every-window).

#### block.subtitles.forced.on

A block's bitmap subtitles show only their forced events.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.subtitles.forced.toggle`](#forced-subtitles-only), [`block.subtitles.forced.on`](#show-forced-subtitles-only), [`window.subtitles.forced.toggle`](#forced-subtitles-only-in-window), [`window.subtitles.forced.on`](#show-forced-subtitles-only-in-window), [`app.subtitles.forced.toggle`](#forced-subtitles-only-in-every-window), or [`app.subtitles.forced.on`](#show-forced-subtitles-only-in-every-window).

#### block.subtitles.forced.off

A block's subtitles show all their events. Before, they showed only their forced events.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.subtitles.forced.toggle`](#forced-subtitles-only), [`block.subtitles.forced.off`](#show-all-subtitles), [`window.subtitles.forced.toggle`](#forced-subtitles-only-in-window), [`window.subtitles.forced.off`](#show-all-subtitles-in-window), [`app.subtitles.forced.toggle`](#forced-subtitles-only-in-every-window), or [`app.subtitles.forced.off`](#show-all-subtitles-in-every-window).

## Video

### Video in a block

#### Picture in Picture

`block.picture_in_picture.toggle`: Play the block in a small window that floats above the windows of every app, or in its block again.

- Acts on a block.
- Keys: ⌃⌘P
- Arguments: none.
- Returns: nothing.
- Events: [`block.picture_in_picture.on`](#blockpicture_in_pictureon), [`block.picture_in_picture.off`](#blockpicture_in_pictureoff).

#### Enter Picture in Picture

`block.picture_in_picture.on`: Play the block in a small window that floats above the windows of every app, unless it plays there already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.picture_in_picture.on`](#blockpicture_in_pictureon).

#### Exit Picture in Picture

`block.picture_in_picture.off`: Play the block in its block again, unless it plays there already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.picture_in_picture.off`](#blockpicture_in_pictureoff).

#### Show/Hide Console

`block.console.toggle`: Show the console over the block's picture, or hide it. The console tells what the file is and how it plays.

- Acts on a block.
- Keys: ~, `
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.on`](#blockconsoleon), [`block.console.off`](#blockconsoleoff).

#### Show Console

`block.console.on`: Show the console over the block's picture, unless it shows already. The console tells what the file is and how it plays.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.on`](#blockconsoleon).

#### Hide Console

`block.console.off`: Hide the console, which tells what the block's file is and how it plays, unless it is hidden already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.off`](#blockconsoleoff).

#### Show/Hide Console Window

`block.console.window.toggle`: Show the block's console window beside the window that the block is in, or close it. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays.

- Acts on a block.
- Keys: ⌥~, ⌥`
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.window.on`](#blockconsolewindowon), [`block.console.window.off`](#blockconsolewindowoff).

#### Show Console Window

`block.console.window.on`: Show the block's console window beside the window that the block is in. It tells what the file or stream is and how it plays. There you can play, pause and skip it, and change its tracks, picture and delays. If it is open already, it comes to the front.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.window.on`](#blockconsolewindowon).

#### Close Console Window

`block.console.window.off`: Close the block's console window, unless it is closed already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.console.window.off`](#blockconsolewindowoff).

#### Next Video Track

`block.video.next_track`: Show the next video track of the file. From the last track, go to the first track.

- Acts on a block.
- Keys: V
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Video Track

`block.video.previous_track`: Show the previous video track of the file. From the first track, go to the last track.

- Acts on a block.
- Keys: ⇧V
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Video Track

`block.video.select_track`: Show one of the video tracks of the file.

- Acts on a block.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Rotate Right

`block.video.rotate_right`: Turn the picture a quarter turn clockwise.

- Acts on a block.
- Keys: ⌘R
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Rotate Left

`block.video.rotate_left`: Turn the picture a quarter turn counterclockwise.

- Acts on a block.
- Keys: ⌘L
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Horizontally

`block.video.flip_horizontally`: Mirror the picture left to right.

- Acts on a block.
- Keys: ⇧⌘H
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Vertically

`block.video.flip_vertically`: Turn the picture upside down as a mirror image.

- Acts on a block.
- Keys: ⇧⌘V
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Aspect Ratio

`block.video.next_aspect_ratio`: Show the picture at the next aspect ratio. From the last one, go to the aspect ratio of the file.

- Acts on a block.
- Keys: X
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Aspect Ratio

`block.video.previous_aspect_ratio`: Show the picture at the previous aspect ratio. From the first one, go to the aspect ratio of the file.

- Acts on a block.
- Keys: ⇧X
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Aspect Ratio

`block.video.set_aspect_ratio`: Show the picture at an aspect ratio, or at the aspect ratio of the file.

- Acts on a block.
- Arguments:
  - `ratio` (one of 1:1, 4:3, 16:10, 16:9, 1.85:1, 2.35:1, optional): The aspect ratio. With none, the picture has the aspect ratio of the file.
- Returns: nothing.
- Events: none.

#### Next Crop

`block.video.next_crop`: Crop the picture to the next shape. From the last shape, remove the crop.

- Acts on a block.
- Keys: C
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Crop

`block.video.previous_crop`: Crop the picture to the previous shape. From the first shape, remove the crop.

- Acts on a block.
- Keys: ⇧C
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Crop

`block.video.set_crop`: Crop the picture to a shape, or remove the crop.

- Acts on a block.
- Arguments:
  - `crop` (one of Black Bars, 1:1, 4:3, 16:9, 1.85:1, 2.39:1, optional): The shape. With none, the picture has no crop.
- Returns: nothing.
- Events: none.

#### Next Projection

`block.video.next_projection`: Show the picture with the next projection of 360° video. From the last one, go to what the file says, then to a flat picture.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Projection

`block.video.previous_projection`: Show the picture with the previous projection of 360° video. From a flat picture, go to what the file says, then to the last projection.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Projection

`block.video.set_projection`: Look around in 360° or 180° video whose file does not name its projection, or show the picture flat. Drag the picture to turn the view. Plays keeps the projection with the file. A device that you cast to gets the file as it is, without the view.

- Acts on a block.
- Arguments:
  - `projection` (one of off, 360, 180, cube-map, fisheye, optional): `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.
- Returns: nothing.
- Events: none.

#### Next Color Format

`block.video.next_color_format`: Read the colors of the video as the next format. From the last one, go to what the file says, then to SDR.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Color Format

`block.video.previous_color_format`: Read the colors of the video as the previous format. From SDR, go to what the file says, then to the last format.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Color Format

`block.video.set_color_format`: Say how the colors of the video are coded, if the file does not say it or is wrong. Use it for an HDR video that looks gray, or for an SDR video that looks too bright. The file does not change. Plays keeps the choice for the file.

- Acts on a block.
- Arguments:
  - `color_format` (one of sdr, hdr10, hdr-p3, hlg, optional): `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.
- Returns: nothing.
- Events: none.

#### Reset Picture

`block.video.reset_picture`: Show the picture as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in the block or fill the block, as Settings say.

- Acts on a block.
- Keys: ⌘0
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom In

`block.video.zoom_in`: Make the picture larger. The block shows the middle part of it.

- Acts on a block.
- Keys: ⌘=, ⌘+
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom Out

`block.video.zoom_out`: Make a zoomed picture smaller, until it fits the block again.

- Acts on a block.
- Keys: ⌘-
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom

`block.video.set_zoom`: Set how large the picture is. The block shows the part that has room.

- Acts on a block.
- Arguments:
  - `zoom` (a number from 100 to 1600): The size in percent. 100 is the picture as it fits the block, or fills it.
- Returns: nothing.
- Events: none.

#### Reset Zoom

`block.video.reset_zoom`: Show the picture without a zoom.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Left

`block.video.look_left`: While the picture is zoomed, show more of it towards the left. In 360° video, turn the view that way.

- Acts on a block.
- Keys: ⇧⌘←
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Right

`block.video.look_right`: While the picture is zoomed, show more of it towards the right. In 360° video, turn the view that way.

- Acts on a block.
- Keys: ⇧⌘→
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Up

`block.video.look_up`: While the picture is zoomed, show more of it towards the top. In 360° video, turn the view that way.

- Acts on a block.
- Keys: ⇧⌘↑
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Down

`block.video.look_down`: While the picture is zoomed, show more of it towards the bottom. In 360° video, turn the view that way.

- Acts on a block.
- Keys: ⇧⌘↓
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look to the Front

`block.video.look_to_front`: Turn the view of 360° video back to the front. While a flat picture is zoomed, show its middle.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Take Screenshot

`block.video.take_screenshot`: Save the frame that shows now as a file, and tell where the file is.

- Acts on a block.
- Keys: Z
- Arguments: none.
- Returns: {path}: the path of the file, which Plays sends once it is saved.
- Events: none.

#### Copy Screenshot

`block.video.copy_screenshot`: Copy the frame that shows now to the clipboard, without saving a file.

- Acts on a block.
- Keys: ⌃Z
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Tone Mapping

`block.video.next_tone_mapping`: Fit HDR to the screen with the next curve: Auto, then each curve in Plays in turn.

- Acts on a block.
- Keys: B
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Tone Mapping

`block.video.previous_tone_mapping`: Fit HDR to the screen with the previous curve: each curve in Plays in reverse order, then Auto.

- Acts on a block.
- Keys: ⇧B
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Tone Mapping

`block.video.set_tone_mapping`: Fit HDR to the screen with the curves that the video has, or with one of the curves in Plays.

- Acts on a block.
- Arguments:
  - `curve` (one of auto, bt2390, dolby-static, dolby-static-203, reinhard): If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.
- Returns: nothing.
- Events: none.

#### Next Upscaling

`block.video.next_upscaling`: When the picture shows larger than the video, scale it up the next way: smooth, sharp, then nearest, then smooth again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Upscaling

`block.video.previous_upscaling`: When the picture shows larger than the video, scale it up the previous way: nearest, sharp, then smooth, then nearest again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Upscaling

`block.video.set_upscaling`: When the picture shows larger than the video, scale it up smoothly, or show each video pixel as a block for pixel art.

- Acts on a block.
- Arguments:
  - `upscaling` (one of smooth, sharp, nearest): `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.
- Returns: nothing.
- Events: none.

#### Deinterlace

`block.video.deinterlace.toggle`: Show video made for TV as one frame for each field, so that it moves without combed lines. Or show each frame as it is.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon), [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Start Deinterlacing

`block.video.deinterlace.on`: Show video made for TV as one frame for each field, unless it shows that way already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon).

#### Stop Deinterlacing

`block.video.deinterlace.off`: Show each frame of the video as it is, unless it shows that way already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Next Deblocking

`block.video.next_deblocking`: Smooth the edges of the blocks in the video the next way: off, light, then strong, then off again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Deblocking

`block.video.previous_deblocking`: Smooth the edges of the blocks in the video the previous way: strong, light, then off, then strong again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Deblocking

`block.video.set_deblocking`: Smooth the edges of the blocks that older video shows at low bitrates: lightly, strongly, or not at all.

- Acts on a block.
- Arguments:
  - `deblocking` (one of off, light, strong): `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.
- Returns: nothing.
- Events: none.

#### Next Debanding

`block.video.next_debanding`: Smooth the bands in flat areas of the video the next way: off, light, then strong, then off again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Debanding

`block.video.previous_debanding`: Smooth the bands in flat areas of the video the previous way: strong, light, then off, then strong again.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Debanding

`block.video.set_debanding`: Smooth the bands and patches that show in flat areas of the video, such as a sky: lightly, strongly, or not at all.

- Acts on a block.
- Arguments:
  - `debanding` (one of off, light, strong): `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.
- Returns: nothing.
- Events: none.

### Video in a window

#### Next Video Track in Window

`window.video.next_track`: Show the next video track of every file in the window. From the last track, go to the first track.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Video Track in Window

`window.video.previous_track`: Show the previous video track of every file in the window. From the first track, go to the last track.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Video Track in Window

`window.video.select_track`: Show a video track in every file in the window that has that track.

- Acts on every block in a window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Rotate Right in Window

`window.video.rotate_right`: Turn the picture of every file in the window a quarter turn clockwise.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Rotate Left in Window

`window.video.rotate_left`: Turn the picture of every file in the window a quarter turn counterclockwise.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Horizontally in Window

`window.video.flip_horizontally`: Mirror the picture of every file in the window left to right.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Vertically in Window

`window.video.flip_vertically`: Turn the picture of every file in the window upside down as a mirror image.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Aspect Ratio in Window

`window.video.next_aspect_ratio`: Show the picture of every file in the window at its next aspect ratio. From the last one, go to the aspect ratio of the file.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Aspect Ratio in Window

`window.video.previous_aspect_ratio`: Show the picture of every file in the window at its previous aspect ratio. From the first one, go to the aspect ratio of the file.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Aspect Ratio in Window

`window.video.set_aspect_ratio`: Show the picture of every file in the window at an aspect ratio, or at the aspect ratio of the file.

- Acts on every block in a window.
- Arguments:
  - `ratio` (one of 1:1, 4:3, 16:10, 16:9, 1.85:1, 2.35:1, optional): The aspect ratio. With none, the picture has the aspect ratio of the file.
- Returns: nothing.
- Events: none.

#### Next Crop in Window

`window.video.next_crop`: Crop the picture of every file in the window to its next shape. From the last shape, remove the crop.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Crop in Window

`window.video.previous_crop`: Crop the picture of every file in the window to its previous shape. From the first shape, remove the crop.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Crop in Window

`window.video.set_crop`: Crop the picture of every file in the window to a shape, or remove the crop.

- Acts on every block in a window.
- Arguments:
  - `crop` (one of Black Bars, 1:1, 4:3, 16:9, 1.85:1, 2.39:1, optional): The shape. With none, the picture has no crop.
- Returns: nothing.
- Events: none.

#### Next Projection in Window

`window.video.next_projection`: Show the picture of every file in the window with its next projection of 360° video.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Projection in Window

`window.video.previous_projection`: Show the picture of every file in the window with its previous projection of 360° video.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Projection in Window

`window.video.set_projection`: Look around in every file in the window as 360° or 180° video, or show the pictures flat.

- Acts on every block in a window.
- Arguments:
  - `projection` (one of off, 360, 180, cube-map, fisheye, optional): `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.
- Returns: nothing.
- Events: none.

#### Next Color Format in Window

`window.video.next_color_format`: Read the colors of every video in the window as the next format.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Color Format in Window

`window.video.previous_color_format`: Read the colors of every video in the window as the previous format.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Color Format in Window

`window.video.set_color_format`: Say how the colors of every video in the window are coded, in place of what the files say.

- Acts on every block in a window.
- Arguments:
  - `color_format` (one of sdr, hdr10, hdr-p3, hlg, optional): `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.
- Returns: nothing.
- Events: none.

#### Reset Picture in Window

`window.video.reset_picture`: Show the picture of every file in the window as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its block or fill the block, as Settings say.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom In in Window

`window.video.zoom_in`: Make the picture of every file in the window larger.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom Out in Window

`window.video.zoom_out`: Make each zoomed picture in the window smaller, until it fits its block again.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom in Window

`window.video.set_zoom`: Set how large the picture of every file in the window is.

- Acts on every block in a window.
- Arguments:
  - `zoom` (a number from 100 to 1600): The size in percent. 100 is the picture as it fits the block, or fills it.
- Returns: nothing.
- Events: none.

#### Reset Zoom in Window

`window.video.reset_zoom`: Show the picture of every file in the window without a zoom.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Left in Window

`window.video.look_left`: Show more of each zoomed picture in the window towards the left, and turn the view of 360° video that way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Right in Window

`window.video.look_right`: Show more of each zoomed picture in the window towards the right, and turn the view of 360° video that way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Up in Window

`window.video.look_up`: Show more of each zoomed picture in the window towards the top, and turn the view of 360° video that way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Down in Window

`window.video.look_down`: Show more of each zoomed picture in the window towards the bottom, and turn the view of 360° video that way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look to the Front in Window

`window.video.look_to_front`: Turn the view of every 360° video in the window back to the front, and show the middle of each zoomed picture.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Take Screenshot in Window

`window.video.take_screenshot`: Save the frame that shows now in every file in the window as a file, and tell where each file is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Tone Mapping in Window

`window.video.next_tone_mapping`: Fit the HDR of every file in the window to the screen with its next curve.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Tone Mapping in Window

`window.video.previous_tone_mapping`: Fit the HDR of every file in the window to the screen with its previous curve.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Tone Mapping in Window

`window.video.set_tone_mapping`: Fit the HDR of every file in the window to the screen. Use the curves that its video has, or one of the curves in Plays.

- Acts on every block in a window.
- Arguments:
  - `curve` (one of auto, bt2390, dolby-static, dolby-static-203, reinhard): If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.
- Returns: nothing.
- Events: none.

#### Next Upscaling in Window

`window.video.next_upscaling`: Scale up the picture of every file in the window the next way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Upscaling in Window

`window.video.previous_upscaling`: Scale up the picture of every file in the window the previous way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Upscaling in Window

`window.video.set_upscaling`: When a picture in the window shows larger than its video, scale it up smoothly, or show each video pixel as a block.

- Acts on every block in a window.
- Arguments:
  - `upscaling` (one of smooth, sharp, nearest): `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.
- Returns: nothing.
- Events: none.

#### Deinterlace in Window

`window.video.deinterlace.toggle`: Show the video of every file in the window as one frame for each field, unless all files show it that way already. If they do, show each frame as it is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon), [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Start Deinterlacing in Window

`window.video.deinterlace.on`: Show the video of every file in the window as one frame for each field.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon).

#### Stop Deinterlacing in Window

`window.video.deinterlace.off`: Show each frame of the video of every file in the window as it is.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Next Deblocking in Window

`window.video.next_deblocking`: Smooth the edges of the blocks in the video of every file in the window the next way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Deblocking in Window

`window.video.previous_deblocking`: Smooth the edges of the blocks in the video of every file in the window the previous way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Deblocking in Window

`window.video.set_deblocking`: Smooth the edges of the blocks in the video of every file in the window: lightly, strongly, or not at all.

- Acts on every block in a window.
- Arguments:
  - `deblocking` (one of off, light, strong): `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.
- Returns: nothing.
- Events: none.

#### Next Debanding in Window

`window.video.next_debanding`: Smooth the bands in the video of every file in the window the next way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Debanding in Window

`window.video.previous_debanding`: Smooth the bands in the video of every file in the window the previous way.

- Acts on every block in a window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Debanding in Window

`window.video.set_debanding`: Smooth the bands in the video of every file in the window: lightly, strongly, or not at all.

- Acts on every block in a window.
- Arguments:
  - `debanding` (one of off, light, strong): `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.
- Returns: nothing.
- Events: none.

### Video in every window

#### Next Video Track in Every Window

`app.video.next_track`: Show the next video track of every file in every window. From the last track, go to the first track.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Previous Video Track in Every Window

`app.video.previous_track`: Show the previous video track of every file in every window. From the first track, go to the last track.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Pick Video Track in Every Window

`app.video.select_track`: Show a video track in every file in every window that has that track.

- Acts on every block in every window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the track, from 1, in the order of the tracks menu.
- Returns: nothing.
- Events: [`block.playback.track_changed`](#blockplaybacktrack_changed).

#### Rotate Right in Every Window

`app.video.rotate_right`: Turn the picture of every file in every window a quarter turn clockwise.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Rotate Left in Every Window

`app.video.rotate_left`: Turn the picture of every file in every window a quarter turn counterclockwise.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Horizontally in Every Window

`app.video.flip_horizontally`: Mirror the picture of every file in every window left to right.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Flip Vertically in Every Window

`app.video.flip_vertically`: Turn the picture of every file in every window upside down as a mirror image.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Aspect Ratio in Every Window

`app.video.next_aspect_ratio`: Show the picture of every file in every window at its next aspect ratio. From the last one, go to the aspect ratio of the file.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Aspect Ratio in Every Window

`app.video.previous_aspect_ratio`: Show the picture of every file in every window at its previous aspect ratio. From the first one, go to the aspect ratio of the file.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Aspect Ratio in Every Window

`app.video.set_aspect_ratio`: Show the picture of every file in every window at an aspect ratio, or at the aspect ratio of the file.

- Acts on every block in every window.
- Arguments:
  - `ratio` (one of 1:1, 4:3, 16:10, 16:9, 1.85:1, 2.35:1, optional): The aspect ratio. With none, the picture has the aspect ratio of the file.
- Returns: nothing.
- Events: none.

#### Next Crop in Every Window

`app.video.next_crop`: Crop the picture of every file in every window to its next shape. From the last shape, remove the crop.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Crop in Every Window

`app.video.previous_crop`: Crop the picture of every file in every window to its previous shape. From the first shape, remove the crop.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Crop in Every Window

`app.video.set_crop`: Crop the picture of every file in every window to a shape, or remove the crop.

- Acts on every block in every window.
- Arguments:
  - `crop` (one of Black Bars, 1:1, 4:3, 16:9, 1.85:1, 2.39:1, optional): The shape. With none, the picture has no crop.
- Returns: nothing.
- Events: none.

#### Next Projection in Every Window

`app.video.next_projection`: Show the picture of every file in every window with its next projection of 360° video.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Projection in Every Window

`app.video.previous_projection`: Show the picture of every file in every window with its previous projection of 360° video.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Projection in Every Window

`app.video.set_projection`: Look around in every file in every window as 360° or 180° video, or show the pictures flat.

- Acts on every block in every window.
- Arguments:
  - `projection` (one of off, 360, 180, cube-map, fisheye, optional): `off` shows the picture flat. `360` and `180` are for the most frequent projection (equirectangular) of the whole sphere and of its front half. `cube-map` is for six faces of a cube, and `fisheye` is for one lens of 180°. With none, the picture has the projection that the file names.
- Returns: nothing.
- Events: none.

#### Next Color Format in Every Window

`app.video.next_color_format`: Read the colors of every video in every window as the next format.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Color Format in Every Window

`app.video.previous_color_format`: Read the colors of every video in every window as the previous format.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Color Format in Every Window

`app.video.set_color_format`: Say how the colors of every video in every window are coded, in place of what the files say.

- Acts on every block in every window.
- Arguments:
  - `color_format` (one of sdr, hdr10, hdr-p3, hlg, optional): `sdr` ignores an HDR label. `hdr10` is PQ in BT.2020, `hdr-p3` is PQ in P3, as in many film masters, and `hlg` is HLG in BT.2020. With none, the colors are as the file says.
- Returns: nothing.
- Events: none.

#### Reset Picture in Every Window

`app.video.reset_picture`: Show the picture of every file in every window as it is in the file: not turned, flipped, reshaped, cropped or zoomed, and with the projection and the colors that the file names. Fit it in its block or fill the block, as Settings say.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom In in Every Window

`app.video.zoom_in`: Make the picture of every file in every window larger.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom Out in Every Window

`app.video.zoom_out`: Make each zoomed picture in every window smaller, until it fits its block again.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Zoom in Every Window

`app.video.set_zoom`: Set how large the picture of every file in every window is.

- Acts on every block in every window.
- Arguments:
  - `zoom` (a number from 100 to 1600): The size in percent. 100 is the picture as it fits the block, or fills it.
- Returns: nothing.
- Events: none.

#### Reset Zoom in Every Window

`app.video.reset_zoom`: Show the picture of every file in every window without a zoom.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Left in Every Window

`app.video.look_left`: Show more of each zoomed picture in every window towards the left, and turn the view of 360° video that way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Right in Every Window

`app.video.look_right`: Show more of each zoomed picture in every window towards the right, and turn the view of 360° video that way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Up in Every Window

`app.video.look_up`: Show more of each zoomed picture in every window towards the top, and turn the view of 360° video that way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look Down in Every Window

`app.video.look_down`: Show more of each zoomed picture in every window towards the bottom, and turn the view of 360° video that way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Look to the Front in Every Window

`app.video.look_to_front`: Turn the view of every 360° video in every window back to the front, and show the middle of each zoomed picture.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Take Screenshot in Every Window

`app.video.take_screenshot`: Save the frame that shows now in every file in every window as a file, and tell where each file is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Next Tone Mapping in Every Window

`app.video.next_tone_mapping`: Fit the HDR of every file in every window to the screen with its next curve.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Tone Mapping in Every Window

`app.video.previous_tone_mapping`: Fit the HDR of every file in every window to the screen with its previous curve.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Tone Mapping in Every Window

`app.video.set_tone_mapping`: Fit the HDR of every file in every window to the screen. Use the curves that its video has, or one of the curves in Plays.

- Acts on every block in every window.
- Arguments:
  - `curve` (one of auto, bt2390, dolby-static, dolby-static-203, reinhard): If the video has curves from Dolby Vision or HDR10+, `auto` uses them. If not, `auto` uses the BT.2390 curve. Or give one of the curves in Plays.
- Returns: nothing.
- Events: none.

#### Next Upscaling in Every Window

`app.video.next_upscaling`: Scale up the picture of every file in every window the next way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Upscaling in Every Window

`app.video.previous_upscaling`: Scale up the picture of every file in every window the previous way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Upscaling in Every Window

`app.video.set_upscaling`: When a picture in every window shows larger than its video, scale it up smoothly, or show each video pixel as a block.

- Acts on every block in every window.
- Arguments:
  - `upscaling` (one of smooth, sharp, nearest): `smooth` mixes the pixels of the video softly. `sharp` shows blocks whose edges span one screen pixel, so that they look even at any size. `nearest` shows blocks with hard edges.
- Returns: nothing.
- Events: none.

#### Deinterlace in Every Window

`app.video.deinterlace.toggle`: Show the video of every file in every window as one frame for each field, unless all files show it that way already. If they do, show each frame as it is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon), [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Start Deinterlacing in Every Window

`app.video.deinterlace.on`: Show the video of every file in every window as one frame for each field.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.on`](#blockvideodeinterlaceon).

#### Stop Deinterlacing in Every Window

`app.video.deinterlace.off`: Show each frame of the video of every file in every window as it is.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.video.deinterlace.off`](#blockvideodeinterlaceoff).

#### Next Deblocking in Every Window

`app.video.next_deblocking`: Smooth the edges of the blocks in the video of every file in every window the next way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Deblocking in Every Window

`app.video.previous_deblocking`: Smooth the edges of the blocks in the video of every file in every window the previous way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Deblocking in Every Window

`app.video.set_deblocking`: Smooth the edges of the blocks in the video of every file in every window: lightly, strongly, or not at all.

- Acts on every block in every window.
- Arguments:
  - `deblocking` (one of off, light, strong): `off` shows the edges of the blocks as they are. `light` moves the samples on each side of an edge a little closer together. `strong` averages three samples on each side, where both sides are flat.
- Returns: nothing.
- Events: none.

#### Next Debanding in Every Window

`app.video.next_debanding`: Smooth the bands in the video of every file in every window the next way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Previous Debanding in Every Window

`app.video.previous_debanding`: Smooth the bands in the video of every file in every window the previous way.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Debanding in Every Window

`app.video.set_debanding`: Smooth the bands in the video of every file in every window: lightly, strongly, or not at all.

- Acts on every block in every window.
- Arguments:
  - `debanding` (one of off, light, strong): `off` shows the bands as they are. `light` smooths the smallest steps, which most bands have. `strong` also smooths steps twice as large, and can smooth faint texture with them.
- Returns: nothing.
- Events: none.

### Video events

#### block.picture_in_picture.on

A block began to play in a small window that floats above the windows of every app.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.picture_in_picture.toggle`](#picture-in-picture), or [`block.picture_in_picture.on`](#enter-picture-in-picture).

#### block.picture_in_picture.off

A block plays in its block again, not in the small window.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.picture_in_picture.toggle`](#picture-in-picture), [`block.picture_in_picture.off`](#exit-picture-in-picture), or the small window's own buttons.

#### block.console.on

A block's console showed over its picture. The console tells what its file is and how it plays.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.console.toggle`](#showhide-console), or [`block.console.on`](#show-console).

#### block.console.off

A block's console hid. The console tells what its file is and how it plays.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.console.toggle`](#showhide-console), or [`block.console.off`](#hide-console).

#### block.console.window.on

A block's console window opened.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.console.window.toggle`](#showhide-console-window), or [`block.console.window.on`](#show-console-window).

#### block.console.window.off

A block's console window closed, but the block did not close.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`window.close`](#close-window), [`block.console.window.toggle`](#showhide-console-window), [`block.console.window.off`](#close-console-window), or the window's own close button.

#### block.video.deinterlace.on

A block starts to show its video as one frame for each field.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.video.deinterlace.toggle`](#deinterlace), [`block.video.deinterlace.on`](#start-deinterlacing), [`window.video.deinterlace.toggle`](#deinterlace-in-window), [`window.video.deinterlace.on`](#start-deinterlacing-in-window), [`app.video.deinterlace.toggle`](#deinterlace-in-every-window), or [`app.video.deinterlace.on`](#start-deinterlacing-in-every-window).

#### block.video.deinterlace.off

A block starts to show each frame of its video as it is.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.video.deinterlace.toggle`](#deinterlace), [`block.video.deinterlace.off`](#stop-deinterlacing), [`window.video.deinterlace.toggle`](#deinterlace-in-window), [`window.video.deinterlace.off`](#stop-deinterlacing-in-window), [`app.video.deinterlace.toggle`](#deinterlace-in-every-window), or [`app.video.deinterlace.off`](#stop-deinterlacing-in-every-window).

## Interface

### Interface in a block

#### Show/Hide All

`block.ui.toggle`: If any panel shows over the block's video, hide every panel. If not, show every panel.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.ui.on`](#blockuion), [`block.ui.off`](#blockuioff), [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show All

`block.ui.on`: Show every panel over the block's video.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.ui.on`](#blockuion), [`block.controls.on`](#blockcontrolson), [`block.top_bar.on`](#blocktop_baron), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.notes.on`](#blocknoteson).

#### Hide All

`block.ui.off`: Hide every panel over the block's video.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.ui.off`](#blockuioff), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.off`](#blocknotesoff).

#### Show/Hide Controls

`block.controls.toggle`: Show the seek bar and buttons at the bottom of the block, or hide them.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff).

#### Show Controls

`block.controls.on`: Show the seek bar and buttons at the bottom of the block, unless they show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.controls.on`](#blockcontrolson).

#### Hide Controls

`block.controls.off`: Hide the seek bar and buttons at the bottom of the block, unless they are hidden already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.controls.off`](#blockcontrolsoff).

#### Show/Hide Top Bar

`block.top_bar.toggle`: Show the file's name and buttons at the top of the block, or hide them.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff).

#### Show Top Bar

`block.top_bar.on`: Show the file's name and buttons at the top of the block, unless they show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.top_bar.on`](#blocktop_baron).

#### Hide Top Bar

`block.top_bar.off`: Hide the file's name and buttons at the top of the block, unless they are hidden already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.top_bar.off`](#blocktop_baroff).

#### Show/Hide Switcher

`block.track_switcher.toggle`: Show the reel over the block, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show Switcher

`block.track_switcher.on`: Show the reel over the block, unless it shows already. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.track_switcher.on`](#blocktrack_switcheron).

#### Hide Switcher

`block.track_switcher.off`: Pick without the reel over the block, unless it is hidden already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show/Hide Notes

`block.notes.toggle`: Show notes on what a shortcut changed, such as the volume, over the block, or hide them. Notes on what is wrong still show.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show Notes

`block.notes.on`: Show notes on what a shortcut changed, such as the volume, over the block, unless they show already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.notes.on`](#blocknoteson).

#### Hide Notes

`block.notes.off`: Hide notes on what a shortcut changed over the block, unless they are hidden already. Notes on what is wrong still show.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.notes.off`](#blocknotesoff).

### Interface in a window

#### Show/Hide All in Window

`window.ui.toggle`: If the window shows any panel over the video, hide every panel over the video in each of its blocks. If not, show them all.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.ui.on`](#windowuion), [`window.ui.off`](#windowuioff), [`window.controls.on`](#windowcontrolson), [`window.controls.off`](#windowcontrolsoff), [`window.top_bar.on`](#windowtop_baron), [`window.top_bar.off`](#windowtop_baroff), [`window.track_switcher.on`](#windowtrack_switcheron), [`window.track_switcher.off`](#windowtrack_switcheroff), [`window.notes.on`](#windownoteson), [`window.notes.off`](#windownotesoff), [`block.ui.on`](#blockuion), [`block.ui.off`](#blockuioff), [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show All in Window

`window.ui.on`: Show every panel over the video in each block in the window, and in blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.ui.on`](#windowuion), [`window.controls.on`](#windowcontrolson), [`window.top_bar.on`](#windowtop_baron), [`window.track_switcher.on`](#windowtrack_switcheron), [`window.notes.on`](#windownoteson), [`block.ui.on`](#blockuion), [`block.controls.on`](#blockcontrolson), [`block.top_bar.on`](#blocktop_baron), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.notes.on`](#blocknoteson).

#### Hide All in Window

`window.ui.off`: Hide every panel over the video in each block in the window, and in blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.ui.off`](#windowuioff), [`window.controls.off`](#windowcontrolsoff), [`window.top_bar.off`](#windowtop_baroff), [`window.track_switcher.off`](#windowtrack_switcheroff), [`window.notes.off`](#windownotesoff), [`block.ui.off`](#blockuioff), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.off`](#blocknotesoff).

#### Show/Hide Controls in Window

`window.controls.toggle`: Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it, or hide them.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.controls.on`](#windowcontrolson), [`window.controls.off`](#windowcontrolsoff), [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff).

#### Show Controls in Window

`window.controls.on`: Show the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.controls.on`](#windowcontrolson), [`block.controls.on`](#blockcontrolson).

#### Hide Controls in Window

`window.controls.off`: Hide the seek bar and buttons at the bottom of each block in the window, and of blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.controls.off`](#windowcontrolsoff), [`block.controls.off`](#blockcontrolsoff).

#### Show/Hide Top Bar in Window

`window.top_bar.toggle`: Show the file's name and buttons at the top of each block in the window, and of blocks opened in it, or hide them.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.top_bar.on`](#windowtop_baron), [`window.top_bar.off`](#windowtop_baroff), [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff).

#### Show Top Bar in Window

`window.top_bar.on`: Show the file's name and buttons at the top of each block in the window, and of blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.top_bar.on`](#windowtop_baron), [`block.top_bar.on`](#blocktop_baron).

#### Hide Top Bar in Window

`window.top_bar.off`: Hide the file's name and buttons at the top of each block in the window, and of blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.top_bar.off`](#windowtop_baroff), [`block.top_bar.off`](#blocktop_baroff).

#### Show/Hide Switcher in Window

`window.track_switcher.toggle`: Show the reel over each block in the window, and over blocks opened in it, or pick without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.track_switcher.on`](#windowtrack_switcheron), [`window.track_switcher.off`](#windowtrack_switcheroff), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show Switcher in Window

`window.track_switcher.on`: Show the reel over each block in the window, and over blocks opened in it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.track_switcher.on`](#windowtrack_switcheron), [`block.track_switcher.on`](#blocktrack_switcheron).

#### Hide Switcher in Window

`window.track_switcher.off`: Pick without the reel in each block in the window, and in blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.track_switcher.off`](#windowtrack_switcheroff), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show/Hide Notes in Window

`window.notes.toggle`: Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it, or hide them. Notes on what is wrong still show.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.notes.on`](#windownoteson), [`window.notes.off`](#windownotesoff), [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show Notes in Window

`window.notes.on`: Show notes on what a shortcut changed, such as the volume, over each block in the window and blocks opened in it.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.notes.on`](#windownoteson), [`block.notes.on`](#blocknoteson).

#### Hide Notes in Window

`window.notes.off`: Hide notes on what a shortcut changed over each block in the window and blocks opened in it. Notes on what is wrong still show.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.notes.off`](#windownotesoff), [`block.notes.off`](#blocknotesoff).

### Interface in every window

#### Show/Hide All in Every Window

`app.ui.toggle`: If Settings show any panel over the video, hide every panel in every window. If not, show them all.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.ui.on`](#appuion), [`app.ui.off`](#appuioff), [`app.controls.on`](#appcontrolson), [`app.controls.off`](#appcontrolsoff), [`app.top_bar.on`](#apptop_baron), [`app.top_bar.off`](#apptop_baroff), [`app.track_switcher.on`](#apptrack_switcheron), [`app.track_switcher.off`](#apptrack_switcheroff), [`app.notes.on`](#appnoteson), [`app.notes.off`](#appnotesoff), [`window.ui.on`](#windowuion), [`window.ui.off`](#windowuioff), [`window.controls.on`](#windowcontrolson), [`window.controls.off`](#windowcontrolsoff), [`window.top_bar.on`](#windowtop_baron), [`window.top_bar.off`](#windowtop_baroff), [`window.track_switcher.on`](#windowtrack_switcheron), [`window.track_switcher.off`](#windowtrack_switcheroff), [`window.notes.on`](#windownoteson), [`window.notes.off`](#windownotesoff), [`block.ui.on`](#blockuion), [`block.ui.off`](#blockuioff), [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show All in Every Window

`app.ui.on`: Show every panel over the video in every window, and in windows that open later.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.ui.on`](#appuion), [`app.controls.on`](#appcontrolson), [`app.top_bar.on`](#apptop_baron), [`app.track_switcher.on`](#apptrack_switcheron), [`app.notes.on`](#appnoteson), [`window.ui.on`](#windowuion), [`window.controls.on`](#windowcontrolson), [`window.top_bar.on`](#windowtop_baron), [`window.track_switcher.on`](#windowtrack_switcheron), [`window.notes.on`](#windownoteson), [`block.ui.on`](#blockuion), [`block.controls.on`](#blockcontrolson), [`block.top_bar.on`](#blocktop_baron), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.notes.on`](#blocknoteson).

#### Hide All in Every Window

`app.ui.off`: Hide every panel over the video in every window, and in windows that open later.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.ui.off`](#appuioff), [`app.controls.off`](#appcontrolsoff), [`app.top_bar.off`](#apptop_baroff), [`app.track_switcher.off`](#apptrack_switcheroff), [`app.notes.off`](#appnotesoff), [`window.ui.off`](#windowuioff), [`window.controls.off`](#windowcontrolsoff), [`window.top_bar.off`](#windowtop_baroff), [`window.track_switcher.off`](#windowtrack_switcheroff), [`window.notes.off`](#windownotesoff), [`block.ui.off`](#blockuioff), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.off`](#blocknotesoff).

#### Show/Hide Controls in Every Window

`app.controls.toggle`: Show or hide the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.controls.on`](#appcontrolson), [`app.controls.off`](#appcontrolsoff), [`window.controls.on`](#windowcontrolson), [`window.controls.off`](#windowcontrolsoff), [`block.controls.on`](#blockcontrolson), [`block.controls.off`](#blockcontrolsoff).

#### Show Controls in Every Window

`app.controls.on`: Show the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.controls.on`](#appcontrolson), [`window.controls.on`](#windowcontrolson), [`block.controls.on`](#blockcontrolson).

#### Hide Controls in Every Window

`app.controls.off`: Hide the seek bar and buttons at the bottom of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.controls.off`](#appcontrolsoff), [`window.controls.off`](#windowcontrolsoff), [`block.controls.off`](#blockcontrolsoff).

#### Show/Hide Top Bar in Every Window

`app.top_bar.toggle`: Show or hide the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.top_bar.on`](#apptop_baron), [`app.top_bar.off`](#apptop_baroff), [`window.top_bar.on`](#windowtop_baron), [`window.top_bar.off`](#windowtop_baroff), [`block.top_bar.on`](#blocktop_baron), [`block.top_bar.off`](#blocktop_baroff).

#### Show Top Bar in Every Window

`app.top_bar.on`: Show the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.top_bar.on`](#apptop_baron), [`window.top_bar.on`](#windowtop_baron), [`block.top_bar.on`](#blocktop_baron).

#### Hide Top Bar in Every Window

`app.top_bar.off`: Hide the file's name and buttons at the top of every block in every window, and of blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.top_bar.off`](#apptop_baroff), [`window.top_bar.off`](#windowtop_baroff), [`block.top_bar.off`](#blocktop_baroff).

#### Show/Hide Switcher in Every Window

`app.track_switcher.toggle`: Show or hide the reel that rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.track_switcher.on`](#apptrack_switcheron), [`app.track_switcher.off`](#apptrack_switcheroff), [`window.track_switcher.on`](#windowtrack_switcheron), [`window.track_switcher.off`](#windowtrack_switcheroff), [`block.track_switcher.on`](#blocktrack_switcheron), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show Switcher in Every Window

`app.track_switcher.on`: Show the reel that rolls to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.track_switcher.on`](#apptrack_switcheron), [`window.track_switcher.on`](#windowtrack_switcheron), [`block.track_switcher.on`](#blocktrack_switcheron).

#### Hide Switcher in Every Window

`app.track_switcher.off`: Hide the reel, so that shortcuts pick without it. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.track_switcher.off`](#apptrack_switcheroff), [`window.track_switcher.off`](#windowtrack_switcheroff), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Show/Hide Notes in Every Window

`app.notes.toggle`: Show or hide notes on what a shortcut changed, such as the volume. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same. Notes on what is wrong still show.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.notes.on`](#appnoteson), [`app.notes.off`](#appnotesoff), [`window.notes.on`](#windownoteson), [`window.notes.off`](#windownotesoff), [`block.notes.on`](#blocknoteson), [`block.notes.off`](#blocknotesoff).

#### Show Notes in Every Window

`app.notes.on`: Show notes on what a shortcut changed, such as the volume. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.notes.on`](#appnoteson), [`window.notes.on`](#windownoteson), [`block.notes.on`](#blocknoteson).

#### Hide Notes in Every Window

`app.notes.off`: Hide notes on what a shortcut changed. This applies to every block in every window, and to blocks that open later. Settings → Appearance does the same. Notes on what is wrong still show.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.notes.off`](#appnotesoff), [`window.notes.off`](#windownotesoff), [`block.notes.off`](#blocknotesoff).

### Interface events

#### app.ui.on

A panel over the video showed in every window, as Settings set it. Before, no panel showed.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.ui.off

Every panel over the video in every window hid, as Settings set them.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.controls.on

The seek bar and buttons at the bottom of every block showed, as Settings set them.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.on`](#show-controls-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.controls.off

The seek bar and buttons at the bottom of every block hid, as Settings set them.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.off`](#hide-controls-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.top_bar.on

The file's name and buttons at the top of every block showed, as Settings set them.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.on`](#show-top-bar-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.top_bar.off

The file's name and buttons at the top of every block hid, as Settings set them.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.off`](#hide-top-bar-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.track_switcher.on

Every block now shows the reel that rolls to what a shortcut picks, as Settings set it.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.on`](#show-switcher-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.track_switcher.off

Shortcuts in every block now pick without the reel, as Settings set it.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.off`](#hide-switcher-in-every-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.notes.on

Every block now shows notes on what a shortcut changed, as Settings set it.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.on`](#show-notes-in-every-window), [`app.settings.reset`](#reset-setting), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### app.notes.off

Every block now shows no notes on what a shortcut changed, as Settings set it.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.off`](#hide-notes-in-every-window), [`app.settings.set`](#change-setting), [`app.settings.reload`](#reload-settings), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.ui.on

A panel showed over the video in a window's blocks and blocks opened in it, which showed no panel before.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.ui.off

Every panel over the video in a window's blocks, and in blocks opened in it, hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.controls.on

The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, showed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.on`](#show-controls-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.controls.toggle`](#showhide-controls-in-window), [`window.controls.on`](#show-controls-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.controls.off

The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.off`](#hide-controls-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.controls.toggle`](#showhide-controls-in-window), [`window.controls.off`](#hide-controls-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.top_bar.on

The file's name and buttons at the top of a window's blocks, and of blocks opened in it, showed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.on`](#show-top-bar-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.top_bar.toggle`](#showhide-top-bar-in-window), [`window.top_bar.on`](#show-top-bar-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.top_bar.off

The file's name and buttons at the top of a window's blocks, and of blocks opened in it, hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.off`](#hide-top-bar-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.top_bar.toggle`](#showhide-top-bar-in-window), [`window.top_bar.off`](#hide-top-bar-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.track_switcher.on

A window's blocks, and blocks opened in it, show the reel, which rolls to what a shortcut picks.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.on`](#show-switcher-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.track_switcher.toggle`](#showhide-switcher-in-window), [`window.track_switcher.on`](#show-switcher-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.track_switcher.off

A window's blocks, and blocks opened in it, pick without the reel.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.off`](#hide-switcher-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.track_switcher.toggle`](#showhide-switcher-in-window), [`window.track_switcher.off`](#hide-switcher-in-window), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.notes.on

A window's blocks, and blocks opened in it, show notes on what a shortcut changed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.on`](#show-notes-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.notes.toggle`](#showhide-notes-in-window), [`window.notes.on`](#show-notes-in-window), [`app.settings.reset`](#reset-setting), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### window.notes.off

A window's blocks, and blocks opened in it, show no notes on what a shortcut changed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.off`](#hide-notes-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.notes.toggle`](#showhide-notes-in-window), [`window.notes.off`](#hide-notes-in-window), [`app.settings.set`](#change-setting), [`app.settings.reload`](#reload-settings), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.ui.on

A panel showed over a block's video, which showed no panel before.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.on`](#show-all), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.ui.off

Every panel over a block's video hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.off`](#hide-all), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.controls.on

The seek bar and buttons at the bottom of a block showed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.on`](#show-controls-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.controls.toggle`](#showhide-controls-in-window), [`window.controls.on`](#show-controls-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.on`](#show-all), [`block.controls.toggle`](#showhide-controls), [`block.controls.on`](#show-controls), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.controls.off

The seek bar and buttons at the bottom of a block hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.off`](#hide-controls-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.controls.toggle`](#showhide-controls-in-window), [`window.controls.off`](#hide-controls-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.off`](#hide-all), [`block.set_ui`](#show-panels), [`block.controls.toggle`](#showhide-controls), [`block.controls.off`](#hide-controls), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.top_bar.on

The file's name and buttons at the top of a block showed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.on`](#show-top-bar-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.top_bar.toggle`](#showhide-top-bar-in-window), [`window.top_bar.on`](#show-top-bar-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.on`](#show-all), [`block.top_bar.toggle`](#showhide-top-bar), [`block.top_bar.on`](#show-top-bar), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.top_bar.off

The file's name and buttons at the top of a block hid.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.off`](#hide-top-bar-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.top_bar.toggle`](#showhide-top-bar-in-window), [`window.top_bar.off`](#hide-top-bar-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.off`](#hide-all), [`block.set_ui`](#show-panels), [`block.top_bar.toggle`](#showhide-top-bar), [`block.top_bar.off`](#hide-top-bar), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.track_switcher.on

A block shows the reel, which rolls to what a shortcut picks.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.on`](#show-switcher-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.track_switcher.toggle`](#showhide-switcher-in-window), [`window.track_switcher.on`](#show-switcher-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.on`](#show-all), [`block.track_switcher.toggle`](#showhide-switcher), [`block.track_switcher.on`](#show-switcher), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.track_switcher.off

A block picks without the reel.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.off`](#hide-switcher-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.track_switcher.toggle`](#showhide-switcher-in-window), [`window.track_switcher.off`](#hide-switcher-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.off`](#hide-all), [`block.set_ui`](#show-panels), [`block.track_switcher.toggle`](#showhide-switcher), [`block.track_switcher.off`](#hide-switcher), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.notes.on

A block shows notes on what a shortcut changed.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.on`](#show-notes-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.on`](#show-all-in-window), [`window.notes.toggle`](#showhide-notes-in-window), [`window.notes.on`](#show-notes-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.on`](#show-all), [`block.notes.toggle`](#showhide-notes), [`block.notes.on`](#show-notes), [`app.settings.reset`](#reset-setting), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

#### block.notes.off

A block shows no notes on what a shortcut changed. Notes on what is wrong still show.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.off`](#hide-notes-in-every-window), [`window.ui.toggle`](#showhide-all-in-window), [`window.ui.off`](#hide-all-in-window), [`window.set_ui`](#show-panels-in-window), [`window.notes.toggle`](#showhide-notes-in-window), [`window.notes.off`](#hide-notes-in-window), [`block.ui.toggle`](#showhide-all), [`block.ui.off`](#hide-all), [`block.notes.toggle`](#showhide-notes), [`block.notes.off`](#hide-notes), [`app.settings.set`](#change-setting), [`app.settings.reload`](#reload-settings), or an action in Settings that turns a panel over the video on or off, imports a settings file or resets every setting.

## Blocks

### Block commands

#### List Blocks

`block.ls`: List the blocks in the window, in the order of the grid. Those that float come last.

- Acts on a player window.
- Arguments: none.
- Returns: [{id, label, title, file, url, playing, opened, error, number, read, front, floating: {x, y, width, height} or null}]: for each block, its id, its label (or null) and the name of its file. Then the path of the file or the URL of the stream, and null for the other. The URL has no user, password or query. Then whether the block plays and whether its file opened. Then why it did not open or why it stopped playing, or null. If this is null and the file did not open yet, the file is still opening. Then its place from 1, its place from 1 as the blocks are read (as block.focus.number counts them), and whether keys go to it. Last, where it floats over the other blocks, or null. `x` and `y` are as block.float.set_position takes them, and `width` and `height` as block.float.set_size takes them. `height` is null for a block as tall as its picture.
- Events: none.

#### Inspect Block

`block.inspect`: Tell all about the block: what it plays, where it is, and how it is set to play.

- Acts on a block.
- Arguments: none.
- Returns: {as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, volume, muted, speed, behind_live, looping, ab_loop: {a, b, on} or null, tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, subtitle_speed: {from, to} or null, effects: {night_mode, dialogue_boost, same_loudness, equalizer: {on, bands}, skip_silence}, picture: {turns, mirrored, aspect_ratio, crop, fit, zoom, center: {x, y}, projection, color_format, facing: {yaw, pitch}, upscaling, deinterlace, deblocking, debanding, tone_mapping}, chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, stays, saving_clip}: the fields of block.ls, and the id and title of its window. Times are in seconds, and the duration is null for a live stream. The frame rate is in frames a second, or null for sound alone. `buffering` tells whether the block waits for data to play from. It does so just after it opens or seeks, or after a stream runs out of data. The volume is in percent, from 0 to 200. The speed is 1 at the file's own speed, as block.playback.set_speed takes it. `behind_live` is how many seconds a live stream plays behind its live edge, and null for a file. `ab_loop` gives the points of the A-B loop, each null if it is not set, and whether the loop is on. Without points, it is null. Tracks and chapters have numbers from 1. `picked` and `chapter` give the picked tracks and the chapter by number, or null. `forced_subtitles` tells whether the subtitles on screen show only their forced events. Delays are in seconds. `subtitle_speed` gives the frame rate that the subtitles were timed for, and the frame rate of the video. It is null for subtitles that play as timed. `effects` tells which sound effects are on (block.audio.night_mode.on, block.audio.dialogue_boost.on, block.audio.same_loudness.on, block.audio.equalizer.on, block.audio.skip_silence.on), and gives the gain of each band of the equalizer in decibels, also while it is off. `turns` counts quarter turns clockwise. `fit` is fit or fill, as block.fit takes it. `zoom` is in percent, as block.video.set_zoom takes it, and `center` is the point of the picture in the middle of the block, in percent of the picture. `projection` is as block.video.set_projection takes it, from the file if the user set none. `color_format` is as block.video.set_color_format takes it, or null if the block uses the label of the file. `facing` is where the view of 360° video looks, in degrees to the right and up from the front. `upscaling` is as block.video.set_upscaling takes it. `deinterlace` tells whether the block deinterlaces its video (block.video.deinterlace.on), `deblocking` is as block.video.set_deblocking takes it, `debanding` is as block.video.set_debanding takes it, and `tone_mapping` is as block.video.set_tone_mapping takes its curve. `output` is the output of its own that the block plays through. `visible` lists the panels over its video that it shows, from controls, top_bar, track_switcher and notes. `skip` gives Skip as its button shows it and as block.playback.skip does it. Its label is Skip Intro or Skip Credits, which skip to `to`. The label can also be Next Episode, with the seconds left in the countdown to it. `countdown` is null while it does not count down. `stays` tells whether going on to the next file is canceled (block.playback.stay). `saving_clip` is how much of a clip came from its stream, or then how much is saved, from 0 to 1, or null if neither goes on (block.playback.save_clip).
- Events: none.

#### Go to Block

`block.focus`: Put the block in front so that keys go to it, and bring its window to the front.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed), [`block.active_changed`](#blockactive_changed).

#### Close Block

`block.close`: Close the block's file. The window stays open, and it is empty after its last file closes. If Settings let Plays keep running with no window open, the window closes with its last file. If the block is in front, the block that was in front or opened most recently before it comes in front.

- Acts on a block.
- Keys: ⌘W
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.layout_changed`](#windowlayout_changed), [`block.float.off`](#blockfloatoff), [`block.active_changed`](#blockactive_changed).

#### Close All Files

`block.close_all`: Close every file in the window. The window stays open and empty. If Settings let Plays keep running with no window open, the window closes too.

- Acts on every block in a window.
- Keys: ⇧⌘W
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.layout_changed`](#windowlayout_changed), [`block.active_changed`](#blockactive_changed).

#### Close Other Files

`block.close_others`: Close every file in the window except the block's file.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.layout_changed`](#windowlayout_changed), [`block.float.off`](#blockfloatoff), [`block.active_changed`](#blockactive_changed).

#### Focus Block to the Left

`block.focus.left`: Send keys to the block to the left of the one that they go to now.

- Acts on a player window.
- Keys: ⌥⌘←
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Block to the Right

`block.focus.right`: Send keys to the block to the right of the one that they go to now.

- Acts on a player window.
- Keys: ⌥⌘→
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Block Above

`block.focus.up`: Send keys to the block above the one that they go to now.

- Acts on a player window.
- Keys: ⌥⌘↑
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Block Below

`block.focus.down`: Send keys to the block below the one that they go to now.

- Acts on a player window.
- Keys: ⌥⌘↓
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Previous Block

`block.focus.previous`: Send keys to the block before the one that they go to now. From the first block, keys go to the last one.

- Acts on a player window.
- Keys: ⌘[
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Next Block

`block.focus.next`: Send keys to the block after the one that they go to now. From the last block, keys go to the first one.

- Acts on a player window.
- Keys: ⌘]
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Focus Block by Number

`block.focus.number`: Send keys to the block of a number, counted from 1 as the blocks are read: row by row from the top, each row from the left. ⌘1 to ⌘9 go to the first nine blocks.

- Acts on a player window.
- Arguments:
  - `number` (a whole number, at least 1): The number of the block, from 1.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Go Back One Block

`block.back`: Send keys to the block that you clicked or went to before the one that they go to now. Run it again to go to the one before that, and so on, until you do something else.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Go to Recent Block

`block.recent`: Send keys to the last block that you clicked or went to before the one that they go to now. Run it again to switch back.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.active_changed`](#blockactive_changed).

#### Move Block Left

`block.move.left`: Swap the block that keys go to with the one to its left. If it floats, move it to the middle of the window, or from there to the left edge.

- Acts on a player window.
- Keys: ⌥⇧⌘←
- Arguments: none.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed).

#### Move Block Right

`block.move.right`: Swap the block that keys go to with the one to its right. If it floats, move it to the middle of the window, or from there to the right edge.

- Acts on a player window.
- Keys: ⌥⇧⌘→
- Arguments: none.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed).

#### Move Block Up

`block.move.up`: Swap the block that keys go to with the one above it. If it floats, move it to the middle of the window, or from there to the top edge.

- Acts on a player window.
- Keys: ⌥⇧⌘↑
- Arguments: none.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed).

#### Move Block Down

`block.move.down`: Swap the block that keys go to with the one below it. If it floats, move it to the middle of the window, or from there to the bottom edge.

- Acts on a player window.
- Keys: ⌥⇧⌘↓
- Arguments: none.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed).

#### Maximize Block

`block.zoom`: Fill the window with the block, or show every block again. If the block is the only one in its window, it fills the screen instead.

- Acts on a block.
- Keys: ⇧⌘↩
- Arguments: none.
- Returns: nothing.
- Events: [`window.full_screen.on`](#windowfull_screenon), [`window.layout_changed`](#windowlayout_changed).

#### Rename Block…

`block.rename`: Label the block. Its header shows the label in place of the file's name, and you can name the block by it. A blank label removes the label, and no label at all makes the window ask for one.

- Acts on a block.
- Arguments:
  - `label` (text, optional): The label, which no other block in any window can have.
- Returns: nothing.
- Events: [`block.label_changed`](#blocklabel_changed).

#### Move Block To

`block.move`: Put the block in another place in its window's grid. The blocks between move over. A block that floats then floats no longer.

- Acts on a block.
- Arguments:
  - `position` (a whole number, at least 1): The place to put it, where 1 is the place of the first block.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed), [`block.float.off`](#blockfloatoff), [`block.active_changed`](#blockactive_changed).

#### Put Block Beside

`block.place`: Put the block on one side of another block, in its window or another window. This splits the cell of that block, as dragging the block near an edge of that block does. From then on, the window keeps this arrangement: a file that opens in the window splits the cell of the last block along its longer side. After a block leaves, the other blocks take its room. Each block has a cell at least as big as every other block's cell, however often the blocks move. A block that floats then floats no longer, and none goes beside one that floats. If the block was the last in its window, that window closes.

- Acts on a block.
- Arguments:
  - `beside` (text): The block, by its id or label in any window, or by its place from 1 in the window in front.
  - `side` (one of left, right, above, below): The side of that block.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed), [`block.float.off`](#blockfloatoff), [`block.moved`](#blockmoved), [`block.active_changed`](#blockactive_changed), [`window.closed`](#windowclosed), [`window.active_changed`](#windowactive_changed).

#### Swap Block With

`block.swap`: Put the block in the place of another block, and that block in its place, in its window or another window. If one of them floats, the other one floats in its place. Dragging the block onto the middle of the other block does the same.

- Acts on a block.
- Arguments:
  - `with` (text): The other block, by its id or label in any window, or by its place from 1 in the window in front.
- Returns: nothing.
- Events: [`window.layout_changed`](#windowlayout_changed), [`block.float.on`](#blockfloaton), [`block.float.off`](#blockfloatoff), [`block.moved`](#blockmoved), [`block.active_changed`](#blockactive_changed).

#### Float Block

`block.float.toggle`: Float the block over the other blocks in its window, or put it back among them. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.

- Acts on a block.
- Keys: ⌥⌘F
- Arguments: none.
- Returns: nothing.
- Events: [`block.float.on`](#blockfloaton), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed).

#### Start Floating Block

`block.float.on`: Float the block over the other blocks in its window, unless it floats already. It starts in the bottom right corner, or in the next free corner. The other blocks take its room. If no block is left under the floating ones, the lowest of them fills the window.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.float.on`](#blockfloaton), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed).

#### Stop Floating Block

`block.float.off`: Put the block back among the other blocks in its window, unless it is there already. It goes to the place it had if they did not move since.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed).

#### Set Floating Block Size

`block.float.set_size`: Set how big the block floats, in percent of its window. A block that does not float starts to. It is at least 160 points wide and 90 points high.

- Acts on a block.
- Arguments:
  - `width` (a number from 0 to 100): How wide, in percent of the window's width.
  - `height` (a number from 0 to 100, optional): How high, in percent of the window's height. Without it, the block is as high as its picture is at that width.
- Returns: nothing.
- Events: [`block.float.on`](#blockfloaton), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed).

#### Set Floating Block Position

`block.float.set_position`: Set where the block floats in its window. A block that does not float starts to. A block in a corner stays in the corner as the window changes size.

- Acts on a block.
- Arguments:
  - `x` (a number from 0 to 100): How far across: 0 is the left edge, 50 the middle and 100 the right edge.
  - `y` (a number from 0 to 100): How far down: 0 is the top edge, 50 the middle and 100 the bottom edge.
- Returns: nothing.
- Events: [`block.float.on`](#blockfloaton), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed).

#### Move Block to Window

`block.move_to_window`: Move the block to the last place in another window, where it continues to play. If the block was the last in its window, that window closes.

- Acts on a block.
- Arguments:
  - `window` (text): The id or label of the window, or its number from 1.
- Returns: nothing.
- Events: [`block.moved`](#blockmoved), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed), [`block.active_changed`](#blockactive_changed), [`window.closed`](#windowclosed), [`window.active_changed`](#windowactive_changed).

#### Move Block to New Window

`block.move_to_new_window`: Move the block to a window of its own beside this one, where it continues to play. If the block was the last in its window, that window closes.

- Acts on a block.
- Arguments: none.
- Returns: {window}: the new window's id.
- Events: [`window.created`](#windowcreated), [`block.moved`](#blockmoved), [`block.float.off`](#blockfloatoff), [`window.layout_changed`](#windowlayout_changed), [`block.active_changed`](#blockactive_changed), [`window.closed`](#windowclosed), [`window.active_changed`](#windowactive_changed).

#### Copy File Path

`block.copy_path`: Copy the path of the block's file, or the URL of its stream, and return it.

- Acts on a block.
- Keys: ⌥⌘C
- Arguments: none.
- Returns: The copied path or URL.
- Events: none.

#### Copy Current Time

`block.copy_time`: Copy the time of the block's file as its bar shows it, such as 1:23:45, and return it.

- Acts on a block.
- Arguments: none.
- Returns: The copied time, such as 1:23:45.
- Events: none.

#### Show Panels

`block.set_ui`: Show the named panels over the block's video, and hide the other panels.

- Acts on a block.
- Arguments:
  - `visible` (a list of any of controls, top_bar, track_switcher, notes, or an empty list): The panels to show. The panels that you do not name hide.
- Returns: nothing.
- Events: [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.off`](#blocktrack_switcheroff).

#### Fit or Fill

`block.fit`: Fit the whole picture in the block, or fill the block with the picture and crop its edges.

- Acts on a block.
- Arguments:
  - `fit` (one of fit, fill): `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.
- Returns: nothing.
- Events: none.

#### Fit/Fill

`block.fit.toggle`: If the block shows the whole picture, fill the block with it and crop its edges. If not, show the whole picture.

- Acts on a block.
- Keys: ⌃\\
- Arguments: none.
- Returns: nothing.
- Events: none.

#### List Playlist

`block.playlist.ls`: List the files that the block plays one after another. This is its playlist, or the one file that it plays.

- Acts on a block.
- Arguments: none.
- Returns: {items: [{number, title, file, url}], playing, next}: the files in order. Each item has its place from 1, its name, and its path or the URL of its stream, with null for the other. A URL has no user, password or query. The playing field is the place of the file that plays now. If that file was taken out of the playlist as it played, it is null. The next field is the place of the file that plays next, and it is null at the end. Without a playlist, items has only the file that plays.
- Events: none.

#### Show/Hide Playlist Window

`block.playlist.window.toggle`: Show the files that the block plays one after another in a separate window beside its own window, or close that window. There, you can play a file, move files, add files, take them out and save them.

- Acts on a block.
- Keys: ⇧P
- Arguments: none.
- Returns: nothing.
- Events: [`block.playlist.window.on`](#blockplaylistwindowon), [`block.playlist.window.off`](#blockplaylistwindowoff).

#### Show Playlist Window

`block.playlist.window.on`: Show the files that the block plays one after another in a separate window beside its own window. If that window is open already, bring it to the front.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playlist.window.on`](#blockplaylistwindowon).

#### Close Playlist Window

`block.playlist.window.off`: Close the block's playlist window, unless it is closed already.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playlist.window.off`](#blockplaylistwindowoff).

#### Play from Playlist

`block.playlist.play`: Play the file at a place in the block's playlist instead of this one. If this one plays, the new one plays too. It gets the languages picked in this one and the delays of this one, unless it has its own. If the block plays it already, nothing happens.

- Acts on a block.
- Arguments:
  - `number` (a whole number, at least 1): The place of the file, from 1.
- Returns: nothing.
- Events: [`block.playback.opened`](#blockplaybackopened), [`block.playlist.changed`](#blockplaylistchanged).

#### Move in Playlist

`block.playlist.move`: Move files in the block's playlist to another place. They go together and keep their order.

- Acts on a block.
- Arguments:
  - `from` (a list of whole numbers, each at least 1): The places of the files, from 1.
  - `to` (a whole number, at least 1): The place of the first of them after the move, from 1.
- Returns: nothing.
- Events: [`block.playlist.changed`](#blockplaylistchanged).

#### Add to Playlist…

`block.playlist.add`: Add files, the media files in folders, the files that playlist files list, and streams to the block's playlist. A block that plays one file alone plays them after it. With no paths, Plays asks for them.

- Acts on a block.
- Arguments:
  - `paths` (a list of text, optional): Each is the path of a file or folder, a file:// URL, or the URL of a stream. With none, you pick them in a dialog.
  - `at` (a whole number, at least 1, optional): The place of the first one, from 1. If it is not given, they go after the other files.
- Returns: nothing.
- Events: [`block.playlist.changed`](#blockplaylistchanged).

#### Add URLs to Playlist…

`block.playlist.add_urls`: Type or paste what to add to the block's playlist, in a sheet over its playlist window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. The window opens if it is closed. To add them without the sheet, give them to block.playlist.add.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`block.playlist.window.on`](#blockplaylistwindowon).

#### Take Out of Playlist

`block.playlist.remove`: Take files out of the block's playlist. If one is the file that plays, it plays on outside the playlist. Once it ends, the playlist goes on from its first file.

- Acts on a block.
- Arguments:
  - `numbers` (a list of whole numbers, each at least 1): The places of the files, from 1.
- Returns: nothing.
- Events: [`block.playlist.changed`](#blockplaylistchanged).

#### Show Playlist Files

`block.playlist.reveal`: Show files of the block's playlist in the file manager of the system. Streams have no file to show.

- Acts on a block.
- Arguments:
  - `numbers` (a list of whole numbers, each at least 1): The places of the files, from 1.
- Returns: The paths of the files that it showed.
- Events: none.

#### Copy Playlist Paths and URLs

`block.playlist.copy`: Copy the path of each file and the URL of each stream in the block's playlist, one a line.

- Acts on a block.
- Arguments:
  - `numbers` (a list of whole numbers, each at least 1, optional): The places of the files, from 1. If it is not given, all of them are copied.
- Returns: The text that it copied.
- Events: none.

#### Save Playlist…

`block.playlist.save`: Save the block's playlist, or the one file that it plays, as an M3U playlist file to open later. A file on the same disk is kept by its path from the folder of the playlist file. A stream is kept by its URL. With no path, Plays asks where to save it.

- Acts on a block.
- Arguments:
  - `path` (text, optional): Where to save it, as the path of a `.m3u8` file. With none, you pick it in a dialog.
- Returns: nothing.
- Events: none.

### Block events

#### block.created

A block came into a window, for a file to play in.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `label`: Its label, or none for a block without one.
- Caused by: [`app.open`](#open-paths-or-urls), or files that you drop on a window or pick after `window.open_files` or `window.open_url` asks for them.

#### block.moved

A block moved to another window. Those who listen to the window that it left also hear this event.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `from_window_id`: The id of the window that it left.
  - `from_window_title`: The title of that window.
- Caused by: [`block.place`](#put-block-beside), [`block.swap`](#swap-block-with), [`block.move_to_window`](#move-block-to-window), or [`block.move_to_new_window`](#move-block-to-new-window).

#### block.closed

A block closed, and the file in it closed too.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`app.quit`](#quit-plays), [`window.close`](#close-window), [`window.close_others`](#close-other-windows), [`block.close`](#close-block), [`block.close_all`](#close-all-files), [`block.close_others`](#close-other-files), or Plays quitting.

#### block.label_changed

A block got a label, or lost its label.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `label`: Its label, or none after the block loses its label.
- Caused by: [`block.rename`](#rename-block).

#### block.active_changed

Keys now go to another block in a window, or to no block.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
  - `block_id`: The id of the block that keys go to, or none.
  - `block_title`: Its title, as its header shows it, or none without a block.
- Caused by: [`app.open`](#open-paths-or-urls), [`block.focus`](#go-to-block), [`block.close`](#close-block), [`block.close_all`](#close-all-files), [`block.close_others`](#close-other-files), [`block.focus.left`](#focus-block-to-the-left), [`block.focus.right`](#focus-block-to-the-right), [`block.focus.up`](#focus-block-above), [`block.focus.down`](#focus-block-below), [`block.focus.previous`](#focus-previous-block), [`block.focus.next`](#focus-next-block), [`block.focus.number`](#focus-block-by-number), [`block.back`](#go-back-one-block), [`block.recent`](#go-to-recent-block), [`block.move`](#move-block-to), [`block.place`](#put-block-beside), [`block.swap`](#swap-block-with), [`block.move_to_window`](#move-block-to-window), [`block.move_to_new_window`](#move-block-to-new-window), or a click on a block, or the mouse moving onto a block.

#### block.float.on

A block began to float over the other blocks in its window.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.swap`](#swap-block-with), [`block.float.toggle`](#float-block), [`block.float.on`](#start-floating-block), [`block.float.set_size`](#set-floating-block-size), [`block.float.set_position`](#set-floating-block-position), or a block that you drop onto the middle of a floating block.

#### block.float.off

A block floats no longer. It is among the other blocks in its window, or in another window.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.close`](#close-block), [`block.close_others`](#close-other-files), [`block.move`](#move-block-to), [`block.place`](#put-block-beside), [`block.swap`](#swap-block-with), [`block.float.toggle`](#float-block), [`block.float.on`](#start-floating-block), [`block.float.off`](#stop-floating-block), [`block.float.set_size`](#set-floating-block-size), [`block.float.set_position`](#set-floating-block-position), [`block.move_to_window`](#move-block-to-window), [`block.move_to_new_window`](#move-block-to-new-window), or a floating block that you drop beside another one with ⌥ held, or outside its window.

#### block.playlist.changed

A block's playlist changed. A file in it played, or a file was moved, added or taken out.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `items`: The files in the playlist, as block.playlist.ls lists them.
  - `playing`: The place of the file that plays now, from 1, or null.
  - `next`: The place of the file that plays next, or null.
- Caused by: [`block.playlist.play`](#play-from-playlist), [`block.playlist.move`](#move-in-playlist), [`block.playlist.add`](#add-to-playlist), [`block.playlist.remove`](#take-out-of-playlist), a file in it that plays on from the file before, or that is picked in the playlist window, or a file that plays by Previous File or Next File, or by Play File Instead.

#### block.playlist.window.on

A block's playlist window opened.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playlist.window.toggle`](#showhide-playlist-window), [`block.playlist.window.on`](#show-playlist-window), or [`block.playlist.add_urls`](#add-urls-to-playlist).

#### block.playlist.window.off

A block's playlist window closed, and the block stays open.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
- Caused by: [`block.playlist.window.toggle`](#showhide-playlist-window), [`block.playlist.window.off`](#close-playlist-window), or the window's own close button.

## Windows

### Window commands

#### List Windows

`window.ls`: List the player windows, in the order that ⌥⌘1 to ⌥⌘9 number them.

- Acts on the app.
- Arguments: none.
- Returns: [{id, label, title, number, front, blocks}]: for each window, its id, its label (or null), and its title as its title bar shows it. Then its number from 1, whether it is in front, and how many blocks it has.
- Events: none.

#### Inspect Window

`window.inspect`: Tell all about the window: where it is, how it shows, and its blocks.

- Acts on a player window.
- Arguments: none.
- Returns: {id, label, title, number, front, blocks: [as block.ls], arranged, floating: [{block, x, y, width, height}], bounds: {x, y, width, height}, screen, full_screen, video_only, on_top, visible}: the fields of window.ls, and its blocks as block.ls lists them. `arranged` tells how you put the blocks beside each other. Each part is a block's id, {row: [...]} of blocks side by side, {column: [...]} of blocks one over another, or null for room left. It is none while the blocks are in rows, as Columns in Settings lays them out. `floating` lists the blocks that float over the others, the lowest first: each by its id, and where it floats, as block.ls tells it. Then where the window is in points, and the id of the screen that it is on. Then whether it is full screen, shows video only and floats on top. Last, the panels over the video that it shows in blocks opened in it, from controls, top_bar, track_switcher and notes.
- Events: none.

#### New Window

`window.new`: Open an empty player window in front. Its number comes after the numbers of the other windows.

- Acts on the app.
- Keys: ⌘N
- Arguments: none.
- Returns: {window}: the new window's id.
- Events: [`window.created`](#windowcreated), [`window.active_changed`](#windowactive_changed).

#### Open…

`window.open_files`: Choose files or folders to play in the window. If there is no window, they play in a new one. If Settings say to open in a new window, they play in a new one unless the window is empty.

- Acts on a player window.
- Keys: ⌘O
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Open URL…

`window.open_url`: Type or paste what to play in the window: the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces separate them. If there is no window, they play in a new one.

- Acts on a player window.
- Keys: ⇧⌘O
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Command Palette…

`window.command_palette`: List every command that can run in the window, to find one by name and run it. You pick or type what it takes.

- Acts on a player window.
- Keys: ⇧⌘P
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Go to…

`window.go_to`: List the windows, their blocks, the files in the front block's folder and the files played lately. Find one by name to go there: bring it to the front, play the file in the block, or open it.

- Acts on a player window.
- Keys: ⌘P
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Close Window

`window.close`: Close the window and the files in it. If you name no window, close the window in front, which can also be Settings, About, or a block's console or equalizer window.

- Acts on a window, including Settings and About.
- Keys: ⌥⌘W, ⌘W
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.closed`](#windowclosed), [`window.active_changed`](#windowactive_changed), [`block.console.window.off`](#blockconsolewindowoff), [`block.audio.equalizer.window.off`](#blockaudioequalizerwindowoff).

#### Close Other Windows

`window.close_others`: Close every player window except this one, and the files in them.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.closed`](#windowclosed).

#### Rename Window…

`window.rename`: Label the window. Its title shows the label, and you can name the window by it. A blank label removes the label, and no label at all makes the window ask for one.

- Acts on a player window.
- Arguments:
  - `label` (text, optional): The label, which no other window can have.
- Returns: nothing.
- Events: [`window.label_changed`](#windowlabel_changed).

#### Go to Window

`window.focus`: Bring the window to the front. ⌥⌘1 to ⌥⌘9 go to the first nine windows by their numbers.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed).

#### Next Window

`window.next`: Bring the window after the one in front to the front. From the last window, the first one comes to the front.

- Acts on the app.
- Keys: ⌃⇥
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed).

#### Previous Window

`window.previous`: Bring the window before the one in front to the front. From the first window, the last one comes to the front.

- Acts on the app.
- Keys: ⌃⇧⇥
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed).

#### Go Back One Window

`window.back`: Bring back the player window that was in front before this one. Run it again to bring back the one before that, and so on, until you do something else.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed).

#### Go to Recent Window

`window.recent`: Bring back the last player window that was in front before this one. Run it again to switch back.

- Acts on the app.
- Keys: ⌘'
- Arguments: none.
- Returns: nothing.
- Events: [`window.active_changed`](#windowactive_changed).

#### Move Window To

`window.move`: Give the window another number, from 1. ⌥⌘1 to ⌥⌘9 go to windows by these numbers, and the windows between move up or down by one.

- Acts on a player window.
- Arguments:
  - `position` (a whole number, at least 1): The new number of the window.
- Returns: nothing.
- Events: none.

#### Move Window Backward

`window.move.backward`: Give the window the number before its own. The window with that number takes its old number.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Move Window Forward

`window.move.forward`: Give the window the number after its own. The window with that number takes its old number.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Full Screen

`window.full_screen.toggle`: Show the window full screen, or show it as it was before.

- Acts on a player window.
- Keys: ⌃⌘F, \\
- Arguments: none.
- Returns: nothing.
- Events: [`window.full_screen.on`](#windowfull_screenon), [`window.full_screen.off`](#windowfull_screenoff).

#### Enter Full Screen

`window.full_screen.on`: Show the window full screen, unless it is already.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.full_screen.on`](#windowfull_screenon).

#### Exit Full Screen

`window.full_screen.off`: Show the window as it was before it was full screen.

- Acts on a player window.
- Keys: ⎋
- Arguments: none.
- Returns: nothing.
- Events: [`window.full_screen.off`](#windowfull_screenoff).

#### Match Video Size

`window.match_video_size`: Size the window so that its videos show at their own size, as far as the screen allows.

- Acts on a player window.
- Keys: ⌥⌘0
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Float on Top

`window.float_on_top.toggle`: Keep player windows above other apps' windows, or stop.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top.on`](#windowfloat_on_topon), [`window.float_on_top.off`](#windowfloat_on_topoff).

#### Start Floating on Top

`window.float_on_top.on`: Keep player windows above other apps' windows, unless they float on top already.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top.on`](#windowfloat_on_topon).

#### Stop Floating on Top

`window.float_on_top.off`: Stop keeping player windows above other apps' windows, unless they float on top while a file in them plays.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top.off`](#windowfloat_on_topoff).

#### Float on Top While Playing

`window.float_on_top_while_playing.toggle`: Keep player windows above other apps' windows while a file in them plays, or stop.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top_while_playing.on`](#windowfloat_on_top_while_playingon), [`window.float_on_top_while_playing.off`](#windowfloat_on_top_while_playingoff).

#### Start Floating on Top While Playing

`window.float_on_top_while_playing.on`: Keep player windows above other apps' windows while a file in them plays, unless they do so already.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top_while_playing.on`](#windowfloat_on_top_while_playingon).

#### Stop Floating on Top While Playing

`window.float_on_top_while_playing.off`: Stop keeping player windows above other apps' windows while a file in them plays, unless they always float on top.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`window.float_on_top_while_playing.off`](#windowfloat_on_top_while_playingoff).

#### Show on Screen

`window.show_on_screen`: Show the window full screen on a screen. After it leaves full screen there, it comes back to where it was.

- Acts on a player window.
- Arguments:
  - `screen` (a whole number, at least 0): The screen's id.
- Returns: nothing.
- Events: [`window.full_screen.on`](#windowfull_screenon).

#### Video Only

`window.video_only.toggle`: Show only the window's video, or show the rest again. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar, and gets that height back with the rest.

- Acts on a player window.
- Keys: H
- Arguments: none.
- Returns: nothing.
- Events: [`window.video_only.on`](#windowvideo_onlyon), [`window.video_only.off`](#windowvideo_onlyoff).

#### Show Video Only

`window.video_only.on`: Show only the window's video, unless it does so already. This hides every panel over the video, the window's own buttons whatever they are set to show, and any toolbar. If the window is free to resize, it gets shorter by the height of the toolbar.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.video_only.on`](#windowvideo_onlyon).

#### Show More Than Video

`window.video_only.off`: After Video Only, show the panels over the window's video, its own buttons as they are set to show, and any toolbar again. The window gets back the height that the toolbar took.

- Acts on a player window.
- Arguments: none.
- Returns: nothing.
- Events: [`window.video_only.off`](#windowvideo_onlyoff).

#### Show Panels in Window

`window.set_ui`: Show the named panels over the video in each block in the window, and in blocks opened in it. Hide the other panels.

- Acts on a player window.
- Arguments:
  - `visible` (a list of any of controls, top_bar, track_switcher, notes, or an empty list): The panels to show. The panels that you do not name hide.
- Returns: nothing.
- Events: [`window.ui.off`](#windowuioff), [`window.controls.off`](#windowcontrolsoff), [`window.top_bar.off`](#windowtop_baroff), [`window.track_switcher.off`](#windowtrack_switcheroff), [`window.notes.off`](#windownotesoff), [`block.ui.off`](#blockuioff), [`block.controls.off`](#blockcontrolsoff), [`block.top_bar.off`](#blocktop_baroff), [`block.track_switcher.off`](#blocktrack_switcheroff), [`block.notes.off`](#blocknotesoff).

#### Fit or Fill in Window

`window.fit`: Fit the whole picture of every file in the window in its block, or fill each block with its picture and crop the edges.

- Acts on every block in a window.
- Arguments:
  - `fit` (one of fit, fill): `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.
- Returns: nothing.
- Events: none.

#### Fit/Fill in Window

`window.fit.toggle`: Fill every block in the window with its picture and crop the edges, unless all blocks do so already. If they do, show each picture whole.

- Acts on every block in a window.
- Keys: ⌃|
- Arguments: none.
- Returns: nothing.
- Events: none.

### Window events

#### window.created

A player window opened.

- Heard by listeners to the events of the app, and listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
  - `label`: Its label, or none for a window without one.
- Caused by: [`app.open`](#open-paths-or-urls), [`window.new`](#new-window), or [`block.move_to_new_window`](#move-block-to-new-window).

#### window.closed

A player window closed. Plays tells this after it tells that each of its blocks closed.

- Heard by listeners to the events of the app, and listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.quit`](#quit-plays), [`window.close`](#close-window), [`window.close_others`](#close-other-windows), [`block.place`](#put-block-beside), [`block.move_to_window`](#move-block-to-window), [`block.move_to_new_window`](#move-block-to-new-window), or Plays quitting.

#### window.label_changed

A window got a label, or lost its label.

- Heard by listeners to the events of the app, and listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
  - `label`: Its label, or none after the window loses its label.
- Caused by: [`window.rename`](#rename-window).

#### window.active_changed

Another player window came to the front, or no window is in front. If no window is in front, its `window_id` and `window_title` are none.

- Heard by listeners to the events of the app, and listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`app.open`](#open-paths-or-urls), [`app.quit`](#quit-plays), [`window.new`](#new-window), [`window.close`](#close-window), [`window.focus`](#go-to-window), [`window.next`](#next-window), [`window.previous`](#previous-window), [`window.back`](#go-back-one-window), [`window.recent`](#go-to-recent-window), [`block.focus`](#go-to-block), [`block.place`](#put-block-beside), [`block.move_to_window`](#move-block-to-window), [`block.move_to_new_window`](#move-block-to-new-window), or a click on another window.

#### window.video_only.on

A window began to show only its video, with no panel over it and without its own buttons.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`window.video_only.toggle`](#video-only), or [`window.video_only.on`](#show-video-only).

#### window.video_only.off

A window showed its panels and its own buttons again, as they are set to show, after it showed only its video.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`window.video_only.toggle`](#video-only), or [`window.video_only.off`](#show-more-than-video).

#### window.full_screen.on

A window went full screen.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`window.full_screen.toggle`](#full-screen), [`window.full_screen.on`](#enter-full-screen), [`window.show_on_screen`](#show-on-screen), [`block.zoom`](#maximize-block), or the window's own full screen button.

#### window.full_screen.off

A window came back from full screen.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
- Caused by: [`window.full_screen.toggle`](#full-screen), [`window.full_screen.off`](#exit-full-screen), or the window's own full screen button.

#### window.float_on_top.on

Player windows began to float above other apps' windows.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`window.float_on_top.toggle`](#float-on-top), [`window.float_on_top.on`](#start-floating-on-top), or a change to floating on top in Settings → Windows, importing a settings file, or resetting every setting.

#### window.float_on_top.off

Player windows stopped floating above other apps' windows.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`window.float_on_top.toggle`](#float-on-top), [`window.float_on_top.off`](#stop-floating-on-top), or a change to floating on top in Settings → Windows, importing a settings file, or resetting every setting.

#### window.float_on_top_while_playing.on

Player windows began to float above other apps' windows while a file in them plays.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`window.float_on_top_while_playing.toggle`](#float-on-top-while-playing), [`window.float_on_top_while_playing.on`](#start-floating-on-top-while-playing), or a change to floating on top in Settings → Windows, importing a settings file, or resetting every setting.

#### window.float_on_top_while_playing.off

Player windows stopped floating above other apps' windows while a file in them plays.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`window.float_on_top_while_playing.toggle`](#float-on-top-while-playing), [`window.float_on_top_while_playing.off`](#stop-floating-on-top-while-playing), or a change to floating on top in Settings → Windows, importing a settings file, or resetting every setting.

#### window.layout_changed

Blocks came into a window, left it, changed places or moved beside each other. Or a block that floats over the others moved or changed size. Or one block filled the window or stopped filling it.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`: the values for its window.
  - `blocks`: The ids of its blocks, in the order that its grid shows them.
  - `arranged`: How you put the blocks beside each other, as window.inspect tells it, or none while they are in rows.
  - `floating`: The blocks that float over the others, the lowest first, as window.inspect tells them.
  - `maximized`: The id of the block that fills it, or none.
- Caused by: [`app.open`](#open-paths-or-urls), [`block.close`](#close-block), [`block.close_all`](#close-all-files), [`block.close_others`](#close-other-files), [`block.move.left`](#move-block-left), [`block.move.right`](#move-block-right), [`block.move.up`](#move-block-up), [`block.move.down`](#move-block-down), [`block.zoom`](#maximize-block), [`block.move`](#move-block-to), [`block.place`](#put-block-beside), [`block.swap`](#swap-block-with), [`block.float.toggle`](#float-block), [`block.float.on`](#start-floating-block), [`block.float.off`](#stop-floating-block), [`block.float.set_size`](#set-floating-block-size), [`block.float.set_position`](#set-floating-block-position), [`block.move_to_window`](#move-block-to-window), [`block.move_to_new_window`](#move-block-to-new-window), files that you drop on a window or pick after `window.open_files` or `window.open_url` asks for them, a click on a floating block, which comes over the others that float, or dragging a floating block, or one of its edges.

## Casting

### Casting commands

#### List Devices

`cast.ls`: List the TVs and speakers that Plays found on the network to play on, by how Plays reaches them.

- Acts on the app.
- Arguments: none.
- Returns: {Chromecast?: [{id, name, shows}], AirPlay?: […], DLNA?: […], Plays?: [{id, name, shows, capabilities?: {decodes, hdr, screen, channels}}], Roon?: […]}: the devices found for each protocol, in order of name. The shows field is video for a TV, sound for a speaker, and music for an output of a Roon Server, which plays songs but not the sound of a video. Another Plays has capabilities too: the video codecs its hardware decodes (ProRes by each kind, as "ProRes 422 HQ"), the HDR its screen shows (PQ, HLG), its largest screen as [width, height] and its sound's channels, the last two null where it does not say. A protocol with no devices found is not there.
- Events: none.

#### Play On

`cast.to`: Play the block on a TV or speaker that Plays found on the network, from its current position. A paused block starts to play there, and one that ended plays from its start. A Roon Server that Plays is not enabled in asks its user to enable Plays first.

- Acts on a block.
- Arguments:
  - `device` (text): The id of the device.
  - `kind` (text, optional): How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.
- Returns: nothing.
- Events: [`cast.started`](#caststarted), [`block.playback.playing`](#blockplaybackplaying).

#### Play Here

`cast.stop`: Stop casting the block, and play it here from the position that the device reached. A block that was paused before the cast stays paused if the device did not play it yet.

- Acts on a block.
- Arguments: none.
- Returns: nothing.
- Events: [`cast.ended`](#castended), [`block.playback.paused`](#blockplaybackpaused).

#### Pair and Play On

`cast.pair`: Pair with a TV that shows a PIN for you to type, such as an Apple TV, or that asks for its password. Then play the block on it.

- Acts on a block.
- Arguments:
  - `device` (text): The id of the device.
  - `kind` (text, optional): How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.
- Returns: nothing.
- Events: none.

#### Trust and Play On

`cast.trust`: Ask whether to trust a Chromecast or another Cast device that shows another certificate than when Plays last played on it. If you trust it, play the block on it.

- Acts on a block.
- Arguments:
  - `device` (text): The id of the device.
  - `kind` (text, optional): How Plays reaches the device, such as Chromecast, AirPlay, DLNA or Roon. Give it for an id that two devices share.
- Returns: nothing.
- Events: none.

#### Let Other Plays Cast Here/Stop

`cast.receiving.toggle`: Let other Plays on the network cast here, or stop. What each casts plays in a window of its own, named after it, a block for each of its blocks. Settings → Plays on Plays does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`cast.receiving.on`](#castreceivingon), [`cast.receiving.off`](#castreceivingoff).

#### Let Other Plays Cast Here

`cast.receiving.on`: Let other Plays on the network find this one and cast to it. The first cast from each asks for a PIN that this one shows. What each casts plays in a window of its own, named after it, a block for each of its blocks. Settings → Plays on Plays does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`cast.receiving.on`](#castreceivingon).

#### Stop Letting Other Plays Cast Here

`cast.receiving.off`: Stop other Plays on the network from finding this one and casting to it. What they cast stops being driven by them, and its windows stay open. Settings → Plays on Plays does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged), [`cast.receiving.off`](#castreceivingoff).

### Casting events

#### cast.devices_changed

TVs or speakers to cast to appeared on the network, or left it.

- Heard by listeners to the events of the app.
- Payload:
  - `devices`: The devices found now, as `cast.ls` lists them.
- Caused by: devices that appear on the network or leave it.

#### cast.started

A block started to play on a TV or speaker.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `device`: The device, with its id, kind and name.
- Caused by: [`cast.to`](#play-on), or a TV paired with `cast.pair`, after you type its PIN.

#### cast.ended

A block stopped playing on a TV or speaker.

- Heard by listeners to the events of its window.
- Payload:
  - `window_id`, `window_title`, `block_id`, `block_title`: the values for its window and its block.
  - `device`: The device that the block played on, with its id, kind and name.
- Caused by: [`cast.stop`](#play-here), or the device stopping or leaving the network.

#### cast.receiving.on

Other Plays on the network began to be let cast here.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`cast.receiving.toggle`](#let-other-plays-cast-herestop), [`cast.receiving.on`](#let-other-plays-cast-here), or a change to letting other Plays cast here in Settings → Plays on Plays, importing a settings file, or resetting every setting.

#### cast.receiving.off

Other Plays on the network stopped being let cast here.

- Heard by listeners to the events of the app.
- Payload: none.
- Caused by: [`cast.receiving.toggle`](#let-other-plays-cast-herestop), [`cast.receiving.off`](#stop-letting-other-plays-cast-here), or a change to letting other Plays cast here in Settings → Plays on Plays, importing a settings file, or resetting every setting.

## Audio output

### Audio output commands

#### List Outputs

`output.ls`: List the connected outputs, the picked output, and where the sound goes now.

- Acts on the app.
- Arguments: none.
- Returns: {outputs: [{id, name, kind}], device: {id, name} or null, route}: the connected outputs, the picked output, and the route. The kind is AirPlay for a speaker on the network, and null for other outputs. The device is null for the default output of the system. The route is {playing: {device, rate, channels, instead_of}}, {waiting: name}, {opening: name} or {unavailable: why}. While the default output of the system plays in place of the picked output, instead_of names the picked output.
- Events: none.

#### Output Device

`output.set_device`: Play the sound of the app through an output, or through the default output of the system. If a Bluetooth output is paired but not connected, Plays connects it.

- Acts on the app.
- Arguments:
  - `id` (text, optional): The id of the output. Without it, Plays uses the default output of the system, or for a block, the output of the app.
  - `name` (text, optional): The name of the output. Give it for an output that is not connected now, and Plays waits for it.
- Returns: nothing.
- Events: [`output.route_changed`](#outputroute_changed), [`app.settings.changed`](#appsettingschanged).

#### Block Output Device

`output.set_block_device`: Play the sound of the block through its own output, or through the output of the app again.

- Acts on a block.
- Arguments:
  - `id` (text, optional): The id of the output. Without it, Plays uses the default output of the system, or for a block, the output of the app.
  - `name` (text, optional): The name of the output. Give it for an output that is not connected now, and Plays waits for it.
- Returns: nothing.
- Events: none.

### Audio output events

#### output.devices_changed

Outputs were connected or disconnected.

- Heard by listeners to the events of the app.
- Payload:
  - `outputs`: The outputs connected now, as `output.ls` lists them.
- Caused by: an output connected or disconnected.

#### output.route_changed

The sound of the app now goes somewhere else.

- Heard by listeners to the events of the app.
- Payload:
  - `route`: Where the sound goes now, as `output.ls` says.
- Caused by: [`output.set_device`](#output-device), or the system's own output changing.

## Screens

### Screen commands

#### List Screens

`screen.ls`: List the connected screens, in the order of the system.

- Acts on the app.
- Arguments: none.
- Returns: [{id, name, bounds: {x, y, width, height}}]: for each screen, its id as window.show_on_screen and window.inspect use it, its name, and where it is, in points.
- Events: none.

## Settings

### Settings commands

#### Settings…

`app.settings.open`: Open the Settings window, or bring it to the front.

- Acts on the app.
- Keys: ⌘,
- Arguments: none.
- Returns: nothing.
- Events: none.

#### List Settings

`app.settings.ls`: List every setting with its key, its name in Settings, its pane, the kind of value it takes, and its value.

- Acts on the app.
- Arguments: none.
- Returns: [{key, title, pane, kind, value, default, choices?: [{value, label}], min?, max?}], in the order that Settings shows them. The kind is toggle, choice (with its choices), number (with its min and max), font, folder, output, screens, keys, languages, name or pattern. A screens setting has a choice for each screen, by its name: default, never or always. A languages setting is a list, by name or code, and Plays keeps it by code. A pattern setting is a line of text in which tags such as {title} stand for what a file says.
- Events: none.

#### Get Setting

`app.settings.get`: Read a setting by its key, such as subtitles.size.

- Acts on the app.
- Arguments:
  - `key` (text): The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.
- Returns: The value of the setting, as the settings file keeps it.
- Events: none.

#### List Shortcuts

`app.settings.keymap`: List each command that keys can run, with the keys that run it now, as Settings → Shortcuts shows them.

- Acts on the app.
- Arguments: none.
- Returns: [{command, title, keys, shown}]: the id and title of each command, its keys as the settings file keeps them, and its keys as the menus show them. For a command with no keys, both lists are empty.
- Events: none.

#### Change Setting

`app.settings.set`: Change a setting by its key to a value that Settings offers, and save it.

- Acts on the app.
- Arguments:
  - `key` (text): The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.
  - `value` (any value): The new value, as the settings file keeps it, for example true, 0.5 or "dark".
- Returns: The new value of the setting.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.settings.keymap_changed`](#appsettingskeymap_changed), [`app.notes.off`](#appnotesoff), [`window.notes.off`](#windownotesoff), [`block.notes.off`](#blocknotesoff).

#### Reset Setting

`app.settings.reset`: Put a setting back to its default value, and save it.

- Acts on the app.
- Arguments:
  - `key` (text): The key of the setting, which is its path in the settings file, for example autoplay or subtitles.size.
- Returns: The new value of the setting.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.settings.keymap_changed`](#appsettingskeymap_changed), [`app.notes.on`](#appnoteson), [`window.notes.on`](#windownoteson), [`block.notes.on`](#blocknoteson).

#### Show Settings File

`app.settings.reveal_file`: Show the settings file in the file manager of the system. If the file does not exist yet, save it first.

- Acts on the app.
- Arguments: none.
- Returns: The path of the file.
- Events: none.

#### Reload Settings

`app.settings.reload`: Read the settings file again, after you change it by hand.

- Acts on the app.
- Arguments: none.
- Returns: [key]: the keys of the settings that the file changed.
- Events: [`app.settings.changed`](#appsettingschanged), [`app.settings.keymap_changed`](#appsettingskeymap_changed), [`app.notes.off`](#appnotesoff), [`window.notes.off`](#windownotesoff), [`block.notes.off`](#blocknotesoff).

### Settings events

#### app.settings.changed

Settings changed.

- Heard by listeners to the events of the app.
- Payload:
  - `keys`: The keys of the settings that changed, as `app.settings.get` takes them.
- Caused by: [`app.ui.toggle`](#showhide-all-in-every-window), [`app.ui.on`](#show-all-in-every-window), [`app.ui.off`](#hide-all-in-every-window), [`app.controls.toggle`](#showhide-controls-in-every-window), [`app.controls.on`](#show-controls-in-every-window), [`app.controls.off`](#hide-controls-in-every-window), [`app.top_bar.toggle`](#showhide-top-bar-in-every-window), [`app.top_bar.on`](#show-top-bar-in-every-window), [`app.top_bar.off`](#hide-top-bar-in-every-window), [`app.track_switcher.toggle`](#showhide-switcher-in-every-window), [`app.track_switcher.on`](#show-switcher-in-every-window), [`app.track_switcher.off`](#hide-switcher-in-every-window), [`app.notes.toggle`](#showhide-notes-in-every-window), [`app.notes.on`](#show-notes-in-every-window), [`app.notes.off`](#hide-notes-in-every-window), [`app.next_episode_countdown.toggle`](#showhide-next-episode-countdown), [`app.next_episode_countdown.on`](#show-next-episode-countdown), [`app.next_episode_countdown.off`](#hide-next-episode-countdown), [`window.float_on_top.toggle`](#float-on-top), [`window.float_on_top.on`](#start-floating-on-top), [`window.float_on_top.off`](#stop-floating-on-top), [`window.float_on_top_while_playing.toggle`](#float-on-top-while-playing), [`window.float_on_top_while_playing.on`](#start-floating-on-top-while-playing), [`window.float_on_top_while_playing.off`](#stop-floating-on-top-while-playing), [`block.subtitles.bigger`](#bigger-subtitles), [`block.subtitles.smaller`](#smaller-subtitles), [`block.subtitles.up`](#move-subtitles-up), [`block.subtitles.down`](#move-subtitles-down), [`cast.receiving.toggle`](#let-other-plays-cast-herestop), [`cast.receiving.on`](#let-other-plays-cast-here), [`cast.receiving.off`](#stop-letting-other-plays-cast-here), [`output.set_device`](#output-device), [`app.settings.set`](#change-setting), [`app.settings.reset`](#reset-setting), [`app.settings.reload`](#reload-settings), or Settings moving a slider, importing a settings file or resetting every setting.

#### app.settings.keymap_changed

The keys that run commands changed.

- Heard by listeners to the events of the app.
- Payload:
  - `commands`: The ids of the commands whose keys changed.
- Caused by: [`app.settings.set`](#change-setting), [`app.settings.reset`](#reset-setting), [`app.settings.reload`](#reload-settings), or Settings importing a settings file or resetting every setting.

## App

### App commands

#### Inspect Plays

`app.inspect`: Get the version of Plays, its player windows, and where the sound goes.

- Acts on the app.
- Arguments: none.
- Returns: {version, windows: [as window.ls], output: as output.ls}.
- Events: none.

#### List Formats

`app.formats`: List the video and audio formats that Plays can open.

- Acts on the app.
- Arguments: none.
- Returns: [{name, kind, extensions}]: for each format, its name, its kind (video or audio), and the extensions of its files in lowercase.
- Events: none.

#### Open Paths or URLs

`app.open`: Play files, the media files in folders, the files that playlist files list, and streams, in the named window or the window in front. If no window is open, open a new one. If Settings say to open in a new window, open a new one unless that window is empty. As Settings say, each plays in its own block, all play one after another in one block, or each plays in its own window. The files of a playlist file play one after another in one block. The first one to open in a window is in front there, and keys go to it.

- Acts on a player window.
- Arguments:
  - `urls` (a list of text): Each is the path of a file or folder, a file:// URL, or the URL of a stream.
  - `autoplay` (true or false, optional): Whether each one plays as it opens, or opens paused. If it is not given, Settings decide.
  - `several_files` (one of together, playlist, windows, optional): How to open several files, or the files of a folder: each in its own block (together), one after another in one block (playlist), or each in its own window (windows). If it is not given, Settings decide. More than 32 files always play one after another in one block.
  - `new_window` (true or false, optional): Whether to open in a new window, unless the window it would open in is empty. If it is not given, Settings decide.
  - `kind` (one of video, audio, optional): Open only the video files in folders, or only the sound files. If it is not given, open all their media files.
- Returns: {window, blocks}: the id of the window that they open in, and the ids of the blocks made there, in order. If Plays found nothing to open, the list of blocks is empty. Plays sends this answer after it makes the blocks.
- Events: [`window.created`](#windowcreated), [`window.active_changed`](#windowactive_changed), [`block.created`](#blockcreated), [`window.layout_changed`](#windowlayout_changed), [`block.active_changed`](#blockactive_changed), [`block.playback.opened`](#blockplaybackopened).

#### Clear Recent Files

`app.clear_recent_files`: Forget the recently played files and streams that File → Open Recent and Go to… list.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Clear Saved File Settings

`app.clear_saved_file_settings`: Forget what Plays saved for each file: where you left it, its tracks, its delays, its picture adjustments, and the files that you added to it. The files themselves do not change. A file that is open keeps what it has, and Plays saves it again.

- Acts on the app.
- Arguments: none.
- Returns: The number of files that Plays forgot.
- Events: none.

#### About Plays

`app.about`: Show the version of Plays and what it is made with.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Make Plays the Default Player…

`app.default_player`: Open Settings at Default Player to pick the formats that Plays opens for files that you open, for example from Finder or a file manager.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Check for Updates…

`app.check_for_updates`: Open Settings at About and check for a newer version of Plays. If there is one, it downloads in the background and installs when Plays restarts or quits.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Restart to Update

`app.restart_to_update`: Install the downloaded update, and start Plays again to run it.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Copy Version Info

`app.copy_version_info`: Copy the version of Plays and the day it was built.

- Acts on the app.
- Arguments: none.
- Returns: The text that it copied, for example Plays 0.1.0 (18 November 2026).
- Events: none.

#### Copy Debug Info

`app.copy_debug_info`: Copy what a bug report needs: the version of Plays, the system, the version of FFmpeg, where the sound goes, the windows and blocks, and the changed settings.

- Acts on the app.
- Arguments: none.
- Returns: The text that it copied, with one line for each item.
- Events: none.

#### Sponsor Plays

`app.sponsor`: Open the GitHub Sponsors page of Plays in the browser, to support its development.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Plays on GitHub

`app.open_repository`: Open the repository of Plays in the browser, with its code, issues and releases.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Quit Plays

`app.quit`: Quit Plays. It remembers how far each file played, and stops the devices that it casts to.

- Acts on the app.
- Keys: ⌘Q
- Arguments: none.
- Returns: nothing.
- Events: [`block.closed`](#blockclosed), [`window.closed`](#windowclosed), [`window.active_changed`](#windowactive_changed), [`app.quit`](#appquit).

#### Fit or Fill in Every Window

`app.fit`: Fit the whole picture of every file in every window in its block, or fill each block with its picture and crop the edges.

- Acts on every block in every window.
- Arguments:
  - `fit` (one of fit, fill): `fit` shows the whole picture. `fill` fills the block and crops the edges of the picture.
- Returns: nothing.
- Events: none.

#### Fit/Fill in Every Window

`app.fit.toggle`: Fill every block in every window with its picture and crop the edges, unless all blocks do so already. If they do, show each picture whole.

- Acts on every block in every window.
- Arguments: none.
- Returns: nothing.
- Events: none.

#### Show/Hide Next Episode Countdown

`app.next_episode_countdown.toggle`: Count down the last seconds of a video before its next episode, or the next file in its playlist, plays. Or go on to it with no countdown. Settings → Playback does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Show Next Episode Countdown

`app.next_episode_countdown.on`: Count down the last seconds of a video before its next episode, or the next file in its playlist, plays. Settings → Playback does the same.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Hide Next Episode Countdown

`app.next_episode_countdown.off`: Go on from a video to its next episode, or to the next file in its playlist, and show nothing over its last seconds. Settings → Playback does the same. Stay on This File still cancels going on.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.settings.changed`](#appsettingschanged).

#### Save Equalizer Preset of Settings

`app.equalizer.save_preset`: Save the bands of the equalizer in Settings as a preset. This replaces the preset with the same name.

- Acts on the app.
- Arguments:
  - `name` (text): The name for the preset.
- Returns: nothing.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed).

#### Add Equalizer Preset File

`app.equalizer.load_preset`: Copy the preset in a file to your presets. The file can be one of Equalizer APO, whose text format many programs write, of Winamp (.eqf), of foobar2000 (.feq), or of EasyEffects (.json).

- Acts on the app.
- Arguments:
  - `path` (text): The path of the file with the preset.
- Returns: The name of the preset: the name of the file, with a number if you have a different preset with that name.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed).

#### Delete Equalizer Preset

`app.equalizer.delete_preset`: Delete an equalizer preset. The files that use it keep their bands.

- Acts on the app.
- Arguments:
  - `preset` (text): The name of the preset, such as Bass Boost.
- Returns: nothing.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed).

#### Add Default Equalizer Presets

`app.equalizer.add_default_presets`: Add the equalizer presets that Plays comes with and that are missing, for example because you deleted them. Your presets with the same names stay as they are.

- Acts on the app.
- Arguments: none.
- Returns: nothing.
- Events: [`app.equalizer.presets_changed`](#appequalizerpresets_changed).

#### Show Equalizer Preset Files

`app.equalizer.reveal_presets`: Show the folder with your equalizer presets in the file manager of the system. Each preset is a text file of Equalizer APO, and each such file that you put there is a preset.

- Acts on the app.
- Arguments: none.
- Returns: The path of the folder.
- Events: none.

#### List Equalizer Presets

`app.equalizer.ls`: List the presets of the equalizer.

- Acts on the app.
- Arguments: none.
- Returns: [{name, bands}]: each preset, with the gain of each band in decibels from 31 Hz to 16 kHz.
- Events: none.

### App events

#### app.command_run

A command is about to run. Plays sends this event before the command changes anything.

- Heard by listeners to the events of the app.
- Payload:
  - `command`: The id of the command.
  - `source`: Where the command was run from: action (a key, a menu item, or a control that sends an action), ui (a control that runs the command itself), palette, cli, applescript, shortcuts (an action in Shortcuts, in Spotlight or by Siri), speaker (an AirPlay speaker, by its buttons, its touch, Siri, or a remote), or system (the media keys, the buttons of headphones, or the media controls of the system).
  - `args`, only sometimes: The arguments that the command got. Without arguments, this field is not there.
  - `target`, only sometimes: The window and the block that the command was aimed at, by name. Without a window or a block, this field is not there.
- Caused by: every command as it runs.

#### app.client_connected

A client, such as the command line, connected to the socket.

- Heard by listeners to the events of the app.
- Payload:
  - `client_id`: A number for the client. Its `app.client_left` event has the same number.
- Caused by: a client connecting.

#### app.client_left

A client disconnected from the socket.

- Heard by listeners to the events of the app.
- Payload:
  - `client_id`: The same number that its `app.client_connected` event had.
- Caused by: a client leaving, or Plays cutting it off, for example because you turned off control from the command line.

#### app.quit

Plays is quitting. This event comes last, after the closing event of each window that is still open.

- Heard by every listener.
- Payload: none.
- Caused by: [`app.quit`](#quit-plays), or Plays quitting from the Dock or with the system.

#### app.equalizer.presets_changed

The presets of the equalizer changed.

- Heard by listeners to the events of the app.
- Payload:
  - `presets`: The names of all presets, in the order of the alphabet.
- Caused by: [`app.equalizer.save_preset`](#save-equalizer-preset-of-settings), [`app.equalizer.load_preset`](#add-equalizer-preset-file), [`app.equalizer.delete_preset`](#delete-equalizer-preset), [`app.equalizer.add_default_presets`](#add-default-equalizer-presets), [`block.audio.equalizer.save_preset`](#save-equalizer-preset), [`block.audio.equalizer.load_preset`](#load-equalizer-preset), or a change that Plays finds in the folder of the presets.

## Command line

### Command-line commands

#### Install Command Line Tool

`cli.install`: Link plays into /usr/local/bin, so that a terminal can run it. Then you can open files, run commands and hear what changes.

- Acts on the app.
- Arguments: none.
- Returns: The path of the link.
- Events: none.
