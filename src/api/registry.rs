//! What each command is: its id, title, description and keywords, what it
//! acts on, the arguments it takes, its keys, and what it does. The
//! commands themselves are in `commands`, a file for each namespace.

use std::collections::HashMap;
use std::iter;
use std::sync::LazyLock;

use gpui::{App, Context, Window};
use serde_json::{Value, json};

use super::args::{self, Arg};
use super::commands;
use super::target::Target;
use super::{Error, Source};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::all::Blocks;

/// What a command hands back, or why it didn't run.
pub type Outcome = Result<Value, Error>;

/// What a command acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The app: it takes no window or block.
    App,
    /// A window, Settings and About too: the one in front, or the player
    /// window named.
    AnyWindow,
    /// A player window: the one in front, or the one named.
    Window,
    /// Every block in a player window.
    Blocks,
    /// Every block in every player window: it takes no window or block.
    EveryBlock,
    /// A block: the one keys go to in the window in front, or the one named.
    Block,
}

impl Scope {
    /// Where a command acting on it works by default: the app's anywhere;
    /// a window's or block's where there are files, but not while typing.
    const fn reach(self) -> Reach {
        match self {
            Self::App | Self::AnyWindow => Reach::Anywhere,
            Self::Window | Self::Blocks | Self::EveryBlock | Self::Block => Reach::NotTyping,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::AnyWindow | Self::Window => "window",
            Self::Blocks => "blocks",
            Self::EveryBlock => "every_block",
            Self::Block => "block",
        }
    }

    /// Whether it acts on a window, or something in one, that can be
    /// named: not the app, nor every block in every window.
    pub fn takes_target(self) -> bool {
        !matches!(self, Self::App | Self::EveryBlock)
    }
}

/// Where a command's keys work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// In any window, Settings and About too.
    Anywhere,
    /// In a player window with files open, typing in a field there too.
    Files,
    /// In a player window with files open, but not while typing in a
    /// field there, where single keys such as space type.
    NotTyping,
}

/// A command's arguments, as given, the command they were given to, and
/// where it was run from.
#[derive(Clone, Copy)]
pub struct Args<'a> {
    pub command: &'static str,
    pub value: &'a Value,
    pub source: Source,
}

impl Args<'_> {
    /// Them as the command's own type; they've been checked already.
    pub fn read<T: serde::de::DeserializeOwned>(self) -> Result<T, Error> {
        args::read(self.command, self.value)
    }
}

type WindowFn = fn(&mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>);
type WindowWithFn = fn(Args, &mut PlayerWindow, &mut Window, &mut Context<PlayerWindow>) -> Outcome;
type BlockFn = fn(&mut Block, &mut Window, &mut Context<Block>);
type BlockWithFn = fn(Args, &mut Block, &mut Window, &mut Context<Block>) -> Outcome;
type BlocksFn = fn(&Blocks, &mut App);
type BlocksWithFn = fn(Args, &Blocks, &mut App) -> Outcome;
type CustomFn = fn(Args, &Target, &mut App) -> Outcome;
/// Reads the state of what a command changes, for its target.
pub type StateFn = fn(&Target, &mut App) -> Outcome;

/// What a command does, given what it acts on. Those with arguments, or
/// something to hand back, are `…With`.
#[derive(Clone, Copy)]
pub enum Run {
    App(fn(&mut App)),
    AppWith(fn(Args, &mut App) -> Outcome),
    Window(WindowFn),
    WindowWith(WindowWithFn),
    Block(BlockFn),
    BlockWith(BlockWithFn),
    /// To every block in a window, or in every window, as
    /// its scope says.
    Blocks(BlocksFn),
    BlocksWith(BlocksWithFn),
    /// A block's, to each block in a window, or in every window, as its
    /// scope says: the twin of one that does nothing else (`in_window`).
    EachBlock(BlockFn),
    /// Finds what it acts on itself.
    Custom(CustomFn),
}

