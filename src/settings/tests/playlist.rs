use super::*;

#[test]
fn a_row_goes_by_its_format_and_by_the_pattern_only_as_custom() {
    let rows = |format| PlaylistRows {
        format,
        pattern: "{year} {title}".to_owned(),
    };
    for (format, pattern) in [
        (RowFormat::FileName, "{file}"),
        (RowFormat::Title, "{title}"),
        (RowFormat::TitleArtist, "{title}  {artist}"),
        (RowFormat::TitleArtistAlbum, "{title}  {artist} · {album}"),
        (RowFormat::Custom, "{year} {title}"),
    ] {
        assert_eq!(rows(format).pattern(), pattern);
    }
    assert_eq!(PlaylistRows::default().format, RowFormat::TitleArtist);
}
