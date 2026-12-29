use super::*;

#[test]
fn a_layer_is_minimal_until_it_changes_a_picture_and_full_from_then_on() {
    let changes = [false, false, true, false, true];
    let kinds = changes.iter().scan(None, |said, &changes| {
        *said = Some(kind(*said, changes));
        *said
    });
    let (minimal, full) = (Enhancement::Minimal, Enhancement::Full);
    assert_eq!(
        kinds.collect::<Vec<_>>(),
        [minimal, minimal, full, full, full]
    );
}
