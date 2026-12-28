//! The definitions of commands, and the lookup of a command by its id.
//!
//! A [`Spec`] defines a command. The commands themselves are in [`commands`],
//! in one file for each namespace.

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

/// The result of a command: the JSON value that it returns, or the reason that
/// it failed.
pub type Outcome = Result<Value, Error>;

/// The things that a command acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The app. The command accepts no window or block as a target.
    App,
    /// Any window, including Settings and About: the window in front, or the
    /// player window that the target names.
    AnyWindow,
    /// A player window: the one in front, or the one that the target names.
    Window,
    /// Every block in a player window.
    Blocks,
    /// Every block in every player window. The command accepts no window or
    /// block as a target.
    EveryBlock,
    /// A block: the active block of the window in front, or the block that the
    /// target names.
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

    /// Returns `true` if a target can name the window or the block that the
    /// command acts on.
    pub fn takes_target(self) -> bool {
        !matches!(self, Self::App | Self::EveryBlock)
    }
}

/// The places where the keys of a command work.
///
/// The keys of a block command also work in the playlist window of the block,
/// and those with ⌘ or Ctrl in its equalizer window, except while the user types in a text field there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// In every window, including Settings and About.
    ///
    /// Keys without ⌘ or Ctrl do not work in Settings, or while the user types
    /// in a text field.
    Anywhere,
    /// In a player window with files open.
    ///
    /// Keys with ⌘ or Ctrl also work while the user types in a text field
    /// there.
    Files,
    /// In a player window with files open, but not while the user types in a
    /// text field there.
    ///
    /// Single keys such as Space need this, because they type text in a field.
    NotTyping,
}

/// The arguments of a command that runs, with the id of the command and its
/// source.
#[derive(Clone, Copy)]
pub struct Args<'a> {
    pub command: &'static str,
    pub value: &'a Value,
    pub source: Source,
}

impl Args<'_> {
    /// Reads the arguments as the type of the command. They were checked
    /// before the command ran.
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
/// A function that reads the state of what a command changes, for a target.
pub type StateFn = fn(&Target, &mut App) -> Outcome;

/// The function of a command, by what it acts on.
///
/// The functions of [`Custom`](Self::Custom) and of the variants whose names
/// end in `With` get the arguments and return a value.
#[derive(Clone, Copy)]
pub enum Run {
    App(fn(&mut App)),
    AppWith(fn(Args, &mut App) -> Outcome),
    Window(WindowFn),
    WindowWith(WindowWithFn),
    Block(BlockFn),
    BlockWith(BlockWithFn),
    /// Acts on many blocks at once: every block in a window, or in every
    /// window, as the scope says.
    Blocks(BlocksFn),
    BlocksWith(BlocksWithFn),
    /// Acts on each block in a window, or in every window, as the scope says.
    ///
    /// [`Spec::in_window`] makes it from the function of a command for one
    /// block.
    EachBlock(BlockFn),
    /// Finds the things to act on itself.
    Custom(CustomFn),
}

/// The definition of a command.
///
/// Create one with [`app`](Self::app), [`window`](Self::window),
/// [`block`](Self::block), [`custom`](Self::custom) or [`query`](Self::query),
/// or with their versions that take arguments. The other methods set the
/// optional fields.
#[derive(Clone, Copy)]
pub struct Spec {
    /// The id, in the form `namespace.name`, such as
    /// `block.playback.play_pause`.
    pub id: &'static str,
    pub title: &'static str,
    /// A sentence that says what the command does.
    pub description: &'static str,
    /// Other words that find the command in a search.
    pub keywords: &'static [&'static str],
    pub scope: Scope,
    pub args: &'static [Arg],
    /// The default keys. The user can change them in Settings.
    ///
    /// In a key, `secondary` is ⌘ on macOS and Ctrl on other systems.
    pub keys: &'static [&'static str],
    pub reach: Reach,
    /// Whether the caller must name a target, because the command does nothing
    /// to the window or the block in front. Such a command has no keys.
    pub needs_target: bool,
    /// Whether a key can run the command without its arguments, which are all
    /// optional.
    pub works_without_args: bool,
    /// Whether the command opens a player window if none is open and the
    /// target names none.
    ///
    /// The command then acts on the new window. The menu bar offers such a
    /// command even with no window open, for example Open….
    pub opens_window: bool,
    pub run: Run,
    /// The function that reads the state of what the command changes, such as
    /// whether a block loops.
    pub state: Option<StateFn>,
    /// A description of the JSON value that the command returns, for the
    /// command reference. `None` if it returns nothing.
    pub returns: Option<&'static str>,
    /// The types of the events that the command causes. A test runs the
    /// command and compares them with the events that it hears.
    pub tells: &'static [&'static str],
    /// Whether the command only reads, such as `window.ls`.
    ///
    /// Such a command, a query, has no keys, and
    /// [`previous_command`](super::previous_command) does not count it.
    pub query: bool,
    /// A function that returns `true` if this system supports the command. If
    /// it returns `false`, the command is not registered.
    pub available: fn() -> bool,
    /// Whether the command is a tool for the development of Plays. It exists
    /// only in debug builds, and the command reference leaves it out.
    pub developer: bool,
    /// The twins of a block command, or `None` if it has none. See
    /// [`InWindow`].
    pub in_window: Option<InWindow>,
}

