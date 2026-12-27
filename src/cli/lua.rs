//! The Lua scripts of `plays do`.
//!
//! A script comes from a file, from `-e` or from stdin. It runs in this
//! process, which is a client of the running Plays, like the rest of the
//! command line. The global table `plays` gives a script the following:
//!
//! - the arguments of the script and the commands of Plays, also for one block
//!   or window (`handles`)
//! - waits for a time or an event (`waiting`)
//! - event handlers (`handlers`) and timers (`timers`)
//! - other programs (`exec`), lists of folders (`folders`) and JSON (`json`)
//!
//! The return value of the script is printed as JSON. If the script has
//! handlers or timers, it then continues to run (`listening`). The inbox
//! (`inbox`) collects everything that a script waits for.
//!
//! # Conversion between JSON and Lua
//!
//! - A JSON null becomes `nil`. To send a null, use `plays.null`.
//! - A JSON object or list becomes a table. A table becomes a list if it came
//!   from Plays as a list or has items from index 1. Any other table becomes
//!   an object.
//! - Integers stay integers, and other numbers are floats, in both directions.

mod check;
mod definitions;
mod exec;
mod folders;
mod handlers;
mod handles;
mod inbox;
mod json;
mod listening;
mod stopping;
mod timers;
mod waiting;

use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use mlua::serde::SerializeOptions;
use mlua::{
    AnyUserData, Function, HookTriggers, IntoLuaMulti, Lua, LuaSerdeExt, MultiValue, Table,
    Value as LuaValue,
};
use serde_json::Value;

pub use self::definitions::definitions;
use self::exec::Programs;
use self::handlers::Handlers;
use self::handles::Kind;
use self::inbox::Inbox;
pub use self::listening::Limits;
use self::listening::Listener;
use self::stopping::OnStop;
use self::timers::Timers;
use super::{Done, Session, Stop, show};
use crate::api::socket::Heard;
use crate::api::socket::client::Failure;
use crate::api::{self, Error, Scope, Target};

/// What a script stopped by `plays.stop` fails with, step after step.
const STOPPED: &str = "stopped";

/// A script to run.
///
/// It holds the code, the name that error messages use, and the folder where
/// `require` looks first.
pub struct Script {
    code: Vec<u8>,
    name: String,
    folder: Option<PathBuf>,
}

/// Returns `true` if the argument `name` of `plays do` is a script and not the
/// id of a command.
///
/// A script is `-` for stdin, or a file name that ends in `.lua` or contains a
/// slash.
pub fn is_script(name: &str) -> bool {
    name == "-" || name.ends_with(".lua") || name.contains('/')
}

impl Script {
    /// Creates a script from the code that was given with `-e`.
    pub fn inline(code: String) -> Self {
        Self {
            code: code.into_bytes(),
            name: "=(command line)".into(),
            folder: None,
        }
    }

    /// Reads the script `name`, from `input` if the name is `-`, or else from
    /// the file.
    pub fn read(name: &str, input: &mut dyn Read) -> Result<Self, Stop> {
        if name == "-" {
            let mut code = Vec::new();
            input
                .read_to_end(&mut code)
                .map_err(|err| Stop::Script(format!("can't read stdin: {err}")))?;
            return Ok(Self {
                code,
                name: "=stdin".into(),
                folder: None,
            });
        }
        let path = Path::new(name);
        let code = std::fs::read(path).map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => Stop::from(Error::not_found("script", name)),
            _ => Stop::Script(format!("can't read {name}: {err}")),
        })?;
        Ok(Self {
            code,
            name: format!("@{name}"),
            folder: path.parent().map(Path::to_owned),
        })
    }
}

