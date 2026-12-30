use std::sync::Arc;

use gpui::{Background, Bounds, ContentTransform, Pixels, Upscaling, Video, Window};

use media::picture::{Frame, Look};
use media::player::Player;
use media::player::os::PlayerFeed;

/// The source of the frames of a video, for the layer that shows them.
pub type Feed = Arc<PlayerFeed>;

/// Returns the source of the frames of `player`.
pub fn feed(player: &Player) -> Feed {
    player.feed()
}

/// Draws `frame` at `shown`, with the gamma and the tone mapping of `look`, and scaled up
/// as `upscaling` says.
///
/// If the window supports it, the video has a layer of its own
/// (`Window::paint_video`). Later frames then come from `feed`, and are drawn
/// outside the main thread. `under` is the background behind transparent parts
/// of the frame.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    window: &mut Window,
    shown: Bounds<Pixels>,
    frame: Frame,
    look: Look,
    content: ContentTransform,
    upscaling: Upscaling,
    under: Option<Background>,
    feed: &Feed,
) {
    let (image_buffer, look) = feed.for_drawing(&frame, look);
    let feed = feed.clone();
    let video = Video { feed, under };
    window.paint_video(shown, image_buffer, look, content, upscaling, video);
}
