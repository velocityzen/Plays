# Roon

This page lists what a Roon Server gives an extension that plays on its
outputs, and which of these features Plays does. ✅ means that Plays does
it, and ⬜ means that Plays does not. An extension is a program that a Roon
Server lets in. The server gets a URL, fetches it and plays it on a zone. A
zone is one output, or a few that play together. The `roon` crate does the
protocol.

Plays offers Roon for music only: a file with sound, no picture and an end.

## Finding servers and getting in

| Feature                | How                                                                                                                  | Plays |
| ---------------------- | -------------------------------------------------------------------------------------------------------------------- | ----- |
| Search                 | SOOD: a UDP query to port 9003, to `239.255.90.90` and to the broadcast address of each network                      | ✅     |
| Who it is              | The reply: `unique_id`, `name`, `http_port`                                                                          | ✅     |
| The connection         | MOO/1 over a WebSocket at `/api`: requests, each with an id, and answers in JSON                                     | ✅     |
| Getting in             | `registry:1/register`. The user enables Plays in Roon, in Settings → Extensions                                      | ✅     |
| Getting in again       | The `token` of the first time. Plays keeps it in the keychain, or in `roon.json` where the keychain does not take it | ✅     |
| Being forgotten        | Settings → Casting → Forget. The server still lists Plays, and its user can remove it there                          | ✅     |
| Whether it is there    | `ping:1`, both ways                                                                                                  | ✅     |
| Its zones and outputs  | `transport:2/subscribe_zones`                                                                                        | ✅     |
| Its library, its queue | `browse:1`, `transport:2/subscribe_queue`                                                                            | ⬜     |

Until the user enables Plays, the cast menu shows the server. A click on it
asks the server to list Plays. Then the menu shows its zones.

## Playback

| Feature                 | How                                                                                          | Plays |
| ----------------------- | -------------------------------------------------------------------------------------------- | ----- |
| A session on a zone     | `audioinput:1/begin_session`, `end_session`                                                  | ✅     |
| What to play            | `audioinput:1/play` with `media_url`, `slot` `play`, and `seek_position_ms` to start partway | ✅     |
| Playing and pausing     | `transport:2/control` with `play` and `pause`                                                | ✅     |
| Seeking                 | `transport:2/seek`, `absolute`                                                               | ✅     |
| The next song           | `play` with `slot` `queue`                                                                   | ✅     |
| Where it is             | `Time`, about once a second, in whole seconds                                                | ✅     |
| How it ended            | `EndedNaturally`, `OnToNext`, `MediaError`, `StoppedUser`                                    | ✅     |
| Next and previous       | Asked of the session from Roon                                                               | ⬜     |
| Grouping, moving a zone | `transport:2/group_outputs`, `transfer_zone`                                                 | ⬜     |

The server goes on to the next song by itself if both songs have the same
sample rate and bit depth. If it does not go on, Plays gives it the next song
again when the first one ends, with a short pause between them.

A server plays what it gets at once. So while a block is paused, Plays does
not give the song. While Roon plays something else on the zone, Plays does
not pause it or seek in it.

## Media

| Feature              | How                                                                                | Plays |
| -------------------- | ---------------------------------------------------------------------------------- | ----- |
| A file, unchanged    | Every song, in any format, stereo or surround                                      | ✅     |
| A file it refuses    | Plays gives it again as a WAV of 16 or 24 bits. The next song goes as its own file | ✅     |
| Another sound track  | A WAV, because the server plays the first track of a file                          | ✅     |
| Sound effects        | A WAV with the effects                                                             | ✅     |
| Seeking in either    | HTTP `Range`                                                                       | ✅     |
| Sound with no length | The server refuses it, so live radio does not go                                   | —     |

Roon 2.76 plays FLAC, WAV, AIFF, MP3, Ogg Vorbis, Opus, and AAC or ALAC in
MP4. It refuses FLAC in Ogg or Matroska, ALAC with chapters, AAC with ADTS
headers, and WMA.

## Volume and metadata

| Feature                | How                                                                             | Plays |
| ---------------------- | ------------------------------------------------------------------------------- | ----- |
| Volume                 | `transport:2/change_volume`, `absolute`, on the output's own scale              | ✅     |
| Its limits             | `hard_limit_max` and `soft_limit`: the volume of the block never goes past them | ✅     |
| Mute                   | `transport:2/mute`                                                              | ✅     |
| Volume turned in Roon  | The zones, as they change                                                       | ✅     |
| An output with buttons | `change_volume`, `relative`, for an output that says no level                   | ⬜     |
| Title, artist, album   | `info` of `play`: `one_line`, `two_line`, `three_line`                          | ✅     |
| Artwork                | `image_url`, which the server fetches                                           | ✅     |

An output has only its own volume. So when a cast starts, Plays leaves the
output where it is, and the volume of the block scales it from there.