/// The placeholder for the place in the description of twins.
///
/// It becomes "the window" in the command for a window, and "every window" in
/// the command for the app.
pub const WINDOW: &str = "{window}";

/// The parts of the twins of a block command that are different from the block
/// command.
///
/// The twins are two more commands that act on many blocks. For example,
/// `block.playback.pause` has the twins `window.playback.pause`, for every
/// block in a window, and `app.playback.pause`, for every block in every
/// window.
///
/// The twins take their names, titles, arguments and events from the block
/// command. They also take its keywords, and add "every" and "all".
#[derive(Clone, Copy)]
pub struct InWindow {
    /// A sentence that says what the twins do, with [`WINDOW`] where it names
    /// the place.
    pub description: &'static str,
    pub run: Run,
    /// The default keys of the twin for a window.
    pub keys: &'static [&'static str],
    /// The default keys of the twin for every window.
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
            works_without_args: false,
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

    /// Creates a command that acts on the app.
    pub const fn app(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: fn(&mut App),
    ) -> Self {
        Self::new(id, title, description, Scope::App, Run::App(run))
    }

    /// Creates a command that acts on the app and takes arguments.
    pub const fn app_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: fn(Args, &mut App) -> Outcome,
    ) -> Self {
        Self::new(id, title, description, Scope::App, Run::AppWith(run)).args(args)
    }

    /// Creates a command that acts on a player window.
    pub const fn window(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: WindowFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Window, Run::Window(run))
    }

    /// Creates a command that acts on a player window and takes arguments.
    pub const fn window_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: WindowWithFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Window, Run::WindowWith(run)).args(args)
    }

    /// Creates a command that acts on a block.
    pub const fn block(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        run: BlockFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Block, Run::Block(run))
    }

    /// Creates a command that acts on a block and takes arguments.
    pub const fn block_with(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        args: &'static [Arg],
        run: BlockWithFn,
    ) -> Self {
        Self::new(id, title, description, Scope::Block, Run::BlockWith(run)).args(args)
    }

    /// Creates a command that finds the things to act on itself. `scope` says
    /// what they are.
    pub const fn custom(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        scope: Scope,
        run: CustomFn,
    ) -> Self {
        Self::new(id, title, description, scope, Run::Custom(run))
    }

    /// Creates a command in the same way as [`custom`](Self::custom), but with
    /// arguments.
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

    /// Creates a query, which is a command that only reads, such as a list of
    /// the windows.
    ///
    /// `returns` describes the value that it returns.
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

    /// Creates a query in the same way as [`query`](Self::query), but with
    /// arguments.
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

    /// Sets the description of the value that the command returns.
    pub const fn returns(mut self, returns: &'static str) -> Self {
        self.returns = Some(returns);
        self
    }

    /// Sets the types of the events that the command causes.
    pub const fn tells(mut self, tells: &'static [&'static str]) -> Self {
        self.tells = tells;
        self
    }

    /// Sets the other words that find the command in a search.
    pub const fn keywords(mut self, keywords: &'static [&'static str]) -> Self {
        self.keywords = keywords;
        self
    }

    const fn args(mut self, args: &'static [Arg]) -> Self {
        self.args = args;
        self
    }

    /// Sets the default keys.
    pub const fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }

    /// Adds twins that run the function of the command on each block
    /// separately.
    ///
    /// `description` says what the twins do, with [`WINDOW`] where it names
    /// the place. [`InWindow`] explains twins.
    ///
    /// # Panics
    ///
    /// Panics if the command was not created with [`block`](Self::block).
    pub const fn in_window(self, description: &'static str) -> Self {
        let Run::Block(run) = self.run else {
            panic!("only a block's command with no arguments does the same to each block");
        };
        self.twinned(description, Run::EachBlock(run))
    }

    /// Adds twins that call `run` once with all their blocks.
    ///
    /// Use it if the result for one block depends on the others. For example,
    /// Mute/Unmute mutes every block if any of them plays its sound.
    /// `description` says what the twins do, with [`WINDOW`] where it names
    /// the place.
    pub const fn in_window_by(self, description: &'static str, run: BlocksFn) -> Self {
        self.twinned(description, Run::Blocks(run))
    }

    /// Adds twins in the same way as [`in_window_by`](Self::in_window_by), but
    /// passes the arguments of the command to `run`.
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

    /// Sets the default keys of the twin for a window.
    ///
    /// # Panics
    ///
    /// Panics if the command has no twins.
    pub const fn window_keys(mut self, keys: &'static [&'static str]) -> Self {
        match &mut self.in_window {
            Some(twins) => twins.keys = keys,
            None => panic!("only a command with twins in a window has their keys"),
        }
        self
    }

    /// Sets the default keys of the twin for every window.
    ///
    /// # Panics
    ///
    /// Panics if the command has no twins.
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

    /// Sets where the keys of the command work.
    ///
    /// By default, they work everywhere for a command with the scope
    /// [`Scope::App`] or [`Scope::AnyWindow`]. For other commands, the default
    /// is [`Reach::NotTyping`].
    pub const fn reach(mut self, reach: Reach) -> Self {
        self.reach = reach;
        self
    }

    /// Requires the caller to name a target. The command then has no keys.
    pub const fn needs_target(mut self) -> Self {
        self.needs_target = true;
        self
    }

    /// Lets keys run the command without its arguments.
    ///
    /// Use it only if all arguments are optional, and the command does what
    /// its title says without them. Its twins get the same.
    pub const fn works_without_args(mut self) -> Self {
        self.works_without_args = true;
        self
    }

    /// Lets the command open a player window and act on it if none is open.
    pub const fn opens_window(mut self) -> Self {
        self.opens_window = true;
        self
    }

    /// Sets the function that reads the state of what the command changes.
    pub const fn state(mut self, state: StateFn) -> Self {
        self.state = Some(state);
        self
    }

    /// Registers the command only if `available` returns `true` on this
    /// system.
    pub const fn only_if(mut self, available: fn() -> bool) -> Self {
        self.available = available;
        self
    }

    /// Marks the command as a tool for the development of Plays.
    #[cfg(debug_assertions)]
    pub const fn developer(mut self) -> Self {
        self.developer = true;
        self
    }

    /// Returns the namespace of the command.
    ///
    /// This is the longest of the known namespaces that its id starts with,
    /// such as `app.settings` for `app.settings.set`. If none fits, it is the
    /// first part of the id.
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

    /// Returns `true` if the user can give keys to the command.
    ///
    /// This is not possible for a query, for a command that needs a target, or
    /// for one with arguments, unless it
    /// [works without them](Self::works_without_args).
    pub fn takes_keys(&self) -> bool {
        let without_args = self.args.is_empty() || self.works_without_args;
        !self.query && without_args && !self.needs_target
    }

    /// Checks that the command can act on the kind of thing that `target`
    /// names.
    ///
    /// Returns [`Error::BadArgs`] if the target names a window or a block for
    /// a command that acts on the app or on every window. It does the same if
    /// the target names a block for a command that acts on a window.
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

    /// Returns the definition as JSON, as `plays api describe` prints it.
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

/// Returns every command that this system supports, grouped by namespace.
pub fn all() -> impl Iterator<Item = &'static Spec> {
    ALL.iter()
}

/// Returns every command that this system supports, sorted by id.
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

/// Returns the command with the id `id`, or `None` if this system does not
/// support it.
pub fn find(id: &str) -> Option<&'static Spec> {
    BY_ID.get(id).copied()
}

/// Returns the command with the id `id`, even if this system does not support
/// it.
///
/// Menus use it to recognize an unsupported command, such as Picture in
/// Picture before macOS 26. Such an id is not a mistake.
pub fn defined(id: &str) -> Option<&'static Spec> {
    DEFINED.iter().find(|spec| spec.id == id)
}

/// Returns `mac` on macOS and `other` on other systems. Use it for keys that
/// are different.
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
