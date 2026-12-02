use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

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

/// Whether `pairer` comes to a step `wanted` takes, within a while.
fn comes_to(pairer: &Pairer, wanted: impl Fn(&Step) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if wanted(&pairer.step()) {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    false
}

fn showing(step: &Step) -> bool {
    matches!(step, Step::Showing { .. })
}

#[test]
fn it_shows_a_pin_and_pairs_with_the_one_typed() {
    let pairer = Pairer::start("TV", taking("1234"));
    assert!(
        comes_to(&pairer, |step| *step == Step::Showing { wrong: None }),
        "{:?}",
        pairer.step()
    );
    pairer.check("1234".into());
    assert!(comes_to(&pairer, |step| *step == Step::Paired));
}

/// A device's name, which whoever runs it picks, can have a NUL, which a
/// thread's name can't: it's paired with all the same.
#[test]
fn a_device_whose_name_has_a_nul_is_paired_with() {
    let pairer = Pairer::start("TV\0", taking("1234"));
    assert!(comes_to(&pairer, showing), "{:?}", pairer.step());
    pairer.check("1234".into());
    assert!(comes_to(&pairer, |step| *step == Step::Paired));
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
    let pairer = Pairer::start("TV", start);
    assert!(comes_to(&pairer, showing));
    pairer.check("0000".into());
    let wrong = Step::Showing {
        wrong: Some("the PIN was wrong".into()),
    };
    assert!(
        comes_to(&pairer, |step| *step == wrong),
        "{:?}",
        pairer.step()
    );
    assert_eq!(started.load(Ordering::SeqCst), 2, "it showed another");
    pairer.check("1234".into());
    assert!(comes_to(&pairer, |step| *step == Step::Paired));
}

#[test]
fn it_cant_be_paired_with_once_gone_or_when_it_shows_no_pin() {
    let pairer = Pairer::start("TV", Arc::new(|| Ok(Box::new(Goes))));
    assert!(comes_to(&pairer, showing));
    pairer.check("1234".into());
    let gone = Step::Failed(Error::Gone.to_string());
    assert!(
        comes_to(&pairer, |step| *step == gone),
        "{:?}",
        pairer.step()
    );

    let pairer = Pairer::start("TV", Arc::new(|| Err(Error::Failed("no".into()))));
    let failed = Step::Failed("no".into());
    assert!(comes_to(&pairer, |step| *step == failed));
    pairer.check("1234".into());
    assert_eq!(
        pairer.step(),
        failed,
        "no PIN is checked but while it shows one"
    );
}

#[test]
fn it_says_how_it_goes_and_which_is_a_failure() {
    let says = |step: Step| step.says("TV");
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
