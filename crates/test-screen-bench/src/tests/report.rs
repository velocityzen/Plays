use super::*;

fn record(label: &str, scenario: Scenario, repeat: usize, measured: Measured) -> Record {
    Record {
        label: label.to_owned(),
        clip: "clip".to_owned(),
        scenario,
        repeat,
        measured,
    }
}

fn clicks(final_ms: [f64; 3], first_ms: [f64; 3], missed: usize, depth: [usize; 3]) -> Measured {
    Measured::Clicks(Clicks {
        clicks: 3,
        missed,
        unmatched: 0,
        first_ms: first_ms.to_vec(),
        final_ms: final_ms.to_vec(),
        depth: depth.to_vec(),
    })
}

fn hold(first_response_ms: Option<f64>) -> Measured {
    Measured::Hold(Hold {
        updates_per_second: 30.0,
        first_response_ms,
        longest_freeze_ms: 100.0,
        settle_ms: 50.0,
        advanced_seconds: Some(1.5),
    })
}

#[test]
fn clicks_are_the_medians_of_each_runs_percentiles() {
    let records = [
        record(
            "A",
            Scenario::Click,
            1,
            clicks([100.0, 200.0, 300.0], [50.0, 60.0, 70.0], 0, [4, 6, 8]),
        ),
        record(
            "A",
            Scenario::Click,
            2,
            clicks([200.0, 300.0, 400.0], [60.0, 70.0, 80.0], 2, [2, 4, 6]),
        ),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains("| A | clip | 250 ms | 350 ms | 65 ms | 1 of 3 | 0 | 5 |\n"),
        "{tables}"
    );
}

#[test]
fn drags_are_the_medians_of_each_runs() {
    let drag = |positions_per_second, longest_freeze_ms, settle_ms: [f64; 2]| {
        Measured::Drag(Drag {
            positions_per_second,
            longest_freeze_ms,
            settle_ms: settle_ms.to_vec(),
        })
    };
    let records = [
        record("A", Scenario::Drag, 1, drag(10.0, 100.0, [100.0, 300.0])),
        record("A", Scenario::Drag, 2, drag(20.0, 300.0, [200.0, 400.0])),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains("| A | clip | 15.0 | 200 ms | 150 ms | 350 ms |\n"),
        "{tables}"
    );
}

#[test]
fn keys_held_are_told_apart() {
    let records = [
        record("A", Scenario::HoldStep, 1, hold(Some(40.0))),
        record("A", Scenario::HoldSeek, 1, hold(Some(40.0))),
        record("A", Scenario::HoldBack, 1, hold(Some(40.0))),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains("| A | clip | step | 30.0 | 40 ms | 100 ms | 50 ms | 1.5 s |\n"),
        "{tables}"
    );
    assert!(tables.contains("| A | clip | seek | "), "{tables}");
    assert!(tables.contains("| A | clip | back | "), "{tables}");
}

#[test]
fn a_number_no_run_had_is_a_dash() {
    let records = [record("A", Scenario::HoldSeek, 1, hold(None))];
    let tables = tables(&records);
    assert!(tables.contains("| 30.0 | – | 100 ms |"), "{tables}");
}

#[test]
fn rows_keep_the_order_they_were_run_in() {
    let records = [
        record("B", Scenario::HoldStep, 1, hold(Some(1.0))),
        record("A", Scenario::HoldStep, 1, hold(Some(1.0))),
        record("B", Scenario::HoldStep, 2, hold(Some(1.0))),
    ];
    let tables = tables(&records);
    let b = tables.find("| B |").unwrap();
    let a = tables.find("| A |").unwrap();
    assert!(b < a, "{tables}");
    assert_eq!(tables.matches("| B |").count(), 1, "{tables}");
}

#[test]
fn no_runs_make_no_tables() {
    assert_eq!(tables(&[]), "");
}

fn played(speed: f64, shown_per_second: f64, skipped: usize, cpu_percent: f64) -> Playing {
    Playing {
        speed,
        seconds: 10.0,
        moved_speed: speed * 0.9,
        shown_per_second,
        due_per_second: 60.0 * speed,
        skipped,
        jank_per_second: 0.5,
        cpu_percent,
        performance_percent: 30.0,
        cpu_watts: 1.25,
    }
}

