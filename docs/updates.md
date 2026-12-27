# Updates

Plays updates itself from a feed signed with minisign. `updater`, in
`crates/updater`, makes the key pair, the update files and the feed:

```bash
cargo run -p updater -- --help
```

On this page, `updater` stands for `cargo run -p updater --`.

## Once: the key pair

```bash
updater keygen ~/plays-release-keys
```

- `updates.key`: the secret key, encrypted with a password. `updater` asks
  for the password on the terminal, or takes it from `UPDATER_PASSWORD`.
  Keep the key and its password out of the repo.
- `updates.pub`: the public key. It goes in `resources/updates.json`:

```json
{
  "feed": "https://example.com/plays/feed.jsonl",
  "keys": ["RW…"]
}
```

- `keys`: the text of a `.pub` file, or only its key line (`RW…`).
- `"feed": null`: Plays does not update itself.
- The build includes this file, so a change takes effect from the next
  build.

## Each release

This example is for 0.2.0, with 0.1.0 as the release before it, on Apple
silicon:

```bash
updater pack --version 0.2.0 target/release/Plays.app Plays-0.2.0-macos-aarch64.update
```

```bash
updater delta Plays-0.1.0-macos-aarch64.update Plays-0.2.0-macos-aarch64.update Plays-0.1.0-to-0.2.0-macos-aarch64.update
```

```bash
updater feed feed.jsonl --notes notes.md --key ~/plays-release-keys/updates.key \
  --update macos-aarch64=Plays-0.2.0-macos-aarch64.update \
  --delta macos-aarch64=Plays-0.1.0-to-0.2.0-macos-aarch64.update
```

```bash
updater verify feed.jsonl --key ~/plays-release-keys/updates.pub
```

- `pack`: packs the install as it ships, at the version in `Cargo.toml`.
  That is `Plays.app` on macOS, the `plays` binary or the AppImage on
  Linux, and `plays.exe` on Windows.
- On macOS, Plays takes only an update that passes
  `codesign --verify --strict --deep`. If the running app has a team, the
  update must also have a signature from that team. If Plays cannot read
  who signed one of them, it does not install the update. Sign, notarize
  and staple the app before you pack it.
- Platforms have the form `OS-ARCH`: `macos-aarch64`, `macos-x86_64`,
  `linux-x86_64`, `linux-aarch64`, `windows-x86_64`. Give one `--update`
  for each platform. Give one `--delta` for each platform and earlier
  version.
- `delta`: makes a delta from the whole update of an earlier release to
  the whole update of this release. So keep the whole updates of each
  release. If no delta exists from its version, a Plays downloads the
  whole update.
- `feed`: if no feed exists, it makes one (`--app plays`). Then it puts the
  release first, and signs the release and the header. The lines of the
  other releases stay as they are. It refuses a version that is not newer
  than the latest.
- `--notes`: a Markdown file. About shows the notes of every release since
  the running one.
- `--built-by OWNER/REPO/PATH@COMMIT`: `feed` signs an update file only
  after `gh attestation verify` says that the workflow built it on that
  commit, on runners that GitHub hosts.
- The feed points to each update file by its name, beside the feed or
  under `--url`. Each name must contain the version and the platform.
- Upload the update files first. Upload the feed last.
- A release does not need to be for every platform. Each platform updates
  to its own newest release. Plays shows only the notes of the releases
  for its own platform.

## On GitHub

The update files go in a GitHub release, which Actions builds. The feed
goes on the `gh-pages` branch, which Pages serves. The secret key stays on
your machine.

Do this once:

- In Settings → Pages, deploy from the root of the `gh-pages` branch.
- In `resources/updates.json`, set `"feed"` to
  `https://OWNER.github.io/REPO/feed.jsonl`.

For each release:

1. Write the notes of the release in `release.md`.
2. On `main`, run this command. Give the version as it is, such as
   `0.2.1`:

   ```bash
   script/release VERSION
   ```

   The script sets `version` in `Cargo.toml`, `Cargo.lock` and
   `flake.nix`, and commits them with `release.md`. It runs `script/check`
   on the commit, in a worktree of it. The script tags the commit only
   after the check passes. After you say so, it pushes `main` and the tag,
   for every OS. The script moves the tag of a release that failed.
   Instead, you can run Actions → Release → Run workflow on that commit,
   with the tag and the OS: `all`, `macos` or `linux`. The workflow:
   - fails in these cases: the tag is not the version in `Cargo.toml` and
     `Cargo.lock`, the tag is released already, or `release.md` is missing
     or empty
   - builds each platform of the OS: `macos-aarch64`, `linux-x86_64`,
     `linux-aarch64`
   - makes their update files and downloads with `script/release-files`,
     with deltas from the last 2 releases of each platform
   - attests that it built its files, then publishes the release with
     `release.md` as its notes. If you run the workflow by hand, it also
     tags the commit
3. After the workflow publishes the release:

```bash
script/feed add VERSION
```

`script/feed add` downloads the update files and notes of the release. It
makes sure that the Release workflow built and attested each file on the
commit of the release. Then it puts the release first in the feed, with
links to the release. It signs the feed, and makes sure that the keys in
`resources/updates.json` accept its signatures. It lists the URL and
SHA-256 of each file in a release with a new signature. After you say so,
it pushes the feed to `gh-pages`. When Pages serves the feed, the Site
workflow calls the deploy hook in the `SITE_DEPLOY_HOOK` secret. Then
playsonplays.com builds again from the release.

A fix for one OS is a release for that OS only:

- The feed has downloads only for the platforms of that OS.
- The GitHub release does not become the latest release. This way, the
  latest release still has an install for every platform.
- The deltas of each platform come from its own earlier releases. So the
  next delta for Linux is from the last Linux release, not from a macOS
  fix.

