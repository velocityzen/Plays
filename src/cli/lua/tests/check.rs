//! Checking scripts: what's found in them, where, and what's let pass.

use super::*;

/// What `check` says of `code`, each problem as `LINE:COLUMN: WHAT`.
fn said(code: &str) -> Vec<String> {
    check(code).iter().map(ToString::to_string).collect()
}

#[test]
fn lua_that_doesnt_parse_is_said_where() {
    let said = said("local x = \nplays.block.playback.play(");
    assert!(!said.is_empty());
    assert!(said[0].starts_with("2:"), "{said:?}");
    assert_eq!(super::super::check::check("return 1"), []);
}

#[test]
fn a_command_plays_hasnt_is_said_at_the_first_name_that_isnt_one() {
    assert_eq!(
        said("plays.block.playback.seeek{time = 1}\nplays.blok.inspect()"),
        [
            "1:22: Plays has no command block.playback.seeek",
            "2:7: Plays has no command blok"
        ]
    );
    assert_eq!(
        said("plays.block.playback()\nplays.json.parse('{}')\nplays.sleeps(1)"),
        [
            "1:7: block.playback is commands' namespace, not one",
            "2:12: plays.json has no parse",
            "3:7: Plays has no command sleeps"
        ]
    );
    let fine = "local w = plays.window_id; plays.log(plays.args.anything.at_all)\n\
                plays.exec{'ls'}; plays.exec.start{'ls'}; plays.json.encode({})\n\
                local f = plays.block.playback.seek; plays.block.focus()\n\
                return plays.app.open{urls = {'.'}}.blocks";
    assert_eq!(said(fine), Vec::<String>::new());
}

#[test]
fn a_commands_arguments_are_checked_as_plays_would() {
    assert_eq!(
        said("plays.block.playback.seek{tme = 1}"),
        [
            "1:7: block.playback.seek needs time",
            "1:27: block.playback.seek takes no tme: it takes time, window_id, block_id"
        ]
    );
    assert_eq!(
        said("plays.block.playback.seek{time = 'x', block_id = 2}"),
        ["1:27: block.playback.seek: time is a number"]
    );
    assert_eq!(
        said("plays.block.playback.seek{time = -1.5}"),
        ["1:27: block.playback.seek: time is at least 0"]
    );
    assert_eq!(
        said("plays.block.playback.seek()\nplays.block.playback.seek(nil)"),
        [
            "1:7: block.playback.seek needs time",
            "2:7: block.playback.seek needs time"
        ]
    );
    assert_eq!(
        said("plays.app.open{urls = 'a.mkv', kind = 'film'}"),
        [
            "1:16: app.open: urls is a list of text, at least one",
            "1:32: app.open: kind is one of video, audio"
        ]
    );
    assert_eq!(
        said("plays.app.quit{window_id = 2}"),
        ["1:16: app.quit takes no window_id: it takes no arguments"],
        "the app's, on no window"
    );
    assert_eq!(
        said("plays.block.playback.seek{90}\nplays.block.playback.seek('90')"),
        [
            "1:27: block.playback.seek's arguments are named: KEY = value",
            "2:27: block.playback.seek's arguments are a table of them"
        ]
    );
    assert_eq!(
        said("plays.call('block.playback.seek', {})\nplays.call('block.nope')"),
        [
            "1:12: block.playback.seek needs time",
            "2:12: Plays has no command block.nope"
        ]
    );
}

#[test]
fn what_it_cant_see_passes() {
    let fine = "local args = {time = 1}\n\
                plays.block.playback.seek(args)\n\
                plays.block.playback.seek{time = math.random(), [key] = 1}\n\
                local key = 'time'; plays.block.playback.seek{[key] = 1}\n\
                plays.block.playback.seek{time = '\\x31'}";
    assert_eq!(said(fine), Vec::<String>::new());
    assert_eq!(
        said("local plays = {}; plays.nope()"),
        Vec::<String>::new(),
        "a plays of its own"
    );
}

#[test]
fn event_types_and_cues_are_checked_where_waited_for_or_handled() {
    assert_eq!(
        said(
            "plays.wait('block.playback.endd')\n\
             plays.on('block.2.position@5', function() end)\n\
             plays.wait({'block.closed', 'window.nope'}, nil, 5)\n\
             plays.wait('block.2.position@end'); plays.wait('block.1.position@-5s')"
        ),
        [
            "1:12: block.playback.endd is no event's type",
            "2:10: block.2.position@5: end it with s, for seconds, or f, for frames",
            "3:29: window.nope is no event's type"
        ]
    );
}

#[test]
fn a_handle_is_followed_to_the_commands_and_events_it_has() {
    let code = "local b = assert(plays.block(2))\n\
                b.playback.seek{time = 1, block_id = 3}\n\
                b.playback.sek()\n\
                b.wait('playback.endd'); b:wait('position@+10s'); b.wait('position@soon')\n\
                local w = plays.window()\n\
                w.block.ls(); w.app.open{urls = {'.'}}; w.playback.play()\n\
                w.block.playback.play()\n\
                return b.id, w.id";
    assert_eq!(
        said(code),
        [
            "2:27: block.playback.seek takes no block_id: it takes time",
            "3:12: a block's handle has no command playback.sek",
            "4:8: playback.endd is no event's type",
            "4:58: block.1.position@soon: end it with s, for seconds, or f, for frames",
            "7:9: a window's handle has no command block.playback"
        ]
    );
}

#[test]
fn a_name_is_a_handle_where_its_declared_and_not_once_it_holds_another() {
    let code = "local b = plays.block()\n\
                local function f(b) b.anything() end\n\
                for _, b in ipairs({}) do b.anything() end\n\
                do local b = {} b.anything() end\n\
                b.nope()\n\
                b = {}\n\
                b.anything()";
    assert_eq!(said(code), ["5:3: a block's handle has no command nope"]);
}
