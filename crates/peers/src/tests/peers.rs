use super::*;

#[test]
fn a_receivers_id_is_its_keys() {
    let identity = identity([7; 32]);
    assert_eq!(identity.id(), id_of(&identity.public()));
    assert_eq!(identity.secret(), [7; 32]);
    assert_ne!(super::identity([8; 32]).id(), identity.id());
}
