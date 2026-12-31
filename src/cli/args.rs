//! What the command line takes, as clap reads it: its subcommands, and
//! the options every one takes.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};

use crate::time::{Seconds, parse_whole_number};
use media::hdr::{self, ToneCurve};
use media::picture::Tone;
use media::still::At;

/// Plays from a terminal.
#[derive(Debug, Parser)]
#[command(
    name = "plays",
    version,
    about = "Drive Plays from a terminal: open files, run its commands, and hear what \
             changes.",
    long_about = "Drive Plays from a terminal: open files, run its commands, and hear \
                  what changes. Each asks the Plays running, starting it if none is.\n\n\
                  plays FILE… opens files, folders and streams in Plays, as opening \
                  them from the Finder does.",
    after_help = "Exit statuses: 0 done, 1 failed, 2 a bad command line, 3 nothing by \
                  the name given, 4 no Plays to ask, 5 control from the command line \
                  turned off (Settings → Command Line turns it on), 6 no answer in \
                  time (Plays may still do what was asked), 130 stopped with Ctrl-C."
)]
pub struct Cli {
    #[command(flatten)]
    pub options: Options,
    #[command(subcommand)]
    pub command: Command,
}

/// What every subcommand takes.
#[derive(Clone, Debug, Default, Args)]
pub struct Options {
    /// Print what comes back as JSON.
    #[arg(long, global = true)]
    pub json: bool,
    /// Don't start Plays if it isn't running.
    #[arg(long, global = true)]
    pub no_autostart: bool,
    /// The window to act on: its id, its label, its number from 1 (#2 by
    /// number alone), or the end of its id. The one in front by default.
    #[arg(short, long, global = true, value_name = "WINDOW")]
    pub window: Option<String>,
    /// The block to act on: its id, its label, its place in the window from 1
    /// (#2 by place alone), or the end of its id. The one keys go to by
    /// default.
    #[arg(short, long, global = true, value_name = "BLOCK")]
    pub block: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run a command, plays do block.playback.seek time=90, or a Lua script: a
    /// file, plays do seek.lua, code with -e, or stdin with -.
    Do {
        /// The command's id, as plays actions lists them; or a script, a file
        /// when it ends in .lua or has a slash, stdin when -.
        #[arg(value_name = "COMMAND|SCRIPT", required_unless_present = "eval")]
        command: Option<String>,
        /// Its arguments, each KEY=VALUE, a value read as JSON if it is some.
        /// A key given again makes a list.
        #[arg(value_name = "KEY=VALUE", value_hint = ValueHint::Other)]
        args: Vec<String>,
        /// Run this Lua code.
        #[arg(short, long, value_name = "CODE")]
        eval: Option<String>,
        /// The arguments as JSON, or @FILE for the file's.
        #[arg(long = "args", value_name = "JSON|@FILE")]
        json_args: Option<String>,
        /// A script runs at most this long from its start, its handlers and
        /// timers too: 90 or 90s, 10m, 1.5h.
        #[arg(long = "for", value_name = "DURATION", value_parser = lasting)]
        listen_for: Option<Duration>,
        /// A script with handlers or timers ends as one fails, exit status 1.
        #[arg(long)]
        fail_fast: bool,
        /// Check the script, running nothing and needing no Plays: each mistake
        /// a line, FILE:LINE:COLUMN: WHAT, exit status 1 if any.
        #[arg(long)]
        check: bool,
    },
    /// List the commands, or those whose id or title has SEARCH: their ids,
    /// titles and keys.
    Actions {
        /// An id, a namespace or a word, in any case: block.video.flip_vertically,
        /// video or flip.
        #[arg(conflicts_with_all = ["markdown", "keyboard"])]
        search: Option<String>,
        /// Write the command reference, in Markdown.
        #[arg(long, conflicts_with = "keyboard")]
        markdown: bool,
        /// Draw the keys commands start out with on a keyboard, and list them:
        /// DIR/keyboard.md, its drawings in DIR/keyboard/.
        #[arg(long, value_name = "DIR")]
        keyboard: Option<PathBuf>,
    },
    /// List, describe and call the API's commands, with JSON arguments.
    #[command(subcommand)]
    Api(Api),
    /// List the windows, each with its blocks.
    Ls,
    /// List, inspect, go to, open, close, rename and move windows.
    #[command(subcommand)]
    Window(Window),
    /// List, inspect, go to, close, maximize, move and rename blocks.
    #[command(subcommand)]
    Block(Block),
    /// Open files, folders and streams, in the window in front or the one
    /// named.
    Open {
        #[arg(required = true, value_name = "FILE|URL", value_hint = ValueHint::AnyPath)]
        paths: Vec<OsString>,
        /// In a new window.
        #[arg(long)]
        new_window: bool,
    },
    /// Print what files and streams hold: their format, tags and chapters,
    /// and each stream's codec, size, colours or sound, read here without
    /// Plays. With --json, an object for each, a list of them for more than
    /// one.
    Info {
        #[arg(required = true, value_name = "FILE|URL", value_hint = ValueHint::AnyPath)]
        paths: Vec<OsString>,
    },
    /// Print the equalizer presets in files of Equalizer APO, Winamp (.eqf),
    /// foobar2000 (.feq) or EasyEffects (.json): the gain of each band in
    /// decibels, read here without Plays and not added to your presets. With
    /// --json, {name, bands} for each, a list of them for more than one.
    Preset {
        #[arg(required = true, value_name = "FILE", value_hint = ValueHint::FilePath)]
        paths: Vec<PathBuf>,
    },
    /// Save a frame of a video as a screenshot, read and converted here
    /// without Plays, as Plays saves them: at the video's full size, turned
    /// as it shows, HDR tone mapped for an SDR screen. Prints the file
    /// written.
    Screenshot {
        #[arg(value_name = "FILE|URL", value_hint = ValueHint::AnyPath)]
        path: OsString,
        /// The frame at a time from the start, 90, 90.5s, 1:30 or 1:02:03.5;
        /// or a frame by its number from 0, 2000f. The first by default.
        #[arg(long, value_name = "TIME|FRAME", value_parser = still_at)]
        at: Option<At>,
        /// The file to write, PNG or JPEG as it's named, .png or .jpg; or a
        /// folder to write it in, named as Plays names screenshots, never
        /// replacing one. The current folder by default.
        #[arg(short, long, value_name = "PATH", value_hint = ValueHint::AnyPath)]
        output: Option<PathBuf>,
        /// Tone map HDR by the video's own curves, Dolby Vision's or
        /// HDR10+'s, where it has them, else by BT.2390's; or by one of
        /// Plays' curves. As Settings → Video's tone mapping starts a block
        /// by default.
        #[arg(long, value_name = "CURVE")]
        tone_mapping: Option<ToneMapping>,
        /// Read the colors as this format, where the file doesn't say how
        /// they're coded or is wrong. As the file says by default.
        #[arg(long, value_name = "FORMAT")]
        color_format: Option<ColorFormat>,
        /// Keep HDR as it is, in a 16-bit PNG.
        #[arg(long)]
        hdr: bool,
        /// Tone map HDR for an SDR screen, where Settings → Screenshots keeps
        /// it.
        #[arg(long, conflicts_with = "hdr")]
        sdr: bool,
    },
    /// Print what changes, as it does: everything, the app's, its windows'
    /// and their blocks', or the window's named (-w).
    Events {
        /// Each block's position too, once a second.
        #[arg(long)]
        positions: bool,
        /// Stop after this many.
        #[arg(long, value_name = "N")]
        count: Option<usize>,
        /// A block reaching a time or a frame, once, as it does:
        /// block.<block>.position@120.5s, or …@345f; back from its end, …@end,
        /// …@-5s or …@-120f; or playing so much more, …@+10s or …@+300f. Again
        /// for more.
        #[arg(long = "cue", value_name = "CUE")]
        cues: Vec<String>,
    },
    /// Wait for an event from the block (-b) or window (-w) named, such as
    /// block.playback.ended, or for a block to reach a time or a frame, and print
    /// it.
    Wait {
        /// The event's type, as plays events prints it: block.playback.ended,
        /// block.playback.paused, block.closed…; or a cue, the block named in it
        /// reaching a time or a frame: block.<block>.position@120.5s, or
        /// …@345f; back from its end, …@end, …@-5s or …@-120f; or playing so
        /// much more, …@+10s or …@+300f.
        event: String,
        /// Give up after this many seconds, with exit status 1.
        // So -1 is read as a time, and refused as one, not as an option.
        #[arg(long, value_name = "SECONDS", allow_negative_numbers = true)]
        timeout: Option<f64>,
    },
    /// List, read and change settings.
    #[command(subcommand)]
    Settings(Settings),
    /// List the commands keys run, with the keys they have now.
    Keymap,
    /// Print this program's version, and that of the Plays running.
    Version,
    /// Print the script that completes plays's subcommands, options,
    /// command ids and setting keys in a shell; or, for lua, the definitions
    /// lua-language-server completes and checks a script's plays with.
    #[command(after_help = "Keep it where the shell finds it:\n  \
                            bash: plays completions bash > \
                            ~/.local/share/bash-completion/completions/plays\n  \
                            zsh:  plays completions zsh > ~/.zfunc/_plays, with \
                            fpath=(~/.zfunc $fpath) before compinit in ~/.zshrc\n  \
                            fish: plays completions fish > \
                            ~/.config/fish/completions/plays.fish\n  \
                            nushell: mkdir ($nu.user-autoload-dirs | first); \
                            plays completions nushell | save -f \
                            ($nu.user-autoload-dirs | first | path join plays.nu)\n  \
                            lua:  plays completions lua > plays.lua, beside the \
                            scripts, or in a folder .luarc.json's player_window.library \
                            lists")]
    Completions { shell: Shell },
}