/// Prints the mistakes in `script` without running it, for `plays do --check`.
///
/// This does not connect to Plays. Each mistake is one line in the form
/// `FILE:LINE:COLUMN: MESSAGE`. The exit status is 1 if there are mistakes.
pub fn check(out: &mut dyn Write, script: &Script) -> Done {
    let name = script.name.strip_prefix(['@', '=']).unwrap_or(&script.name);
    let problems = check::check(&String::from_utf8_lossy(&script.code));
    for problem in &problems {
        writeln!(out, "{name}:{problem}").map_err(Stop::Output)?;
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Exit(1))
    }
}

/// Runs `script` with the arguments `args`.
///
/// The script acts on the window of `-w` and the block of `-b`. By default,
/// these are the front window and its focused block. After the first run, this
/// prints what the script returned. If the script has handlers or timers, it
/// continues to run as `listening` says.
pub fn run(session: &mut Session, script: Script, args: Value, listening: Limits) -> Done {
    let clock = session.clock.clone();
    let ends = listening.at_most.map(|at_most| clock.after(at_most));
    let here = whereabouts(session)?;
    let lua = Lua::new();
    let failed = |err: mlua::Error| Stop::Script(message(&err));
    set_up(&lua, script.folder.as_deref()).map_err(failed)?;
    let tostring: Function = lua.globals().get("tostring").map_err(failed)?;
    let stopped = Cell::new(None);
    let window = here
        .window
        .clone()
        .filter(|_| session.options.window.is_some());
    let heard = window.clone().map_or(Heard::All, Heard::Window);
    let inbox = RefCell::new(Inbox::new(session.socket.clone(), heard, clock.clone()));
    inbox.borrow_mut().end_at(ends);
    let handlers = Handlers::default();
    let timers = Timers::new(clock.clone());
    let programs = Programs::new(clock);
    let on_stop = OnStop::default();
    let session = RefCell::new(session);
    let here = RefCell::new(here);
    let ran = lua.scope(|scope| {
        let plays = lua.create_table()?;
        plays.set("args", to_lua(&lua, &args)?)?;
        plays.set("window_id", here.borrow().window.clone())?;
        plays.set("block_id", here.borrow().block.clone())?;
        plays.set("null", lua.null())?;
        let by_id = scope.create_function(|lua, (id, args): (String, LuaValue)| {
            call(lua, &session, &inbox, &id, args, None, &here.borrow())
        })?;
        plays.set("call", by_id)?;
        let command = scope.create_function(|lua, (node, args): (Table, LuaValue)| {
            let (id, bound) = runs(&node)?;
            let bound = bound.as_ref().map(|(key, on)| (key.as_str(), on.as_str()));
            call(lua, &session, &inbox, &id, args, bound, &here.borrow())
        })?;
        add_commands(&lua, &plays, &command, api::all(), "", None)?;
        add_stop(&lua, &plays, scope, &stopped)?;
        waiting::add(&plays, scope, &inbox)?;
        add_handles(&lua, &plays, scope, &command, (&session, &inbox, &here))?;
        exec::add(&lua, &plays, scope, &programs, &inbox)?;
        json::add(&lua, &plays)?;
        folders::add(&lua, &plays)?;
        plays.set("on", scope.create_function(|_, args| handlers.on(args))?)?;
        let stops = scope.create_function(|lua, function: Option<Function>| {
            on_stop.set(lua, function, inbox.borrow().sender())
        })?;
        plays.set("on_stop", stops)?;
        let (timers, stopped, session) = (&timers, &stopped, &session);
        let timer = |every| {
            scope
                .create_function(move |lua, args| timer(lua, timers, args, every, stopped, session))
        };
        plays.set("after", timer(false)?)?;
        plays.set("every", timer(true)?)?;
        add_output(&lua, &plays, scope, session, &tostring)?;
        lua.globals().set("plays", plays)?;
        let script_here = here.borrow().clone();
        let ran = lua
            .load(&script.code[..])
            .set_name(&script.name)
            .call::<MultiValue>(())
            .map(|returned| {
                programs.top_level_over();
                let say = |line: &str| writeln!(session.borrow_mut().err, "{line}");
                let listener = Listener {
                    lua: &lua,
                    handlers: &handlers,
                    timers,
                    programs: &programs,
                    inbox: &inbox,
                    here: &here,
                    window: window.as_deref(),
                    stopped,
                    say: &say,
                    listening,
                };
                let printed = print_returned(&mut session.borrow_mut(), &lua, returned);
                printed.and_then(|()| listening::listen(&listener))
            });
        let interrupted = stopping::caught();
        let stopping = Stopping {
            lua: &lua,
            inbox: &inbox,
            here: &here,
            programs: &programs,
        };
        let on_stop_ran = stopping.run(&on_stop, script_here);
        Ok((ran, on_stop_ran, interrupted))
    });
    let (ran, on_stop_ran, interrupted) = ran.map_err(failed)?;
    // Ended by `--for`, wherever it was, as listening ends by it.
    let ran = if inbox.borrow().is_over() {
        Ok(Ok(()))
    } else {
        ran
    };
    let err = &mut *session.borrow_mut().err;
    ended(ran, on_stop_ran, interrupted, stopped.get(), err)
}

