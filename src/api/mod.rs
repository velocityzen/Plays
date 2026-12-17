//! The API: every command Plays has, by id, run one way. Keys, menus and
//! the controls that send actions run them through here, sending one
//! action, `Run`, which carries the command; the command palette and the
//! command line run them here too.
//!
//! A command (`registry`, with the commands themselves in `commands`) has
//! an id such as `block.playback.play_pause`, a title, a description, keywords,
//! its keys, the arguments it takes (`args`) and what it acts on: the app,
//! a window, every block in a window, or a block, by default the window in
//! front and the block in it that keys go to, or as an invocation names
//! them (`target`). It hands back a JSON value, or an `Error`; over the
//! socket, one may answer later, once what it started is done
//! (`answer_later`).
//!
//! What a command, or anything else, changes is told to whoever listens
//! (`events`), with each command run.
//!
//! One Plays runs, and the command line reaches it over a socket
//! (`socket`), only this user's, which runs commands as keys do and tells
//! events to those who ask for them.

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
pub use target::{Target, front_window, read_block};

use crate::player_window::{self, PlayerWindow, PlayerWindowHandle};

/// What keys, menu items and the controls that send actions send: run
/// this. One action for every command, so a command needs nothing more
/// to take keys or be in a menu.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = plays, no_json)]
pub struct Run(pub Invocation);

impl Run {
    /// `command`, with no arguments, on what's in front.
    pub fn command(command: &str) -> Self {
        Self(Invocation::new(command).from(Source::Action))
    }

    /// `command`, given `args`, on what's in front.
    pub fn with(command: &str, args: Value) -> Self {
        Self(
            Invocation::new(command)
                .with_args(args)
                .from(Source::Action),
        )
    }
}

/// Run every `Run` sent, and enable a menu item only when its command can
/// run; tell what settings change to whoever listens.
pub fn register(cx: &mut App) {
    events::register(cx);
    cx.on_action(|run: &Run, cx| dispatch(run.0.clone(), cx));
    cx.validate_menu_actions_with(|action, cx| {
        let run = action.as_any().downcast_ref::<Run>()?;
        Some(can_run(&run.0.command, &run.0.target, cx))
    });
}

/// A command to run, with its arguments, what it's aimed at, and where it
/// came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invocation {
    pub command: String,
    /// An object of them, or null for none.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub args: Value,
    #[serde(default, skip_serializing_if = "Target::is_empty")]
    pub target: Target,
    pub source: Source,
}

/// Where an invocation came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A key, a menu item, or a control that sends `Run`.
    Action,
    /// A control that runs it itself.
    Ui,
    Palette,
    Cli,
}

impl Invocation {
    /// `command`, with no arguments, aimed at the window in front, as if
    /// from a control.
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            args: Value::Null,
            target: Target::default(),
            source: Source::Ui,
        }
    }

    pub fn with_args(mut self, args: Value) -> Self {
        self.args = args;
        self
    }

    /// Aimed at the window `name` names.
    pub fn in_window(mut self, name: impl Into<String>) -> Self {
        self.target.window = Some(name.into());
        self
    }

    /// Aimed at the block `name` names.
    pub fn on_block(mut self, name: impl Into<String>) -> Self {
        self.target.block = Some(name.into());
        self
    }

    pub fn from(mut self, source: Source) -> Self {
        self.source = source;
        self
    }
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

/// Call `f` once each command that changes something is done, however it
/// ran: from a key, a menu, a control, a script or the command line.
/// Queries, which only read, and commands that can't run, don't.
pub fn observe_done(cx: &mut App, f: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<Done>(f)
}

/// The command run before the one running now, for one that goes on
/// from where it left off when run again with nothing run between, as Go
/// Back One Window walks back. Queries, which only read, don't count.
pub fn ran_before(cx: &App) -> Option<&'static str> {
    cx.try_global::<Ran>().and_then(|ran| ran.before)
}

/// Run `invocation` now, handing back what the command does. One that
/// changes something is told to whoever listens as it runs, and what it
/// changed once that has settled; and, once done, to what observes
/// commands done (`observe_done`).
///
/// Not while a window is being updated: not from an action's or a view's
/// listener, where gpui holds the window the event came to, which the
/// command may need. `dispatch` runs it once the event is handled.
pub fn run(invocation: Invocation, cx: &mut App) -> Result<Value, Error> {
    let done = run_now(invocation, cx);
    // With no one to send it to, an answer later goes.
    later(cx);
    done
}

/// What a command comes back with: now, or once what it started is done.
pub enum Answer {
    Now(Result<Value, Error>),
    Later(Task<Result<Value, Error>>),
}

