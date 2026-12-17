//! A test's hooks into running a command: what each test that runs one
//! checks of its answer, as its reference sketches it, and what controls
//! send, noted and run or only noted.

use std::cell::Cell;

use super::*;

thread_local! {
    /// The answers later checked as they come on this thread.
    static CHECKING_LATER: Cell<usize> = const { Cell::new(0) };
}

/// How many answers later on this thread are checked as they come.
pub fn checking_later() -> usize {
    CHECKING_LATER.with(Cell::get)
}

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// Noted while a test records or intercepts, and run unless it
    /// intercepts.
    fn running(invocation: &Invocation, cx: &mut App) -> bool {
        if !cx.has_global::<Recorder>() {
            return true;
        }
        let recorder = cx.global_mut::<Recorder>();
        recorder.seen.push(invocation.clone());
        recorder.runs
    }

    /// The command it runs, if there's one by its name.
    fn checks(invocation: &Invocation) -> Option<&'static Spec> {
        find(&invocation.command)
    }

    /// Checked as its reference sketches it once it comes.
    fn answered_later(
        checks: Option<&'static Spec>,
        later: Task<Result<Value, Error>>,
        cx: &App,
    ) -> Task<Result<Value, Error>> {
        let Some(spec) = checks else {
            return later;
        };
        CHECKING_LATER.with(|checking| checking.set(checking.get() + 1));
        cx.spawn(async move |_| {
            let answer = later.await;
            if let Ok(value) = &answer {
                sketch::hooks::check(spec, value);
            }
            answer
        })
    }

    /// What it handed back, checked as its reference sketches it, unless
    /// its answer comes later (`answer_later`), which is checked once it
    /// comes. Each test that runs a command checks it so.
    fn ran(spec: &Spec, done: &Result<Value, Error>, cx: &App) {
        let later = cx
            .try_global::<Later>()
            .is_some_and(|later| later.0.is_some());
        if let (Ok(value), false) = (done, later) {
            sketch::hooks::check(spec, value);
        }
    }
}

/// Every invocation run while it's set, as tests see what controls send.
struct Recorder {
    seen: Vec<Invocation>,
    /// Whether they run, or are only noted.
    runs: bool,
}

impl gpui::Global for Recorder {}

/// Note every invocation run from now on, for `recorded`, and run it.
pub fn record(cx: &mut App) {
    cx.set_global(Recorder {
        seen: Vec::new(),
        runs: true,
    });
}

/// Note every invocation from now on, for `recorded`, but run none: what
/// controls send, without what it does.
pub fn intercept(cx: &mut App) {
    cx.set_global(Recorder {
        seen: Vec::new(),
        runs: false,
    });
}

/// The invocations since `record` or `intercept`, or since last asked.
pub fn recorded(cx: &mut App) -> Vec<Invocation> {
    std::mem::take(&mut cx.global_mut::<Recorder>().seen)
}

/// Check `args` against what `spec` takes.
pub fn check_args(spec: &registry::Spec, args: &Value) -> Result<(), Error> {
    args::check(spec.id, spec.args, args)
}
