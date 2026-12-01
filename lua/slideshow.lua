-- slideshow.lua: the videos in a folder, in a new window with nothing over
-- them, playing one at a time for `seconds` each, in turn, round and
-- round, a cue telling when each turn is up. Each loops, so one that
-- ends in its turn starts over.
--
--   plays do slideshow.lua folder=~/Movies/loops
--   plays do slideshow.lua folder=. seconds=5 full_screen=true --for 8h
--
-- Ctrl-C stops it, as closing its window does: its videos paused, and
-- out of full screen.

local folder = plays.args.folder
local seconds = plays.args.seconds or 10
assert(type(folder) == "string", "give the folder: folder=/path/to/videos")
assert(type(seconds) == "number" and seconds >= 0.001, "seconds: 0.001 or more")

assert(plays.ls(folder)) -- there, and a folder

-- A window of its own, and nothing over the video in it: blocks opened
-- in it start out so.
local window = assert(plays.window.new()).window
assert(plays.window.set_ui{window_id = window, visible = {}})

-- However it stops: Ctrl-C, --for up, an error, no videos left. The
-- window may be gone, so neither call needs to work.
plays.on_stop(function()
  plays.window.playback.pause{window_id = window}
  plays.window.full_screen.off{window_id = window}
  plays.log("slideshow: stopped")
end)

-- The folder's videos, by name, each in a block of its own, whatever
-- Settings say of several files and Autoplay: paused, looping, and from
-- its start, not where it was left last time. All are in the window by
-- the first one's block.created. The mark: to hear the first open later.
local mark = assert(plays.mark())
assert(plays.app.open{
  window_id = window, urls = {folder},
  kind = "video", several_files = "together", autoplay = false,
})
if not plays.wait("block.created", {window_id = window}, 10) then
  error(folder .. ": no videos in it", 0)
end
local blocks = {}
for _, block in ipairs(assert(plays.block.ls{window_id = window})) do
  assert(plays.block.playback.loop.on{block_id = block.id})
  assert(plays.block.playback.seek{block_id = block.id, time = 0})
  blocks[#blocks + 1] = block.id
end
assert(#blocks > 0, "no video opened")

if plays.args.full_screen then
  assert(plays.window.full_screen.on{window_id = window})
end

-- The block's turn: `seconds` more of it played, then paused, a cue
-- saying when, looping round its end or not. It ends early if the block
-- closes, or is 10 seconds late: paused by hand, or stalled.
local function play_turn(id)
  if plays.block.playback.play{block_id = id} then
    plays.wait(("block.%s.position@+%.3fs"):format(id, seconds), nil, seconds + 10)
  end
  plays.block.playback.pause{block_id = id}
end

-- The block whose turn it is, in order, round and round: a block still
-- opening, or with no video, passes its turn, and one closed, or that
-- can't play, is out. Nil if none is ready.
local turn = 0 -- the place in blocks of the one whose turn it was
local function next_turn()
  for _ = 1, #blocks do
    turn = turn % #blocks + 1
    local id = blocks[turn]
    local block = plays.block.inspect{block_id = id}
    if not block or block.error then
      if block then plays.log(block.title .. ": " .. block.error) end
      table.remove(blocks, turn)
      turn = turn - 1
      if #blocks == 0 then return end
    elseif block.opened and #block.tracks.video > 0 then
      return id
    end
  end
end

-- The first video first: once it's open, or can't be, or in 30 seconds.
-- Then the turns, till it stops or no video's left.
plays.wait({"block.playback.opened", "block.playback.open_failed"}, {block_id = blocks[1]}, 30, mark)
plays.log(("slideshow: %d videos from %s, %gs each"):format(#blocks, folder, seconds))
while #blocks > 0 do
  local id = next_turn()
  if id then play_turn(id) else plays.sleep(1) end -- none ready: again in a second
end
plays.log("slideshow: no videos left")
