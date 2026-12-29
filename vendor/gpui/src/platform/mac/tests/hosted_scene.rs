use super::*;
use crate::platform::mac::alone::alone;
use crate::{Bounds, Painter, black, fill, point, px};

/// The view, `width`x`height` points big.
fn hosted(width: f64, height: f64) -> HostedScene {
    let hosted = HostedScene::on_this_thread().unwrap();
    unsafe { NSView::setFrameSize(hosted.view, NSSize::new(width, height)) };
    hosted
}

/// A scene as big as the view, with a black square.
fn square(hosted: &HostedScene) -> ScenePainter {
    let mut painter = hosted.painter(hosted.size(), 1.);
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(10.), px(10.)));
    painter.paint_quad(fill(bounds, black()));
    painter
}

fn is_hidden(hosted: &HostedScene) -> bool {
    let hidden: BOOL = unsafe { msg_send![hosted.view, isHidden] };
    hidden == YES
}

#[test]
fn a_view_is_only_made_on_the_main_thread() {
    // Tests run on threads of their own.
    assert!(HostedScene::new().is_none());
}

#[test]
fn the_view_shows_from_its_first_scene_until_its_hidden() {
    if !alone(
        module_path!(),
        "the_view_shows_from_its_first_scene_until_its_hidden",
    ) {
        return;
    }
    let mut hosted = hosted(100., 60.);
    assert!(is_hidden(&hosted));
    let scene = square(&hosted);
    assert!(hosted.show(scene));
    assert!(!is_hidden(&hosted));
    assert_eq!(hosted.drawn, hosted.size());
    hosted.hide();
    assert!(is_hidden(&hosted));
    let scene = square(&hosted);
    assert!(hosted.show(scene));
    assert!(!is_hidden(&hosted), "again");
}

#[test]
fn a_view_without_a_size_shows_nothing() {
    if !alone(module_path!(), "a_view_without_a_size_shows_nothing") {
        return;
    }
    let mut hosted = hosted(0., 0.);
    let scene = square(&hosted);
    assert!(hosted.show(scene));
    assert!(is_hidden(&hosted));
}
