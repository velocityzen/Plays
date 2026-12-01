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

-- A window of its own, held, and nothing over the video in it: blocks
-- opened in it start out so.
local window = assert(plays.window(assert(plays.window.new()).window))
assert(window.set_ui{visible = {}})

-- However it stops: Ctrl-C, --for up, an error, no videos left. The
-- window may be gone, so neither call needs to work.
plays.on_stop(function()
  window.playback.pause()
  window.full_screen.off()
  plays.log("slideshow: stopped")
end)

-- The folder's videos, by name, each in a block of its own, whatever
-- Settings say of several files and Autoplay: paused, looping, and from
-- its start, not where it was left last time. app.open answers once the
-- blocks are made. The mark: to hear the first one open later.
local mark = assert(plays.mark())
local opened = assert(plays.app.open{
  window_id = window.id, urls = {folder},
  kind = "video", several_files = "together", autoplay = false,
}).blocks
if #opened == 0 then error(folder .. ": no videos in it", 0) end
local blocks = {}
for _, id in ipairs(opened) do
  local block = assert(plays.block(id))
  assert(block.playback.loop.on())
  assert(block.playback.seek{time = 0})
  blocks[#blocks + 1] = block
end

if plays.args.full_screen then assert(window.full_screen.on()) end

-- The block's turn: `seconds` more of it played, then paused, a cue
-- saying when, looping round its end or not. It ends early if the block
-- closes, or is 10 seconds late: paused by hand, or stalled.
local function play_turn(block)
  if block.playback.play() then
    block.wait(("position@+%.3fs"):format(seconds), nil, seconds + 10)
  end
  block.playback.pause()
end

-- The block whose turn it is, in order, round and round: a block still
-- opening, or with no video, passes its turn, and one closed, or that
-- can't play, is out. Nil if none is ready.
local turn = 0 -- the place in blocks of the one whose turn it was
local function next_turn()
  for _ = 1, #blocks do
    turn = turn % #blocks + 1
    local block = blocks[turn]
    local now = block.inspect()
    if not now or now.error then
      if now then plays.log(now.title .. ": " .. now.error) end
      table.remove(blocks, turn)
      turn = turn - 1
      if #blocks == 0 then return end
    elseif now.opened and #now.tracks.video > 0 then
      return block
    end
  end
end

-- The first video first: once it's open, or can't be, or in 30 seconds.
-- Then the turns, till it stops or no video's left.
blocks[1].wait({"playback.opened", "playback.open_failed"}, nil, 30, mark)
plays.log(("slideshow: %d videos from %s, %gs each"):format(#blocks, folder, seconds))
while #blocks > 0 do
  local block = next_turn()
  if block then play_turn(block) else plays.sleep(1) end -- none ready: again in a second
end
plays.log("slideshow: no videos left")
