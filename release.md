# Plays — what's new since 0.4.0

## 🔧 Improvements
- **Signed and notarized on macOS**: Plays is signed with its developer's ID and checked by Apple, so it opens like any other app, with no trip to System Settings → Privacy & Security → Open Anyway.
- **A DMG for macOS**: download `Plays-0.4.1-macos-aarch64.dmg`, open it and drag Plays to Applications.

## 🐛 Fixes
- A file played to its end on a busy computer could be told `block.playback.paused` after `block.playback.ended`, so a script waiting for a pause heard one that never happened.

## ⚠️ Worth knowing
- After updating to 0.4.1, macOS may ask once more whether Plays may find devices on your local network, which casting needs, and use Bluetooth, since Plays is now signed differently. Allow it once; later updates keep the answer.