/// A command's answer once what it started is done, set as it runs.
#[derive(Default)]
struct Later(Option<Task<Result<Value, Error>>>);

impl Global for Later {}

/// From a command as it runs: what `answer` comes to is its answer over
/// the socket, in place of what it hands back, which keys, the palette
/// and menus go on with.
pub fn answer_later(answer: Task<Result<Value, Error>>, cx: &mut App) {
    cx.default_global::<Later>().0 = Some(answer);
}

/// Run `invocation` as `run` does, its answer later if the command says
/// so (`answer_later`) and runs.
pub fn run_answered(invocation: Invocation, cx: &mut App) -> Answer {
    #[cfg(test)]
    let spec = find(&invocation.command);
    let done = run_now(invocation, cx);
    match (done, later(cx)) {
        (Ok(_), Some(later)) => {
            #[cfg(test)]
            let later = match spec {
                Some(spec) => checked_later(spec, later, cx),
                None => later,
            };
            Answer::Later(later)
        }
        (done, _) => Answer::Now(done),
    }
}

/// `later`, the answer `spec` gives later, checked as its reference
/// sketches it once it comes.
#[cfg(test)]
fn checked_later(
    spec: &'static Spec,
    later: Task<Result<Value, Error>>,
    cx: &App,
) -> Task<Result<Value, Error>> {
    cx.spawn(async move |_| {
        let answer = later.await;
        if let Ok(value) = &answer {
            sketch::check(spec, value);
        }
        answer
    })
}

/// The answer later the command run last set, if it did.
fn later(cx: &mut App) -> Option<Task<Result<Value, Error>>> {
    cx.has_global::<Later>()
        .then(|| cx.global_mut::<Later>().0.take())
        .flatten()
}

fn run_now(invocation: Invocation, cx: &mut App) -> Result<Value, Error> {
    #[cfg(test)]
    if cx.has_global::<Recorder>() {
        let recorder = cx.global_mut::<Recorder>();
        recorder.seen.push(invocation.clone());
        if !recorder.runs {
            return Ok(Value::Null);
        }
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
    events::command_done(cx);
    cx.set_global(Done);
    done
}

/// Check what `spec` handed back as it ran, as its reference sketches it,
/// unless its answer comes later (`answer_later`), which is checked once
/// it comes. Each test that runs a command checks it so.
#[cfg(test)]
fn checked(spec: &Spec, done: &Result<Value, Error>, cx: &App) {
    let later = cx
        .try_global::<Later>()
        .is_some_and(|later| later.0.is_some());
    if let (Ok(value), false) = (done, later) {
        sketch::check(spec, value);
    }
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
    #[cfg(test)]
    checked(spec, &done, cx);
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

/// Every invocation run while it's set, as tests see what controls send.
#[cfg(test)]
struct Recorder {
    seen: Vec<Invocation>,
    /// Whether they run, or are only noted.
    runs: bool,
}

#[cfg(test)]
impl gpui::Global for Recorder {}

/// Note every invocation run from now on, for `recorded`, and run it.
#[cfg(test)]
pub fn record(cx: &mut App) {
    cx.set_global(Recorder {
        seen: Vec::new(),
        runs: true,
    });
}

/// Note every invocation from now on, for `recorded`, but run none: what
/// controls send, without what it does.
#[cfg(test)]
pub fn intercept(cx: &mut App) {
    cx.set_global(Recorder {
        seen: Vec::new(),
        runs: false,
    });
}

/// The invocations since `record` or `intercept`, or since last asked.
#[cfg(test)]
pub fn recorded(cx: &mut App) -> Vec<Invocation> {
    std::mem::take(&mut cx.global_mut::<Recorder>().seen)
}

/// Check `args` against what `spec` takes.
#[cfg(test)]
pub fn check_args(spec: &registry::Spec, args: &Value) -> Result<(), Error> {
    args::check(spec.id, spec.args, args)
}

/// Run `invocation` once the current event is handled, as keys, menus and
/// controls do, noting why if it doesn't run.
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

/// Run `f` on the window `target` names, or the one in front, once the
/// current event is handled, as `dispatch` runs a command: for what the app
/// does there that is no command, asking for an output's PIN, say.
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

/// What `command` changes, aimed at `target`, as it is now: whether Loop
/// is on, say. Null for a command that changes nothing it can read.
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

/// Whether `command` can run now, aimed at `target`: this system has what
/// it does, and there's what it acts on.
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
        registry::Scope::EveryBlock => !player_window::all::views(cx).is_empty(),
        registry::Scope::Block => target::block(target, cx).is_ok(),
    };
    there && spec.check_target(target).is_ok()
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
