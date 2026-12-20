//! Plays: frames asking for drawables as the screen lets them go, with
//! the test as the thread asking, and the thread asking itself.

use super::*;
use objc::{msg_send, sel, sel_impl};

/// One asking with the test as its thread: the test takes its asks and
/// gives its answers. With no thread to ask, the frame asks itself, and
/// gets `own`.
fn asker(
    own: Option<u32>,
) -> (
    DrawableAsker<u32>,
    mpsc::Receiver<()>,
    mpsc::Sender<Option<u32>>,
) {
    let (asks, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let drawables = DrawableAsker {
        ask: Arc::new(move || own),
        asks,
        answers,
        asked: false,
    };
    (drawables, asked, answer)
}

/// How many asks have come since last counted.
fn asks(asked: &mpsc::Receiver<()>) -> usize {
    asked.try_iter().count()
}

/// A frame asks once, and gets the drawable it's answered with, or none,
/// the layer failing to make one.
#[test]
fn a_frame_gets_the_drawable_its_ask_is_answered_with() {
    let (mut drawables, asked, answer) = asker(None);
    answer.send(Some(1)).unwrap();
    assert_eq!(drawables.next().ok(), Some(Some(1)));
    assert_eq!(asks(&asked), 1);
    answer.send(None).unwrap();
    assert_eq!(drawables.next().ok(), Some(None));
    assert_eq!(asks(&asked), 1);
}

/// While the screen lets no drawable go, a frame is late once it has
/// waited, and those after it are late without asking again, till one
/// comes.
#[test]
fn a_frame_unanswered_in_time_is_late_and_those_after_it_too() {
    let (mut drawables, asked, _answer) = asker(None);
    assert!(matches!(drawables.next(), Err(Late)));
    assert_eq!(asks(&asked), 1);
    assert!(matches!(drawables.next(), Err(Late)));
    assert!(matches!(drawables.next(), Err(Late)));
    assert_eq!(asks(&asked), 0);
}

/// The drawable that comes after its frame was left out is let go, as it
/// may be for another size, and the next frame asks for one of its own.
#[test]
fn a_drawable_for_a_frame_left_out_is_let_go() {
    let (mut drawables, asked, answer) = asker(None);
    assert!(matches!(drawables.next(), Err(Late)));
    assert_eq!(asks(&asked), 1);
    answer.send(Some(1)).unwrap();
    answer.send(Some(2)).unwrap();
    assert_eq!(drawables.next().ok(), Some(Some(2)));
    assert_eq!(asks(&asked), 1);
}

/// With no thread to take its ask, a frame asks itself, as gpui did.
#[test]
fn with_no_thread_to_ask_a_frame_asks_itself() {
    let (mut drawables, asked, _answer) = asker(Some(7));
    drop(asked);
    assert_eq!(drawables.next().ok(), Some(Some(7)));
}

/// With the thread gone before it answers, a frame asks itself.
#[test]
fn with_the_thread_gone_unanswered_a_frame_asks_itself() {
    let (mut drawables, asked, answer) = asker(Some(7));
    drop(answer);
    assert_eq!(drawables.next().ok(), Some(Some(7)));
    assert_eq!(asks(&asked), 1);
}

/// The thread asking answers each ask with what it's given, asked on a
/// thread of its own, named for it.
#[test]
fn the_thread_answers_each_ask_on_a_thread_of_its_own() {
    let drawables = DrawableAsker::new(|| std::thread::current().name().map(str::to_owned));
    for _ in 0..2 {
        drawables.asks.send(()).unwrap();
        let answer = drawables.answers.recv().unwrap();
        assert_eq!(answer.as_deref(), Some("drawables"));
    }
}

/// The thread asking ends with the renderer, and lets go of what it asks
/// with.
#[test]
fn asking_ends_with_the_renderer() {
    let (alive, ended) = mpsc::channel::<()>();
    let drawables = DrawableAsker::new(move || {
        let _alive = &alive;
        None::<u32>
    });
    drop(drawables);
    assert!(ended.recv().is_err());
}

/// A renderer's first frame asks the thread, in time or not.
#[test]
fn a_renderers_first_frame_asks() {
    let (call, calls) = mpsc::channel();
    let mut drawables = DrawableAsker::new(move || {
        call.send(()).unwrap();
        Some(1)
    });
    let _ = drawables.next();
    drop(drawables);
    assert!(calls.recv().is_ok());
}

/// A layer's drawables are asked of it, of the size it draws at.
#[test]
fn a_layers_drawables_are_asked_of_it() {
    let Some(device) = metal::Device::system_default() else {
        eprintln!("skipped: no GPU here");
        return;
    };
    let layer = super::super::window_layer(&device);
    let size = cocoa::foundation::NSSize {
        width: 4.,
        height: 2.,
    };
    unsafe {
        let _: () = msg_send![&*layer, setDrawableSize: size];
    }
    let drawables = DrawableAsker::for_layer(layer);
    drawables.asks.send(()).unwrap();
    let drawable = drawables.answers.recv().unwrap().expect("a drawable");
    let texture = drawable.texture();
    assert_eq!((texture.width(), texture.height()), (4, 2));
}
