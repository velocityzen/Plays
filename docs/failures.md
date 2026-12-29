# Failures

This page lists what fails, or plays with something missing, because of a
platform, a device or a protocol, not because of Plays. For things that
Plays does not do yet but that are possible, see
[Limitations](../README.md#limitations) in the README.

## Wayland

- Plays cannot make windows float on top or place them, also those that it
  brings back at launch. Wayland leaves both to the compositor.
- Full screen on another screen depends on the compositor.
- Plays blacks out other screens only where the compositor has wlr
  layer-shell (Sway, KDE, Hyprland), and not on GNOME.
- Plays matches the refresh rate of the screen to the video only where the
  compositor has wlr output management (Sway, Hyprland), and not on GNOME
  or KDE. They leave the rate to their own settings.

## AirPlay

- Plays cannot play through AirPlay 1 speakers with FairPlay or MFi. Both
  need keys or a chip from Apple.
- Plays cannot play through speakers and TVs that let only their Home play
  to them. Plays is not in the Home.
- TVs with AirPlay built in, other than Apple TVs, get H.264 up to 1080p and
  stereo AAC, with their HDR fitted to SDR. This is because their AirPlay
  player sometimes shows no HEVC. The player of a VisionMaster projector
  shows none.
- On Linux, Plays sends no AAC-ELD to AirPlay speakers. No AAC-ELD
  encoder is free to ship under the LGPL. A speaker that takes AAC-ELD
  alone gets no sound.
- Plays sends buffered sound only if it can open ports 319 and 320 for
  PTP. On Linux, these ports need root or `CAP_NET_BIND_SERVICE`. On
  macOS, the AirPlay Receiver can hold them. Without them, speakers get
  realtime sound.
- If no keychain takes the pairing of a TV, Plays keeps it in its own
  folder, which belongs only to its owner. This happens on Linux without a
  Secret Service (GNOME Keyring, KWallet), or with the Secret Service
  locked.

## DLNA

- DLNA has no way to name HDR. HDR reaches a TV only in one case: the TV
  names no codecs, and AirPlay at its address lists the HDR of its screen.
- DLNA has no authentication. A device on the network can take the name of
  another device. If devices of one protocol share a name, Plays shows their
  addresses.

## Roon

- Roon plays a URL only if the server says how long the sound is. Live
  radio has no length, so Plays does not offer Roon for it.
- Plays offers Roon for music only. The delay of an output is not known, so
  a picture here cannot follow it.
- A Roon Server lets a new extension in only when its user enables it, in
  Settings → Extensions in Roon.
- The connection to a Roon Server has no encryption. The token that lets
  Plays in goes over it as it is.

## Any cast device

- Speed and frame steps do not apply while a block casts. The device plays
  on its own clock.
- A device that takes only files gets them as they are, without delays,
  picture adjustments, sound effects or bitmap subtitles.
- Only another Plays skips silence. Any other device plays the pauses as long
  as they are.
- A device that decodes nothing that this computer encodes gets the video as
  it is, without picture adjustments or bitmap subtitles. In MPEG-TS, the
  video from a phone plays sideways, because MPEG-TS cannot say that the
  video is turned.

## Dolby Vision

Dolby has not published how a player applies these, so Plays leaves them
out:

- The clip trim of level 8.
- Level 4, its anchor PQ and anchor power.
- Level 11, the content type, the white point and the reference mode.

Dolby has not published the black and the primaries of the displays that
level 8 names by a preset number. Plays takes their black as 0.005 nits and
does not pick their trims by primaries.

Dolby has not published how a player matches the primaries that level 10
gives as coordinates of their own. Plays takes them as BT.709's, P3's or
BT.2020's when each x and y is within a code of theirs.

Dolby has not published the primaries of the mastering display of a video
without level 9. When Plays sends such a video as HDR10, it gives P3's
primaries and D65's white, as Dolby's mastering displays have.

Dolby has not published how a player fits colors from the gamut of level 9's
mastering display into a screen's. Plays squeezes them toward gray in ICtCp,
at the same intensity and hue. Colors up to 80% of the way to the screen's
edge stay as they are.

## Shortcuts

- macOS takes actions for Shortcuts, Spotlight and Siri only from an app
  signed with a certificate. A build signed ad hoc has none.
- macOS 12 and older have no such actions.

## Prompts

- The firewall can ask about Plays while it casts. While the stream server
  serves a device, it listens at the address where the device reaches this
  computer.
- On macOS 15 and later, the search for devices asks for permission to use
  the local network.
