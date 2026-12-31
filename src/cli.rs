//! The command line, for example `plays ls` or `plays do
//! block.playback.play_pause`.
//!
//! The command line is a separate process without a window. It sends requests
//! to the running app through a socket (`api::socket`). If the app does not
//! run, the command line starts it, except in two cases:
//!
//! - The user gave the option `--no-autostart`.
//! - Control from the command line is off in Settings, because the app then
//!   refuses all requests.
//!
//! Results go to stdout, as text or as JSON with `--json`. Errors go to
//! stderr.
//!
//! # Exit status
//!
//! - 0: success
//! - 1: failure
//! - 2: wrong arguments
//! - 3: nothing with this name exists
//! - 4: the app does not run
//! - 5: control from the command line is off
//! - 6: no answer in time
//! - 130: stopped with Ctrl-C
//!
//! # Commands without the app
//!
//! `plays do` can also run a Lua script. The script runs in this process, and
//! controls the app through the same socket (`lua`). `plays info`, `plays
//! preset` and `plays screenshot` do not need the app, because they read the
//! files themselves.
//!
//! `plays FILE…` without a subcommand starts the app with these files. If the
//! app runs already, it opens them there.

mod args;
mod completions;
mod events;
mod info;
mod keyboard;
mod lua;
mod preset;
mod reference;
mod screenshot;
mod show;
mod windows;

#[cfg(test)]
#[path = "tests/cli.rs"]
mod tests;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser};
use serde_json::{Map, Value, json};

use self::args::{Api, Cli, Command, Options, Settings};
use crate::api::args::Kind;
use crate::api::socket::client::{self, Client, Failure};
use crate::api::socket::clock::Clock;
use crate::api::{self, Error, Target};
use crate::files::Folder;

/// Returns `true` if `args` are for the command line, and `false` if they are
/// files to open.
///
/// The first argument decides. It is for the command line if it is a
/// subcommand, an option, or a word that is not the name of a file. Such a
/// word is probably a subcommand with a typing error.
pub fn wanted(args: &[OsString]) -> bool {
    let Some(first) = args.first().and_then(|arg| arg.to_str()) else {
        return false;
    };
    let cli = Cli::command();
    if let Some(long) = first.strip_prefix("--") {
        let long = long.split_once('=').map_or(long, |(long, _)| long);
        return ["help", "version"].contains(&long)
            || cli.get_arguments().any(|arg| arg.get_long() == Some(long));
    }
    if let Some(short) = first.strip_prefix('-') {
        let mut letters = short.chars();
        return letters.next().is_some_and(|letter| {
            ['h', 'V'].contains(&letter)
                || cli
                    .get_arguments()
                    .any(|arg| arg.get_short() == Some(letter))
        });
    }
    let word = !first.is_empty() && !first.contains(['/', '.', ':', '\\']);
    first == "help"
        || cli
            .get_subcommands()
            .any(|command| command.get_name() == first)
        || (word && !Path::new(first).exists())
}

/// The settings the command line reads, all it needs of them.
const SETTINGS: &[&str] = &["command_line_control"];

/// Runs the command line with `args`, and returns the exit status.
///
/// This function uses the stdin, stdout and stderr of the process. It starts
/// the app if necessary, but only if control from the command line is on.
pub fn main(args: Vec<OsString>) -> u8 {
    let start = client::start_plays;
    let control =
        crate::settings::Settings::load_only(&Folder::app(), SETTINGS).command_line_control;
    let unanswered = if control {
        Unanswered::Starts(&start)
    } else {
        Unanswered::Off
    };
    let streams = Streams {
        input: &mut io::stdin().lock(),
        out: &mut io::stdout().lock(),
        err: &mut io::stderr().lock(),
    };
    run(
        args,
        api::socket::path(),
        unanswered,
        streams,
        Clock::System,
    )
}

/// What to do if no app answers on the socket.
#[derive(Clone, Copy)]
pub enum Unanswered<'a> {
    /// Report an error. Tests use this, because they do not start the app.
    #[cfg(test)]
    Fails,
    /// Start the app with this function, and try again. The option
    /// `--no-autostart` prevents this.
    Starts(&'a dyn Fn() -> io::Result<()>),
    /// Report that control from the command line is off.
    Off,
}

/// The input and output of a command line: stdin, stdout and stderr.
pub struct Streams<'a> {
    pub input: &'a mut dyn Read,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// Runs the command line with `args`, and returns the exit status.
