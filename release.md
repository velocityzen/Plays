# Plays — what's new since 0.5.0

## 🐛 Fixes
- **Shortcuts follow the keys, not the layout**: a shortcut without ⌘ or Ctrl is the key in its place on the keyboard, as [the keyboard page](https://github.com/velocityzen/Plays/blob/main/docs/keyboard.md) draws it, whatever layout is on. With the Russian layout, `~` sped the video up instead of showing the console, and on Linux the key in `/`'s place stepped a frame. ⌘ and Ctrl shortcuts work as before, as in other apps.

## ⚠️ Worth knowing
- **Shortcuts you changed go back to their defaults** once, since Settings now keeps them by each command's id. Set them again in Settings → Hotkeys.
- From Plays 0.3 or earlier, the screen settings (sound following the screen, each screen's speakers, black out, full screen over the screen) and saved window positions are no longer read; the rest of its settings are.
