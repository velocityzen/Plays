//! `plays.after` and `plays.every`, in scripts run against a Plays of the
//! test's own: when timers run, on which window, and how many a script
//! may have.

use std::time::Duration;

use gpui::TestAppContext;

use crate::api::socket::clock::Clock;
use crate::api::socket::tests::serving;
use crate::cli::show;
use crate::cli::tests::{plays, plays_timed};

/// As far as a test's clock runs on as a script waits: short of how long
/// an answer may take.
const SECONDS: Duration = Duration::from_secs(5);

#[gpui::test]
fn a_timer_runs_once_its_seconds_are_up_and_every_one_until_cancelled(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers", cx);
    let code = r#"
        local ticks = 0
        local ticking
        ticking = plays.every(0.05, function()
          ticks = ticks + 1
          if ticks == 3 then
            ticking:cancel()
            plays.after(0.2, function() print("after", ticks) end)
          end
        end)
        plays.after(0.1, function() error("burnt", 0) end)
        print("first run over")
    "#;
    let clock = Clock::stepped();
    let args = ["do", "--for", "10", "-e", code];
    let ran = plays_timed(&mut cx, &path, &args, &clock, SECONDS, |_| {});
    assert_eq!(
        (ran.status, ran.out.as_str(), ran.err.as_str()),
        (
            0,
            "first run over\nafter\t3\n",
            "running: 2 timers; Ctrl-C to stop\nplays: a timer failed: burnt\n"
        ),
        "{ran:?}"
    );
    // Three ticks, then 0.2 seconds: none going, it ends.
    assert_eq!(clock.stepped_by(), Duration::from_millis(350));
}

#[gpui::test]
fn a_timers_calls_act_on_the_scripts_window_though_a_handler_made_it(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers-window", cx);
    let code = r#"
        plays.on("window.label_changed", function(ctx)
          plays.after(0, function()
            print(plays.window.inspect().id == plays.window_id, ctx.window_id ~= plays.window_id)
            plays.stop()
          end)
        end)
        local other = plays.window.new().window
        plays.window.rename{window_id = other, label = "Attic"}
    "#;
    let ran = plays(&mut cx, &path, &["do", "--for", "10", "-e", code]);
    assert_eq!(
        (ran.status, ran.out.as_str(), ran.err.as_str()),
        (0, "true\ttrue\n", "listening: 1 handler; Ctrl-C to stop\n"),
        "{ran:?}"
    );
}

#[gpui::test]
fn a_tick_missed_while_busy_runs_once(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers-busy", cx);
    let code = r#"
        local ticks = 0
        plays.on("window.closed", print)
        plays.every(0.2, function() ticks = ticks + 1 end)
        plays.after(0.05, function()
          plays.sleep(0.5)
          plays.after(0.1, function() print(ticks); plays.stop() end)
        end)
    "#;
    let clock = Clock::stepped();
    let args = ["do", "--for", "10", "-e", code];
    let ran = plays_timed(&mut cx, &path, &args, &clock, SECONDS, |_| {});
    assert_eq!(
        (ran.status, ran.out.as_str(), ran.err.as_str()),
        (
            0,
            "1\n",
            "listening: 1 handler, running: 2 timers; Ctrl-C to stop\n"
        ),
        "{ran:?}"
    );
}

#[gpui::test]
fn a_script_has_at_most_so_many_timers(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers-most", cx);
    let code = r#"
        for _ = 1, 1024 do plays.after(60, print) end
        print(pcall(plays.every, 60, print))
        return "on"
    "#;
    let ran = plays(&mut cx, &path, &["do", "-e", code]);
    assert_eq!(
        ran.failed(),
        (1, "plays: a script has at most 1024 timers"),
        "{ran:?}"
    );

    for (code, why) in [
        (
            "plays.after(-1, print)",
            "plays: plays.after can't wait -1 seconds",
        ),
        (
            "plays.every(0, print)",
            "plays: plays.every can't wait 0 seconds",
        ),
    ] {
        let ran = plays(&mut cx, &path, &["do", "-e", code]);
        assert_eq!(ran.failed(), (1, why), "{code}");
    }
}

/// The rename's event comes in before its timer is done (`plays.mark`):
/// it comes on a connection of its own, and the test's clock is stepped
/// through each tick's sleep at once, however late the event comes.
#[gpui::test]
fn a_timer_slower_than_its_period_keeps_no_handler_waiting(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers-slow", cx);
    let code = r#"
        local ticks = 0
        plays.on("window.label_changed", function(_, event)
          print(event.label)
          plays.stop()
        end)
        plays.every(0.05, function()
          ticks = ticks + 1
          if ticks == 10 then print("starved"); plays.stop() end
          plays.sleep(0.1)
        end)
        plays.after(0.12, function()
          plays.window.rename{label = "Hall"}
          plays.mark()
        end)
    "#;
    let clock = Clock::stepped();
    let args = ["do", "--for", "10", "-e", code];
    let ran = plays_timed(&mut cx, &path, &args, &clock, SECONDS, |_| {});
    assert_eq!((ran.status, ran.out.as_str()), (0, "Hall\n"), "{ran:?}");
}

#[gpui::test]
fn a_script_with_no_handlers_runs_on_though_its_window_closes(cx: &mut TestAppContext) {
    let (path, _, mut cx) = serving("lua-timers-closes", cx);
    let other = plays(&mut cx, &path, &["--json", "do", "window.new"]).json()["window"].clone();
    let other = show::text(&other);
    let code = r#"
        plays.after(0, function() plays.window.close() end)
        plays.after(0.2, function() print("on") end)
    "#;
    let args = ["-w", &other, "do", "--for", "10", "-e", code];
    let ran = plays_timed(&mut cx, &path, &args, &Clock::stepped(), SECONDS, |_| {});
    assert_eq!(
        (ran.status, ran.out.as_str(), ran.err.as_str()),
        (0, "on\n", "running: 2 timers; Ctrl-C to stop\n"),
        "{ran:?}"
    );
}
