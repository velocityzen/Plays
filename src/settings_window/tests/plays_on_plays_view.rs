use gpui::{TestAppContext, VisualTestContext};
use pairing::Controller;
use peers::fake::{Fake, paired_with};
use peers::{Capabilities, Codec};

use super::*;
use crate::cast::fake::FakeTarget;
use crate::cast::plays::PlaysTarget;
use crate::cast::spawner::Spawner;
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
        let plays = |_| {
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

#[gpui::test]
fn its_switches_set_receiving_and_looking_and_it_shows_what_it_tells(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    assert!(text_in(&mut settings, "plays-told").contains("Shown once other Plays can cast here"));

    click(&mut settings, "plays-receive");
    assert!(casting(&mut settings).receive);
    wait_until(&mut settings, |cx| {
        cx.update(|cx| Receiving::advertised_capabilities(cx).is_some())
    });
    settings.run_until_parked();
    let said =
        settings.update(|_, cx| plays::describe(&Receiving::advertised_capabilities(cx).unwrap()));
    let shown = text_in(&mut settings, "plays-told");
    assert!(shown.contains(&said), "{shown:?} says {said:?}");
    click(&mut settings, "plays-receive");
    assert!(!casting(&mut settings).receive);
    settings.run_until_parked();
    assert!(text_in(&mut settings, "plays-told").contains("Shown once"));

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
fn it_says_why_other_plays_cant_cast_here(cx: &mut TestAppContext) {
    use crate::cast::pairings::tests::TestKeys;

    let folder = Folder::for_test("settings-receiving-locked");
    let keys = Arc::new(TestKeys::default());
    let kept = || crate::receiving::Kept::load(&folder, Some(keys.clone()));
    kept().identity().unwrap();
    *keys.locked.lock() = true;
    let (mut cx, mut settings) = pane(cx);
    cx.update(|_, cx| Receiving::keep_in(kept(), cx));
    click(&mut settings, "plays-receive");
    wait_until(&mut settings, |cx| {
        cx.update(|cx| Receiving::failure(cx).is_some())
    });
    settings.run_until_parked();
    let shown = text_in(&mut settings, "plays-told");
    assert!(shown.contains("the keychain is locked"), "{shown}");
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
        kept.keep(
            &Controller {
                id: "SENDER-1".into(),
                key: [1; 32],
            },
            Some("Den"),
        );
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

/// As what pairing with other Plays left changes by itself, as when
/// another Plays forgets this one, the pane is drawn again.
#[gpui::test]
fn it_is_drawn_again_as_another_plays_forgets_this_one(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    let (_, mut settings) = pane(cx);
    let fake = Fake::start();
    let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
    let den = fake.receiver().id().to_owned();
    pairings.keep(&den, "Den", &paired_with(&fake));
    settings.update(|_, cx| cx.set_global(AppPlaysPairings(Arc::clone(&pairings))));
    let view = settings.update(|window, _| window.root::<SettingsView>().flatten().unwrap());
    let told = Rc::new(Cell::new(0));
    let _counted = settings.update(|_, cx| {
        let told = told.clone();
        cx.observe(&view, move |_, _| told.set(told.get() + 1))
    });
    settings.run_until_parked();
    told.set(0);
    settings.update(|_, cx| plays::forgotten_by(&den, cx));
    settings.run_until_parked();
    assert!(pairings.paired(&den).is_none());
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
fn a_plays_paired_with_is_forgotten_there_too_and_asks_for_its_pin_again(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    let fake = Fake::start();
    // The other Plays told on this thread, at once.
    let pairings = PlaysPairings::load(&Folder::default(), None).deleting_by(Spawner::Here);
    let pairings = Arc::new(pairings);
    settings.update(|_, cx| cx.set_global(AppPlaysPairings(Arc::clone(&pairings))));
    let id = fake.receiver().id().to_owned();
    pairings.keep(&id, "Den", &paired_with(&fake));
    let this = fake.played().paired[0].id.clone();
    let found = PlaysTarget::with(
        vec![fake.peer("Den", Capabilities::default())],
        Arc::clone(&pairings),
    );
    settings.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(found)])));
    settings.update(|window, _| window.refresh());
    settings.run_until_parked();
    assert!(shows(&mut settings, "forget-plays-Den"));

    testing::scroll_to(&mut settings, "forget-plays-Den");
    click(&mut settings, "forget-plays-Den");
    assert!(pairings.paired(&id).is_none(), "it asks for its PIN again");
    assert!(
        fake.receiver().paired().is_empty(),
        "forgot this one there too"
    );
    let played = fake.wait_until(|played| !played.forgotten.is_empty());
    assert_eq!(played.forgotten, [this]);
    drop(played);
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
        let tv = |_| {
            let target = FakeTarget::default();
            target.add("Den TV", Shows::Video);
            Ok(Arc::new(target) as Arc<dyn Target>)
        };
        let plays = move |_| {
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

/// The blue of PlayCast's icon, as its glyph is PlayCast's.
#[test]
fn it_has_the_color_of_playcasts_icon() {
    assert_eq!(PlaysOnPlaysPane.color(), ui::theme::system::light::BLUE);
}

#[gpui::test]
fn on_macos_it_says_that_the_firewall_asks_once(cx: &mut TestAppContext) {
    let (_, mut settings) = pane(cx);
    let mac = cfg!(target_os = "macos");
    let said = text_in(&mut settings, "plays-receive-row");
    assert!(said.contains("PIN"), "{said:?}");
    assert_eq!(said.contains("incoming connections"), mac, "{said:?}");

    press(&mut settings, "secondary-f");
    settings.simulate_input("firewall");
    settings.run_until_parked();
    assert_eq!(shows(&mut settings, "pane-Plays on Plays"), mac);
}

/// The pane is listed with PlayCast's glyph, which the app has built in.
#[gpui::test]
fn the_pane_is_listed_with_playcasts_glyph(cx: &mut TestAppContext) {
    use gpui::AssetSource;

    let (_, mut settings) = pane(cx);
    let row = testing::find(&mut settings, "pane-Plays on Plays");
    let drawn: Vec<_> = ui::testing::icons(&mut settings)
        .into_iter()
        .filter(|(_, bounds, _)| row.contains(&bounds.center()))
        .map(|(path, _, _)| path.to_string())
        .collect();
    assert_eq!(drawn, ["icons/playcast.svg"]);
    let built_in = crate::assets::Assets.load("icons/playcast.svg").unwrap();
    assert!(built_in.is_some_and(|svg| svg.starts_with(b"<svg")));
}