/// Which curve HDR is tone mapped by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ToneMapping {
    /// The video's own, Dolby Vision's or HDR10+'s, where it has them;
    /// else BT.2390's.
    Auto,
    /// ITU-R BT.2390's.
    Bt2390,
    /// SMPTE ST 2094-10's, Dolby Vision's without its metadata, with 100
    /// nits SDR white.
    DolbyStatic,
    /// As dolby-static, with 203 nits SDR white.
    #[value(name = "dolby-static-203")]
    DolbyStatic203,
    /// Reinhard's, from half of the screen's light.
    Reinhard,
}

impl ToneMapping {
    /// As a block tone maps.
    pub fn tone(self) -> Tone {
        match self {
            Self::Auto => Tone::Auto,
            Self::Bt2390 => Tone::Curve(ToneCurve::Bt2390),
            Self::DolbyStatic => Tone::Curve(ToneCurve::DolbyStatic),
            Self::DolbyStatic203 => Tone::Curve(ToneCurve::DolbyStatic203),
            Self::Reinhard => Tone::Curve(ToneCurve::Reinhard),
        }
    }
}

/// How the colors of a video are coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ColorFormat {
    /// SDR, whatever HDR label it has.
    Sdr,
    /// PQ in BT.2020.
    Hdr10,
    /// PQ in P3, as in many film masters.
    HdrP3,
    /// HLG in BT.2020.
    Hlg,
}