/// A command.
#[derive(Clone, Copy)]
pub struct Spec {
    /// `namespace.name`, such as `block.playback.play_pause`.
    pub id: &'static str,
    pub title: &'static str,
    /// A sentence saying what it does.
    pub description: &'static str,
    /// Other words it may be looked for by.
    pub keywords: &'static [&'static str],
    pub scope: Scope,
    pub args: &'static [Arg],
    /// The keys it starts out with: `secondary` is ⌘ on macOS and Ctrl
    /// elsewhere. Settings can change them.
    pub keys: &'static [&'static str],
    pub reach: Reach,
    /// Whether it must be told what to act on, as it does nothing to what's
    /// in front; such a command takes no keys of its own.
    pub needs_target: bool,
    /// Whether, with no window named and none in front, it opens one and
    /// acts on that: a window's command the menu bar offers with none, as
    /// Open… is.
    pub opens_window: bool,
    pub run: Run,
    /// What it changes, as it is now: whether Loop is on, say.
    pub state: Option<StateFn>,
    /// What it hands back, as JSON, if anything: what the command reference
    /// says of it.
    pub returns: Option<&'static str>,
    /// The events it tells, by type, as `events` registers them; a test
    /// runs it to hear them.
    pub tells: &'static [&'static str],
    /// Whether it only reads, as `window.ls` does: such a command takes no
    /// keys, and doesn't count as one run between two others, as Go Back
    /// One Window's walk sees them.
    pub query: bool,
    /// Whether this system has what it does: where it hasn't, it isn't
    /// registered.
    pub available: fn() -> bool,
    /// Whether it's for working on Plays itself, in debug builds only, and
    /// so left out of the command reference.
    pub developer: bool,
    /// For a block's command, what its twins for every block in a window,
    /// and in every window, are but for what they share with it.
    pub in_window: Option<InWindow>,
}

/// Where a twin's description names the window it acts in: "the window"
/// for a window's, "every window" for the app's.
pub const WINDOW: &str = "{window}";

/// What a block's command's twins for every block in a window, and in
/// every window, have of their own. The rest is the block's: its name in
/// their ids, its title in theirs, its keywords with "every" and "all",
/// its arguments and the events it tells.
#[derive(Clone, Copy)]
pub struct InWindow {
    /// What they do, with `WINDOW` where it names where.
    pub description: &'static str,
    pub run: Run,
    /// The keys the window's starts out with.
    pub keys: &'static [&'static str],
    /// The keys the app's starts out with.
    pub every_window_keys: &'static [&'static str],
}

impl Spec {
    const fn new(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        run: Run,
    ) -> Self {
        Self {
            id,
            title,
            description,
            keywords: &[],
            scope,
            args: &[],
            keys: &[],
            reach: scope.reach(),
            needs_target: false,
            opens_window: false,
            run,
            state: None,
            returns: None,
            tells: &[],
            query: false,
            available: || true,
            developer: false,
            in_window: None,
        }
    }

    pub const fn app(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: fn(&mut App),
    ) -> Self {
        Self::new(id, title, description, Scope::App, Run::App(run))
    }

