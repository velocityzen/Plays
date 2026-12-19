use super::*;
use std::time::Instant;

/// Plays: a screen letting the drawables `free` names go, one an ask,
/// holding asks until then.
fn screen() -> (mpsc::Sender<u32>, DrawableAsker<u32>) {
    let (free, freed) = mpsc::channel();
    let freed = Mutex::new(freed);
    (free, DrawableAsker::new(move || freed.lock().recv().ok()))
}

/// Plays: the next drawable, waiting out frames that are late.
fn answered(drawables: &mut DrawableAsker<u32>) -> Option<u32> {
    let given_up = Instant::now() + Duration::from_secs(1);
    loop {
        if let Ok(drawable) = drawables.next() {
            return drawable;
        }
        assert!(Instant::now() < given_up, "no drawable");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Plays: while the screen takes no frames, a frame waits for a
/// drawable no longer than `DRAWABLE_WAIT`, and those after it not at
/// all, until one comes.
#[test]
fn frames_are_late_rather_than_wait_for_the_screen() {
    let (free, mut drawables) = screen();
    free.send(1).unwrap();
    assert_eq!(drawables.next().ok(), Some(Some(1)));

    let asked = Instant::now();
    assert!(drawables.next().is_err());
    let waited = asked.elapsed();
    assert!(waited >= DRAWABLE_WAIT && waited < DRAWABLE_WAIT * 4);
    let asked = Instant::now();
    assert!(drawables.next().is_err());
    assert!(asked.elapsed() < DRAWABLE_WAIT / 2);
}

/// Plays: a drawable that comes after its frame was left out is let
/// go, and the next frame gets one of its own.
#[test]
fn a_drawable_for_a_frame_left_out_is_let_go() {
    let (free, mut drawables) = screen();
    assert!(drawables.next().is_err());
    free.send(1).unwrap();
    free.send(2).unwrap();
    assert_eq!(answered(&mut drawables), Some(2));
}

/// Plays: the thread asking ends with the renderer.
#[test]
fn asking_ends_with_the_renderer() {
    let (free, drawables) = screen();
    drop(drawables);
    let given_up = Instant::now() + Duration::from_secs(1);
    while free.send(0).is_ok() {
        assert!(Instant::now() < given_up, "still asking");
        std::thread::sleep(Duration::from_millis(1));
    }
}