impl ColorFormat {
    /// As a block reads the video.
    pub fn colors(self) -> hdr::ColorFormat {
        match self {
            Self::Sdr => hdr::ColorFormat::Sdr,
            Self::Hdr10 => hdr::ColorFormat::Hdr10,
            Self::HdrP3 => hdr::ColorFormat::HdrP3,
            Self::Hlg => hdr::ColorFormat::Hlg,
        }
    }
}

/// The shells `completions` writes for.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    #[value(alias = "nu")]
    Nushell,
    // Not a shell: lua-language-server's definitions of a script's plays.
    Lua,
}

#[derive(Debug, Subcommand)]
pub enum Api {
    /// Describe every command, by id, as the Plays running has them.
    List,
    /// Describe a command: its arguments, keys and what it hands back.
    Describe { command: String },
    /// Run a command with its arguments as a JSON object, and print what it
    /// hands back as JSON.
    Call {
        command: String,
        #[arg(value_name = "JSON")]
        args: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum Window {
    /// List the windows, in the order ⌥⌘1 to ⌥⌘9 number them.
    Ls,
    /// Say all about a window.
    Inspect { window: Option<String> },
    /// Bring a window to the front: one named, or next or prev.
    Focus { window: Option<String> },
    /// Open an empty window, labeled if a label is given, and print its id.
    New { label: Option<String> },
    /// Close windows: those named, or the one in front.
    Close { windows: Vec<String> },
    /// Label a window: [WINDOW] LABEL. A blank label takes it away.
    Rename {
        #[arg(num_args = 1..=2, required = true, value_names = ["WINDOW", "LABEL"])]
        names: Vec<String>,
    },
    /// Give a window another number.
    Move {
        window: Option<String>,
        #[command(flatten)]
        to: Place,
    },
}

#[derive(Debug, Subcommand)]
pub enum Block {
    /// List the window's blocks, in the grid's order.
    Ls,
    /// Say all about a block.
    Inspect { block: Option<String> },
    /// Put a block in front, keys going to it, and its window too.
    Focus { block: Option<String> },
    /// Close blocks: those named, or the one keys go to.
    Close { blocks: Vec<String> },
    /// Fill the window with a block, or show every block again.
    Zoom { block: Option<String> },
    /// Put a block in another place in its window's grid.
    Move {
        block: Option<String>,
        #[command(flatten)]
        to: Place,
    },
    /// Label a block: [BLOCK] LABEL. A blank label takes it away.
    Rename {
        #[arg(num_args = 1..=2, required = true, value_names = ["BLOCK", "LABEL"])]
        names: Vec<String>,
    },
}

/// Where a window or block moves to.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct Place {
    /// Before the one named.
    #[arg(long, value_name = "NAME")]
    pub before: Option<String>,
    /// After the one named.
    #[arg(long, value_name = "NAME")]
    pub after: Option<String>,
    /// At this place, from 1.
    #[arg(long, value_name = "N")]
    pub index: Option<usize>,
}

#[derive(Debug, Subcommand)]
pub enum Settings {
    /// List every setting, with its value.
    Ls,
    /// Read a setting by its key, such as subtitles.size.
    Get { key: String },
    /// Change a setting: VALUE as the settings file keeps it, true, 0.5 or
    /// dark.
    Set { key: String, value: String },
}

/// Where in a video `given` says: a frame by its number, 2000f; or a time,
/// as `Seconds` reads it, an s after it or not.
pub fn still_at(given: &str) -> Result<At, String> {
    let wrong =
        || "a time, as 90, 90.5s, 1:30 or 1:02:03.5; or a frame by its number, as 2000f".to_owned();
    if let Some(frame) = given.strip_suffix('f') {
        return parse_whole_number(frame).map(At::Frame).ok_or_else(wrong);
    }
    let time: Seconds = given
        .strip_suffix('s')
        .unwrap_or(given)
        .parse()
        .map_err(|_| wrong())?;
    Ok(At::Time(time.0))
}

/// How long `given` says: seconds, as 90 or 90s; minutes, 10m; or hours,
/// 1.5h.
pub fn lasting(given: &str) -> Result<Duration, String> {
    let (number, unit) = match given.char_indices().last() {
        Some((at, 'h')) => (&given[..at], 3600.0),
        Some((at, 'm')) => (&given[..at], 60.0),
        Some((at, 's')) => (&given[..at], 1.0),
        _ => (given, 1.0),
    };
    number
        .parse::<f64>()
        .ok()
        .and_then(|number| Duration::try_from_secs_f64(number * unit).ok())
        .ok_or_else(|| "seconds, as 90 or 90s; minutes, 10m; or hours, 1.5h".into())
}

#[cfg(test)]
#[path = "tests/args.rs"]
mod tests;
