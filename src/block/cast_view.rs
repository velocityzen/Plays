//! The cast button's menu, which says where a block plays. Play Video On:
//! the screens, with more than one, to put the window full screen on, as
//! Video → Output Device does on macOS, and the devices that show video.
//! Play Audio On: with more than one audio output, those the block can
//! play its sound through instead of the app's, as Audio → Block Output
//! Device does (the only place to pick them on Linux, which has no menu
//! bar), and the speakers to cast its sound to. While it casts its
//! picture, what fills the block says where it plays.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Corner, Div, ElementId, MouseDownEvent, Window, div,
};

use super::block::Block;
use super::block_view::BlockView;
use super::cast::cast_to;
use super::controls_view::BlockControlsView;
use crate::api::commands::{output, window as windows};
use crate::app::{AudioEngine, airplay_id, output_kind};
use crate::cast::{Casting, Device, Phase, Protocol, Shows};
use crate::media::decoder::MediaInfo;
use crate::media::output::DeviceInfo;
use crate::screens::{self, Screen};
use crate::settings::{AudioDevice, Settings};
use crate::ui::components::{Button, Icon, MenuRow, Panel, Popover};
use crate::ui::theme::Theme;
use crate::ui::theme::player::{CAST_MENU_WIDTH, ERROR_MAX_WIDTH, PIP_ICON, TRACK_MENU_OFFSET};
use crate::ui::theme::text::TextStyle;

/// What a Bluetooth output says it is.
const BLUETOOTH: &str = "Bluetooth";
/// What the speakers of the screen a block's window follows say.
const FOLLOWS_SCREEN: &str = "Follows the screen";

impl BlockView {
    /// Close the menu, and cast to `device` (`cast.to`), or play here again
    /// (`cast.stop`).
    fn send_cast(&mut self, device: Option<&Device>, cx: &mut Context<Self>) {
        self.controls.cast_menu.set_open(false, cx);
        cx.notify();
        self.send_run(cast_to(device), cx);
    }

    /// What fills the block while it casts: where it plays, how the media
    /// gets there, what stays here, and a button to play it here again.
    pub(super) fn render_cast(
        &self,
        block: &Block,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let cast = block
            .playback
            .cast
            .as_ref()
            .filter(|cast| !cast.picture_here)?;
        let device = cast.link.device();
        let phase = cast.link.phase();
        let (line, detail) = match &phase {
            Phase::On { serves, .. } => (
                format!("Playing on {}", device.name),
                Some(format!("{} · {serves}", device.kind)),
            ),
            _ => (format!("Connecting to {}…", device.name), None),
        };
        let stays = block.stays_here(&phase, cx);
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .max_w(ERROR_MAX_WIDTH)
                .px_4()
                .text_center()
                .child(Icon::new("cast").size(PIP_ICON).color(theme.text_muted))
                .child(div().text_sm().text_color(theme.text).child(line))
                .when_some(detail, |this, detail| {
                    this.child(div().text_xs().text_color(theme.text_muted).child(detail))
                })
                .children(
                    stays
                        .into_iter()
                        .map(|line| div().text_xs().text_color(theme.text_muted).child(line)),
                )
                .child(
                    Button::new("play-here", "Play Here")
                        .mt_1()
                        .on_click(cx.listener(|this, _, _, cx| this.send_cast(None, cx))),
                )
                .into_any_element(),
        )
    }
}

