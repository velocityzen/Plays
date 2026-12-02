use super::*;
use crate::media::chapters::Part;

#[test]
fn skip_is_said_as_its_label_and_where_it_plays_on_from_or_its_countdown() {
    assert_eq!(
        skip_json(Skip::Past(Part::Credits, 90.)),
        json!({"label": "Skip Credits", "to": 90.0})
    );
    assert_eq!(
        skip_json(Skip::Next {
            countdown: Some(12.5)
        }),
        json!({"label": "Next Episode", "countdown": 12.5})
    );
    assert_eq!(
        skip_json(Skip::Next { countdown: None }),
        json!({"label": "Next Episode", "countdown": null})
    );
}
