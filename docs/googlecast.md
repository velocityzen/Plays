# Google Cast

This page lists what Google Cast gives a sender, and which of these
features Plays does as a sender. ✅ means that Plays does it, and ⬜ means
that Plays does not. A Cast device runs a receiver app, which fetches a URL
and plays it itself. Plays uses Google's Default Media Receiver. The
sender sends JSON messages to the device over TLS, each in a namespace.
The `chromecast` crate does the protocol.

The `chromecast` crate can also be a Cast device. PlayCast
(`crates/playcast`) uses it to act as a Google TV Streamer, a Chromecast
with Google TV (HD), or a Chromecast. You cast to PlayCast while you work
on Plays. See [CONTRIBUTING.md](../CONTRIBUTING.md#casting-to-playcast).

- Chromecast: the first three generations, 1080p.
- Chromecast Ultra, and Chromecast with Google TV: HEVC, VP9 and HDR, in
  HLS of fragmented MP4.
- Google TV Streamer: also AV1.
- TVs with Cast built in, and other makes: Plays sends them what nearly
  every TV plays.
- Nest speakers and speaker groups: sound only.

## Finding devices

| Feature             | How                                                                     | Plays |
| ------------------- | ----------------------------------------------------------------------- | ----- |
| Devices             | mDNS `_googlecast._tcp`: `id`, `fn`, `md`, `ca`, `rs`                   | ✅     |
| What it does        | `ca`: video out (bit 0), audio out (bit 2), a group of speakers (bit 5) | ✅     |
| Speaker groups      | A group has a record of its own, at one of its speakers                 | ✅     |
| What it shows now   | `rs`, the name of the app on the screen                                 | ⬜     |
| On several networks | An address on each network, tried in order                              | ✅     |

## Connection and trust

| Feature               | How                                                                                                                        | Plays |
| --------------------- | -------------------------------------------------------------------------------------------------------------------------- | ----- |
| TLS                   | To the port of the record. The device signs its own certificate                                                            | ✅     |
| Messages              | `CastMessage` of `cast_channel.proto`, after its length in 4 bytes, big-endian. Each carries JSON                          | ✅     |
| Virtual connections   | `urn:x-cast:com.google.cast.tp.connection`: `CONNECT` to `receiver-0`, then to the app's `transportId`. `CLOSE` at the end | ✅     |
| Kept alive            | `urn:x-cast:com.google.cast.tp.heartbeat`: `PING` every 5 s, answered with `PONG`. A device silent for 15 s is gone        | ✅     |
| Device authentication | `urn:x-cast:com.google.cast.tp.deviceauth`: the device signs a random number and its TLS certificate with its own key      | ✅     |
| The first identity    | Plays keeps the key that a device proves the first time. If it proves none, Plays keeps its TLS certificate                | ✅     |
| Google's certificate  | The certificate of the device's key comes from Google                                                                      | ⬜     |

A device makes a new TLS certificate every few days, but its key stays.
If a device later proves another key, or none, Plays does not play on it.
The user must trust the device first.

## The receiver app

| Feature                   | How                                                                                                    | Plays |
| ------------------------- | ------------------------------------------------------------------------------------------------------ | ----- |
| Default Media Receiver    | `urn:x-cast:com.google.cast.receiver`: `LAUNCH` of `CC1AD845`. If the app runs already, Plays joins it | ✅     |
| Waiting for the app       | `GET_STATUS` until `applications` lists the app with a `transportId`                                   | ✅     |
| A receiver app of its own | An app ID that Google registers, and a page that the device loads                                      | ⬜     |
| Closed on the device      | `RECEIVER_STATUS` without the app. Plays ends the cast                                                 | ✅     |
| Another sender takes it   | Another app, or another `LOAD`. Plays ends the cast                                                    | ✅     |
| Ending                    | `STOP` with the app's `sessionId`, then `CLOSE`                                                        | ✅     |

## Playback

Each message here is in `urn:x-cast:com.google.cast.media`.

| Feature                   | How                                                                                                              | Plays |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------- | ----- |
| What to play              | `LOAD`: `contentId`, `contentUrl`, `contentType`, `streamType`, `metadata`, `duration`                           | ✅     |
| Where it starts           | `currentTime` in `LOAD`                                                                                          | ✅     |
| Started paused            | `autoplay` false in `LOAD`                                                                                       | ✅     |
| Playing, pausing, seeking | `PLAY`, `PAUSE`, `SEEK` with `currentTime`, each with the `mediaSessionId`                                       | ✅     |
| Where it is               | `MEDIA_STATUS`: `playerState`, `idleReason`, `currentTime`, `duration`. Sent on each change, and on `GET_STATUS` | ✅     |
| Live streams              | `streamType` `LIVE`                                                                                              | ✅     |
| Other speeds              | `SET_PLAYBACK_RATE`                                                                                              | ⬜     |
| The next item             | `QUEUE_INSERT` with `preloadTime`, over the last 30 s. `MEDIA_STATUS` then has the new `media`                   | ✅     |
| A queue on the device     | `QUEUE_LOAD`, `QUEUE_NEXT`, `QUEUE_PREV`, `QUEUE_REORDER`                                                        | ⬜     |

A device that refuses the next item gets the next file once the file
before it ends. A live stream, a file that resumes partway, and a video for
a speaker go that way too.

## Media

Plays picks what a device gets by its model, `md`, as Google lists its
own devices. Any other model gets H.264 up to 1080p and AAC, in MP4 files
or HLS of MPEG-TS.

| Device                         | `md`                                     | Video                      | Largest | HDR        |
| ------------------------------ | ---------------------------------------- | -------------------------- | ------- | ---------- |
| Chromecast                     | `Chromecast`                             | H.264, VP8                 | 1080p   | None       |
| Chromecast Ultra               | Has `Ultra`                              | H.264, HEVC, VP9, VP8      | 4K      | HDR10      |
| Chromecast with Google TV (HD) | `Chromecast HD`, or has `Google TV (HD)` | H.264, HEVC, VP9, VP8      | 1080p   | HDR10, HLG |
| Chromecast with Google TV (4K) | Has `Google TV`                          | H.264, HEVC, VP9, VP8      | 4K      | HDR10, HLG |
| Google TV Streamer             | Has `Streamer`                           | H.264, HEVC, VP9, AV1, VP8 | 4K      | HDR10, HLG |

Each of these takes AAC, MP3, Opus, Vorbis, FLAC and PCM. A speaker takes
the same sound, as files or in HLS.

| Feature                   | How                                                                               | Plays |
| ------------------------- | --------------------------------------------------------------------------------- | ----- |
| A file, unchanged         | MP4, WebM, MP3, AAC, FLAC, Ogg, WAV                                               | ✅     |
| HLS of MPEG-TS            | `hlsSegmentFormat` `ts`, `hlsVideoSegmentFormat` `mpeg2_ts`                       | ✅     |
| HLS of fragmented MP4     | `hlsSegmentFormat` and `hlsVideoSegmentFormat` `fmp4`. For HEVC, VP9, AV1 and HDR | ✅     |
| Streams from the internet | The device fetches a URL that fits it                                             | ✅     |
| HDR10, HLG                | In HLS of fragmented MP4, on the devices above                                    | ✅     |
| Dolby Vision              | `dvh1` or `dvhe` in HLS of fragmented MP4. Plays sends it as HDR10 or HLG instead | ⬜     |
| More than two channels    | AC-3, E-AC-3, or AAC in 5.1                                                       | ⬜     |

### Subtitles

| Feature                        | How                                                                                                                                    | Plays |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------- | ----- |
| A WebVTT track                 | `tracks`: `type` `TEXT`, `subtype` `SUBTITLES`, `trackContentId`, `trackContentType` `text/vtt`, `language`. Shown by `activeTrackIds` | ✅     |
| Their look                     | `textTrackStyle`: colors, edge, font scale, font family and style, as Settings say                                                     | ✅     |
| Turned on and off, or restyled | `EDIT_TRACKS_INFO`                                                                                                                     | ✅     |
| Other subtitles                | A track cannot change to other subtitles, so Plays gives the media again from where it is                                              | ✅     |

A Chromecast takes subtitles beside HLS, not in the playlist. So Plays
puts no subtitles in the HLS playlist for a Cast device, and the device
does not show two.

## Volume, metadata and remote control

| Feature                        | How                                                                                             | Plays |
| ------------------------------ | ----------------------------------------------------------------------------------------------- | ----- |
| Volume of the stream           | `SET_VOLUME` in the media namespace: `level` 0 to 1, `muted`                                    | ✅     |
| Volume of the device           | `SET_VOLUME` in the receiver namespace: `level` 0 to 1, `muted`                                 | ⬜     |
| Volume turned on the device    | `RECEIVER_STATUS`, sent to every sender                                                         | ⬜     |
| Title                          | `metadata.title`                                                                                | ✅     |
| Artist, album                  | `metadataType` 3: `artist`, `albumName`, `albumArtist`                                          | ✅     |
| Movie, TV show                 | `metadataType` 1: `studio`, `releaseDate`. `metadataType` 2: `seriesTitle`, `season`, `episode` | ⬜     |
| Artwork                        | `metadata.images`: `url`, `width`, `height`                                                     | ✅     |
| Progress                       | The device gives it: `MEDIA_STATUS`                                                             | ✅     |
| Now playing, for other senders | `MEDIA_STATUS`, sent to every sender: Google Home, the media notification of Android            | ✅     |
| Driven from the device         | Its remote, Google Home or a phone. `MEDIA_STATUS` tells the sender                             | ✅     |

The volume of the block is the volume of the stream, so the device keeps
its own volume. Each `LOAD` starts at the full volume of the stream, and
then Plays sets the volume of the block.

The device plays the media itself, so its remote, Google Home and phones
pause and seek it without the sender. With the Default Media Receiver,
nothing sends a command back to the sender, such as the next track.

## References

- [Supported Media for Google Cast](https://developers.google.com/cast/docs/media)
- [Web Receiver Player Streaming Protocols](https://developers.google.com/cast/docs/media/streaming_protocols)
- [Media Playback Messages](https://developers.google.com/cast/docs/media/messages)
- [MusicTrackMediaMetadata](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.messages.MusicTrackMediaMetadata)
- [QueueLoadRequestData](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.messages.QueueLoadRequestData)
- [cast_channel.proto](https://chromium.googlesource.com/openscreen/+/refs/heads/main/cast/common/channel/proto/cast_channel.proto)
- [pychromecast](https://github.com/home-assistant-libs/pychromecast)
