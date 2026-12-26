use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Whatever the server says of whichever track, in whatever order, a track
/// gone on from isn't gone back to, one that failed or ended stays so, and
/// nothing comes after the end.
#[hegel::test]
fn a_session_only_goes_on_whatever_the_server_says(tc: TestCase) {
    let (events, mut said) = network::events::events();
    let heard = Heard {
        kept: Mutex::new(Kept {
            stage: Stage::On("session".into()),
            status: None,
            next: None,
            given: 0,
        }),
        events,
    };
    heard.kept().go_on(1);
    heard.kept().next = Some(2);
    let names = [
        "Playing",
        "Paused",
        "Unpaused",
        "Time",
        "EndedNaturally",
        "OnToNext",
        "MediaError",
        "StoppedUser",
        "Cleared",
        "ZoneLost",
        "Nonsense",
    ];
    let mut before = heard.kept().status.unwrap();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let name = tc.draw(gs::sampled_from(names.to_vec()));
        let answer = Answer {
            name: name.to_owned(),
            body: json!({
                "length_ms": tc.draw(gs::optional(gs::integers::<i64>())),
                "seek_position_ms": tc.draw(gs::optional(gs::integers::<i64>())),
            }),
            last: tc.draw(gs::booleans()),
        };
        heard.track(
            tc.draw(gs::sampled_from(vec![1, 2, 3])),
            &answer,
            Instant::now(),
        );
        let kept = heard.kept();
        let now = kept.status.unwrap();
        assert!(now.track >= before.track && now.track <= 2);
        assert_ne!(kept.next, Some(now.track));
        before = now;
    }
    let is_over = matches!(heard.kept().stage, Stage::Over(_));
    let mut ends = 0;
    while let Ok(event) = said.try_recv() {
        assert_eq!(ends, 0, "nothing comes after the end");
        ends += usize::from(matches!(event, Event::Ended(_)));
    }
    assert_eq!(ends == 1, is_over);
}
