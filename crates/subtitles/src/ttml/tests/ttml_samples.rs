//! Files put in `ignore/`.

use super::tests::kept;
use super::*;

/// The files of other projects' test suites of TTML put in
/// `ignore/subtitles`: the W3C's IMSC tests, AndroidX Media's and IRT's,
/// among others of XML; none, said so, where they haven't been.
fn suites() -> Vec<std::path::PathBuf> {
    let ignored = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ignore/subtitles");
    let mut folders: Vec<_> = ["imsc-tests", "androidx-media", "irt-scf"]
        .iter()
        .map(|suite| ignored.join(suite))
        .filter(|folder| folder.is_dir())
        .collect();
    if folders.is_empty() {
        test_skipped::skip(
            test_skipped::Need::Assets,
            "no test suites of TTML in ignore/subtitles",
        );
    }
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "ttml" || extension == "xml")
            {
                files.push(path);
            }
        }
    }
    files
}

#[test]
fn the_ttml_of_test_suites_keeps_4_times_what_is_read_at_most() {
    // Paragraphs of regions shown one after another, and times
    // overlapping, keep the most, 4 and 3.7 times; a programme's 64
    // subtitles, 1 time. Kept to 16 times, each is whole.
    for path in suites() {
        let bytes = std::fs::read(&path).unwrap();
        let Some((_, builder)) = build(&bytes) else {
            continue;
        };
        let read = builder.text.len() + builder.runs.len() * size_of::<Span>();
        let kept = kept(&Document::read(&bytes).unwrap().cues);
        assert!(kept <= 4 * read, "{kept} of {read}: {}", path.display());
    }
}
