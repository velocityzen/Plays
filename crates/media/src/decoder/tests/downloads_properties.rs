use hegel::generators as gs;

use super::tests::{Remote, on, open};
use super::*;

/// However many read whatever they do of a few downloads in turn, those of
/// any length, sized or not, breaking off now and then: each is given what
/// it reads, in order, with none left out, and no more is kept than may be
/// but what's being read.
#[hegel::test]
fn each_reader_is_given_its_download_in_order(tc: hegel::TestCase) {
    let most = tc.draw(gs::integers::<usize>().min_value(1).max_value(20_000));
    let downloads = Arc::new(Downloads::of(most));
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let remotes: Vec<Remote> = (0..count)
        .map(|seed| {
            let mut remote = Remote::new(seed, tc.draw(gs::integers().max_value(9000)));
            remote.sized = tc.draw(gs::booleans());
            remote
        })
        .collect();
    let mut readers: Vec<(usize, Box<dyn Link>, usize)> = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        let which = tc.draw(gs::integers::<usize>().max_value(count - 1));
        match tc.draw(gs::integers::<usize>().max_value(5)) {
            0 => {
                let link = open(&downloads, &which.to_string(), &remotes[which]);
                readers.push((which, link, 0));
            }
            1 if !readers.is_empty() => {
                let gone = tc.draw(gs::integers::<usize>().max_value(readers.len() - 1));
                drop(readers.swap_remove(gone));
            }
            2 => remotes[which].break_after(tc.draw(gs::integers::<usize>().max_value(9000))),
            _ if !readers.is_empty() => {
                let at = tc.draw(gs::integers::<usize>().max_value(readers.len() - 1));
                let (which, link, read) = &mut readers[at];
                let body = &remotes[*which].body;
                let mut buffer = vec![0; tc.draw(gs::integers::<usize>().max_value(5000))];
                match link.read(&mut buffer, &on) {
                    Ok(0) => assert!(buffer.is_empty() || *read == body.len()),
                    Ok(more) => {
                        assert!(body[*read..].starts_with(&buffer[..more]));
                        *read += more;
                    }
                    Err(err) => assert!(
                        matches!(err.kind(), io::ErrorKind::ConnectionReset),
                        "{err}"
                    ),
                }
            }
            _ => {}
        }
        let kept = downloads.kept.lock();
        let unread: usize = (kept.iter())
            .filter(|kept| Arc::strong_count(&kept.download) == 1)
            .map(|kept| kept.bytes)
            .sum();
        assert!(unread <= most, "{unread} bytes kept");
        for kept in kept.iter() {
            assert_eq!(kept.bytes, kept.download.state.lock().body.len());
        }
    }
}