#[test]
fn playing_is_a_row_a_speed_each_the_median_of_its_runs() {
    let records = [
        record(
            "A",
            Scenario::Play,
            1,
            Measured::Play(vec![
                played(1.0, 59.0, 0, 40.0),
                played(2.0, 100.0, 30, 80.0),
            ]),
        ),
        record(
            "A",
            Scenario::Play,
            2,
            Measured::Play(vec![
                played(1.0, 60.0, 2, 50.0),
                played(2.0, 110.0, 10, 90.0),
            ]),
        ),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains("| A | clip | 1× | 0.9× | 59.5 | 60 | 1 | 0.5 | 45 % | 30 % | 1.25 W |\n"),
        "{tables}"
    );
    assert!(
        tables
            .contains("| A | clip | 2× | 1.8× | 105.0 | 120 | 20 | 0.5 | 85 % | 30 % | 1.25 W |\n"),
        "{tables}"
    );
    assert!(tables.find("| 1× |").unwrap() < tables.find("| 2× |").unwrap());
}

#[test]
fn playing_hovered_is_told_apart() {
    let records = [
        record(
            "A",
            Scenario::Play,
            1,
            Measured::Play(vec![played(1.0, 60.0, 0, 40.0)]),
        ),
        record(
            "A",
            Scenario::Hover,
            1,
            Measured::Play(vec![played(1.0, 58.0, 3, 55.0)]),
        ),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains(
            "| A | clip | 1× | 0.9× | 60.0 | 60 | 0 | 0.5 | 40 % | 30 % | 1.25 W |
"
        ),
        "{tables}"
    );
    assert!(
        tables.contains(
            "| A | clip | 1×, hovering | 0.9× | 58.0 | 60 | 3 | 0.5 | 55 % | 30 % | 1.25 W |
"
        ),
        "{tables}"
    );
}

#[test]
fn a_speed_one_run_lacked_is_the_median_of_the_others() {
    let records = [
        record(
            "A",
            Scenario::Play,
            1,
            Measured::Play(vec![played(4.0, 120.0, 4, 100.0)]),
        ),
        record("A", Scenario::Play, 2, Measured::Play(Vec::new())),
    ];
    let tables = tables(&records);
    assert!(
        tables
            .contains("| A | clip | 4× | 3.6× | 120.0 | 240 | 4 | 0.5 | 100 % | 30 % | 1.25 W |\n"),
        "{tables}"
    );
}

fn memory(paused_mib: Option<f64>) -> Measured {
    Measured::Memory(Memory {
        opened_mib: vec![900.0, 1000.0],
        played_mib: vec![1010.0, 1020.0],
        dragged_mib: vec![1100.0],
        paused_mib,
        paused_cpu_percent: paused_mib.map(|_| 2.0),
        paused_wakeups_per_second: paused_mib.map(|_| 30.0),
    })
}

#[test]
fn memory_is_a_row_each_reading_the_median_of_its_runs() {
    let records = [
        record("A", Scenario::Memory, 1, memory(Some(500.0))),
        record("A", Scenario::Memory, 2, memory(Some(700.0))),
    ];
    let tables = tables(&records);
    assert!(
        tables.contains(
            "| Run | Clip | Opened 1.5 s | Opened 6 s | Played 1.5 s | Played 6 s | Dragged 1.5 s \
             | Dragged 6 s | Paused 10 s | Paused CPU | Paused wakeups/s |\n\
             |---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|\n"
        ),
        "{tables}"
    );
    assert!(
        tables.contains(
            "| A | clip | 900 MiB | 1000 MiB | 1010 MiB | 1020 MiB | 1100 MiB | – | 600 MiB | 2 % \
             | 30 |\n"
        ),
        "{tables}"
    );
}

#[test]
fn memory_never_read_paused_is_dashes() {
    let tables = tables(&[record("A", Scenario::Memory, 1, memory(None))]);
    assert!(tables.ends_with("| – | – | – |\n\n"), "{tables}");
}