Every week, the Feed workflow runs `script/feed check 14`. If the published
feed has fewer than 14 days left, this command fails. In that case, run:

```bash
script/feed sign
```

- `script/feed` signs the feed for 30 days (`FEED_DAYS`), with
  `~/plays-release-keys/updates.key` (`UPDATER_KEY`).
- In a public repo, GitHub turns off scheduled workflows after 60 days with
  no activity. It sends an email first.

## Before the feed expires

```bash
updater sign feed.jsonl --key ~/plays-release-keys/updates.key
```

- Plays refuses a feed after its expiry. This way, a stale mirror cannot
  keep Plays on an old release.
- `sign` signs the header again. The lines of the releases stay as they
  are.
- If another key signed a line, `feed` and `sign` sign that line again only
  on one condition: a `--trusted` public key signed it. Otherwise, they
  refuse the feed. `script/feed` gives them the keys in `keys`.
- `feed` and `sign` take `--days`. The default is 30.
- Before the feed expires, sign it again. Then upload it.
- If the feed has fewer than 14 days left, `updater verify --at-least 14`
  fails.
- `updater verify --published OLD.jsonl` lists the URL and SHA-256 of each
  file in a release with a new signature since `OLD.jsonl`. `script/feed`
  gives it the feed from `gh-pages`, and shows the list before it asks to
  push.

## A new key

1. Make a new key pair with `keygen` in another folder.
2. Add the new public key to `keys`, beside the old one. Then release that
   build, with the feed still signed with the old key.
3. After that build is out, run `sign` with the new key and with the old
   public key as `--trusted`. This signs the lines of the old key again.
   Then remove the old key from `keys`.

## What Plays does

- While Settings → About → Check for updates automatically is on, Plays
  checks for updates a minute after it starts, then once a day. Plays →
  Check for Updates… checks now.
- It reads the feed as it arrives, and stops at the running version.
- It takes the feed only on these conditions:
  - each line has a signature from one of `keys`, for `plays`
  - it names `plays`
  - it is not past its expiry
  - it was published no earlier than the newest feed that it read before.
    This way, Plays refuses a feed that is held back. Plays keeps the
    publication time of that newest feed in its own folder, not in the
    cache. So clearing the cache does not undo it
  - it came over HTTPS (HTTP only from this machine)
- If a delta from the running version exists, Plays downloads it.
  Otherwise, it downloads the whole update. Plays compares each file with
  its SHA-256. If a delta does not apply, Plays uses the whole update
  instead.
- It puts the update together beside the install. Restart to Update swaps
  it in. Otherwise, Plays swaps it in as it quits.
- Updates are off in these cases:
  - Plays runs from the `target` folder of Cargo
  - Plays is installed under `/usr`, `/nix` or `/gnu`
  - Plays is in a Flatpak or Snap, or comes from the Microsoft Store
  - macOS runs Plays from a translocated copy
- If macOS runs Plays from a translocated copy, a note says that Plays
  cannot update itself in the place where it was downloaded. The note has
  Not Now and Move to Applications, and About does the same. Move to
  Applications:
  - moves Plays from where it was downloaded to `/Applications`. If it
    cannot write to `/Applications`, it moves Plays to `~/Applications`.
    Across volumes, it copies Plays and removes the download where it can
  - removes the download quarantine of macOS from it. Without this step,
    macOS runs it from a copy again
  - puts a Plays that is already there in the Trash, when the new one is
    ready to take its place. If the move fails, both stay where they were
  - starts it again from its new place
- When an update is ready, a note says so. The note shows over the block
  that your key presses go to, or at the top of an empty window. It stays
  until you dismiss it, and has Dismiss and Restart Now. No note shows
  while notes are hidden.
- About says why Plays does not update, or why an update failed.

## Trying it here

```bash
script/try-updates tests/fixtures/clip.mp4
```

- The debug build updates a stand-in for its install, from a feed served
  on `127.0.0.1`, with its own key. It covers Settings → About, the notes,
  the progress of the download, the note that says that the update is
  ready, and Restart to Update.
- `target/try-updates` holds the stand-in at the version in `Cargo.toml`,
  two newer versions with deltas, their feed, and `try.json`, which
  `PLAYS_TRY_UPDATES` names. Release builds do not read it.
- If `release.md` exists, the newest version uses it as its notes.
- `RATE` (bytes a second), `FIRST_CHECK` (seconds), `PORT`.
- The files that you give the script open in it.
- It runs beside another Plays.

## Trying a release

1. In `resources/updates.json`, set `"feed": "http://localhost:8000/feed.jsonl"`
   and the public key.
2. Build the earlier version with `cargo build`: a release build fetches
   over HTTPS alone. Then copy it out of `target`.
3. Pack the newer version into a folder. Make its feed in that folder.
4. Serve that folder: `python3 -m http.server 8000`.
5. Open the copy. Then choose Plays → Check for Updates….

## Formats

- The feed is JSON Lines. [feed.rs](../crates/updater/src/feed.rs)
  describes it line by line.

| Line | What it is |
| --- | --- |
| 1 | `{"signature": …, "header": …}`: `app`, `latest`, `published`, `expires` (seconds since 1970) |
| 2… | `{"signature": …, "release": …}`, newest first: `version`, `published`, `notes`, `downloads` by platform |

- Each `signature` is a minisign signature of the JSON of the record, as it
  is in the line. Its trusted comment is the app.
- The first release is the `latest` of the header, and each release after
  it is older. Leaving out a release hides only its notes.

- An update file holds `UPDATER1`, the length of its header, the header as
  JSON, then zstd frames. Each file in it is kept, patched from the
  installed one, or whole. [package.rs](../crates/updater/src/package.rs)
  has the details.