impl BlockControlsView {
    /// The cast button, while there are screens, devices or outputs to
    /// play the block on, and the menu of them it opens. It's lit while the
    /// block plays elsewhere (`plays_elsewhere`).
    pub(super) fn render_cast_button(
        &self,
        block: &Block,
        info: Option<&MediaInfo>,
        theme: &Theme,
        window: &Window,
        cx: &Context<BlockView>,
    ) -> Option<AnyElement> {
        let choices = choices(block, info, window, cx);
        if choices.is_empty() {
            return None;
        }
        let button = Button::icon("cast", "cast")
            .overlay()
            // Not over its menu.
            .when(!self.cast_menu.is_open(), |button| {
                button.tooltip("Play On")
            })
            .selected(block.plays_elsewhere(cx))
            .on_click(cx.listener(|this, _, _, cx| {
                let open = !this.controls.cast_menu.is_open();
                this.controls.cast_menu.set_open(open, cx);
                // As Linux doesn't say when outputs come and go.
                if open {
                    AudioEngine::list_devices(cx);
                }
                cx.notify();
            }));
        Some(
            Popover::new("cast-backdrop", button)
                .anchor(Corner::BottomRight, TRACK_MENU_OFFSET)
                .when(self.cast_menu.drawn(), |this| {
                    this.menu(render_cast_menu(block, choices, theme, cx), self.cast_menu)
                })
                .on_dismiss(cx.listener(close_cast_menu))
                .into_any_element(),
        )
    }
}

/// What `block`'s menu lists, as things are now.
fn choices(block: &Block, info: Option<&MediaInfo>, window: &Window, cx: &App) -> Choices {
    // Until the file says, it may well have sound.
    let has_audio = info.is_none_or(|info| info.has_audio);
    let has_video = info.is_some_and(|info| info.has_video);
    let mut devices = Casting::devices_for(cx, has_audio);
    if let Some(casting) = block.casting()
        && !devices.iter().any(|device| device.is(casting))
    {
        devices.push(casting.clone());
    }
    // Numbered among them all, in both lists.
    let (video, sound) = devices
        .into_iter()
        .enumerate()
        .partition(|(_, device)| has_video && device.shows == Shows::Video);
    let mut screens = if has_video {
        screens::connected(cx)
    } else {
        Vec::new()
    };
    if screens.len() < 2 {
        screens.clear();
    }
    let here = (!screens.is_empty())
        .then(|| screens::of(window, cx))
        .flatten();
    let outputs = AudioEngine::devices(cx);
    let outputs = if has_audio && (outputs.len() > 1 || block.sound.is_some()) {
        outputs.to_vec()
    } else {
        Vec::new()
    };
    Choices {
        screens,
        here,
        video,
        sound,
        outputs,
    }
}

/// Where its picture plays (`render_video_on`), while it has one to play
/// elsewhere, then where its sound does (`render_audio_on`).
fn render_cast_menu(
    block: &Block,
    choices: Choices,
    theme: &Theme,
    cx: &Context<BlockView>,
) -> AnyElement {
    let Choices {
        screens,
        here,
        video,
        sound,
        outputs,
    } = choices;
    let picture = (!video.is_empty() || !screens.is_empty())
        .then(|| render_video_on(block, screens, here, video, theme, cx));
    let audio = (!outputs.is_empty() || !sound.is_empty())
        .then(|| render_audio_on(block, outputs, sound, cx));
    Panel::new()
        .occlude()
        .flex()
        .flex_col()
        .w(CAST_MENU_WIDTH)
        .pb_1()
        .when_some(picture, |this, rows| {
            this.child(heading("Play Video On", theme)).children(rows)
        })
        .when_some(audio, |this, rows| {
            this.child(heading("Play Audio On", theme)).children(rows)
        })
        .into_any_element()
}