///
/// It asks the app at `socket`. If there is no answer, `unanswered` decides
/// what happens. `clock` measures the time limits.
pub fn run(
    args: Vec<OsString>,
    socket: Option<PathBuf>,
    unanswered: Unanswered,
    streams: Streams,
    clock: Clock,
) -> u8 {
    let Streams { input, out, err } = streams;
    let cli = match Cli::try_parse_from(std::iter::once(OsString::from("plays")).chain(args)) {
        Ok(cli) => cli,
        // Help and the version too, which aren't errors.
        Err(parse) if parse.use_stderr() => {
            write!(err, "{}", parse.render()).ok();
            return 2;
        }
        Err(parse) => {
            write!(out, "{}", parse.render()).ok();
            return 0;
        }
    };
    let mut session = Session {
        options: cli.options,
        socket,
        unanswered,
        input,
        out,
        err: &mut *err,
        client: None,
        clock,
    };
    let ran = session.run(cli.command);
    drop(session);
    match ran {
        Ok(()) => 0,
        Err(Stop::Output(broken)) if broken.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(Stop::Exit(status)) => status,
        Err(stop) => {
            writeln!(err, "plays: {stop}").ok();
            stop.exit_status()
        }
    }
}

/// Why a command line stopped short.
#[derive(Debug)]
enum Stop {
    /// Plays said no, or couldn't be reached.
    Failed(Failure),
    /// The command line asks for what can't be.
    Usage(String),
    /// What came back couldn't be printed: stdout closed, as `| head`
    /// closes it, say.
    Output(io::Error),
    /// A script failed, saying why.
    Script(String),
    /// A script stopped with this exit status (`plays.stop`), saying
    /// nothing.
    Exit(u8),
}

impl Stop {
    fn exit_status(&self) -> u8 {
        match self {
            Self::Failed(failure) => failure.exit_status(),
            Self::Usage(_) => 2,
            Self::Output(_) | Self::Script(_) => 1,
            Self::Exit(status) => *status,
        }
    }
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(failure) => failure.fmt(f),
            Self::Usage(why) | Self::Script(why) => f.write_str(why),
            Self::Output(err) => write!(f, "can't print: {err}"),
            Self::Exit(status) => write!(f, "stopped with {status}"),
        }
    }
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl From<io::Error> for Stop {
    fn from(err: io::Error) -> Self {
        Self::Output(err)
    }
}

impl From<Error> for Stop {
    fn from(err: Error) -> Self {
        Self::Failed(Failure::Command(err))
    }
}

type Done = Result<(), Stop>;

/// A command line running: what it was given, where it reads and prints,
/// and Plays, once asked.
struct Session<'a> {
    options: Options,
    socket: Option<PathBuf>,
    unanswered: Unanswered<'a>,
    input: &'a mut dyn Read,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    client: Option<Client>,
    /// What its waits go by.
    clock: Clock,
}

