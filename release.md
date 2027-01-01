# What is new in Plays since 0.14.0

## New features

### Zoom

- You can zoom into the picture, up to 16 times
- To zoom, pinch on a touchpad, or hold ⌘ (Ctrl on Linux) and turn the mouse wheel. You can also press ⌘= and ⌘-
- To see another part of a zoomed picture, drag it
- To move the window or the block while the picture is zoomed, hold ⌥ (Alt on Linux) and drag

### 360° and 180° video

- You can look around in 360° and 180° video. Drag the picture to turn the view, or press ⇧⌘ with an arrow key. Pinch to zoom
- A 360° video has a projection, which is the way that the sphere becomes a flat picture. Plays reads the projection from MP4 and MKV files
- If a file does not name its projection, set it in Video → Projection. Plays keeps your choice for the file
- Many VR180 files on a disk now open in the 180° view without a setting
- For 3D video, Plays shows the picture of the left eye

### Color format

- Some videos have a wrong color label, or none. For example, an HDR video without a label looks gray
- To correct the colors, open Video → Color Format. Then pick SDR, HDR10, HDR P3 or HLG
- Plays keeps your choice for the file. Casts and screenshots use it too

### Clips

- Save Clip now works for streams. Set the points A and B, and then save the clip as for a file
- Save Clip also works for a live stream. Plays must have a recording of the part, or the server must still have it

## Improvements

- If another Plays casts a stream to this one, you can cast that stream on to a third device
- Some web servers can send only whole files. If the connection to such a server breaks off, Plays now continues at the same place. Before, playback stopped and did not continue
- A new device shows in Plays about 0.1 seconds after Plays finds it. Before, this took up to one second
- Each setting has the same name in the menus, in the command palette and in the texts over the video

## Fixes

- HDR video with P3 colors, as in many film masters, now has the correct colors on Linux, in screenshots, in previews and in converted casts. Before, it had too much color
- Some videos that the GPU cannot decode now play from their first picture. Before, they stayed at "Opening…" or lost pictures. An example is H.264 with 4:4:4 color (macOS)
- If you pick a subtitle track again, its current line shows at once. Before, nothing showed until the next line
- If you end a cast and start it again at once on the same TV, the video plays. Before, the TV sometimes stopped it
- If a web server does not give the size of a video, the video now stops at its end. Before, it started again and again
- If a web server can send only whole files, you can now play a video again from its start. Before, only about the last second played
- If a download of subtitles breaks off, Plays does not use the damaged file
- If a WAV file starts again from a saved position, it now plays to its end at the correct times
- You can now save a clip from the start of an MPEG-TS file. Before, this failed
- If Plays opens the next file of a playlist early, the tone mapping menu stays correct for the file on screen

## Changes to know about

- Set the crop of the black bars again for each file that had it, in Video → Crop → Black Bars. This update clears that crop. Your other choices for the file stay
- Casts, Picture in Picture and the pictures of the seek bar show 360° video as a flat picture, without the view

## For scripts

- Change the crop value `Bars cut` to `Black Bars` in your scripts. Plays does not accept the old value
- New commands for the zoom: `block.video.zoom_in`, `.zoom_out`, `.set_zoom` and `.reset_zoom`
- New commands for the view: `block.video.look_left`, `.look_right`, `.look_up`, `.look_down` and `.look_to_front`
- New commands for the projection: `block.video.set_projection`, `.next_projection` and `.previous_projection`
- New commands for the color format: `block.video.set_color_format`, `.next_color_format` and `.previous_color_format`
- All the new commands also work for `window` and `app`
- `block.inspect` has the new fields `zoom`, `center`, `projection`, `color_format` and `facing` in `picture`
- `block.playback.ab_loop.set_a` and `.set_b` now accept a live stream. `block.playback.save_clip` can then save the part between them
- `plays screenshot` has the new option `--color-format`
- If a file fails while it is paused, the event `block.playback.failed` now comes at once