/// What a script's `plays.on_stop` function runs with.
struct Stopping<'a> {
    lua: &'a Lua,
    inbox: &'a RefCell<Inbox>,
    here: &'a RefCell<Target>,
    programs: &'a Programs,
}

impl Stopping<'_> {
    /// As the script ends, however it ends but as Plays goes: its
    /// `plays.on_stop` function run, if it gave one, once, its calls on
    /// the script's window and block; what that came to.
    fn run(&self, on_stop: &OnStop, script: Target) -> mlua::Result<()> {
        let Some(function) = on_stop.take() else {
            return Ok(());
        };
        if self.inbox.borrow().plays_gone() {
            return Ok(());
        }
        stopping::clear_interrupt(self.lua);
        self.inbox.borrow_mut().remove_limit();
        self.here.replace(script);
        self.programs.part(|| function.call::<()>(()))
    }
}

/// How a script that `ran` ended: as `plays.stop` said, if it `stopped`;
/// else failed, if its `plays.on_stop` function did; else as Ctrl-C ends
/// one, if it was `interrupted`; else as it ran. Its function's failure
/// is said on `err` where the script's own is what it ends with.
fn ended(
    ran: mlua::Result<Done>,
    on_stop: mlua::Result<()>,
    interrupted: bool,
    stopped: Option<u8>,
    err: &mut dyn Write,
) -> Done {
    if let Some(status) = stopped {
        return Err(Stop::Exit(status));
    }
    if let Err(failure) = on_stop {
        let why = format!("plays.on_stop's function failed: {}", message(&failure));
        if interrupted || matches!(ran, Ok(Ok(()))) {
            return Err(Stop::Script(why));
        }
        writeln!(err, "plays: {why}")?;
    }
    if interrupted {
        return Err(Stop::Exit(stopping::INTERRUPTED_STATUS));
    }
    ran.map_err(|err| Stop::Script(message(&err)))?
}

/// The ids of the window and block `-w` and `-b` name, else of the window
/// in front and the block keys go to in it: none where there's none.
fn whereabouts(session: &mut Session) -> Result<Target, Stop> {
    let named = session.target();
    match session.call_on("block.inspect", Value::Null, named.clone()) {
        Ok(block) => {
            return Ok(Target {
                window: Some(show::text(&block["window"])),
                block: Some(show::text(&block["id"])),
            });
        }
        Err(Failure::Command(err)) if err.is_not_found() && named.block.is_none() => {}
        Err(failure) => return Err(failure.into()),
    }
    let window = Target {
        window: named.window.clone(),
        block: None,
    };
    match session.call_on("window.inspect", Value::Null, window) {
        Ok(window) => Ok(Target {
            window: Some(show::text(&window["id"])),
            block: None,
        }),
        Err(Failure::Command(err)) if err.is_not_found() && named.window.is_none() => {
            Ok(Target::default())
        }
        Err(failure) => Err(failure.into()),
    }
}

