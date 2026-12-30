use std::thread;

use super::*;

const DEBLOCKS: [Deblock; 3] = [Deblock::Off, Deblock::Light, Deblock::Strong];
const DEBANDS: [Deband; 3] = [Deband::Off, Deband::Light, Deband::Strong];

/// Each way of filtering set is the one got back, by every clone of it,
/// starting with none.
#[test]
fn keeps_each_way_of_filtering_for_every_clone() {
    let shared = SharedFilters::default();
    assert_eq!(shared.get(), Filters::default());
    let clone = shared.clone();
    for deinterlace in [true, false] {
        for deblock in DEBLOCKS {
            for deband in DEBANDS {
                let filters = Filters {
                    deinterlace,
                    deblock,
                    deband,
                };
                shared.set(filters);
                assert_eq!(clone.get(), filters);
            }
        }
    }
}

/// A decoder thread filters frames as the block it follows asks, as that
/// changes; any other thread, and a thread before it follows one, not at
/// all.
#[test]
fn a_decoder_thread_filters_as_its_block_asks() {
    let shared = SharedFilters::default();
    let wanted = Filters {
        deinterlace: true,
        deblock: Deblock::Strong,
        deband: Deband::Light,
    };
    shared.set(wanted);
    assert_eq!(
        current_filters(),
        Filters::default(),
        "this thread follows none"
    );
    let followed = shared.clone();
    let seen = thread::spawn(move || {
        let before = current_filters();
        followed.follow();
        let first = current_filters();
        followed.set(Filters::default());
        (before, first, current_filters())
    })
    .join()
    .unwrap();
    assert_eq!(seen, (Filters::default(), wanted, Filters::default()));
    assert_eq!(current_filters(), Filters::default(), "nor does it now");
}
