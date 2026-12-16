use gpui::{TestAppContext, VisualTestContext};
use hegel::generators as gs;
use pairing::Controller;
use peers::fake::{Fake, paired_with};
use peers::{Capabilities, Codec};

use super::*;
use crate::cast::fake::FakeTarget;
use crate::cast::plays::PlaysTarget;
use crate::cast::{Looker, PlaysPairings, Shows, Target};
use crate::files::Folder;
use crate::settings::Save;
use crate::testing::{self, click, open_settings, press, shows, wait_until};

/// The text drawn in what `selector` tags, a line each, as it reads.
fn text_in(cx: &mut VisualTestContext, selector: &'static str) -> String {
    let Some(bounds) = cx.debug_bounds(selector) else {
        return String::new();
    };
    testing::painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name's field: what's typed, and what it shows while nothing is.
fn name_field(cx: &mut VisualTestContext) -> (String, String) {
    cx.update(|window, cx| {
        let view = window.root::<SettingsView>().flatten().unwrap();
        let view = view.read(cx);
        let input = view.receive_name.as_ref().unwrap().input.read(cx);
        (input.text().to_owned(), input.placeholder().to_owned())
    })
}

/// Settings on Plays on Plays, in an app that looks for other Plays, of
/// which it finds none.
fn pane(cx: &mut TestAppContext) -> (VisualTestContext, VisualTestContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        let plays = || {
            let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
            Ok(Arc::new(PlaysTarget::with(Vec::new(), pairings)) as Arc<dyn Target>)
        };
        cx.set_global(Casting::new(vec![Looker::new(Protocol::Plays, plays)]));
        Casting::watch(cx);
    });
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Plays on Plays");
    (cx, settings)
}

fn casting(cx: &mut VisualTestContext) -> crate::settings::CastingSettings {
    cx.update(|_, cx| cx.global::<Settings>().casting.clone())
}

#[test]
fn a_name_typed_is_fitted_as_settings_take_it() {
    assert_eq!(fitted("  Den  "), "Den");
    assert_eq!(fitted("Den\tTV"), "DenTV", "no control characters");
    assert_eq!(fitted("\u{1f} Den"), "Den", "trimmed of what's left");
    assert_eq!(fitted(""), "");
    assert_eq!(
        fitted(&"a".repeat(64)),
        "a".repeat(63),
        "as long as a name is"
    );
    let long = "é".repeat(40);
    let cut = fitted(&long);
    assert_eq!(cut.len(), 62, "at a character's end");
    assert_eq!(
        fitted(&format!("{} x", "a".repeat(62))),
        "a".repeat(62),
        "and trimmed"
    );
}

/// A name fitted once is fitted: fitting it again keeps it as it is.
#[hegel::test(test_cases = 300)]
fn a_name_fitted_is_fitted_again_as_it_is(tc: hegel::TestCase) {
    let name = fitted(&tc.draw(gs::text().max_size(120)));
    assert_eq!(fitted(&name), name);
}

/// Whatever is typed, fitted, Settings take as it is.
#[hegel::test(test_cases = 300)]
fn whatever_is_typed_fitted_is_a_name_settings_take_as_it_is(tc: hegel::TestCase) {
    let typed: String = tc.draw(gs::text().max_size(120));
    let name = fitted(&typed);
    let field = fields::find("casting.receive_name", &[]).unwrap();
    let taken = fields::with(&Settings::default(), &field, serde_json::json!(name), &[]);
    assert_eq!(taken.map(|s| s.casting.receive_name), Ok(name));
}

#[gpui::test]
fn its_switches_set_receiving_and_looking_and_it_shows_what_it_tells(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    assert!(text_in(&mut settings, "plays-told").contains("Told once other Plays can cast here."));

    click(&mut settings, "plays-receive");
    assert!(casting(&mut settings).receive);
    wait_until(&mut settings, |cx| {
        cx.update(|cx| Receiving::told(cx).is_some())
    });
    settings.run_until_parked();
    let said = settings.update(|_, cx| plays::said(&Receiving::told(cx).unwrap()));
    let shown = text_in(&mut settings, "plays-told");
    assert!(shown.contains(&said), "{shown:?} says {said:?}");
    click(&mut settings, "plays-receive");
    assert!(!casting(&mut settings).receive);
    settings.run_until_parked();
    assert!(text_in(&mut settings, "plays-told").contains("Told once"));

    assert!(casting(&mut settings).looks_with(Protocol::Plays));
    testing::scroll_to(&mut settings, "look-with-Plays");
    click(&mut settings, "look-with-Plays");
    assert!(!casting(&mut settings).looks_with(Protocol::Plays));
    assert!(shows(&mut settings, "plays-not-looking"));
    testing::scroll_to(&mut settings, "look-with-Plays");
    click(&mut settings, "look-with-Plays");
    assert!(casting(&mut settings).looks_with(Protocol::Plays));
}

#[gpui::test]
fn a_name_typed_is_taken_by_return_or_leaving_it_and_none_is_this_computers(
    cx: &mut TestAppContext,
) {
    let (_, mut settings) = pane(cx);
    let computer = crate::cast::computer::name();
    assert_eq!(name_field(&mut settings), (String::new(), computer.clone()));

    click(&mut settings, "plays-receive-name");
    settings.simulate_input("  Den ");
    assert_eq!(casting(&mut settings).receive_name, "", "not as it's typed");
    press(&mut settings, "enter");
    assert_eq!(casting(&mut settings).receive_name, "Den");

    press(&mut settings, "secondary-a");
    press(&mut settings, "backspace");
    settings.simulate_input("Studio");
    press(&mut settings, "tab");
    // gpui tells of focus leaving as it draws next.
    testing::painted(&mut settings);
    settings.run_until_parked();
    assert_eq!(
        casting(&mut settings).receive_name,
        "Studio",
        "on leaving it"
    );

    // Set elsewhere, it shows here.
    settings.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.casting.receive_name = String::new())
    });
    settings.run_until_parked();
    assert_eq!(name_field(&mut settings), (String::new(), computer));
}

