use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::testing;

/// Pairs with `pin` alone; another is wrong.
struct Takes(&'static str);

impl Pairing for Takes {
    fn finish(self: Box<Self>, pin: &str) -> Result<(), Error> {
        if pin == self.0 {
            Ok(())
        } else {
            Err(Error::Failed("the PIN was wrong".into()))
        }
    }
}

/// Gone before the PIN is checked.
struct Goes;

impl Pairing for Goes {
    fn finish(self: Box<Self>, _: &str) -> Result<(), Error> {
        Err(Error::Gone)
    }
}

fn taking(pin: &'static str) -> StartPairing {
    Arc::new(move || Ok(Box::new(Takes(pin))))
}

/// Pairing with what's called `name`, each step done before the call
/// that asks for it returns.
fn pairing_here(name: &str, start: StartPairing) -> Pairer {
    Pairer::start(name, start, Spawner::Here)
}

#[test]
fn it_shows_a_pin_and_pairs_with_the_one_typed() {
    let pairer = pairing_here("TV", taking("1234"));
    assert_eq!(pairer.step(), Step::Showing { wrong: None });
    pairer.check("1234".into());
    assert_eq!(pairer.step(), Step::Paired);
}

/// On threads of their own, as the app pairs, its steps go on as they're
/// done there: with a device whose name has a NUL, which a thread's name
/// can't, all the same.
#[test]
fn on_threads_of_its_own_it_pairs_with_a_device_whose_name_has_a_nul() {
    let pairer = Pairer::start("TV\0", taking("1234"), Spawner::Threads);
    testing::until(|| pairer.step() != Step::Asking);
    assert_eq!(pairer.step(), Step::Showing { wrong: None });
    pairer.check("1234".into());
    testing::until(|| pairer.step() != Step::Checking);
    assert_eq!(pairer.step(), Step::Paired);
}

#[test]
fn a_wrong_pin_has_it_show_another_saying_why() {
    let started = Arc::new(AtomicUsize::new(0));
    let start: StartPairing = {
        let started = Arc::clone(&started);
        Arc::new(move || {
            started.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Takes("1234")))
        })
    };
    let pairer = pairing_here("TV", start);
    assert_eq!(pairer.step(), Step::Showing { wrong: None });
    pairer.check("0000".into());
    let wrong = Step::Showing {
        wrong: Some("the PIN was wrong".into()),
    };
    assert_eq!(pairer.step(), wrong);
    assert_eq!(started.load(Ordering::SeqCst), 2, "it showed another");
    pairer.check("1234".into());
    assert_eq!(pairer.step(), Step::Paired);
    pairer.check("1234".into());
    assert_eq!(
        started.load(Ordering::SeqCst),
        2,
        "nothing more once paired"
    );
}

#[test]
fn it_cant_be_paired_with_once_gone_or_when_it_shows_no_pin() {
    let pairer = pairing_here("TV", Arc::new(|| Ok(Box::new(Goes))));
    assert_eq!(pairer.step(), Step::Showing { wrong: None });
    pairer.check("1234".into());
    assert_eq!(pairer.step(), Step::Failed(Error::Gone.to_string()));

    let pairer = pairing_here("TV", Arc::new(|| Err(Error::Failed("no".into()))));
    let failed = Step::Failed("no".into());
    assert_eq!(pairer.step(), failed);
    pairer.check("1234".into());
    assert_eq!(
        pairer.step(),
        failed,
        "no PIN is checked but while it shows one"
    );
}

#[test]
fn it_says_how_it_goes_and_which_is_a_failure() {
    let says = |step: Step| step.message("TV", Asks::Pin);
    assert_eq!(says(Step::Asking), ("Asking TV for a PIN…".into(), false));
    assert_eq!(
        says(Step::Showing { wrong: None }),
        ("Enter the PIN TV shows.".into(), false)
    );
    assert_eq!(
        says(Step::Showing {
            wrong: Some("the PIN was wrong".into())
        }),
        (
            "The PIN was wrong. Enter the new PIN TV shows.".into(),
            true
        )
    );
    assert_eq!(says(Step::Checking), ("Pairing with TV…".into(), false));
    assert_eq!(says(Step::Paired), ("Pairing with TV…".into(), false));
    assert_eq!(
        says(Step::Failed("it can't be reached".into())),
        ("Can't pair with TV: it can't be reached".into(), true)
    );
    assert!(Step::Paired.is_over() && Step::Failed(String::new()).is_over());
    assert!(!Step::Checking.is_over());
}

#[test]
fn asking_for_a_password_it_says_so() {
    let says = |step: Step| step.message("TV", Asks::Password);
    assert_eq!(says(Step::Asking), ("Connecting to TV…".into(), false));
    assert_eq!(
        says(Step::Showing { wrong: None }),
        ("Enter the password for TV.".into(), false)
    );
    assert_eq!(
        says(Step::Showing {
            wrong: Some("pairing failed: the password is wrong".into())
        }),
        (
            "Pairing failed: the password is wrong. Enter the password for TV.".into(),
            true
        )
    );
    assert_eq!(
        says(Step::Checking),
        ("Checking the password with TV…".into(), false)
    );
    assert_eq!(
        says(Step::Failed("it can't be reached".into())),
        ("Can't pair with TV: it can't be reached".into(), true)
    );
}
