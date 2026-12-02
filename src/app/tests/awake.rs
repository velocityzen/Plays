use super::*;

/// Whether `keeping` tries to keep `want` awake at each of `looks`.
fn tries(keeping: &mut Keeping, want: Awake, looks: usize) -> Vec<bool> {
    (0..looks).map(|_| keeping.tries(want)).collect()
}

#[test]
fn what_couldnt_be_kept_awake_is_tried_again_less_often_each_time() {
    let mut keeping = Keeping::default();
    assert!(!keeping.tries(Awake::Nothing), "nothing to keep");
    assert!(keeping.tries(Awake::Screen));
    keeping.held(Awake::Screen, false);
    // Waiting a look, then three, then seven...
    assert_eq!(tries(&mut keeping, Awake::Screen, 2), [false, true]);
    keeping.held(Awake::Screen, false);
    assert_eq!(
        tries(&mut keeping, Awake::Screen, 4),
        [false, false, false, true]
    );
    for _ in 0..10 {
        keeping.held(Awake::Screen, false);
    }
    // ...a minute at most.
    let waits = tries(&mut keeping, Awake::Screen, 64);
    assert_eq!(waits.iter().filter(|tried| !**tried).count(), 63);
    assert_eq!(waits.last(), Some(&true));
    keeping.held(Awake::Screen, true);
    assert!(!keeping.tries(Awake::Screen), "kept");
    // Starting over once it holds.
    assert!(keeping.tries(Awake::Computer));
    keeping.held(Awake::Computer, false);
    assert_eq!(tries(&mut keeping, Awake::Computer, 2), [false, true]);
}

#[test]
fn nothing_to_keep_awake_is_kept_at_once_failing_or_not() {
    let mut keeping = Keeping::default();
    assert!(keeping.tries(Awake::Computer));
    keeping.held(Awake::Computer, false);
    // Played no more while it waited to try again.
    assert!(!keeping.tries(Awake::Nothing));
    assert!(
        keeping.tries(Awake::Screen),
        "no wait once nothing's wanted"
    );
    keeping.held(Awake::Screen, true);
    assert!(keeping.tries(Awake::Nothing));
    keeping.held(Awake::Nothing, false);
    assert!(!keeping.tries(Awake::Nothing));
}
