//! The function `plays.on_stop`, and Ctrl-C in a script.
//!
//! `plays.on_stop` registers a function that runs once at the end of the
//! script. It runs for each kind of end, except when Plays quits.
//!
//! While such a function is registered, Ctrl-C does not end the process
//! immediately. The script stops where it is, and the function runs. A second
//! Ctrl-C ends the process immediately. So does the first one if no function
//! is registered.
//!
//! The signal handler belongs to the whole process. It only writes a byte to a
//! pipe. A separate thread reads the pipe and wakes the scripts that wait.

use std::cell::RefCell;
use std::ffi::CStr;
use std::io::{self, PipeReader, Read};
use std::os::fd::IntoRawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use libc::c_int;
use mlua::{Function, Lua, ffi};

use super::inbox::Came;

/// The error message of a script that Ctrl-C stopped. Lua raises it again
/// until the script has ended.
pub const INTERRUPTED: &str = match RAISED.to_str() {
    Ok(text) => text,
    Err(_) => panic!("INTERRUPTED is UTF-8"),
};

/// `INTERRUPTED`, as Lua's hook raises it.
const RAISED: &CStr = c"interrupted";

/// The exit status of a script that Ctrl-C stopped. A shell uses the same
/// value for a program that this signal ended.
pub const INTERRUPTED_STATUS: u8 = 130;

/// How many instructions Lua runs between looks at whether Ctrl-C came.
const LOOK_EVERY: c_int = 1000;

/// The scripts of the process that catch Ctrl-C.
static SCRIPTS: Scripts = Scripts::new();

/// The pipe's end the signal handler writes to.
static WAKE: AtomicI32 = AtomicI32::new(-1);

/// The number the next script catching Ctrl-C has.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Scripts with a function to run as they stop, for which Ctrl-C is
/// caught: with none, it ends the process at once.
struct Scripts {
    /// Where what waits for events, or for programs, is woken: each
    /// script's inbox, by the script's number.
    waiting: Mutex<Vec<(u64, Sender<Came>)>>,
    /// Whether Ctrl-C was caught: what runs stops where it is. Set with
    /// `waiting` held, so never for a script let go of.
    stopping: AtomicBool,
}

