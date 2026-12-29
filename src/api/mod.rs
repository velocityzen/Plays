//! The API: every command that Plays has, by its id.
//!
//! Keys, menus, controls, the command palette and the command line all run
//! commands through this module. Keys, menu items and most controls send one
//! gpui action, [`Run`], which carries the command.
//!
//! # Commands
//!
//! A [`Spec`] defines a command. It has an id such as
//! `block.playback.play_pause`, a title, a description, keywords, keys and
//! arguments ([`args`]). The commands themselves are in [`commands`].
//!
//! A command acts on the app, on a window, on every block in a window, or on
//! one block. An [`Invocation`] can name the window or the block with a
//! [`Target`]. Without a name, the command acts on the window in front, or on
//! the active block in it. The active block is the one that gets the keys.
//!
//! A command returns a JSON value or an [`Error`]. Over the socket, a command
//! can answer later, when the work that it started is done ([`answer_later`]).
//!
//! # Events
//!
//! The [`events`] report what changes, whether a command or something else
//! caused the change. They also report each command that runs, except queries,
//! which only read.
//!
//! # Socket
//!
//! Only one Plays runs for each user. The command line reaches it over a
//! [`socket`]. The socket runs commands in the same way as keys do, and sends
//! events to the clients that ask for them.

pub mod args;
pub mod commands;
mod error;
pub mod events;
mod registry;
pub mod sketch;
pub mod socket;
mod target;

use gpui::{App, Context, Global, Subscription, Task, Window};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use error::Error;
pub use registry::{Reach, Scope, Spec, all, by_id, defined, find};
#[cfg(target_os = "macos")]
pub use target::window;
pub use target::{Target, front_window, read_block};

use crate::hooks::Unhooked;
use crate::player_window::{self, PlayerWindow, PlayerWindowHandle};
use crate::settings::Settings;

/// The action that runs a command.
///
/// Keys, menu items and controls send it. There is one action for all
/// commands, so a new command needs no other code to have keys or a menu item.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = plays, no_json)]
pub struct Run(pub Invocation);

impl Run {
    /// Returns the action that runs `command` without arguments, on the window
    /// or the block in front.
    pub fn command(command: &str) -> Self {
        Self(Invocation::new(command).from(Source::Action))
    }

    /// Returns the action that runs `command` with `args`, on the window or
    /// the block in front.
    pub fn with(command: &str, args: Value) -> Self {
        Self(
            Invocation::new(command)
                .with_args(args)
                .from(Source::Action),
        )
    }
}

/// Sets up the API. Call it once, as the app starts.
///
/// From then on, each [`Run`] action runs its command. A menu item is enabled
/// only while its command can run. Changes of settings are sent as events.
pub fn register(cx: &mut App) {
    events::register(cx);
    cx.on_action(|run: &Run, cx| dispatch(run.0.clone(), cx));
    cx.validate_menu_actions_with(|action, cx| {
        let run = action.as_any().downcast_ref::<Run>()?;
        Some(can_run(&run.0.command, &run.0.target, cx))
    });
}

/// A command to run, with its arguments, its target and its source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invocation {
    pub command: String,
    /// The arguments as a JSON object, or null for no arguments.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub args: Value,
    #[serde(default, skip_serializing_if = "Target::is_empty")]
    pub target: Target,
    pub source: Source,
}

/// The place that a command was run from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A key, a menu item, or a control that sends [`Run`].
    Action,
    /// A control that runs the command directly.
    Ui,
    Palette,
    Cli,
    /// An AirPlay speaker: its buttons, its touch surface, Siri on it, or a
    /// remote that controls it.
    Speaker,
    /// The media keys, the buttons of headphones, or the media controls of the
    /// system.
    System,
    /// A script in AppleScript, on macOS.
    #[serde(rename = "applescript")]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    AppleScript,
    /// An action in the Shortcuts app, in Spotlight or by Siri, on macOS.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Shortcuts,
}

impl Invocation {
    /// Creates an invocation of `command` without arguments, on the window or
    /// the block in front.
    ///
    /// The source is [`Source::Ui`]. Change it with [`from`](Self::from).
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            args: Value::Null,
            target: Target::default(),
            source: Source::Ui,
        }
    }

    /// Sets the arguments, as a JSON object.
    pub fn with_args(mut self, args: Value) -> Self {
        self.args = args;
        self
    }

    /// Sets the window to act on. `name` is an id, a label or a number, as
    /// [`Target`] explains.
    pub fn in_window(mut self, name: impl Into<String>) -> Self {
        self.target.window = Some(name.into());
        self
    }

    /// Sets the block to act on. `name` is an id, a label or a number, as
    /// [`Target`] explains.
    pub fn on_block(mut self, name: impl Into<String>) -> Self {
        self.target.block = Some(name.into());
        self
    }

    /// Sets the source.
    pub fn from(mut self, source: Source) -> Self {
        self.source = source;
        self
    }
}

