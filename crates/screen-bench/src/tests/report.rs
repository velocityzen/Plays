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
    ];
    let tables = tables(&records);
    assert!(
        tables.contains("| A | clip | step | 30.0 | 40 ms | 100 ms | 50 ms | 1.5 s |\n"),
        "{tables}"
    );
    assert!(tables.contains("| A | clip | seek | "), "{tables}");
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