    pub const fn app_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: fn(Args, &mut App) -> Outcome,
    ) -> Self {
        Self::new(id, title, description, Scope::App, Run::AppWith(run)).args(args)
    }

    pub const fn window(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: WindowFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Window, Run::Window(run))
    }

    pub const fn window_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: WindowWithFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Window, Run::WindowWith(run)).args(args)
    }

    pub const fn block(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: BlockFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Block, Run::Block(run))
    }

    pub const fn block_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: BlockWithFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Block, Run::BlockWith(run)).args(args)
    }

    /// One that finds what it acts on, a `scope`, itself.
    pub const fn custom(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        run: CustomFn,
    ) -> Self {
        Self::new(id, title, description, scope, Run::Custom(run))
    }

    /// One that finds what it acts on, a `scope`, itself, given `args`.
    pub const fn custom_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        args: &'static [Arg],
        run: CustomFn,
    ) -> Self {
        Self::new(id, title, description, scope, Run::Custom(run)).args(args)
    }

    /// One that only reads what `scope` is, and hands back what `returns`
    /// says: listing the windows, say.
    pub const fn query(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        returns: &'static str,
        run: CustomFn,
    ) -> Self {
        let mut spec = Self::custom(id, title, description, scope, run);
        spec.returns = Some(returns);
        spec.query = true;
        spec
    }

    /// A query given `args`: reading one setting, say.
    pub const fn query_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        args: &'static [Arg],
        returns: &'static str,
        run: CustomFn,
    ) -> Self {
        Self::query(id, title, description, scope, returns, run).args(args)
    }

    pub const fn returns(mut self, returns: &'static str) -> Self {
        self.returns = Some(returns);
        self
    }

    /// It tells the events `tells`, by type.
    pub const fn tells(mut self, tells: &'static [&'static str]) -> Self {
        self.tells = tells;
        self
    }

    pub const fn keywords(mut self, keywords: &'static [&'static str]) -> Self {
        self.keywords = keywords;
        self
    }

    const fn args(mut self, args: &'static [Arg]) -> Self {
        self.args = args;
        self
    }

    pub const fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }

    /// A block's command that does nothing to its block it couldn't do
    /// to each: its twins, for every block in a window and in every
    /// window, do it to each, and say so as `description` does, with
    /// `WINDOW` where it names where.
    pub const fn in_window(self, description: &'static str) -> Self {
        let Run::Block(run) = self.run else {
            panic!("only a block's command with no arguments does the same to each block");
        };
        self.twinned(description, Run::EachBlock(run))
    }

    /// A block's command with twins, for every block in a window and in
    /// every window, that do to them what `run` does: all at once, as
    /// Mute/Unmute mutes them all if any plays. They say so as
    /// `description` does, with `WINDOW` where it names where.
    pub const fn in_window_by(self, description: &'static str, run: BlocksFn) -> Self {
        self.twinned(description, Run::Blocks(run))
    }

    /// As `in_window_by`, given the block's arguments.
    pub const fn in_window_with(self, description: &'static str, run: BlocksWithFn) -> Self {
        self.twinned(description, Run::BlocksWith(run))
    }

    const fn twinned(mut self, description: &'static str, run: Run) -> Self {
        self.in_window = Some(InWindow {
            description,
            run,
            keys: &[],
            every_window_keys: &[],
        });
        self
    }

    /// The keys its twin for every block in a window starts out with.
    pub const fn window_keys(mut self, keys: &'static [&'static str]) -> Self {
        match &mut self.in_window {
            Some(twins) => twins.keys = keys,
            None => panic!("only a command with twins in a window has their keys"),
        }
        self
    }

    /// The keys its twin for every block in every window starts out with.
    pub const fn every_window_keys(mut self, keys: &'static [&'static str]) -> Self {
        match &mut self.in_window {
            Some(twins) => twins.every_window_keys = keys,
            None => panic!("only a command with twins in a window has their keys"),
        }
        self
    }

    /// Its twins, if it has them (`in_window`): for every block in a
    /// window, `window.` and its name, its title "in Window", "the window"
    /// where their description names where; and for every block in every
    /// window, `app.`, "in Every Window", "every window". Made once, with
    /// the rest, their words are kept as long as the app runs.
    fn twins(&self) -> impl Iterator<Item = Self> + use<> {
        let spec = *self;
        (spec.in_window.into_iter()).flat_map(move |twins| {
            let name = spec.id.split_once('.').map_or(spec.id, |(_, name)| name);
            let every = ["every", "all"].into_iter();
            let every = every.filter(|word| !spec.keywords.contains(word));
            let keywords = every.chain(spec.keywords.iter().copied());
            let keywords: &'static [&str] = keywords.collect::<Vec<_>>().leak();
            [
                ("window", "the window", "Window", Scope::Blocks, twins.keys),
                (
                    "app",
                    "every window",
                    "Every Window",
                    Scope::EveryBlock,
                    twins.every_window_keys,
                ),
            ]
            .map(|(namespace, place, title, scope, keys)| Self {
                id: format!("{namespace}.{name}").leak(),
                title: format!("{} in {title}", spec.title).leak(),
                description: twins.description.replace(WINDOW, place).leak(),
                keywords,
                scope,
                keys,
                reach: Scope::reach(scope),
                needs_target: false,
                opens_window: false,
                run: twins.run,
                state: None,
                returns: None,
                query: false,
                in_window: None,
                ..spec
            })
        })
    }

    pub const fn reach(mut self, reach: Reach) -> Self {
        self.reach = reach;
        self
    }

    pub const fn needs_target(mut self) -> Self {
        self.needs_target = true;
        self
    }

    pub const fn opens_window(mut self) -> Self {
        self.opens_window = true;
        self
    }

    pub const fn state(mut self, state: StateFn) -> Self {
        self.state = Some(state);
        self
    }

    pub const fn only_if(mut self, available: fn() -> bool) -> Self {
        self.available = available;
        self
    }

    /// For working on Plays itself, in debug builds only.
    #[cfg(debug_assertions)]
    pub const fn developer(mut self) -> Self {
        self.developer = true;
        self
    }

    /// The namespace its id is in: the longest of `NAMESPACES` it starts
    /// with, as `app.settings` for `app.settings.set`; else its first part.
    pub fn namespace(&self) -> &'static str {
        commands::NAMESPACES
            .iter()
            .map(|&(namespace, _)| namespace)
            .filter(|namespace| {
                self.id
                    .strip_prefix(namespace)
                    .is_some_and(|name| name.starts_with('.'))
            })
            .max_by_key(|namespace| namespace.len())
            .unwrap_or_else(|| {
                self.id
                    .split_once('.')
                    .map_or(self.id, |(namespace, _)| namespace)
            })
    }

    /// Whether it can be given keys: it changes something, and needs no
    /// arguments or target.
    pub fn takes_keys(&self) -> bool {
        !self.query && self.args.is_empty() && !self.needs_target
    }

    /// Whether `target` names what it can act on: nothing, for the app's
    /// and every block's; no block, for a window's.
    pub fn check_target(&self, target: &Target) -> Result<(), Error> {
        let message = match self.scope {
            Scope::App if !target.is_empty() => "acts on the app, not on a window or block",
            Scope::EveryBlock if !target.is_empty() => {
                "acts on every block in every window: name no window or block"
            }
            Scope::AnyWindow | Scope::Window | Scope::Blocks if target.block.is_some() => {
                "acts on a window: name it with window, not block"
            }
            _ => return Ok(()),
        };
        Err(Error::bad_args(self.id, message))
    }

    /// All it is, as `plays api describe` says.
    pub fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "description": self.description,
            "keywords": self.keywords,
            "namespace": self.namespace(),
            "scope": self.scope.name(),
            "keys": self.keys,
            "args": self.args.iter().map(Arg::describe).collect::<Vec<_>>(),
            "state": self.state.is_some(),
            "returns": self.returns,
            "tells": self.tells,
            "query": self.query,
        })
    }
}