/// This computer, or each screen (`screens`) with the window's
/// (`here`) checked, and the devices that show the picture (`devices`),
/// the one it's cast to checked. Picking a screen puts the window full
/// screen there (`window.show_on_screen`), or plays the block here
/// again while it casts, if the window is on it; Wayland may keep it on
/// its own screen, which the menu says.
fn render_video_on(
    block: &Block,
    screens: Vec<Screen>,
    here: Option<u32>,
    devices: Vec<(usize, Device)>,
    theme: &Theme,
    cx: &Context<BlockView>,
) -> Vec<AnyElement> {
    let picture = block
        .casting()
        .filter(|device| device.shows == Shows::Video)
        .cloned();
    let mut rows = Vec::new();
    if screens.is_empty() {
        let row = MenuRow::new("cast-here", "This Computer").checked(picture.is_none());
        let row = match picture {
            Some(_) => row.on_click(cx.listener(|this, _, _, cx| this.send_cast(None, cx))),
            None => row.on_click(cx.listener(close_menu)),
        };
        rows.push(row.mx_1().into_any_element());
    }
    let wayland = !screens.is_empty() && screens::placed_by_compositor();
    for (i, screen) in screens.into_iter().enumerate() {
        let row = MenuRow::new(
            ElementId::Name(format!("screen-{i}").into()),
            screen.name.clone(),
        )
        .checked(picture.is_none() && here == Some(screen.id))
        .detail(div().text_xs().child("Full screen"))
        .mx_1()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.controls.cast_menu.set_open(false, cx);
            window.dispatch_action(Box::new(windows::show_on_screen(screen.id)), cx);
            cx.notify();
        }));
        rows.push(row.into_any_element());
    }
    if wayland {
        rows.push(
            div()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(theme.text_muted)
                .child("Wayland may keep it where it is")
                .into_any_element(),
        );
    }
    for (i, device) in devices {
        let checked = picture.as_ref().is_some_and(|picture| picture.is(&device));
        rows.push(cast_row(i, device, checked, cx));
    }
    rows
}

/// The app's output, saying which it is, then `outputs`, its own
/// checked, and listed too while it isn't connected, or else the
/// screen's speakers its window follows; then the devices
/// that play its sound alone (`devices`). The one it's cast to is
/// checked instead, its picture with it or not, and listed while it
/// isn't an output. Picking an output plays the block here, through it
/// (`output.set_block_device`).
fn render_audio_on(
    block: &Block,
    outputs: Vec<DeviceInfo>,
    devices: Vec<(usize, Device)>,
    cx: &Context<BlockView>,
) -> Vec<AnyElement> {
    let casting = block.casting().cloned();
    let own = block.sound.clone().filter(|_| casting.is_none());
    let screen = (block.screen_sound.clone()).filter(|_| casting.is_none() && own.is_none());
    let app = cx.global::<Settings>().audio_output.device.as_ref();
    let app = app.map_or_else(|| "System Default".to_owned(), |app| app.name.clone());
    let same = casting.is_none() && own.is_none() && screen.is_none();
    let mut rows = vec![sound_row(
        MenuRow::new("sound-app", output::SAME_AS_APP).detail(
            div()
                .debug_selector(|| "sound-app-output".into())
                .text_xs()
                .child(app),
        ),
        None,
        same,
        cx,
    )];
    let missing = own
        .clone()
        .filter(|own| !outputs.iter().any(|output| output.id == own.id));
    let mut cast_listed = false;
    for (i, output) in outputs.into_iter().enumerate() {
        let cast_here = casting
            .as_ref()
            .is_some_and(|cast| is_cast_to(&output.id, cast));
        cast_listed |= cast_here;
        let follows = screen.as_ref().is_some_and(|screen| screen.id == output.id);
        let checked = cast_here || follows || own.as_ref().is_some_and(|own| own.id == output.id);
        let mut row = MenuRow::new(
            ElementId::Name(format!("sound-{i}").into()),
            output.name.clone(),
        );
        // As the devices say theirs: a speaker also cast to, with DLNA
        // say, is told apart. The screen's speakers its window follows
        // say so instead.
        if follows {
            row = row.detail(
                div()
                    .debug_selector(move || format!("sound-{i}-follows"))
                    .text_xs()
                    .child(FOLLOWS_SCREEN),
            );
        } else if let Some(kind) = says(&output) {
            row = row.detail(
                div()
                    .debug_selector(move || format!("sound-{i}-kind"))
                    .text_xs()
                    .child(kind),
            );
        }
        let device = AudioDevice {
            id: output.id,
            name: output.name,
        };
        rows.push(sound_row(row, Some(device), checked, cx));
    }
    if let Some(device) = missing {
        let row = MenuRow::new("sound-missing", device.name.clone())
            .detail(div().text_xs().child("Not connected"));
        rows.push(sound_row(row, Some(device), true, cx));
    }
    for (i, device) in devices {
        let checked = casting.as_ref().is_some_and(|cast| cast.is(&device));
        cast_listed |= checked;
        rows.push(cast_row(i, device, checked, cx));
    }
    if let Some(cast) = casting.filter(|_| !cast_listed) {
        let row = MenuRow::new("sound-cast", cast.name.clone())
            .checked(true)
            .detail(div().text_xs().child(cast.kind.name()))
            .mx_1()
            .on_click(cx.listener(close_menu));
        rows.push(row.into_any_element());
    }
    rows
}

