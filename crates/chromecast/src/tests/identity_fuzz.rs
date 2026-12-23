use std::sync::LazyLock;

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::genuine;
use super::*;

const NUMBER: &[u8] = &[1; NONCE];
const SHOWN: &[u8] = b"what it shows";

static GENUINE: LazyLock<(Vec<u8>, Fingerprint)> = LazyLock::new(|| {
    let (response, key) = genuine(NUMBER, SHOWN);
    let auth = DeviceAuth {
        response: Some(response),
        ..DeviceAuth::default()
    };
    (auth.encode_to_vec(), key)
});

/// What a device proves, whatever it says, is the key it has or nothing:
/// a genuine answer with some of it changed, cut, or any bytes in its
/// place.
#[hegel::test]
fn whatever_a_device_says_it_proves_its_own_key_or_none(tc: TestCase) {
    let (answer, key) = &*GENUINE;
    let mut said = answer.clone();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(3)) {
        let at = tc.draw(gs::integers::<usize>().max_value(said.len()));
        let to = (at + tc.draw(gs::integers::<usize>().max_value(8))).min(said.len());
        said.splice(at..to, tc.draw(gs::binary().max_size(8)));
    }
    if tc.draw(gs::booleans()) {
        said.truncate(tc.draw(gs::integers::<usize>().max_value(said.len())));
    }
    let said = CastMessage::binary(PLATFORM, SENDER, DEVICE_AUTH, said);
    if let Some(response) = read(&said).response
        && let Ok(proven) = proven(&response, NUMBER, SHOWN)
    {
        assert_eq!(proven, *key);
    }
}
