use super::*;
use crate::support::Scratch;
use crate::tests::signed_staged;

fn named(team: &str) -> Option<String> {
    Some(team.to_owned())
}

#[test]
fn an_update_is_the_team_s_that_signed_the_install() {
    same_team(named("ABC"), named("ABC")).unwrap();
    // One nobody's team signed, as a build of one's own, takes any.
    same_team(None, None).unwrap();
    same_team(None, named("ABC")).unwrap();
    for other in [named("XYZ"), None] {
        let refused = same_team(named("ABC"), other.clone());
        assert!(
            matches!(&refused, Err(Error::CodeSignature(why)) if why.contains("team ABC")),
            "{other:?}: {refused:?}"
        );
    }
}

/// What `codesign` says of a signature is a team, or none, or neither,
/// which isn't none.
#[test]
fn who_signed_is_a_team_or_none_or_cant_be_told() {
    let signed = "Identifier=test.plays\nTeamIdentifier=ABC\nSealed Resources=none\n";
    assert_eq!(signer(true, signed), Ok(named("ABC")));
    assert_eq!(signer(true, "TeamIdentifier=not set\n"), Ok(None));
    let unsigned = "Plays.app: code object is not signed at all\n";
    assert_eq!(signer(false, unsigned), Ok(None));
    let unread = [
        (true, "Identifier=test.plays\n"),
        (true, ""),
        (false, ""),
        (false, signed),
        (false, "Plays.app: No such file or directory\n"),
    ];
    for (shown, said) in unread {
        assert_eq!(signer(shown, said), Err(said.trim().to_owned()), "{shown}");
    }
}

/// As `codesign` itself says it: an app that isn't signed, and one signed
/// by no team, are nobody's, and one that can't be read takes no update.
#[test]
fn an_app_whose_signature_cant_be_read_takes_no_update() {
    let scratch = Scratch::new();
    let staged = signed_staged(&scratch);
    let (install, update) = (staged.install.path(), staged.install.staging());
    assert_eq!(team(install).unwrap(), None, "not signed");
    assert_eq!(team(&update).unwrap(), None, "signed by no team");
    check_code_signature(install, &update).unwrap();
    let refused = check_code_signature(&scratch.join("gone"), &update);
    assert!(
        matches!(&refused, Err(Error::CodeSignature(why)) if why.contains("can't be read")),
        "{refused:?}"
    );
}