/// The standard library as a script has it: without `io.popen` and
/// `os.execute`, and with `require` looking in the script's folder first,
/// and never in the folder it's run in, which may be anyone's.
fn set_up(lua: &Lua, folder: Option<&Path>) -> mlua::Result<()> {
    let globals = lua.globals();
    globals.get::<Table>("io")?.set("popen", LuaValue::Nil)?;
    globals.get::<Table>("os")?.set("execute", LuaValue::Nil)?;
    let package: Table = globals.get("package")?;
    let path: String = package.get("path")?;
    let mut paths: Vec<String> = Vec::new();
    if let Some(folder) = folder {
        // A script named alone is in the folder it's run in.
        let folder = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let folder = folder.display();
        paths.extend([format!("{folder}/?.lua"), format!("{folder}/?/init.lua")]);
    }
    let here = |entry: &&str| entry.starts_with("./") || entry.starts_with(".\\");
    paths.extend(
        path.split(';')
            .filter(|entry| !here(entry))
            .map(str::to_owned),
    );
    package.set("path", paths.join(";"))?;
    Ok(())
}

/// Each of `specs`, under `root` by its id, `prefix` left off, as
/// `plays.block.playback.seek`: a table, as a namespace may be within it,
/// that runs it when called, through `command`; on what `bound` names, by
/// its argument and its id, if anything.
fn add_commands<'a>(
    lua: &Lua,
    root: &Table,
    command: &Function,
    specs: impl Iterator<Item = &'a api::Spec>,
    prefix: &str,
    bound: Option<(&str, &str)>,
) -> mlua::Result<()> {
    for spec in specs {
        let mut node = root.clone();
        let path = spec.id.strip_prefix(prefix).unwrap_or(spec.id);
        for part in path.split('.') {
            node = match node.raw_get::<Option<Table>>(part)? {
                Some(within) => within,
                None => {
                    let within = lua.create_table()?;
                    node.raw_set(part, &within)?;
                    within
                }
            };
        }
        let runs = lua.create_table()?;
        runs.raw_set("__call", command)?;
        runs.raw_set("id", spec.id)?;
        if let Some((key, on)) = bound {
            runs.raw_set("bound", key)?;
            runs.raw_set("on", on)?;
        }
        node.set_metatable(Some(runs))?;
    }
    Ok(())
}

/// The command `node` runs, as `add_commands` made it: its id, and the
/// argument naming what it's bound to, with its id, if anything.
fn runs(node: &Table) -> mlua::Result<(String, Option<(String, String)>)> {
    let runs = node
        .metatable()
        .ok_or_else(|| mlua::Error::runtime("not a command"))?;
    let bound = match runs.raw_get::<Option<String>>("bound")? {
        Some(key) => Some((key, runs.raw_get("on")?)),
        None => None,
    };
    Ok((runs.raw_get("id")?, bound))
}

/// `plays.block(name)` and `plays.window(name)`, each handing back a
/// handle (`hold`), its commands run through `command` and its waits
/// through `plays.wait`, which comes first.
fn add_handles<'s, 'env>(
    lua: &Lua,
    plays: &Table,
    scope: &'s mlua::Scope<'s, 'env>,
    command: &Function,
    (session, inbox, here): (
        &'env RefCell<&mut Session>,
        &'env RefCell<Inbox>,
        &'env RefCell<Target>,
    ),
) -> mlua::Result<()> {
    let wait: Function = plays.raw_get("wait")?;
    for kind in Kind::ALL {
        let (command, wait) = (command.clone(), wait.clone());
        let named = scope.create_function(move |lua, (_, name): (Table, LuaValue)| {
            let at = (session, inbox, &*here.borrow());
            hold(lua, at, kind, name, (&command, &wait))
        })?;
        handles::callable(lua, plays, kind, named)?;
    }
    Ok(())
}