impl Session<'_> {
    fn run(&mut self, command: Command) -> Done {
        match command {
            Command::Do {
                command,
                args,
                eval,
                json_args,
                listen_for,
                fail_fast,
                check,
            } => {
                let listening = lua::Limits {
                    at_most: listen_for,
                    fail_fast,
                };
                self.run_do(command, args, eval, json_args.as_deref(), listening, check)
            }
            Command::Actions {
                keyboard: Some(folder),
                ..
            } => keyboard::write(self.out, &folder),
            Command::Actions { markdown: true, .. } => reference::markdown(self.out),
            Command::Actions {
                search,
                markdown: false,
                keyboard: None,
            } => reference::actions(self.out, self.options.json, search.as_deref()),
            Command::Api(api) => self.api(api),
            Command::Ls => windows::ls(self),
            Command::Window(window) => windows::window(self, window),
            Command::Block(block) => windows::block(self, block),
            Command::Open { paths, new_window } => self.open(&paths, new_window),
            Command::Info { paths } => info::info(self.out, self.err, self.options.json, &paths),
            Command::Preset { paths } => {
                preset::preset(self.out, self.err, self.options.json, &paths)
            }
            Command::Screenshot {
                path,
                at,
                output,
                tone_mapping,
                color_format,
                hdr,
                sdr,
            } => {
                let asked = screenshot::Asked {
                    path,
                    at,
                    output,
                    tone_mapping,
                    color_format,
                    keep_hdr: (hdr || sdr).then_some(hdr),
                };
                screenshot::screenshot(self.out, self.err, self.options.json, asked)
            }
            Command::Events {
                positions,
                count,
                cues,
            } => events::events(self, positions, count, &cues),
            Command::Wait { event, timeout } => events::wait(self, &event, timeout),
            Command::Settings(settings) => self.settings(settings),
            Command::Keymap => self.keymap(),
            Command::Version => self.version(),
            Command::Completions { shell } => {
                completions::completions(self.out, shell).map_err(Stop::Output)
            }
        }
    }

    /// `plays do`: run the command `given` names, or the script, with the
    /// arguments `pairs` or `json` give, a script listening as `listening`
    /// says; or, with `check`, check the script instead.
    fn run_do(
        &mut self,
        given: Option<String>,
        mut pairs: Vec<String>,
        eval: Option<String>,
        json: Option<&str>,
        listening: lua::Limits,
        check: bool,
    ) -> Done {
        let script = match (eval, given) {
            (Some(code), first) => {
                // What came after -e's code is an argument.
                pairs.splice(0..0, first);
                lua::Script::inline(code)
            }
            (None, Some(name)) if lua::is_script(&name) => lua::Script::read(&name, self.input)?,
            (None, Some(_)) if listening.at_most.is_some() || listening.fail_fast || check => {
                return Err(Stop::Usage(
                    "--for, --fail-fast and --check are for scripts".into(),
                ));
            }
            (None, Some(command)) => {
                let args = given_arguments(&command, &pairs, json)?;
                let result = self.call(&command, args)?;
                return self.result(&result);
            }
            (None, None) => return Err(Stop::Usage("name a command or a script".into())),
        };
        if check {
            return lua::check(self.out, &script);
        }
        let args = match given_arguments("", &pairs, json)? {
            Value::Null => json!({}),
            args => args,
        };
        lua::run(self, script, args, listening)
    }

    /// Plays, connected to, or started first.
    fn client(&mut self) -> Result<&mut Client, Failure> {
        if self.client.is_none() {
            let Some(path) = self.socket.as_deref() else {
                let none = "this build has no socket of its own: name one with PLAYS_SOCKET";
                return Err(io::Error::new(io::ErrorKind::NotFound, none).into());
            };
            let start = match self.unanswered {
                Unanswered::Starts(start) if !self.options.no_autostart => Some(start),
                _ => None,
            };
            let off = matches!(self.unanswered, Unanswered::Off);
            let client =
                client::connect_or_start(path, start, &self.clock).map_err(
                    |failure| match failure {
                        Failure::Unreachable(err) if off && client::is_not_running(&err) => {
                            Failure::Command(Error::command_line_off())
                        }
                        failure => failure,
                    },
                )?;
            self.client = Some(client);
        }
        Ok(self.client.as_mut().expect("connected"))
    }

    /// What `-w` and `-b` name.
    fn target(&self) -> Target {
        Target {
            window: self.options.window.clone(),
            block: self.options.block.clone(),
        }
    }

    /// Run `command` with `args` on what `-w` and `-b` name.
    fn call(&mut self, command: &str, args: Value) -> Result<Value, Failure> {
        let target = self.target();
        self.call_on(command, args, target)
    }

    /// Run `command` with `args` on what `target` names.
    fn call_on(&mut self, command: &str, args: Value, target: Target) -> Result<Value, Failure> {
        self.client()?.call(command, args, target)
    }

    /// Print what a command handed back.
    fn result(&mut self, value: &Value) -> Done {
        Ok(show::result(self.out, value, self.options.json)?)
    }

    fn api(&mut self, api: Api) -> Done {
        match api {
            Api::List => {
                let commands = self.client()?.commands()?;
                if self.options.json {
                    return self.result(&commands);
                }
                let rows: Vec<Vec<String>> = listed(&commands)
                    .map(|spec| vec![show::text(&spec["id"]), show::text(&spec["title"])])
                    .collect();
                Ok(show::table(self.out, &["ID", "TITLE"], &rows)?)
            }
            Api::Describe { command } => {
                let described = self.client()?.describe(&command)?;
                Ok(show::pretty(self.out, &described)?)
            }
            Api::Call { command, args } => {
                let args = match args {
                    Some(args) => serde_json::from_str(&args)
                        .map_err(|err| Stop::Usage(format!("the arguments aren't JSON: {err}")))?,
                    None => Value::Null,
                };
                let result = self.call(&command, args)?;
                Ok(show::pretty(self.out, &result)?)
            }
        }
    }

    /// Open `paths`, files by their full paths, in a new window or the one
    /// named.
    fn open(&mut self, paths: &[OsString], new_window: bool) -> Done {
        let urls: Vec<String> = paths.iter().map(|path| client::address(path)).collect();
        let target = if new_window {
            if self.options.window.is_some() {
                return Err(Stop::Usage("open in a new window, or in -w's".into()));
            }
            let opened = self.call_on("window.new", Value::Null, Target::default())?;
            Target {
                window: Some(show::text(&opened["window"])),
                block: None,
            }
        } else {
            self.target()
        };
        let opened = self.call_on("app.open", json!({"urls": urls}), target)?;
        if self.options.json {
            self.result(&opened)?;
        }
        Ok(())
    }

    fn settings(&mut self, settings: Settings) -> Done {
        match settings {
            Settings::Ls => {
                let listing = self.call("app.settings.ls", Value::Null)?;
                if self.options.json {
                    return self.result(&listing);
                }
                let rows: Vec<Vec<String>> = listed(&listing)
                    .map(|setting| vec![show::text(&setting["key"]), show::text(&setting["value"])])
                    .collect();
                Ok(show::table(self.out, &["KEY", "VALUE"], &rows)?)
            }
            Settings::Get { key } => {
                let value = self.call("app.settings.get", json!({"key": key}))?;
                self.result(&value)
            }
            Settings::Set { key, value } => {
                let value = json!({"key": key, "value": typed(None, &value)});
                let now = self.call("app.settings.set", value)?;
                self.result(&now)
            }
        }
    }

    fn keymap(&mut self) -> Done {
        let keymap = self.call("app.settings.keymap", Value::Null)?;
        if self.options.json {
            return self.result(&keymap);
        }
        let rows: Vec<Vec<String>> = listed(&keymap)
            .map(|command| {
                let shown: Vec<String> = listed(&command["shown"]).map(show::text).collect();
                vec![
                    shown.join(", "),
                    show::text(&command["command"]),
                    show::text(&command["title"]),
                ]
            })
            .collect();
        Ok(show::table(self.out, &["KEYS", "COMMAND", "TITLE"], &rows)?)
    }

    /// This program's version, and the running Plays', if one is: not
    /// started to say.
    fn version(&mut self) -> Done {
        let running = self
            .socket
            .as_deref()
            .and_then(|path| Client::connect_with_clock(path, self.clock.clone()).ok())
            .and_then(|mut client| client.hello().ok());
        let version = env!("CARGO_PKG_VERSION");
        if self.options.json {
            let running =
                running.map(|hello| json!({"version": hello["version"], "pid": hello["pid"]}));
            return self.result(&json!({"version": version, "running": running}));
        }
        writeln!(self.out, "plays {version}")?;
        match running {
            Some(hello) => writeln!(
                self.out,
                "running: Plays {}, process {}",
                show::text(&hello["version"]),
                hello["pid"]
            )?,
            None => writeln!(self.out, "running: none")?,
        }
        Ok(())
    }
}

