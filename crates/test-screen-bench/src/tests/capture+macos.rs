use std::marker::PhantomData;
use std::rc::Rc;

use super::*;

/// Whether `T` is `Send`, read where `T` is known: the inherent constant
/// applies only where `T: Send`, the trait's to any other.
struct Probe<T>(PhantomData<T>);

trait NotSend {
    const SEND: bool = false;
}

impl<T> NotSend for Probe<T> {}

impl<T: Send> Probe<T> {
    const SEND: bool = true;
}

#[test]
fn only_what_screencapturekit_lists_is_handed_between_threads() {
    let send = [
        Probe::<Handed<Listing>>::SEND,
        Probe::<Handed<Rc<()>>>::SEND,
        Probe::<Handed<Retained<SCWindow>>>::SEND,
    ];
    assert_eq!(send, [true, false, false]);
}
