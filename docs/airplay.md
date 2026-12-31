# AirPlay

This page lists what AirPlay does in each version, and which of these
features Plays does as a sender. ✓ means that the version has the feature.
✅ means that Plays does it, and ⬜ means that Plays does not. Apple
publishes no specification. This page follows the
[references](#references), which name some bits differently. The `airplay`
crate gives bits 38 and 48 other names.

- AirPlay 1: sound by RAOP (`_raop._tcp`), video and photos by HTTP
  (`_airplay._tcp`), and mirroring on port 7100.
- AirPlay 2 legacy: the AirPlay 2 session, set up with property lists. Its
  sound is in realtime and timed by NTP. It pairs by legacy pairing and
  FairPlay. UxPlay calls it the "Legacy Protocol". For a receiver that does
  not buffer, senders fall back to it.
- AirPlay 2 modern: buffered sound timed by PTP, which several speakers need
  to play in step. HomeKit pairing and access. A remote-control stream with
  a play queue for video. This stream is the only way that tvOS 18 and later
  take a URL.

The `airplay` crate can also be a receiver. PlayCast (`crates/playcast`)
uses it to act as an Apple TV 4K, an Apple TV HD, an Apple TV 3 or a TV
with AirPlay 2 built in. You cast to PlayCast while you work on Plays. See
[CONTRIBUTING.md](../CONTRIBUTING.md#casting-to-playcast).

## Finding receivers

| Feature                  | How                                                                                                   | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | ----------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Speakers                 | mDNS `_raop._tcp`, `MAC@name`: `cn`, `et`, `md`, `pw`, `sr`, `ss`, `ch`, `tp`, `am`, `sf`, `ft`, `pk` | ✓   | ✓        | ✓        | ✅     |
| Receivers                | mDNS `_airplay._tcp`: `deviceid`, `features`, `flags`, `model`, `pk`, `srcvers`                       | ✓   | ✓        | ✓        | ✅     |
| What it does             | `features`, `ft`: 64 bits, as `0xLOW,0xHIGH`                                                          | ✓   | ✓        | ✓        | ✅     |
| What it wants            | `flags`, `sf`: 3 for a PIN, 7 for a password, 9 for pairing once                                      | ✓   | ✓        | ✓        | ✅     |
| Who it is                | `GET /server-info`                                                                                    | ✓   |          |          | ⬜     |
| Its screen               | `GET /info`: `displays`, their size, HDR and Dolby Vision codecs                                      |     | ✓        | ✓        | ✅     |
| Its group                | `gid`, `igl`, `gcgl`, `pgid`, `pgcgl`, `gpn`. Its Home: `hgid`, `hmid`                                |     |          | ✓        | ⬜     |
| On this computer         | A receiver at an address of this computer. Plays leaves out one whose `model` is a Mac's or missing   | ✓   | ✓        | ✓        | ✅     |
| Without a shared network | Peer-to-peer over AWDL                                                                                | ✓   | ✓        | ✓        | ⬜     |

## Pairing and encryption

| Feature                               | How                                                                                                                                                                             | 1   | 2 legacy | 2 modern | Plays |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| None                                  | The receiver plays what it gets                                                                                                                                                 | ✓   |          |          | ✅     |
| A password                            | `pw`, flag 7. HTTP Digest once on each connection: the user `AirPlay` and the password (1). Transient pairing with the password as its PIN (2)                                  | ✓   | ✓        | ✓        | ✅     |
| Legacy pairing with a PIN             | Bit 27. `/pair-pin-start`, `/pair-setup-pin` (SRP-6a), `/pair-verify` (Curve25519, Ed25519). tvOS 10.2 and later                                                                | ✓   | ✓        |          | ⬜     |
| FairPlay                              | `/fp-setup`. Bits 12, 14                                                                                                                                                        | ✓   | ✓        | ✓        | ⬜     |
| MFi                                   | `/auth-setup`: the MFi certificate of the receiver. Bit 51                                                                                                                      | ✓   | ✓        | ✓        | ⬜     |
| HomeKit pairing with the PIN it shows | Bit 46. `/pair-pin-start`, `/pair-setup` M1 to M6, TLV8, SRP-6a 3072-bit with SHA-512, Ed25519, `X-Apple-HKP: 3`. The pairing is kept, and verified with `/pair-verify`, X25519 | ✓   |          | ✓        | ✅     |
| The code it shows, on each connection | `pin=1`, flag 3. HomeKit pairing with the code, then HTTP Digest once on each connection: the user `AirPlay`, the code as its password. Apple TV 3                              | ✓   |          |          | ✅     |
| Transient pairing                     | Bit 48. `/pair-setup` M1 to M4 with PIN 3939, or the password of a receiver with one, `X-Apple-HKP: 4`                                                                          |     |          | ✓        | ✅     |
| System pairing                        | Bit 43, `psi`: devices of one Apple Account                                                                                                                                     |     |          | ✓        | ⬜     |
| Only its Home                         | Flag 10, `acl`. The receiver turns others away with 403                                                                                                                         |     |          | ✓        | ⬜     |
| Encrypted control connection          | Bit 38. ChaCha20-Poly1305 frames, with keys by HKDF-SHA-512 from the secret of the pairing                                                                                      |     |          | ✓        | ✅     |
| Encrypted event connection            | As for the control connection, with `Events-Salt`                                                                                                                               |     |          | ✓        | ✅     |

Plays gives a kept password only to a receiver that says the same key
(`pk`) and AirPlay version as when Plays kept it. If either changed, Plays
asks for the password again.

## Sound

| Feature                  | How                                                                                                                                                    | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ | --- | -------- | -------- | ----- |
| RTSP session             | `OPTIONS`, `ANNOUNCE` with SDP, `SETUP` with `Transport`, `RECORD`, `FLUSH`, `TEARDOWN`                                                                | ✓   |          |          | ✅     |
| AirPlay 2 session        | `SETUP` with property lists: first for the session (`sessionUUID`, `timingProtocol`, `eventPort`), then for each stream. `RECORD`, `FLUSH`, `TEARDOWN` |     | ✓        | ✓        | ✅     |
| Kept alive               | `OPTIONS` (1), `POST /feedback` every 2 s (2)                                                                                                          | ✓   | ✓        | ✓        | ✅     |
| The receiver's events    | The event connection, to `eventPort`. Plain where it doesn't pair                                                                                      | ✓   | ✓        | ✓        | ✅     |
| Realtime                 | RTP over UDP: audio 96, sync 84. Stream type 96                                                                                                        | ✓   | ✓        | ✓        | ✅     |
| Lost packets sent again  | Resend requests 85, replies 86                                                                                                                         | ✓   | ✓        | ✓        | ✅     |
| Redundant packets        | Bit 11: each packet again before the next. Bit 61 (2): RFC 2198, payload type 97                                                                       | ✓   | ✓        | ✓        | ✅     |
| Timed by NTP             | Timing requests 82, replies 83. Bit 45 (2). Plays answers only the receiver                                                                            | ✓   | ✓        |          | ✅     |
| The receiver's latency   | `Audio-Latency` (1). `latencyMin`, `latencyMax` (2)                                                                                                    | ✓   | ✓        | ✓        | ✅     |
| Buffered                 | Bit 40. Stream type 103 over TCP, sent ahead                                                                                                           |     |          | ✓        | ✅     |
| Timed by PTP             | Bit 41. `timingPeerInfo`, `SETPEERS`, `SETPEERSX` (bit 52)                                                                                             |     |          | ✓        | ✅     |
| Playing from a time      | `SETRATEANCHORTIME`, on the PTP clock                                                                                                                  |     |          | ✓        | ✅     |
| Flushing a range         | `FLUSHBUFFERED`                                                                                                                                        |     |          | ✓        | ✅     |
| Several speakers in step | Buffered and PTP, with the `groupUUID` of a group                                                                                                      |     |          | ✓        | ⬜     |
| From Apple's servers     | Bit 34, flag 6: the receiver fetches it                                                                                                                |     | ✓        | ✓        | ⬜     |

A speaker that sets bits 40 and 41 gets the formats that it lists in
`bufferStream` buffered. Plays sends each such format buffered first, and
then in realtime. The SSRC of a buffered packet names its format, as
Apple's senders write it, and Shairport Sync drops a packet whose SSRC
names no format. So only these formats go buffered: ALAC at 44.1 kHz and
16-bit (`0x12000000`), ALAC at 48 kHz and 24-bit (`0x15000000`), and
AAC-LC at 44.1 kHz (`0x16000000`) and 48 kHz (`0x17000000`). Plays
follows the speaker's PTP clock and keeps no clock of its own, as
Shairport Sync's nqptp does. Plays listens on ports 319 and 320, tells the
speaker its peers, and takes the time from each Follow_Up. The first
packet plays 1.5 s after it goes, on that clock. Plays sends the format
in realtime in these cases: Plays reaches the speaker over IPv6, another
program holds the ports, the speaker's clock says nothing for 3 s, or the
speaker refuses the stream. Plays sends buffered packets as they are due,
as in realtime.

To an AirPlay 2 receiver that sets bit 61, each realtime packet carries
the frames of the packets before it, the last one first, up to seven, as
Apple's senders do. They go only if the packet still fits in the MTU, and
if each is shorter than 1024 bytes. So loud ALAC goes once, and quiet ALAC
and AAC several times. The RFC 2198 headers go in the clear, and all the
frames are sealed as one. A receiver that sets only bit 11 gets each
packet again, as it was, right before the next one: receivers drop a
sequence number that they have.

### Encryption

| Feature                         | How                                                                               | 1   | 2 legacy | 2 modern | Plays |
| ------------------------------- | --------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Plain                           | `et` 0                                                                            | ✓   |          |          | ✅     |
| AES, its key wrapped by RSA     | `et` 1, bit 23: AES-128 CBC, `a=rsaaeskey`, `a=aesiv`, as an AirPort Express does | ✓   |          |          | ✅     |
| Proving it is an AirPort        | `Apple-Challenge`, `Apple-Response`                                               | ✓   |          |          | ⬜     |
| FairPlay                        | `et` 3, 5: `a=fpaeskey`. `ekey`, `eiv` (2)                                        | ✓   | ✓        |          | ⬜     |
| MFi-SAP                         | `et` 4                                                                            | ✓   |          |          | ⬜     |
| Sealed with a key sent in SETUP | `shk`: each packet in ChaCha20-Poly1305                                           |     |          | ✓        | ✅     |

### Formats

AirPlay 1 names a format by `cn`. AirPlay 2 names it by a bit of
`audioFormat` and by `ct`. An AirPlay 2 speaker lists its formats in
`GET /info`. Plays tries the best format that a speaker lists first:
lossless stereo at 48 kHz and 24-bit, then lower rates and sizes, ALAC
before PCM of each. At each rate, stereo goes before mono, and lossless
before AAC-LC, then AAC-ELD. If the speaker refuses the format, or lists
no formats, Plays tries the next one. A speaker that plays a format for
10 seconds without an error starts in that format next time. A speaker
lost before then starts one step lower: from buffered to realtime, and
from realtime to the next format. Plays keeps these formats in
`airplay-sound.json`, beside `airplay.json`. Plays sends no sound to a
speaker that lists no format that Plays sends.

Plays codes ALAC itself. Of 24-bit sound, it sends the low byte of each
sample as it is, and codes the 16 bits above it, as Apple's encoder
does.

On macOS, AudioToolbox codes AAC-LC in packets of 1024 frames, and
AAC-ELD in packets of 480 frames, without SBR. On Linux, FFmpeg's own
encoder codes AAC-LC, and macOS uses it too if AudioToolbox fails.
Receivers are not told the AudioSpecificConfig, so Plays sends AAC only
if its config is the one receivers assume. Linux has no AAC-ELD encoder
under the LGPL, so Plays on Linux sends no AAC-ELD.

Plays sends no Opus. Opus is mono only, so it ranks below every other
format, and every AirPlay 2 speaker takes lossless stereo. Also, no
reference gives the frames in an Opus packet.

| Feature                                        | How                                   | 1   | 2 legacy | 2 modern | Plays |
| ---------------------------------------------- | ------------------------------------- | --- | -------- | -------- | ----- |
| PCM, 16-bit stereo, 44.1 kHz                   | `cn` 0. Bit 11, `ct` 1                | ✓   | ✓        | ✓        | ✅     |
| PCM, 8 to 48 kHz, 16 or 24-bit, mono or stereo | Bits 2 to 17                          |     | ✓        | ✓        | ✅     |
| ALAC, 16-bit stereo, 44.1 kHz                  | `cn` 1. Bit 18, `ct` 2                | ✓   | ✓        | ✓        | ✅     |
| ALAC, 48 kHz or 24-bit                         | Bits 19 to 21                         |     |          | ✓        | ✅     |
| AAC-LC, stereo, 44.1 or 48 kHz                 | `cn` 2. Bits 22, 23, `ct` 4           | ✓   |          | ✓        | ✅     |
| AAC, 5.1 and 7.1                               | Buffered                              |     |          | ✓        | ⬜     |
| AAC-ELD, as in mirroring                       | `cn` 3. Bits 24 to 27, 31, 32, `ct` 8 | ✓   | ✓        | ✓        | ✅     |
| Opus, mono                                     | `cn` 4. Bits 28 to 30                 |     | ✓        | ✓        | ⬜     |

### Volume, metadata and remote control

A speaker shows what plays in the block that keys go to in the window in
front, if that block plays through the speaker. A speaker with bit 50 gets
it as MediaRemote does, in property lists. Another speaker gets by
`SET_PARAMETER` only the kinds that it lists in `md`. Plays does not send
again a kind that the speaker refuses. A cover that is not a JPEG or a PNG,
or is larger than 512 KB, goes as a JPEG of 600 pixels a side.

The buttons of a speaker, its touch, Siri on it, and a remote act on the
block that the speaker shows. They play, pause, go to the next or previous
file, seek, skip, and change the volume of that block. An Apple TV that
wakes pauses by itself in its first 30 seconds, without parameters. Plays
ignores that pause.

The volume of a block scales the samples for every speaker. Most speakers also have a volume of their own, and Plays leaves it
where it is. A speaker with `sv=true` leaves its volume to the sender, and
one with `sm=true` leaves only its mute. If such a speaker reports a volume
that someone set on it, by DACP (`dmcp.device-volume`, `dmcp.volume`) or as
`dvlc`, Plays scales or silences its samples. Plays keeps the volume of an
`sv` speaker until Plays quits. Before a report, that speaker plays at full
volume.

| Feature                          | How                                                                        | 1   | 2 legacy | 2 modern | Plays |
| -------------------------------- | -------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Volume                           | `SET_PARAMETER` `volume:`, dB from -30 to 0, -144 for silent               | ✓   | ✓        | ✓        | ✅     |
| Asking for the volume            | `GET_PARAMETER` `volume`                                                   | ✓   | ✓        | ✓        | ✅     |
| Volume by the sender             | `sv`, `sm`: the sender scales the samples                                  | ✓   |          |          | ✅     |
| Track, artist, album             | `SET_PARAMETER`, DMAP. `md` 0, bit 17                                      | ✓   | ✓        | ✓        | ✅     |
| Artwork                          | `SET_PARAMETER`, an image. `md` 1, bit 15                                  | ✓   | ✓        | ✓        | ✅     |
| Progress                         | `SET_PARAMETER` `progress:` start, now and end in RTP time. `md` 2, bit 16 | ✓   | ✓        | ✓        | ✅     |
| Now playing                      | `POST /command`: `updateMRNowPlayingInfo`, `updateMRPlaybackState`. Bit 50 |     |          | ✓        | ✅     |
| Driven from the speaker          | DACP: `DACP-ID`, `Active-Remote`, `_dacp._tcp`, `/ctrl-int/1/…`            | ✓   | ✓        | ✓        | ✅     |
| Driven as Media Remote asks      | `POST /command` on the event connection: `sendMediaRemoteCommand`          |     |          | ✓        | ✅     |
| Commands offered                 | `POST /command`: `updateMRSupportedCommands`                               |     |          | ✓        | ✅     |
| Media Remote relay               | MRP on a remote-control stream (type 130). Relay, flag 11                  |     |          | ✓        | ⬜     |

## Video

A URL that the receiver plays itself. If the URL of a stream has a user
name or a password, the stream server of Plays fetches the stream and
serves it. The receiver never gets the password. The stream server does
the same for a stream that another Plays casts here, because only Plays
has the certificate of that stream.

A TV with bit 0 gets an MP4 or MOV file as it is, if it plays its codecs.
It gets HLS while subtitles show, because subtitles go only in the HLS
playlist. It also gets HLS for video tagged `hev1` or `dvhe`, because
Apple's players show no picture for it. A TV that says it cannot play the
file, or does not start it in 30 seconds, gets HLS from where it was. Plays
keeps that TV in `airplay-hls-only.json`, beside `airplay.json`, and sends
it HLS from then on.

| Feature                           | How                                                                                                                                                                           | 1   | 2 legacy | 2 modern | Plays |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Told with `/play` alone           | `POST /play` (`Content-Location`, `Start-Position` as a fraction), `/rate`, `/scrub`, `/stop`, `/playback-info`, with no session                                              | ✓   |          |          | ⬜     |
| Told with `/play` on a session    | After the `SETUP` of the session: `POST /play` (`Start-Position-Seconds`), `/rate`, `/scrub`, `/stop`, `/playback-info`, `PUT /setProperty`. tvOS 17 and earlier, Apple TV 3  | ✓   | ✓        |          | ✅     |
| Queued on a remote-control stream | Bit 33. Stream type 130, `POST /command`: `insertPlayQueueItem`, `removePlayQueueItem`, `setRate`, `seek`, `setProperty`, and `playbackInfo` answered on the event connection |     |          | ✓        | ✅     |
| Where it starts                   | `/play`: `Start-Position-Seconds`, and `Start-Position` as a share of the length, which an Apple TV 3 goes by. The queue: `Start-Position`, a time                            | ✓   | ✓        | ✓        | ✅     |
| Started paused                    | The queue: an item set still before it is ready says `loading` till it is set still again, `setRate` 0. tvOS 27.3 shows its spinner on such an item till it plays             |     |          | ✓        | ✅     |
| Where it is                       | `/playback-info`, `playbackInfo`: position, duration, rate, ready, buffer empty, its error                                                                                    | ✓   | ✓        | ✓        | ✅     |
| What it loaded                    | `loadedTimeRanges`, each a start and a duration: seconds in `/playback-info`, times in `playbackInfo`                                                                         | ✓   | ✓        | ✓        | ✅     |
| What can be sought                | `seekableTimeRanges`, said the same way                                                                                                                                       | ✓   | ✓        | ✓        | ⬜     |
| Its logs                          | `/getProperty` `playbackAccessLog`, `playbackErrorLog`                                                                                                                        | ✓   | ✓        |          | ⬜     |
| Told what it is doing             | Reverse HTTP, `/reverse`: `POST /event` loading, playing, paused, stopped                                                                                                     | ✓   |          |          | ⬜     |
| A file, unchanged                 | MP4 or MOV, downloaded as it plays. Bit 0                                                                                                                                     | ✓   | ✓        | ✓        | ✅     |
| HLS                               | Bit 4                                                                                                                                                                         | ✓   | ✓        | ✓        | ✅     |
| Lighter versions                  | The master playlist lists lighter versions: one at most for a stream from a network, and none for a live stream. The receiver picks one that it can play. Plays makes a version only when the receiver asks for it      | ✓   | ✓        | ✓        | ✅     |
| Subtitles                         | WebVTT in the HLS playlist                                                                                                                                                    | ✓   | ✓        | ✓        | ✅     |
| Sound: AAC, up to 5.1             | In the HLS                                                                                                                                                                    | ✓   | ✓        | ✓        | ✅     |
| Sound: AC-3, E-AC-3, ALAC, 7.1    | In the HLS. An Apple TV 3 reads the playlist of such a stream and fetches none of it                                                                                          |     | ✓        | ✓        | ✅     |
| HEVC, up to 4K                    | HLS of fragmented MP4                                                                                                                                                         |     | ✓        | ✓        | ✅     |
| HDR10, HLG, Dolby Vision          | HLS of fragmented MP4, `VIDEO-RANGE`                                                                                                                                          |     | ✓        | ✓        | ✅     |
| TVs with AirPlay built in         | Bit 49                                                                                                                                                                        |     | ✓        | ✓        | ✅     |
| Volume                            | Bit 3. `SET_PARAMETER` on the session                                                                                                                                         | ✓   | ✓        | ✓        | ✅     |
| FairPlay Streaming                | Bit 2                                                                                                                                                                         | ✓   | ✓        | ✓        | ⬜     |

### Photos

| Feature           | How                                                                               | 1   | 2 legacy | 2 modern | Plays |
| ----------------- | --------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| A photo           | Bit 1. `PUT /photo`, JPEG, with a transition                                      | ✓   |          |          | ⬜     |
| Photos sent ahead | Bit 13. `cacheOnly`, `displayCached`                                              | ✓   |          |          | ⬜     |
| Slideshows        | Bit 5. `/slideshow-features`, `PUT /slideshows/1`, photos fetched by reverse HTTP | ✓   |          |          | ⬜     |

### Screen mirroring

A TV that macOS mirrors to is a screen that Plays plays on. Plays itself
mirrors nothing.

| Feature                  | How                                                                                                       | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | --------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Mirroring                | Bit 7. Port 7100, `/stream.xml`, `POST /stream`: H.264, its key wrapped by FairPlay, NTP on 7010 and 7011 | ✓   |          |          | ⬜     |
| Mirroring on the session | Stream type 110                                                                                           |     | ✓        | ✓        | ⬜     |
| HEVC, up to 4K           | Bit 42                                                                                                    |     | ✓        | ✓        | ⬜     |
| Its sound                | AAC-ELD, realtime                                                                                         | ✓   | ✓        | ✓        | ⬜     |
| Rotated                  | Bit 8                                                                                                     | ✓   | ✓        | ✓        | ⬜     |

## References

- [Unofficial AirPlay Protocol Specification](https://openairplay.github.io/airplay-spec/)
- [pyatv: protocols](https://pyatv.dev/documentation/protocols/)
- [airplay2-receiver](https://github.com/openairplay/airplay2-receiver)
- [Shairport Sync: AirPlay 2](https://github.com/mikebrady/shairport-sync/blob/master/AIRPLAY2.md)
- [UxPlay](https://github.com/FDH2/UxPlay)