/// Returns `true` if Settings allow other programs to run commands: the command
/// line and, on macOS, AppleScript and Shortcuts.
pub fn control_allowed(cx: &App) -> bool {
    cx.try_global::<Settings>()
        .is_some_and(|settings| settings.command_line_control)
}

/// The command run last, and the one run before it.
#[derive(Default)]
struct Ran {
    last: Option<&'static str>,
    before: Option<&'static str>,
}
impl Global for Ran {}

/// Set as each command that changes something is done, for what shows
/// what commands change to look again (`observe_done`).
struct Done;
impl Global for Done {}

/// Calls `f` after each command that can change something, wherever the
/// command was run from.
///
/// Queries do not count, because they only read. A command with an unknown id,
/// wrong arguments or the wrong kind of target does not count either. Drop the
/// subscription to stop.
pub fn observe_done(cx: &mut App, f: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<Done>(f)
}

/// Returns the id of the command that ran before the current one.
///
/// A command can use it to find out whether it runs twice in a row, and then
/// continue from where it stopped. For example, Go Back One Window goes back
/// one more window each time. Queries do not count.
pub fn previous_command(cx: &App) -> Option<&'static str> {
    cx.try_global::<Ran>().and_then(|ran| ran.before)
}

/// Runs a command now, and returns its result.
///
/// If the command is not a query, listeners get the event `app.command_run`
/// before it runs. After it, the functions of [`observe_done`] run, and
/// listeners get events for what it changed.
///
/// Do not call this function while a window is being updated, for example in a
/// listener of a view or of an action. gpui holds that window at that time,
/// and the command can need it. Use [`dispatch`] there.
pub fn run(invocation: Invocation, cx: &mut App) -> Result<Value, Error> {
    let done = run_now(invocation, cx);
    // With no one to send it to, an answer later goes.
    later(cx);
    done
}

/// The answer to a command: now, or after the work that it started is done.
pub enum Answer {
    Now(Result<Value, Error>),
    Later(Task<Result<Value, Error>>),
}

/// A command's answer once what it started is done, set as it runs.
#[derive(Default)]
struct Later(Option<Task<Result<Value, Error>>>);

impl Global for Later {}

/// Sets the answer that the current command gives later.
///
/// Call it from a command while it runs. Over the socket, the client gets the
/// result of `answer` in place of the value that the command returns. Keys,
/// menus and the palette ignore `answer`.
pub fn answer_later(answer: Task<Result<Value, Error>>, cx: &mut App) {
    cx.default_global::<Later>().0 = Some(answer);
}

/// Runs a command in the same way as [`run`], and returns its answer.
///
/// The answer is [`Answer::Later`] if the command succeeded and called
/// [`answer_later`].
pub fn run_answered(invocation: Invocation, cx: &mut App) -> Answer {
    let checks = Hooked::checks(&invocation);
    let done = run_now(invocation, cx);
    match (done, later(cx)) {
        (Ok(_), Some(later)) => Answer::Later(Hooked::answered_later(checks, later, cx)),
        (done, _) => Answer::Now(done),
    }
}

/// The answer later the command run last set, if it did.
fn later(cx: &mut App) -> Option<Task<Result<Value, Error>>> {
    cx.has_global::<Later>()
        .then(|| cx.global_mut::<Later>().0.take())
        .flatten()
}

fn run_now(invocation: Invocation, cx: &mut App) -> Result<Value, Error> {
    if !Hooked::running(&invocation, cx) {
        return Ok(Value::Null);
    }
    let spec = find(&invocation.command).ok_or_else(|| Error::NoSuchCommand {
        command: invocation.command.clone(),
    })?;
    args::check(spec.id, spec.args, &invocation.args)?;
    spec.check_target(&invocation.target)?;
    if spec.query {
        return run_spec(spec, invocation, cx);
    }
    let ran = cx.default_global::<Ran>();
    ran.before = ran.last.replace(spec.id);
    events::command_run(&invocation, spec.id, cx);
    let done = run_spec(spec, invocation, cx);
    cx.set_global(Done);
    done
}

