//! The actions of the Shortcuts app, which Spotlight and Siri have too.
//!
//! macOS takes actions only from Swift. They are in `intents/`, which
//! `script/build-intents` builds into a library of `Plays.app`. Plays loads it
//! as it starts. An app without it, such as one that Cargo built, has no
//! actions, and neither has one on a macOS older than 13.
//!
//! An action sends a [`Request`] as JSON, on any thread. It gets one answer as
//! JSON: `{"value": …}`, or `{"error": …, "message": …}` with the kind of an
//! [`Error`] and its text.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::check_allowed;
use crate::api::{self, Answer, Error, Invocation, Source};

/// The library, in the folder of the app for libraries.
const LIBRARY: &str = "libPlaysIntents.dylib";

/// The function of the library that takes the function that actions call.
const START: &CStr = c"plays_intents_start";

/// Takes the answer to a request, with what came with the request.
type Reply = unsafe extern "C" fn(*mut c_void, *const c_char);
/// Takes a request as JSON, what to give to the reply, and the reply.
type Ask = unsafe extern "C" fn(*const c_char, *mut c_void, Reply);
type Start = unsafe extern "C" fn(Ask);

/// Where the requests of actions go.
static ASKED: OnceLock<UnboundedSender<Asked>> = OnceLock::new();

/// A request of an action, and what takes the answer.
pub struct Asked {
    request: String,
    replies: Replies,
}

/// The requests of actions, in the order in which they come.
pub struct Requests(UnboundedReceiver<Asked>);

/// What an action asks for.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
enum Request {
    /// The result of a command, on the window or the block in front.
    Run {
        command: String,
        #[serde(default)]
        args: Value,
    },
    /// The id, the title and the description of each command.
    Commands,
}

/// Takes one answer, on any thread.
struct Replies {
    context: *mut c_void,
    reply: Option<Reply>,
}

// SAFETY: the library takes an answer on any thread, and the context is only
// handed back to it.
unsafe impl Send for Replies {}

impl Replies {
    fn send(mut self, answer: &Value) {
        self.reply(answer);
    }

    fn reply(&mut self, answer: &Value) {
        let Some(reply) = self.reply.take() else {
            return;
        };
        // JSON writes a zero byte in a text as `\u0000`.
        let answer = CString::new(answer.to_string()).unwrap_or_default();
        // SAFETY: the library gave the reply and its context, which it takes
        // once, and it copies the text.
        unsafe { reply(self.context, answer.as_ptr()) };
    }
}

/// An action waits till it gets an answer, so it gets one in any case.
impl Drop for Replies {
    fn drop(&mut self) {
        self.reply(&told(Err(Error::failed("Plays quit before it was done"))));
    }
}

/// Loads the actions, if this is an app that has them.
///
/// Call it once, before the app starts: macOS asks the app for its actions as
/// it starts. Requests wait until [`answer`] is called.
pub fn load() -> Requests {
    let (asked, requests) = unbounded();
    if let Some(library) = library().filter(|_| ASKED.set(asked).is_ok()) {
        match start(&library) {
            Ok(()) => log::debug!("loaded the actions for Shortcuts"),
            Err(why) => log::info!("no actions for Shortcuts: {why}"),
        }
    }
    Requests(requests)
}

/// The library in the app that this program is in, if there is one.
fn library() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let library = program.parent()?.parent()?.join("Frameworks").join(LIBRARY);
    library.exists().then_some(library)
}

/// Load `library`, and hand it the function that actions call.
fn start(library: &Path) -> Result<(), String> {
    let path =
        CString::new(library.as_os_str().as_encoded_bytes()).map_err(|err| err.to_string())?;
    // SAFETY: the paths and the name end with a zero byte. The library is part
    // of the app, and it stays loaded. `dlerror` returns a text or null.
    unsafe {
        let loaded = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        let start = match loaded.is_null() {
            true => loaded,
            false => libc::dlsym(loaded, START.as_ptr()),
        };
        if start.is_null() {
            let why = libc::dlerror();
            return Err(match why.is_null() {
                true => "it can't be loaded".to_owned(),
                false => CStr::from_ptr(why).to_string_lossy().into_owned(),
            });
        }
        std::mem::transmute::<*mut c_void, Start>(start)(ask);
    }
    Ok(())
}

/// What an action calls.
unsafe extern "C" fn ask(request: *const c_char, context: *mut c_void, reply: Reply) {
    let replies = Replies {
        context,
        reply: Some(reply),
    };
    // SAFETY: the library gives a text that ends with a zero byte.
    let request = unsafe { CStr::from_ptr(request) };
    let request = request.to_string_lossy().into_owned();
    if let Some(asked) = ASKED.get() {
        // Without anyone to take it, it is dropped, which answers it.
        asked.unbounded_send(Asked { request, replies }).ok();
    }
}

/// Answers the requests of actions from now on.
pub(super) fn answer(requests: Requests, cx: &App) {
    let Requests(mut requests) = requests;
    cx.spawn(async move |cx| {
        while let Some(Asked { request, replies }) = requests.next().await {
            match cx.update(|cx| run(&request, cx)) {
                Ok(Answer::Now(done)) => replies.send(&told(done)),
                // Others need not wait for it.
                Ok(Answer::Later(later)) => cx
                    .foreground_executor()
                    .spawn(async move { replies.send(&told(later.await)) })
                    .detach(),
                Err(_) => break,
            }
        }
    })
    .detach();
}

/// Do what `request` asks for.
fn run(request: &str, cx: &mut App) -> Answer {
    let request = match serde_json::from_str(request) {
        Ok(request) => request,
        Err(err) => return Answer::Now(Err(Error::failed(format!("not a request: {err}")))),
    };
    match request {
        Request::Commands => Answer::Now(Ok(commands())),
        Request::Run { command, args } => match check_allowed(cx) {
            Ok(()) => {
                let invocation = Invocation::new(command)
                    .with_args(args)
                    .from(Source::Shortcuts);
                api::run_answered(invocation, cx)
            }
            Err(error) => Answer::Now(Err(error)),
        },
    }
}

/// Every command, by its id.
fn commands() -> Value {
    api::by_id()
        .into_iter()
        .map(|spec| json!({"id": spec.id, "title": spec.title, "description": spec.description}))
        .collect()
}

/// `done` as an action takes it.
fn told(done: Result<Value, Error>) -> Value {
    match done {
        Ok(value) => json!({ "value": value }),
        Err(error) => {
            let mut told = json!(error);
            told["message"] = json!(error.to_string());
            told
        }
    }
}

#[cfg(test)]
#[path = "tests/shortcuts+macos.rs"]
mod tests;
