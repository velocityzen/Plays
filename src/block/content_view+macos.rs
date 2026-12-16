use std::sync::Arc;

use gpui::{Background, Bounds, ContentTransform, Pixels, Upscaling, Video, Window};

use crate::media::hdr::ToneMapping;
use crate::media::picture::Frame;
use crate::media::player::Player;
use crate::media::player::os::PlayerFeed;

/// Where a player's frames come from for its video's layer.
pub type Feed = Arc<PlayerFeed>;

/// Where `player`'s frames come from for its video's layer.
pub fn feed(player: &Player) -> Feed {
    player.feed()
}

/// `frame` drawn at `shown`, its surface as it is, HDR tone mapped as
/// `tone` says, scaled up as `upscaling` says, over `under` where it has
/// alpha: in a layer of its own, drawn off the main thread from `feed` as
/// each frame comes due, where the window can (`Window::paint_video`).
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