/// `plays.block(name)` or `plays.window(name)`, as `kind` says: the
/// handle of the one `name` names, else the script's, by its id now; or
/// nil and why not. Asked for, as `block.inspect` or `window.inspect`.
fn hold(
    lua: &Lua,
    (session, inbox, here): (&RefCell<&mut Session>, &RefCell<Inbox>, &Target),
    kind: Kind,
    name: LuaValue,
    (command, wait): (&Function, &Function),
) -> mlua::Result<Answer> {
    let args = match name {
        LuaValue::Nil => Value::Null,
        name => serde_json::json!({kind.key(): lua.from_value::<Value>(name)?}),
    };
    let held = match called(lua, session, inbox, kind.inspect(), args, here)? {
        Ok(held) => held,
        Err(why) => return Ok(Answer(Err(why))),
    };
    let id = show::text(&held["id"]);
    let handle = handles::handle(lua, kind, &id, command, wait)?;
    Ok(Answer(Ok(LuaValue::Table(handle))))
}

/// The result that a Lua function of `plays` gives to a script.
///
/// A success gives one value. A failure gives `nil` and the reason, like the
/// standard functions of Lua.
pub struct Answer(pub Result<LuaValue, String>);

impl IntoLuaMulti for Answer {
    fn into_lua_multi(self, lua: &Lua) -> mlua::Result<MultiValue> {
        match self.0 {
            Ok(value) => value.into_lua_multi(lua),
            Err(why) => (LuaValue::Nil, why).into_lua_multi(lua),
        }
    }
}

/// Run the command `id` with `args`, a table or nil, on what `bound`
/// names, by its argument and its id, if anything: what it hands back,
/// else nil and why not.
fn call(
    lua: &Lua,
    session: &RefCell<&mut Session>,
    inbox: &RefCell<Inbox>,
    id: &str,
    args: LuaValue,
    bound: Option<(&str, &str)>,
    here: &Target,
) -> mlua::Result<Answer> {
    let mut args: Value = lua.from_value(args)?;
    if let Some((key, on)) = bound {
        if args.is_null() {
            args = Value::Object(serde_json::Map::new());
        }
        if let Some(args) = args.as_object_mut() {
            args.insert(key.to_owned(), Value::from(on));
        }
    }
    Ok(Answer(match called(lua, session, inbox, id, args, here)? {
        Ok(value) => Ok(handed_back(lua, id, &value)?),
        Err(why) => Err(why),
    }))
}

/// Run the command `id` with `args`: what it hands back, else why not. A
/// wait after it hears what it does, and nothing from before. Once Ctrl-C
/// is caught, or `--for` is up, none is made, and one made meanwhile as
/// Ctrl-C comes fails.
fn called(
    lua: &Lua,
    session: &RefCell<&mut Session>,
    inbox: &RefCell<Inbox>,
    id: &str,
    mut args: Value,
    here: &Target,
) -> mlua::Result<Result<Value, String>> {
    stopping::unless_caught()?;
    inbox.borrow_mut().unless_over(lua)?;
    let target = target(id, &mut args, here);
    inbox.borrow_mut().hear_from_now();
    let called = session.borrow_mut().call_on(id, args, target);
    stopping::unless_caught()?;
    Ok(called.map_err(|failure| failure.to_string()))
}

/// What the command `id`, having worked, hands a script: what it returns,
/// null as nil; true where it returns nothing, as Lua's own functions do,
/// so nil is one that failed, or a value that's null.
fn handed_back(lua: &Lua, id: &str, value: &Value) -> mlua::Result<LuaValue> {
    let returns_nothing = api::find(id).is_some_and(|spec| spec.returns.is_none());
    if returns_nothing && value.is_null() {
        return Ok(LuaValue::Boolean(true));
    }
    to_lua(lua, value)
}