/// The items of `list`, none if it isn't one.
fn listed(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

/// The arguments `plays do` was given for `command`: as `json` has them,
/// JSON or `@FILE` for the file's, else as `pairs`, each `KEY=VALUE`.
fn given_arguments(command: &str, pairs: &[String], json: Option<&str>) -> Result<Value, Stop> {
    let Some(json) = json else {
        return arguments(command, pairs);
    };
    if !pairs.is_empty() {
        return Err(Stop::Usage(
            "give the arguments as KEY=VALUE or with --args, not both".into(),
        ));
    }
    let text = match json.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file)
            .map_err(|err| Stop::Usage(format!("can't read {file}: {err}")))?,
        None => json.to_owned(),
    };
    serde_json::from_str(&text)
        .map_err(|err| Stop::Usage(format!("the arguments aren't JSON: {err}")))
}

/// `pairs`, each `KEY=VALUE`, as `command`'s arguments: each value as its
/// argument takes it, text as given, numbers and the rest read as JSON.
/// A key given again, or one taking a list, makes a list; one taking a
/// list of words or numbers takes them apart at commas, and none from
/// `KEY=`.
fn arguments(command: &str, pairs: &[String]) -> Result<Value, Stop> {
    if pairs.is_empty() {
        return Ok(Value::Null);
    }
    let spec = api::find(command);
    let mut args = Map::new();
    for pair in pairs {
        let Some((key, text)) = pair.split_once('=') else {
            return Err(Stop::Usage(format!("arguments are KEY=VALUE, not {pair}")));
        };
        let kind = spec
            .and_then(|spec| spec.args.iter().find(|arg| arg.name == key))
            .map(|arg| &arg.kind);
        if let Some(Kind::Choices(_) | Kind::Integers { .. }) = kind {
            let items = text
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty());
            let listed = args.entry(key).or_insert_with(|| json!([]));
            if let Value::Array(listed) = listed {
                listed.extend(items.map(|item| typed(kind, item)));
            }
            continue;
        }
        let value = typed(kind, text);
        match args.get_mut(key) {
            Some(Value::Array(values)) => values.push(value),
            Some(first) => *first = json!([first.take(), value]),
            None if matches!(kind, Some(Kind::Texts)) => {
                args.insert(key.to_owned(), json!([value]));
            }
            None => {
                args.insert(key.to_owned(), value);
            }
        }
    }
    Ok(Value::Object(args))
}

/// `text` as an argument of `kind` takes it: as given for text, else read
/// as JSON if it is some, as given if not.
fn typed(kind: Option<&Kind>, text: &str) -> Value {
    match kind {
        Some(Kind::Text | Kind::Texts | Kind::Choice(_) | Kind::Choices(_)) => text.into(),
        _ => serde_json::from_str(text).unwrap_or_else(|_| text.into()),
    }
}
