# AirPlay

What AirPlay does, by version, and what of it Plays does, as a sender:
✓ the version has it; ✅ Plays does it, ⬜ it doesn't. Apple publishes no
specification: this follows the [references](#references), which name
some bits differently; the `airplay` crate names bits 38 and 48 otherwise.

- **AirPlay 1**: sound by RAOP (`_raop._tcp`), video and photos by HTTP
  (`_airplay._tcp`), mirroring on port 7100.
- **AirPlay 2 legacy**: AirPlay 2's session, set up with property lists,
  its sound in realtime and timed by NTP, paired by legacy pairing and
  FairPlay: UxPlay's "Legacy Protocol", and what senders fall back to
  where a receiver doesn't buffer.
- **AirPlay 2 modern**: buffered sound timed by PTP, which several speakers
  in step need; HomeKit pairing and access; a remote-control stream with a
  play queue for video, the only way tvOS 18 and later take a URL.

## Finding receivers

| Feature                  | How                                                                                                   | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | ----------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Speakers                 | mDNS `_raop._tcp`, `MAC@name`: `cn`, `et`, `md`, `pw`, `sr`, `ss`, `ch`, `tp`, `am`, `sf`, `ft`, `pk` | ✓   | ✓        | ✓        | ✅     |
| Receivers                | mDNS `_airplay._tcp`: `deviceid`, `features`, `flags`, `model`, `pk`, `srcvers`                       | ✓   | ✓        | ✓        | ✅     |
| What it does             | `features`, `ft`: 64 bits, as `0xLOW,0xHIGH`                                                          | ✓   | ✓        | ✓        | ✅     |
| What it wants            | `flags`, `sf`: 3 a PIN, 7 a password, 9 pairing once                                                  | ✓   | ✓        | ✓        | ✅     |
| Who it is                | `GET /server-info`                                                                                    | ✓   |          |          | ⬜     |
| Its screen               | `GET /info`: `displays`, their size, HDR and Dolby Vision codecs                                      |     | ✓        | ✓        | ✅     |
| Its group                | `gid`, `igl`, `gcgl`, `pgid`, `pgcgl`, `gpn`; its Home, `hgid`, `hmid`                                |     |          | ✓        | ⬜     |
| Without a shared network | Peer-to-peer over AWDL                                                                                | ✓   | ✓        | ✓        | ⬜     |

## Pairing and encryption

| Feature                               | How                                                                                                                                                              | 1   | 2 legacy | 2 modern | Plays |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| None                                  | It plays what it's sent                                                                                                                                          | ✓   |          |          | ✅     |
| A password                            | `pw`, flag 7; HTTP Digest (1)                                                                                                                                    | ✓   | ✓        | ✓        | ⬜     |
| Legacy pairing with a PIN             | Bit 27; `/pair-pin-start`, `/pair-setup-pin` (SRP-6a), `/pair-verify` (Curve25519, Ed25519); tvOS 10.2 on                                                        | ✓   | ✓        |          | ⬜     |
| FairPlay                              | `/fp-setup`; bits 12, 14                                                                                                                                         | ✓   | ✓        | ✓        | ⬜     |
| MFi                                   | `/auth-setup`: the receiver's MFi certificate; bit 51                                                                                                            | ✓   | ✓        | ✓        | ⬜     |
| HomeKit pairing with the PIN it shows | Bit 46; `/pair-pin-start`, `/pair-setup` M1 to M6, TLV8, SRP-6a 3072-bit with SHA-512, Ed25519, `X-Apple-HKP: 3`; kept, and verified with `/pair-verify`, X25519 |     |          | ✓        | ✅     |
| Transient pairing                     | Bit 48; `/pair-setup` M1 to M4 with PIN 3939, `X-Apple-HKP: 4`                                                                                                   |     |          | ✓        | ✅     |
| System pairing                        | Bit 43, `psi`: devices of one Apple Account                                                                                                                      |     |          | ✓        | ⬜     |
| Only its Home                         | Flag 10, `acl`; others turned away, 403                                                                                                                          |     |          | ✓        | ⬜     |
| Encrypted control connection          | Bit 38; ChaCha20-Poly1305 frames, keys by HKDF-SHA-512 from pairing's secret                                                                                     |     |          | ✓        | ✅     |
| Encrypted event connection            | As the control connection's, `Events-Salt`                                                                                                                       |     |          | ✓        | ✅     |

## Sound

| Feature                  | How                                                                                                                                          | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| RTSP session             | `OPTIONS`, `ANNOUNCE` with SDP, `SETUP` with `Transport`, `RECORD`, `FLUSH`, `TEARDOWN`                                                      | ✓   |          |          | ✅     |
| AirPlay 2 session        | `SETUP` with property lists: the session's (`sessionUUID`, `timingProtocol`, `eventPort`), then each stream's; `RECORD`, `FLUSH`, `TEARDOWN` |     | ✓        | ✓        | ✅     |
| Kept alive               | `OPTIONS` (1), `POST /feedback` every 2 s (2)                                                                                                | ✓   | ✓        | ✓        | ✅     |
| The receiver's events    | The event connection, to `eventPort`                                                                                                         |     | ✓        | ✓        | ✅     |
| Realtime                 | RTP over UDP: audio 96, sync 84; stream type 96                                                                                              | ✓   | ✓        | ✓        | ✅     |
| Resent when lost         | Resend requests 85, replies 86                                                                                                               | ✓   | ✓        | ✓        | ✅     |
| Redundant packets        | Bit 11; RFC 2198, bit 61                                                                                                                     | ✓   | ✓        | ✓        | ⬜     |
| Timed by NTP             | Timing requests 82, replies 83; bit 45 (2)                                                                                                   | ✓   | ✓        |          | ✅     |
| The receiver's latency   | `Audio-Latency` (1); `latencyMin`, `latencyMax` (2)                                                                                          | ✓   | ✓        | ✓        | ✅     |
| Buffered                 | Bit 40; stream type 103 over TCP, sent ahead                                                                                                 |     |          | ✓        | ⬜     |
| Timed by PTP             | Bit 41; `timingPeerInfo`, `SETPEERS`, `SETPEERSX` (bit 52)                                                                                   |     |          | ✓        | ⬜     |
| Playing from a time      | `SETRATEANCHORTIME`, on the PTP clock                                                                                                        |     |          | ✓        | ⬜     |
| Flushing a range         | `FLUSHBUFFERED`                                                                                                                              |     |          | ✓        | ⬜     |
| Several speakers in step | Buffered and PTP, a group's `groupUUID`                                                                                                      |     |          | ✓        | ⬜     |
| From Apple's servers     | Bit 34, flag 6: the receiver fetches it                                                                                                      |     | ✓        | ✓        | ⬜     |

### Encryption

| Feature                         | How                                                                          | 1   | 2 legacy | 2 modern | Plays |
| ------------------------------- | ---------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Plain                           | `et` 0                                                                       | ✓   |          |          | ✅     |
| AES, its key wrapped by RSA     | `et` 1, bit 23: AES-128 CBC, `a=rsaaeskey`, `a=aesiv`, as an AirPort Express | ✓   |          |          | ✅     |
| Proving it's an AirPort         | `Apple-Challenge`, `Apple-Response`                                          | ✓   |          |          | ⬜     |
| FairPlay                        | `et` 3, 5: `a=fpaeskey`; `ekey`, `eiv` (2)                                   | ✓   | ✓        |          | ⬜     |
| MFi-SAP                         | `et` 4                                                                       | ✓   |          |          | ⬜     |
| Sealed with a key sent in SETUP | `shk`: each packet in ChaCha20-Poly1305                                      |     |          | ✓        | ✅     |

### Formats

Named by `cn` in AirPlay 1, by a bit of `audioFormat` and by `ct` in AirPlay 2.

| Feature                                        | How                                   | 1   | 2 legacy | 2 modern | Plays |
| ---------------------------------------------- | ------------------------------------- | --- | -------- | -------- | ----- |
| PCM, 16-bit stereo, 44.1 kHz                   | `cn` 0; bit 11, `ct` 1                | ✓   | ✓        | ✓        | ✅     |
| PCM, 8 to 48 kHz, 16 or 24-bit, mono or stereo | Bits 2 to 17                          |     | ✓        | ✓        | ⬜     |
| ALAC, 16-bit stereo, 44.1 kHz                  | `cn` 1; bit 18, `ct` 2                | ✓   | ✓        | ✓        | ⬜     |
| ALAC, 48 kHz or 24-bit                         | Bits 19 to 21                         |     |          | ✓        | ⬜     |
| AAC-LC, stereo, 44.1 or 48 kHz                 | `cn` 2; bits 22, 23, `ct` 4           | ✓   |          | ✓        | ⬜     |
| AAC, 5.1 and 7.1                               | Buffered                              |     |          | ✓        | ⬜     |
| AAC-ELD, mirroring's                           | `cn` 3; bits 24 to 27, 31, 32, `ct` 8 | ✓   | ✓        | ✓        | ⬜     |
| Opus, mono                                     | `cn` 4; bits 28 to 30                 |     | ✓        | ✓        | ⬜     |

### Volume, metadata and remote control

| Feature                          | How                                                                        | 1   | 2 legacy | 2 modern | Plays |
| -------------------------------- | -------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Volume                           | `SET_PARAMETER` `volume:`, dB from -30 to 0, -144 silent                   | ✓   | ✓        | ✓        | ✅     |
| Volume asked                     | `GET_PARAMETER` `volume`                                                   | ✓   | ✓        | ✓        | ✅     |
| Volume by the sender             | `sv`, `sm`: the sender scales the samples                                  | ✓   |          |          | ⬜     |
| Track, artist, album             | `SET_PARAMETER`, DMAP; `md` 0, bit 17                                      | ✓   | ✓        | ✓        | ⬜     |
| Artwork                          | `SET_PARAMETER`, an image; `md` 1, bit 15                                  | ✓   | ✓        | ✓        | ⬜     |
| Progress                         | `SET_PARAMETER` `progress:` start, now and end in RTP time; `md` 2, bit 16 | ✓   | ✓        | ✓        | ⬜     |
| Now playing                      | A property list; bit 50                                                    |     |          | ✓        | ⬜     |
| Driven from the speaker          | DACP: `DACP-ID`, `Active-Remote`, `_dacp._tcp`, `/ctrl-int/1/…`            | ✓   | ✓        | ✓        | ⬜     |
| Driven and asked by Media Remote | MRP on a remote-control stream (type 130); relay, flag 11                  |     |          | ✓        | ⬜     |

## Video

A URL the receiver plays itself.

| Feature                           | How                                                                                                                                                                           | 1   | 2 legacy | 2 modern | Plays |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Told with `/play` alone           | `POST /play` (`Content-Location`, `Start-Position` a fraction), `/rate`, `/scrub`, `/stop`, `/playback-info`, with no session                                                 | ✓   |          |          | ⬜     |
| Told with `/play` on a session    | Paired, after the session's `SETUP`: `POST /play` (`Start-Position-Seconds`), `/rate`, `/scrub`, `/stop`, `/playback-info`, `PUT /setProperty`; tvOS 17 and earlier           |     | ✓        |          | ✅     |
| Queued on a remote-control stream | Bit 33; stream type 130, `POST /command`: `insertPlayQueueItem`, `removePlayQueueItem`, `setRate`, `seek`, `setProperty`, and `playbackInfo` answered on the event connection |     |          | ✓        | ✅     |
| Where it's at                     | `/playback-info`, `playbackInfo`: position, duration, rate, ready, buffer empty, its error                                                                                    | ✓   | ✓        | ✓        | ✅     |
| What it's loaded                  | `loadedTimeRanges`, `seekableTimeRanges`                                                                                                                                      | ✓   | ✓        |          | ⬜     |
| Its logs                          | `/getProperty` `playbackAccessLog`, `playbackErrorLog`                                                                                                                        | ✓   | ✓        |          | ⬜     |
| Told what it's doing              | Reverse HTTP, `/reverse`: `POST /event` loading, playing, paused, stopped                                                                                                     | ✓   |          |          | ⬜     |
| A file as it is                   | MP4, downloaded as it plays; bit 0                                                                                                                                            | ✓   | ✓        | ✓        | ⬜     |
| HLS                               | Bit 4                                                                                                                                                                         | ✓   | ✓        | ✓        | ✅     |
| Subtitles                         | WebVTT in the HLS playlist                                                                                                                                                    | ✓   | ✓        | ✓        | ✅     |
| HEVC, up to 4K                    | HLS of fragmented MP4                                                                                                                                                         |     | ✓        | ✓        | ✅     |
| HDR10, HLG, Dolby Vision          | HLS of fragmented MP4, `VIDEO-RANGE`                                                                                                                                          |     | ✓        | ✓        | ✅     |
| TVs with AirPlay built in         | Bit 49                                                                                                                                                                        |     | ✓        | ✓        | ✅     |
| Volume                            | Bit 3; `SET_PARAMETER` on the session                                                                                                                                         | ✓   | ✓        | ✓        | ✅     |
| FairPlay Streaming                | Bit 2                                                                                                                                                                         | ✓   | ✓        | ✓        | ⬜     |

### Photos

| Feature           | How                                                                               | 1   | 2 legacy | 2 modern | Plays |
| ----------------- | --------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| A photo           | Bit 1; `PUT /photo`, JPEG, with a transition                                      | ✓   |          |          | ⬜     |
| Photos sent ahead | Bit 13; `cacheOnly`, `displayCached`                                              | ✓   |          |          | ⬜     |
| Slideshows        | Bit 5; `/slideshow-features`, `PUT /slideshows/1`, photos fetched by reverse HTTP | ✓   |          |          | ⬜     |

### Screen mirroring

A TV mirrored to by macOS is a screen Plays plays on; Plays itself mirrors
nothing.

| Feature                  | How                                                                                                       | 1   | 2 legacy | 2 modern | Plays |
| ------------------------ | --------------------------------------------------------------------------------------------------------- | --- | -------- | -------- | ----- |
| Mirroring                | Bit 7; port 7100, `/stream.xml`, `POST /stream`: H.264, its key wrapped by FairPlay, NTP on 7010 and 7011 | ✓   |          |          | ⬜     |
| Mirroring on the session | Stream type 110                                                                                           |     | ✓        | ✓        | ⬜     |
| HEVC, up to 4K           | Bit 42                                                                                                    |     | ✓        | ✓        | ⬜     |
| Its sound                | AAC-ELD, realtime                                                                                         | ✓   | ✓        | ✓        | ⬜     |
| Turned                   | Bit 8                                                                                                     | ✓   | ✓        | ✓        | ⬜     |

## References

- [Unofficial AirPlay Protocol Specification](https://openairplay.github.io/airplay-spec/)
- [pyatv: protocols](https://pyatv.dev/documentation/protocols/)
- [airplay2-receiver](https://github.com/openairplay/airplay2-receiver)
- [Shairport Sync: AirPlay 2](https://github.com/mikebrady/shairport-sync/blob/master/AIRPLAY2.md)
- [UxPlay](https://github.com/FDH2/UxPlay)