/// What the command `id` acts on: the window and block `window_id` and
/// `block_id` name, taken out of `args`; else the script's, as far as the
/// command acts on a window or a block.
fn target(id: &str, args: &mut Value, here: &Target) -> Target {
    let mut named = |key| {
        args.as_object_mut()
            .and_then(|args| args.remove(key))
            .map(|name| show::text(&name))
    };
    let (window, block) = (named("window_id"), named("block_id"));
    if window.is_some() || block.is_some() {
        return Target { window, block };
    }
    match api::find(id).map(|spec| spec.scope) {
        Some(Scope::Block) => here.clone(),
        Some(Scope::AnyWindow | Scope::Window | Scope::Blocks) => Target {
            window: here.window.clone(),
            block: None,
        },
        _ => Target::default(),
    }
}

/// `plays.after` or, with `every`, `plays.every`: a timer, unless the
/// script has as many as it may, which stops it, exit status 1.
fn timer(
    lua: &Lua,
    timers: &Timers,
    args: (f64, Function),
    every: bool,
    stopped: &Cell<Option<u8>>,
    session: &RefCell<&mut Session>,
) -> mlua::Result<AnyUserData> {
    if timers.count() >= timers::MAX_TIMERS {
        let line = format!(
            "plays: a script has at most {} timers\n",
            timers::MAX_TIMERS
        );
        write_all(&mut *session.borrow_mut().err, line.as_bytes())?;
        stop(lua, Some(1), stopped)?;
    }
    timers.add(lua, args, every)
}

/// End the script now with exit status `status`, 0 if none: an error raised
/// again at each step on, so no `pcall` holds it.
fn stop(lua: &Lua, status: Option<i64>, stopped: &Cell<Option<u8>>) -> mlua::Result<()> {
    let status = u8::try_from(status.unwrap_or(0))
        .map_err(|_| mlua::Error::runtime("plays.stop takes an exit status from 0 to 255"))?;
    stopped.set(Some(status));
    lua.set_hook(HookTriggers::new().every_nth_instruction(1), |_, _| {
        Err(mlua::Error::runtime(STOPPED))
    })?;
    Err(mlua::Error::runtime(STOPPED))
}

/// `plays.stop`, and `os.exit` as it, added for as long as `scope` is:
/// Lua's own ends the process, its programs left running and its
/// `plays.on_stop` function not run.
fn add_stop<'s, 'env>(
    lua: &Lua,
    plays: &Table,
    scope: &'s mlua::Scope<'s, 'env>,
    stopped: &'env Cell<Option<u8>>,
) -> mlua::Result<()> {
    let stops =
        scope.create_function(move |lua, status: Option<i64>| stop(lua, status, stopped))?;
    plays.set("stop", stops)?;
    let exits =
        scope.create_function(move |lua, code: LuaValue| stop(lua, exit_status(code)?, stopped))?;
    lua.globals().get::<Table>("os")?.set("exit", exits)
}

/// `os.exit`'s `code` as `plays.stop` takes it: true or none 0, false 1,
/// else a number from 0 to 255.
fn exit_status(code: LuaValue) -> mlua::Result<Option<i64>> {
    let status = match code {
        LuaValue::Nil | LuaValue::Boolean(true) => 0,
        LuaValue::Boolean(false) => 1,
        LuaValue::Integer(status) => status,
        LuaValue::Number(status) if status.fract() == 0.0 => status as i64,
        _ => -1,
    };
    if !(0..=255).contains(&status) {
        return Err(mlua::Error::runtime(
            "os.exit takes true, false or an exit status from 0 to 255",
        ));
    }
    Ok(Some(status))
}