/// Run `spec`, checked, as `invocation` asks: in a new window, if it
/// opens one and there's none to act on.
fn run_spec(spec: &Spec, invocation: Invocation, cx: &mut App) -> Result<Value, Error> {
    let Invocation {
        args,
        target,
        source,
        ..
    } = invocation;
    let opened = if spec.opens_window && target.window.is_none() && front_window(cx).is_none() {
        Some(commands::window::opened(cx)?)
    } else {
        None
    };
    let args = registry::Args {
        command: spec.id,
        value: &args,
        source,
    };
    let done = match spec.run {
        registry::Run::App(run) => {
            run(cx);
            Ok(Value::Null)
        }
        registry::Run::AppWith(run) => run(args, cx),
        registry::Run::Window(run) => {
            in_window(opened, &target, cx, |player_window, window, cx| {
                run(player_window, window, cx);
                Ok(Value::Null)
            })
        }
        registry::Run::WindowWith(run) => {
            in_window(opened, &target, cx, |player_window, window, cx| {
                run(args, player_window, window, cx)
            })
        }
        registry::Run::Block(run) => target::on_block(&target, cx, |block, window, cx| {
            run(block, window, cx);
            Ok(Value::Null)
        }),
        registry::Run::BlockWith(run) => target::on_block(&target, cx, |block, window, cx| {
            run(args, block, window, cx)
        }),
        registry::Run::Blocks(run) => {
            run(&target::blocks(&target, spec.scope, cx)?, cx);
            Ok(Value::Null)
        }
        registry::Run::BlocksWith(run) => run(args, &target::blocks(&target, spec.scope, cx)?, cx),
        registry::Run::EachBlock(run) => {
            target::blocks(&target, spec.scope, cx)?.each_in_window(cx, run);
            Ok(Value::Null)
        }
        registry::Run::Custom(run) => run(args, &target, cx),
    };
    Hooked::ran(spec, &done, cx);
    done
}

/// Run `f` in `opened`, the window opened for it, else in the one
/// `target` names, or the one in front: one just opened isn't among them
/// till what opened it is done.
fn in_window<R>(
    opened: Option<PlayerWindowHandle>,
    target: &Target,
    cx: &mut App,
    f: impl FnOnce(&mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>) -> Result<R, Error>,
) -> Result<R, Error> {
    match opened {
        Some(window) => window.update(cx, f).map_err(|_| target::closed())?,
        None => target::in_window(target, cx, f),
    }
}

/// The hooks running a command calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What running a command tells a test, and asks of it.
trait Hooks {
    /// `invocation` is to run: whether it does. It does.
    fn running(_invocation: &Invocation, _cx: &mut App) -> bool {
        true
    }

    /// The command whose answer, if it comes later, is checked once it
    /// comes, of those `invocation` runs: none.
    fn checks(_invocation: &Invocation) -> Option<&'static Spec> {
        None
    }

    /// `later`, the answer the command `checks` names gives later: as it
    /// comes.
    fn answered_later(
        _checks: Option<&'static Spec>,
        later: Task<Result<Value, Error>>,
        _cx: &App,
    ) -> Task<Result<Value, Error>> {
        later
    }

    /// `spec` ran, and handed back `done`.
    fn ran(_spec: &Spec, _done: &Result<Value, Error>, _cx: &App) {}
}

/// Runs a command after the current event is handled.
///
/// Keys, menus and controls use this function. If the command fails, it writes
/// the error to the log.
pub fn dispatch(invocation: Invocation, cx: &mut App) {
    cx.defer(move |cx| {
        let command = invocation.command.clone();
        match run(invocation, cx) {
            Ok(_) => {}
            // A key pressed with no file open, say.
            Err(err) if err.is_not_found() => log::debug!("{command}: {err}"),
            Err(err) => log::warn!("{command}: {err}"),
        }
    });
}

/// Runs `f` on a window after the current event is handled.
///
/// The window is the one that `target` names, or the one in front. Use this
/// for work on a window that is not a command, such as asking for the PIN of
/// an audio output. If there is no such window, it writes a warning to the
/// log.
pub fn in_window_later(
    target: Target,
    cx: &mut App,
    f: impl FnOnce(&mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>) + 'static,
) {
    cx.defer(move |cx| {
        let done = target::in_window(&target, cx, |player_window, window, cx| {
            f(player_window, window, cx);
            Ok(())
        });
        if let Err(err) = done {
            log::warn!("can't reach the window: {err}");
        }
    });
}

/// Returns the current state of what a command changes, such as whether a
/// block loops.
///
/// Returns null if the command has no state to read.
pub fn state(command: &str, target: &Target, cx: &mut App) -> Result<Value, Error> {
    let spec = find(command).ok_or_else(|| Error::NoSuchCommand {
        command: command.to_owned(),
    })?;
    spec.check_target(target)?;
    match spec.state {
        Some(state) => state(target, cx),
        None => Ok(Value::Null),
    }
}

/// Returns `true` if `command` can run on `target` now.
///
/// This system must support the command, and there must be a window or a block
/// for it to act on.
pub fn can_run(command: &str, target: &Target, cx: &mut App) -> bool {
    let Some(spec) = find(command) else {
        return false;
    };
    let there = match spec.scope {
        registry::Scope::App => true,
        registry::Scope::AnyWindow => {
            target.window.is_none() && cx.active_window().is_some()
                || target::window(target, cx).is_ok()
        }
        registry::Scope::Window | registry::Scope::Blocks => {
            spec.opens_window && target.window.is_none() || target::window(target, cx).is_ok()
        }
        registry::Scope::EveryBlock => !player_window::all::blocks(cx).is_empty(),
        registry::Scope::Block => target::block(target, cx).is_ok(),
    };
    there && spec.check_target(target).is_ok()
}

#[cfg(test)]
#[path = "tests/mod_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
