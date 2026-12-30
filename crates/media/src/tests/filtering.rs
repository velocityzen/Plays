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