/// Every command there is, each with its twin, as `commands::ALL` has
/// them: those this system can't run too.
static DEFINED: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    commands::ALL
        .iter()
        .flat_map(|commands| commands.iter())
        .flat_map(|spec| iter::once(*spec).chain(spec.twins()))
        .collect()
});

/// Every command, by namespace, as the namespaces first come: each for
/// every block in a window with its twin for every window, in its own
/// namespace.
static ALL: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    let mut specs: Vec<Spec> = DEFINED
        .iter()
        // One this system can't run isn't there at all: not in menus,
        // keys, Lua or the command line.
        .filter(|spec| (spec.available)())
        .copied()
        .collect();
    let mut namespaces: Vec<&str> = Vec::new();
    for spec in &specs {
        if !namespaces.contains(&spec.namespace()) {
            namespaces.push(spec.namespace());
        }
    }
    specs.sort_by_key(|spec| {
        namespaces
            .iter()
            .position(|&namespace| namespace == spec.namespace())
    });
    specs
});

/// Every command, by namespace.
pub fn all() -> impl Iterator<Item = &'static Spec> {
    ALL.iter()
}

/// Every command, by id, alphabetically: as lists of them show them.
pub fn by_id() -> Vec<&'static Spec> {
    let mut specs: Vec<&Spec> = all().collect();
    specs.sort_unstable_by_key(|spec| spec.id);
    specs
}

/// Every command, by id: the first of any two with the same.
static BY_ID: LazyLock<HashMap<&'static str, &'static Spec>> = LazyLock::new(|| {
    let mut by_id = HashMap::with_capacity(ALL.len());
    for spec in all() {
        by_id.entry(spec.id).or_insert(spec);
    }
    by_id
});

/// The command `id`.
pub fn find(id: &str) -> Option<&'static Spec> {
    BY_ID.get(id).copied()
}

/// The command `id`, whether or not this system can run it: what menus
/// and the palette name is one, though `find` leaves it out here, as
/// Picture in Picture before macOS 26.
pub fn defined(id: &str) -> Option<&'static Spec> {
    DEFINED.iter().find(|spec| spec.id == id)
}

/// `mac` on macOS, else `other`: keys that differ.
pub const fn on_mac(
    mac: &'static [&'static str],
    other: &'static [&'static str],
) -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

#[cfg(test)]
#[path = "tests/registry.rs"]
mod tests;