impl Scripts {
    const fn new() -> Self {
        Self {
            waiting: Mutex::new(Vec::new()),
            stopping: AtomicBool::new(false),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<(u64, Sender<Came>)>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ctrl-C came, taken as `handled` says: the scripts told to stop, what
    /// waits woken. False with none to stop.
    fn stop(&self, handled: impl FnOnce()) -> bool {
        let waiting = self.waiting();
        handled();
        if waiting.is_empty() {
            return false;
        }
        self.stopping.store(true, Ordering::SeqCst);
        for (_, inbox) in waiting.iter() {
            inbox.send(Came::Interrupted).ok();
        }
        true
    }

    /// Ctrl-C is caught for script `number` no more: one caught by then
    /// told it to stop, and none does after.
    fn let_go(&self, number: u64) {
        self.waiting().retain(|(of, _)| *of != number);
    }

    /// Whether what runs is to stop.
    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// What runs from now on isn't to stop: a script's function, once the
    /// script was let go of.
    fn calm(&self) {
        self.stopping.store(false, Ordering::SeqCst);
    }
}

/// The function that a script runs at its end, and whether the script catches
/// Ctrl-C.
#[derive(Default)]
pub struct OnStop {
    function: RefCell<Option<Function>>,
    /// The script's number, as it catches Ctrl-C.
    catching: RefCell<Option<u64>>,
}

impl OnStop {
    /// Sets the function to run at the end of the script. This is
    /// `plays.on_stop(fn)`.
    ///
    /// It replaces an earlier function. With a function, the script catches
    /// Ctrl-C from now on. `None` removes the function, and Ctrl-C ends the
    /// process again.
    pub fn set(
        &self,
        lua: &Lua,
        function: Option<Function>,
        inbox: Sender<Came>,
    ) -> mlua::Result<()> {
        if function.is_some() && self.catching.borrow().is_none() {
            let number = catch(lua, inbox)?;
            self.catching.replace(Some(number));
        } else if function.is_none() {
            self.let_go();
        }
        self.function.replace(function);
        Ok(())
    }

    /// Removes the function and returns it, so that it runs only once.
    ///
    /// From now on, Ctrl-C ends the process, also while the function runs.
    pub fn take(&self) -> Option<Function> {
        self.let_go();
        self.function.take()
    }

    /// Ctrl-C ends the process at once again, but for other scripts'.
    fn let_go(&self) {
        if let Some(number) = self.catching.take() {
            SCRIPTS.let_go(number);
        }
    }
}

impl Drop for OnStop {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// Returns `true` if Ctrl-C was caught and the script must stop.
pub fn caught() -> bool {
    SCRIPTS.stopping()
}

/// Returns an error if Ctrl-C was caught, so that the script stops and sends
/// no more commands to Plays.
pub fn unless_caught() -> mlua::Result<()> {
    if caught() {
        Err(mlua::Error::runtime(INTERRUPTED))
    } else {
        Ok(())
    }
}

/// Clears a caught Ctrl-C. Call this before the `plays.on_stop` function runs,
/// so that the function can wait and sleep.
///
/// Call [`OnStop::take`] first. After it, another Ctrl-C does not stop the
/// script but ends the process.
pub fn clear_interrupt(lua: &Lua) {
    SCRIPTS.calm();
    lua.remove_hook();
}

/// Catch Ctrl-C for a script whose waits `inbox` wakes, and stop its Lua
/// where it is once it's caught: the script's number.
fn catch(lua: &Lua, inbox: Sender<Came>) -> mlua::Result<u64> {
    static HEARING: OnceLock<io::Result<()>> = OnceLock::new();
    if let Err(err) = HEARING.get_or_init(hear) {
        let why = format!("plays.on_stop can't catch Ctrl-C: {err}");
        return Err(mlua::Error::runtime(why));
    }
    // SAFETY: exec_raw's function only sets the hook, which raises
    // nothing, on the state it's given, and keeps nothing of it.
    unsafe {
        lua.exec_raw::<()>((), |state| {
            ffi::lua_sethook(state, Some(interrupting), ffi::LUA_MASKCOUNT, LOOK_EVERY);
        })?;
    }
    let number = NEXT.fetch_add(1, Ordering::SeqCst);
    let mut waiting = SCRIPTS.waiting();
    waiting.push((number, inbox));
    // With them held, as one that came before is handled (`heard`).
    handle(caught_signal as *const () as libc::sighandler_t);
    Ok(number)
}

/// Lua's hook, every `LOOK_EVERY` instructions, as a script catches
/// Ctrl-C: once it's caught, `INTERRUPTED` raised where Lua is, as Lua's
/// own interpreter stops at Ctrl-C. A hook of Lua's, not mlua's: mlua's
/// raises with its error in the running function's first register, where
/// a closure over that local, its `plays.on_stop` function's, sees it.
unsafe extern "C-unwind" fn interrupting(state: *mut ffi::lua_State, _: *mut ffi::lua_Debug) {
    if caught() {
        // SAFETY: as a hook runs, Lua keeps the stack's top above the
        // running function's registers, so the message is pushed past
        // them; and a hook may raise, as a C function does.
        unsafe {
            ffi::lua_pushstring(state, RAISED.as_ptr());
            ffi::lua_error(state);
        }
    }
}

/// The pipe the signal handler writes to, and the thread that reads it,
/// started.
fn hear() -> io::Result<()> {
    let (reader, writer) = io::pipe()?;
    // Kept open for the process: the handler may write to it any time.
    WAKE.store(writer.into_raw_fd(), Ordering::SeqCst);
    std::thread::Builder::new()
        .name("ctrl-c".into())
        .spawn(move || heard(reader))?;
    Ok(())
}

/// Each Ctrl-C, as the pipe says it: what waits woken, the script to stop;
/// or, with no script to stop, the process ended, as Ctrl-C would.
fn heard(mut reader: PipeReader) {
    let mut byte = [0];
    while reader.read_exact(&mut byte).is_ok() {
        // The next ends the process at once.
        if !SCRIPTS.stop(|| handle(libc::SIG_DFL)) {
            // SAFETY: raise(3) takes any signal number; SIGINT, handled as
            // by default now, ends the process as Ctrl-C does.
            unsafe { libc::raise(libc::SIGINT) };
        }
    }
}

/// Handle SIGINT with `handler`: `caught_signal`, or the default.
fn handle(handler: libc::sighandler_t) {
    // SAFETY: signal(2) with SIGINT and either the default action or
    // `caught_signal`, which only writes to a pipe: async-signal-safe.
    unsafe { libc::signal(libc::SIGINT, handler) };
}

/// SIGINT's handler: a byte to the pipe, for the thread that hears it.
extern "C" fn caught_signal(_: libc::c_int) {
    let fd = WAKE.load(Ordering::SeqCst);
    if fd >= 0 {
        let byte = 1u8;
        // SAFETY: write(2) is async-signal-safe, and `byte` is a live byte
        // on this stack; the pipe is open for the process.
        unsafe { libc::write(fd, (&raw const byte).cast(), 1) };
    }
}

#[cfg(test)]
#[path = "tests/stopping.rs"]
mod tests;
