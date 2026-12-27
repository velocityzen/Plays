use std::sync::Arc;

use gpui::{Background, Bounds, ContentTransform, Pixels, Upscaling, Video, Window};

use media::hdr::ToneMapping;
use media::picture::Frame;
use media::player::Player;
use media::player::os::PlayerFeed;

/// The source of the frames of a video, for the layer that shows them.
pub type Feed = Arc<PlayerFeed>;

/// Returns the source of the frames of `player`.
pub fn feed(player: &Player) -> Feed {
    player.feed()
}

/// Draws `frame` at `shown`, with HDR tone mapped as `tone` says and scaled up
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
    tone: ToneMapping,
    content: ContentTransform,
    upscaling: Upscaling,
    under: Option<Background>,
    feed: &Feed,
) {
    let (image_buffer, look) = feed.for_drawing(&frame, tone);
    let feed = feed.clone();
    let video = Video { feed, under };
    window.paint_video(shown, image_buffer, look, content, upscaling, video);
}