/// What a block's menu lists.
struct Choices {
    /// The screens to put the window full screen on, while there are two
    /// or more and the block has a picture.
    screens: Vec<Screen>,
    /// The screen the window is on, while they're listed.
    here: Option<u32>,
    /// The devices that show its picture, and play its sound with it,
    /// numbered among all it can be cast to.
    video: Vec<(usize, Device)>,
    /// Those that play its sound alone: speakers, or for a block without a
    /// picture, any.
    sound: Vec<(usize, Device)>,
    /// The outputs to pick from, while there's a choice.
    outputs: Vec<DeviceInfo>,
}

impl Choices {
    fn is_empty(&self) -> bool {
        self.screens.is_empty()
            && self.video.is_empty()
            && self.sound.is_empty()
            && self.outputs.is_empty()
    }
}

/// What `output` says it is, on the right of its row: the protocol it's
/// reached by, or Bluetooth. This computer's others, built in or wired,
/// say nothing.
fn says(output: &DeviceInfo) -> Option<&'static str> {
    output_kind(&output.id)
        .map(Protocol::name)
        .or(output.bluetooth.then_some(BLUETOOTH))
}

/// Whether output `id` is the device `cast`, as an AirPlay TV is both.
fn is_cast_to(id: &str, cast: &Device) -> bool {
    output_kind(id) == Some(cast.kind) && airplay_id(id) == Some(cast.id.as_str())
}

/// Device `device`, the `i`th the block can be cast to, `checked` while it
/// is; picking it casts the block there.
fn cast_row(i: usize, device: Device, checked: bool, cx: &Context<BlockView>) -> AnyElement {
    MenuRow::new(
        ElementId::Name(format!("cast-{i}").into()),
        device.name.clone(),
    )
    .checked(checked)
    .detail(div().text_xs().child(device.kind.name()))
    .mx_1()
    .on_click(cx.listener(move |this, _, _, cx| this.send_cast(Some(&device), cx)))
    .into_any_element()
}

/// `row`, for `device` (or with `None`, the app's output), `checked` while
/// the block plays there. Picking it, unchecked, plays the block here
/// through it: one cast plays here again first.
fn sound_row(
    row: MenuRow,
    device: Option<AudioDevice>,
    checked: bool,
    cx: &Context<BlockView>,
) -> AnyElement {
    let row = row.checked(checked).mx_1();
    if checked {
        return row.on_click(cx.listener(close_menu)).into_any_element();
    }
    row.on_click(cx.listener(move |view, _, _, cx| {
        view.controls.cast_menu.set_open(false, cx);
        if view.block.read(cx).casting().is_some() {
            view.send_run(cast_to(None), cx);
        }
        view.send_run(output::set_block_device(device.as_ref()), cx);
        cx.notify();
    }))
    .into_any_element()
}

/// Clicks on what's picked already close the menu, and do nothing else.
fn close_menu(view: &mut BlockView, _: &ClickEvent, _: &mut Window, cx: &mut Context<BlockView>) {
    view.controls.cast_menu.set_open(false, cx);
    cx.notify();
}

/// Clicks outside the menu close it, and do nothing else.
fn close_cast_menu(
    view: &mut BlockView,
    _: &MouseDownEvent,
    _: &mut Window,
    cx: &mut Context<BlockView>,
) {
    view.controls.cast_menu.set_open(false, cx);
    cx.notify();
}

fn heading(text: &'static str, theme: &Theme) -> Div {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_label()
        .text_color(theme.text_muted)
        .child(text)
}

#[cfg(test)]
#[path = "tests/cast_view.rs"]
mod tests;
