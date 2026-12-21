use super::*;

#[test]
fn this_computer_has_a_name_with_no_space_around_it() {
    let name = name();
    assert!(!name.is_empty());
    assert_eq!(name.trim(), name);
}