/// `print`, `io.write` and `plays.log`: on the session's stdout, or
/// stderr, added for as long as `scope` is. `io.write` writes what it's
/// given as it is, as Lua's does, but in order with `print`: Lua's own
/// goes through C's buffer, out when it likes.
fn add_output<'s, 'env>(
    lua: &Lua,
    plays: &Table,
    scope: &'s mlua::Scope<'s, 'env>,
    session: &'env RefCell<&mut Session>,
    tostring: &'env Function,
) -> mlua::Result<()> {
    let log = scope.create_function(move |_, values: MultiValue| {
        let line = line(tostring, values)?;
        write_all(&mut *session.borrow_mut().err, &line)
    })?;
    plays.set("log", log)?;
    let print = scope.create_function(move |_, values: MultiValue| {
        let line = line(tostring, values)?;
        write_all(&mut *session.borrow_mut().out, &line)
    })?;
    lua.globals().set("print", print)?;
    // What it returns writes there too, as Lua's returns its file.
    let out = lua.create_table()?;
    let write = move |values: MultiValue| -> mlua::Result<()> {
        let mut written = Vec::new();
        for (at, value) in values.into_iter().enumerate() {
            if !matches!(
                value,
                LuaValue::String(_) | LuaValue::Integer(_) | LuaValue::Number(_)
            ) {
                return Err(mlua::Error::runtime(format!(
                    "bad argument #{} to 'write' (string expected, got {})",
                    at + 1,
                    value.type_name()
                )));
            }
            let text: mlua::LuaString = tostring.call(value)?;
            written.extend_from_slice(&text.as_bytes());
        }
        write_all(&mut *session.borrow_mut().out, &written)
    };
    let more = scope.create_function(move |_, (out, values): (Table, MultiValue)| {
        write(values)?;
        Ok(out)
    })?;
    out.set("write", more)?;
    let writes = scope.create_function(move |_, values: MultiValue| {
        write(values)?;
        Ok(out.clone())
    })?;
    lua.globals().get::<Table>("io")?.set("write", writes)
}

/// `values` on a line of their own, as Lua's `print` writes them: each as
/// `tostring` has it, with tabs between.
fn line(tostring: &Function, values: MultiValue) -> mlua::Result<Vec<u8>> {
    let mut line = Vec::new();
    for (at, value) in values.into_iter().enumerate() {
        if at > 0 {
            line.push(b'\t');
        }
        let text: mlua::LuaString = tostring.call(value)?;
        line.extend_from_slice(&text.as_bytes());
    }
    line.push(b'\n');
    Ok(line)
}

fn write_all(to: &mut dyn io::Write, line: &[u8]) -> mlua::Result<()> {
    to.write_all(line).map_err(mlua::Error::external)
}

/// `value` in Lua: null as nil.
fn to_lua(lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    let options = SerializeOptions::new()
        .serialize_none_to_null(false)
        .serialize_unit_to_null(false);
    lua.to_value_with(value, options)
}

/// Print what the script returned as JSON, indented with `--json`: nothing
/// for nothing.
fn print_returned(session: &mut Session, lua: &Lua, returned: MultiValue) -> Done {
    let Some(value) = returned.into_iter().next().filter(|value| !value.is_nil()) else {
        return Ok(());
    };
    let value: Value = lua
        .from_value(value)
        .map_err(|err| Stop::Script(format!("what it returned isn't JSON: {}", message(&err))))?;
    if session.options.json {
        show::pretty(session.out, &value)?;
    } else {
        writeln!(session.out, "{value}")?;
    }
    Ok(())
}

/// Why a script failed, as Lua says it, without the calls it was in.
fn message(err: &mlua::Error) -> String {
    match err {
        mlua::Error::RuntimeError(message) | mlua::Error::SyntaxError { message, .. } => {
            let (message, _) = message
                .split_once("\nstack traceback:")
                .unwrap_or((message, ""));
            message.to_owned()
        }
        mlua::Error::CallbackError { cause, .. } => message(cause),
        err => err.to_string(),
    }
}

#[cfg(test)]
#[path = "tests/lua.rs"]
mod tests;

#[cfg(test)]
#[path = "lua/tests/guides.rs"]
mod guides;

#[cfg(test)]
#[path = "lua/tests/examples.rs"]
mod examples;