#[gpui::test]
fn a_sender_forgotten_goes_and_pairs_again(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    assert!(!shows(&mut settings, "forget-sender-Den"), "none yet");
    settings.update(|_, cx| {
        let kept = Receiving::kept(cx);
        kept.keep(&Controller {
            id: "SENDER-1".into(),
            key: [1; 32],
        });
        kept.connected("SENDER-1", "Den");
        // As pairing has it, receiving changed.
        cx.update_global::<Receiving, _>(|_, _| {});
    });
    settings.run_until_parked();
    assert!(shows(&mut settings, "forget-sender-Den"));
    click(&mut settings, "forget-sender-Den");
    assert!(settings.update(|_, cx| Receiving::senders(cx)).is_empty());
    assert!(!shows(&mut settings, "forget-sender-Den"), "it goes");
}

/// As what receiving keeps changes, as when a sender pairs, the pane is
/// drawn again.
#[gpui::test]
fn it_is_drawn_again_as_what_receiving_keeps_changes(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    let (_, mut settings) = pane(cx);
    let view = settings.update(|window, _| window.root::<SettingsView>().flatten().unwrap());
    let told = Rc::new(Cell::new(0));
    let _counted = settings.update(|_, cx| {
        let told = told.clone();
        cx.observe(&view, move |_, _| told.set(told.get() + 1))
    });
    settings.run_until_parked();
    told.set(0);
    settings.update(|_, cx| cx.update_global::<Receiving, _>(|_, _| {}));
    settings.run_until_parked();
    assert!(told.get() > 0, "not drawn again");
}

#[gpui::test]
fn other_plays_found_show_what_they_can_do_and_those_gone_go(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    let fake = Fake::start();
    let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
    let able = Capabilities {
        decodes: [Codec::Hevc].into(),
        screen: Some((3840, 2160)),
        ..Capabilities::default()
    };
    let target = PlaysTarget::with(vec![fake.peer("Den", able)], Arc::clone(&pairings));
    settings.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(target)])));
    settings.run_until_parked();
    assert_eq!(
        text_in(&mut settings, "found-plays-Den"),
        "Den HEVC · 3840×2160"
    );

    let none = PlaysTarget::with(Vec::new(), pairings);
    settings.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(none)])));
    settings.run_until_parked();
    assert!(!shows(&mut settings, "found-plays-Den"), "gone");
    assert!(shows(&mut settings, "plays-none-yet"));
}

#[gpui::test]
fn a_plays_paired_with_is_forgotten_and_asks_for_its_pin_again(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    let fake = Fake::start();
    let pairings = settings.update(|_, cx| Arc::clone(&cx.global::<AppPlaysPairings>().0));
    let id = fake.receiver().id().to_owned();
    pairings.keep(&id, "Den", &paired_with(&fake));
    settings.update(|window, _| window.refresh());
    settings.run_until_parked();
    assert!(shows(&mut settings, "forget-plays-Den"));

    testing::scroll_to(&mut settings, "forget-plays-Den");
    click(&mut settings, "forget-plays-Den");
    assert!(pairings.paired(&id).is_none(), "it asks for its PIN again");
    let target = PlaysTarget::with(vec![fake.peer("Den", Capabilities::default())], pairings);
    let device = target.devices().remove(0);
    assert!(matches!(
        target.connect(&device).map(drop),
        Err(crate::cast::target::Error::NeedsPin)
    ));
    assert!(!shows(&mut settings, "forget-plays-Den"), "it goes");
}

#[gpui::test]
fn the_search_finds_its_rows_and_casting_lists_no_plays(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    let fake = Fake::start();
    let den = fake.peer("Den", Capabilities::default());
    settings.update(|_, cx| {
        let tv = || {
            let target = FakeTarget::default();
            target.add("Den TV", Shows::Video);
            Ok(Arc::new(target) as Arc<dyn Target>)
        };
        let plays = move || {
            let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
            Ok(Arc::new(PlaysTarget::with(vec![den.clone()], pairings)) as Arc<dyn Target>)
        };
        cx.set_global(Casting::new(vec![
            Looker::new(Protocol::Fake, tv),
            Looker::new(Protocol::Plays, plays),
        ]));
        Casting::watch(cx);
    });
    settings.run_until_parked();
    assert!(shows(&mut settings, "found-plays-Den"));
    assert!(
        !shows(&mut settings, "found-plays-Den TV"),
        "other Plays only"
    );
    for typed in ["cast here", "name", "other plays"] {
        press(&mut settings, "escape");
        press(&mut settings, "secondary-f");
        settings.simulate_input(typed);
        settings.run_until_parked();
        assert!(
            shows(&mut settings, "pane-Plays on Plays"),
            "{typed} finds the pane"
        );
    }
    press(&mut settings, "escape");
    click(&mut settings, "pane-Casting");
    assert!(shows(&mut settings, "look-with-Fake"));
    assert!(shows(&mut settings, "found-Fake-Den TV"));
    assert!(!shows(&mut settings, "look-with-Plays"), "its own pane's");
    assert!(!shows(&mut settings, "found-Plays-Den"));
}
