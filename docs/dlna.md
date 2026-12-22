# DLNA

This page lists what DLNA gives a sender, and which of these features
Plays does as a sender. ✅ means that Plays does it, and ⬜ means that
Plays does not. DLNA is built on UPnP AV. A renderer, a TV or a speaker,
gets a URL, fetches it and plays it itself. The sender drives it with
SOAP actions on three services: AVTransport, RenderingControl and
ConnectionManager. The renderer tells the sender what it does with GENA
events. The `dlna` crate does the protocol.

The `dlna` crate can also be a renderer. PlayCast (`crates/playcast`) uses
it to act as a TV that lists the files that it plays, or as a set-top box
that says that it plays anything. You cast to PlayCast while you work on
Plays. See [CONTRIBUTING.md](../CONTRIBUTING.md#casting-to-playcast).

## Finding renderers

| Feature          | How                                                                                                                                                     | Plays |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ----- |
| Search           | SSDP `M-SEARCH` for `urn:schemas-upnp-org:device:MediaRenderer:1`, to `239.255.255.250:1900`, and to `[ff02::c]:1900` on each link                      | ✅     |
| Coming and going | `NOTIFY` with `ssdp:alive` and its `max-age`, or `ssdp:byebye`                                                                                          | ✅     |
| Who it is        | The device description at `LOCATION`: `UDN`, `friendlyName`, `manufacturer`, `modelName` and the services                                               | ✅     |
| Its icons        | `iconList` in the description                                                                                                                           | ⬜     |
| What it plays    | ConnectionManager `GetProtocolInfo`: the `Sink` list, each `http-get:*:MIME:DLNA.ORG_PN=…`. When Plays finds the renderer, it asks once                 | ✅     |
| TVs and speakers | A renderer that lists a `video/` type is a TV. One that lists only `audio/` types is a speaker. One that lists neither, as a picture frame, is left out | ✅     |
| Its screen       | DLNA has none. Where AirPlay at the same address answers `GET /info`, Plays takes the HDR and the size of the screen from there                         | ✅     |

Plays knows a renderer by its `UDN`. Anyone on the network can send an
advert that points anywhere, so Plays reads a description at one address
only so often. A `UDN` heard at a second address, while the first address
still answers, is another renderer. The one exception is the same renderer
over the other IP version.

## Playback

| Feature                             | How                                                                                                                                                          | Plays |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----- |
| What to play                        | AVTransport `SetAVTransportURI`: `CurrentURI`, and `CurrentURIMetaData` as DIDL-Lite. A renderer that refuses it while it plays (701, 705) gets `Stop` first | ✅     |
| Playing and pausing                 | `Play` at `Speed` 1, `Pause`                                                                                                                                 | ✅     |
| Seeking                             | `Seek` by `REL_TIME`. If the renderer refuses that (710), `Seek` by `ABS_TIME`. Once the renderer plays, a seek that it refused before goes again            | ✅     |
| Seeking in a stream made as it goes | The stream is given again, with `?start=` at the new time                                                                                                    | ✅     |
| Stopping                            | `Stop`                                                                                                                                                       | ✅     |
| Where it is                         | `GetPositionInfo`: `RelTime`, `TrackDuration`. Asked every second                                                                                            | ✅     |
| What it is doing                    | `GetTransportInfo`: `CurrentTransportState`                                                                                                                  | ✅     |
| Its events                          | GENA `SUBSCRIBE` to AVTransport and RenderingControl, `TIMEOUT: Second-300`, renewed at half that. `NOTIFY` with `LastChange`. `UNSUBSCRIBE` at the end      | ✅     |
| Another sender takes it             | An event or `GetMediaInfo` names a URI that Plays did not give. Plays ends the cast                                                                          | ✅     |
| Other speeds                        | `Play` at another `Speed`                                                                                                                                    | ⬜     |
| The next item                       | `SetNextAVTransportURI`, over the last 30 s. The renderer goes on by itself, and AVTransport events or `GetPositionInfo` name the new URI                    | ✅     |
| Next and previous                   | `Next`, `Previous`. Plays gives the other file itself                                                                                                        | ⬜     |
| Repeat and shuffle                  | `SetPlayMode`                                                                                                                                                | ⬜     |

Plays asks a service that it subscribed to until the first event comes.
Some renderers send no events, and some networks drop them.

A renderer that refuses the next item, or names what it plays by a URI of
its own, gets the next file once the file before it ends. A live stream, a
file that resumes partway, and a video for a speaker go that way too.

## Media

A renderer that lists the MIME type of a file's container gets the file as
it is. Any other renderer gets a progressive MPEG-TS stream, because more
TVs take that than HLS. A renderer that says nothing of what it plays gets
H.264 and AAC in MPEG-TS. Plays serves everything itself, because many
renderers cannot fetch HTTPS.

| Feature                  | How                                                                                                                                | Plays |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------- | ----- |
| A file, unchanged        | The renderer lists the MIME type. Samsung's and LG's TVs list MPEG-TS as `video/mpeg`                                              | ✅     |
| Seeking in a file        | HTTP `Range`, `DLNA.ORG_OP=01`                                                                                                     | ✅     |
| A stream made as it goes | Progressive MPEG-TS over HTTP, `DLNA.ORG_OP=10`, `DLNA.ORG_CI=1`                                                                   | ✅     |
| Seeking in a stream      | `TimeSeekRange.dlna.org: npt=`, answered with the range                                                                            | ✅     |
| DLNA headers             | `transferMode.dlna.org: Streaming`, `contentFeatures.dlna.org`                                                                     | ✅     |
| Sound to a speaker       | The files that it lists. The sound of a video as a stream of AAC or FLAC, as internet radio sends it                               | ✅     |
| HEVC                     | A profile named `HEVC`, or `video/hevc`                                                                                            | ✅     |
| MPEG-2                   | A profile named `MPEG_TS`, `MPEG_PS`, `MPEG1` or `MPEG2`                                                                           | ✅     |
| VP8, VP9                 | `video/webm`                                                                                                                       | ✅     |
| 4K                       | A profile named `UHD` or `2160`. Else up to 1080p                                                                                  | ✅     |
| AC-3, E-AC-3, up to 5.1  | A profile named `AC3`, `EAC3`, `DDP` or `MULT5`, or their MIME types                                                               | ✅     |
| HDR10, HLG, Dolby Vision | DLNA cannot name HDR. A renderer that names no codecs, on a screen that AirPlay says shows HDR, gets HEVC at 10 bits with that HDR | ✅     |
| Photos                   | DIDL-Lite `object.item.imageItem.photo`                                                                                            | ⬜     |

### Subtitles

| Feature             | How                                                                                                | Plays |
| ------------------- | -------------------------------------------------------------------------------------------------- | ----- |
| Beside the media    | SRT as a second `res` in the DIDL-Lite, and as Samsung's `sec:CaptionInfoEx` and `sec:CaptionInfo` | ✅     |
| Asked for by the TV | `getcaptionInfo.sec: 1` on the request for the media, answered with `CaptionInfo.sec`              | ✅     |
| Other subtitles     | The renderer takes subtitles only with the media, so Plays gives the media again from where it is  | ✅     |

Few TVs show the SRT that they get. So where Plays encodes the video for a
renderer, it draws text subtitles into the video.

## Volume, metadata and remote control

| Feature                        | How                                                                                       | Plays |
| ------------------------------ | ----------------------------------------------------------------------------------------- | ----- |
| Volume                         | RenderingControl `SetVolume`, `Channel` `Master`, 0 to 100                                | ✅     |
| Mute                           | `SetMute`, `GetMute`                                                                      | ✅     |
| Asking for the volume          | `GetVolume`                                                                               | ✅     |
| Volume in decibels             | `SetVolumeDB`, `GetVolumeDBRange`                                                         | ⬜     |
| Volume turned on the renderer  | `LastChange` of RenderingControl. Without events, `GetVolume` every 5 s                   | ✅     |
| Title                          | DIDL-Lite `dc:title`                                                                      | ✅     |
| Artist, album                  | `upnp:artist`, `upnp:album`, `upnp:albumArtist`, class `object.item.audioItem.musicTrack` | ✅     |
| Artwork                        | `upnp:albumArtURI`, a URL that the renderer fetches                                       | ✅     |
| Progress                       | The renderer gives it: `GetPositionInfo`                                                  | ✅     |
| Now playing, for other senders | `GetMediaInfo`: `CurrentURIMetaData`, the DIDL-Lite that the renderer got                 | ✅     |
| Driven from the renderer       | Its own remote. AVTransport events, or `GetTransportInfo`, tell the sender                | ✅     |

DLNA has no volume for the media apart from the volume of the renderer. So
the volume of the block scales the volume of the renderer. When the cast
starts, the renderer keeps its volume, and that is the full volume of the
block. If someone turns the volume on the renderer, the block's volume
scales from there.

The renderer plays the media itself, so its own remote pauses and seeks
without the sender. DLNA has no way for the renderer to send a command
back to the sender, such as the next track.

## References

- [UPnP Standards & Architecture](https://openconnectivity.org/developer/specifications/upnp-resources/upnp/)
- [AVTransport:1](https://upnp.org/specs/av/UPnP-av-AVTransport-v1-Service.pdf)
- [RenderingControl:1](https://upnp.org/specs/av/UPnP-av-RenderingControl-v1-Service.pdf)
- [ConnectionManager:1](https://upnp.org/specs/av/UPnP-av-ConnectionManager-v1-Service.pdf)
- [ContentDirectory:1](https://upnp.org/specs/av/UPnP-av-ContentDirectory-v1-Service.pdf), for DIDL-Lite and its `upnp:` properties
