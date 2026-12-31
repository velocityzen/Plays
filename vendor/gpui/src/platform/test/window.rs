use crate::{
    AnyWindowHandle, AtlasKey, AtlasTextureId, AtlasTile, Bounds, DispatchEventResult, GpuSpecs,
    Pixels, PlatformAtlas, PlatformDisplay, PlatformInput, PlatformInputHandler, PlatformWindow,
    Point, PromptButton, RequestFrameOptions, Size, TestPlatform, TileId, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowParams,
};
use collections::HashMap;
use parking_lot::Mutex;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{
    rc::{Rc, Weak},
    sync::{self, Arc},
};

pub(crate) struct TestWindowState {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) handle: AnyWindowHandle,
    display: Rc<dyn PlatformDisplay>,
    pub(crate) title: Option<String>,
    pub(crate) edited: bool,
    platform: Weak<TestPlatform>,
    sprite_atlas: Arc<dyn PlatformAtlas>,
    pub(crate) should_close_handler: Option<Box<dyn FnMut() -> bool>>,
    hit_test_window_control_callback: Option<Box<dyn FnMut() -> Option<WindowControlArea>>>,
    input_callback: Option<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
    active_status_change_callback: Option<Box<dyn FnMut(bool)>>,
    hover_status_change_callback: Option<Box<dyn FnMut(bool)>>,
    resize_callback: Option<Box<dyn FnMut(Size<Pixels>, f32)>>,
    moved_callback: Option<Box<dyn FnMut()>>,
    input_handler: Option<PlatformInputHandler>,
    is_fullscreen: bool,
    fullscreen_style: crate::FullscreenStyle,
    // Plays: on its way to full screen, till `finish_fullscreen`.
    entering_fullscreen: bool,
    // Plays: the shape it holds as the user resizes it.
    shape_hold: crate::ShapeHold,
    // Plays.
    on_top: bool,
    // Plays: zoomed by `zoom`, unzoomed by it again.
    zoomed: bool,
    // Plays: who draws its decorations, server side unless a test has the
    // app draw them; what the app set around them; the edges it was
    // resized from, in order.
    decorations: crate::Decorations,
    client_inset: Option<Pixels>,
    client_corner_radius: Option<Pixels>,
    resized_from: Vec<crate::ResizeEdge>,
    // Plays: how many times the app started moving it, and whether it was
    // minimized.
    moves: usize,
    minimized: bool,
    // Plays: where on the screen its mouse events last had the mouse.
    mouse: Option<Point<Pixels>>,
    // Plays: its look, light till a test changes it, and what's told when
    // it does.
    appearance: WindowAppearance,
    appearance_changed_callback: Option<Box<dyn FnMut()>>,
    // Plays: where it was last asked to blur what's behind it or lay glass
    // over it.
    behind_regions: Vec<crate::BehindRegion>,
    // Plays: whether it says the system blurs what's behind it.
    blurs_behind: bool,
    // Plays: what draws each frame, stepped by a test as a display would;
    // whether the last step left it idle, till it's woken; and how many
    // times it's been woken while idle.
    request_frame_callback: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    idle: Rc<std::cell::Cell<bool>>,
    wakes: Rc<std::cell::Cell<usize>>,
}

#[derive(Clone)]
pub(crate) struct TestWindow(pub(crate) Rc<Mutex<TestWindowState>>);

impl HasWindowHandle for TestWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // Plays: no platform window behind it, which callers can handle.
        Err(raw_window_handle::HandleError::Unavailable)
    }
}

impl HasDisplayHandle for TestWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        unimplemented!("Test Windows are not backed by a real platform window")
    }
}

impl TestWindow {
    pub fn new(
        handle: AnyWindowHandle,
        params: WindowParams,
        platform: Weak<TestPlatform>,
        display: Rc<dyn PlatformDisplay>,
    ) -> Self {
        Self(Rc::new(Mutex::new(TestWindowState {
            bounds: params.bounds,
            display,
            platform,
            handle,
            sprite_atlas: Arc::new(TestAtlas::new()),
            title: Default::default(),
            edited: false,
            should_close_handler: None,
            hit_test_window_control_callback: None,
            input_callback: None,
            active_status_change_callback: None,
            hover_status_change_callback: None,
            resize_callback: None,
            moved_callback: None,
            input_handler: None,
            is_fullscreen: false,
            fullscreen_style: Default::default(),
            entering_fullscreen: false,
            shape_hold: Default::default(),
            on_top: false,
            zoomed: false,
            decorations: crate::Decorations::Server,
            client_inset: None,
            client_corner_radius: None,
            resized_from: Vec::new(),
            moves: 0,
            minimized: false,
            mouse: None,
            appearance: WindowAppearance::Light,
            appearance_changed_callback: None,
            behind_regions: Vec::new(),
            blurs_behind: true,
            request_frame_callback: None,
            idle: Rc::default(),
            wakes: Rc::default(),
        })))
    }

    /// Plays: step the window as the display refreshes; whether it's idle
    /// after, nothing wanting another frame.
    pub fn simulate_step(&self) -> bool {
        let callback = self.0.lock().request_frame_callback.take();
        if let Some(mut callback) = callback {
            callback(RequestFrameOptions::default());
            self.0.lock().request_frame_callback = Some(callback);
        }
        self.0.lock().idle.get()
    }

    /// Plays: whether the last step left it idle and nothing's woken it
    /// since, and how many times it's been woken while idle.
    pub fn idling(&self) -> (bool, usize) {
        let state = self.0.lock();
        (state.idle.get(), state.wakes.get())
    }

    /// Plays: who draws the window's decorations from now on, as Wayland
    /// tells it: the app (`Decorations::Client`) on GNOME.
    pub fn simulate_decorations(&self, decorations: crate::Decorations) {
        self.0.lock().decorations = decorations;
    }

    /// Plays: the edges the window was resized from, in order, as
    /// `start_window_resize` asked.
    pub fn resized_from(&self) -> Vec<crate::ResizeEdge> {
        self.0.lock().resized_from.clone()
    }

    /// Plays: how many times the app started moving the window.
    pub fn moves(&self) -> usize {
        self.0.lock().moves
    }

    /// Plays: where the window was last asked to blur what's behind it or
    /// lay glass over it.
    pub fn behind_regions(&self) -> Vec<crate::BehindRegion> {
        self.0.lock().behind_regions.clone()
    }

    /// Plays: have the system blur what's behind the window, or not.
    pub fn set_blurs_behind(&self, blurs: bool) {
        self.0.lock().blurs_behind = blurs;
    }

    /// Plays: whether the window was minimized.
    pub fn is_minimized(&self) -> bool {
        self.0.lock().minimized
    }

    /// Plays: dragged onto `display`, and told it moved, as a system tells
    /// it.
    pub fn simulate_move_to(&self, display: Rc<dyn PlatformDisplay>) {
        self.0.lock().display = display;
        self.tell_it_moved();
    }

    /// Plays: at the end of its way to full screen: there, or `refused`, and
    /// told so as macOS tells it.
    pub fn finish_fullscreen(&self, refused: bool) {
        let mut lock = self.0.lock();
        assert!(lock.entering_fullscreen, "on its way to full screen");
        lock.entering_fullscreen = false;
        lock.is_fullscreen = !refused;
        drop(lock);
        self.tell_it_moved();
    }

    /// Plays.
    fn tell_it_moved(&self) {
        let Some(mut callback) = self.0.lock().moved_callback.take() else {
            return;
        };
        callback();
        self.0.lock().moved_callback = Some(callback);
    }

    /// Plays: the system's look changed to `appearance`, as it does going
    /// dark at sunset, and the window told so.
    pub fn simulate_appearance(&self, appearance: WindowAppearance) {
        let mut lock = self.0.lock();
        lock.appearance = appearance;
        let Some(mut callback) = lock.appearance_changed_callback.take() else {
            return;
        };
        drop(lock);
        callback();
        self.0.lock().appearance_changed_callback = Some(callback);
    }

    pub fn simulate_resize(&mut self, size: Size<Pixels>) {
        let scale_factor = self.scale_factor();
        let mut lock = self.0.lock();
        let Some(mut callback) = lock.resize_callback.take() else {
            return;
        };
        lock.bounds.size = size;
        drop(lock);
        callback(size, scale_factor);
        self.0.lock().resize_callback = Some(callback);
    }

    /// Plays: resized by the user, who drags it to each of `sizes` and lets
    /// go, as a system asks: in the shape it holds, inside its inset.
    pub fn simulate_drag_resize(&mut self, sizes: &[Size<Pixels>]) {
        for &to in sizes {
            let mut lock = self.0.lock();
            let inset = lock.client_inset.unwrap_or_default() * 2.;
            let inset = crate::size(inset, inset);
            let now = lock.bounds.size - inset;
            let held = lock.shape_hold.resized(now, to - inset, None) + inset;
            drop(lock);
            self.simulate_resize(held);
        }
        self.0.lock().shape_hold.let_go();
    }

    pub(crate) fn simulate_active_status_change(&self, active: bool) {
        let mut lock = self.0.lock();
        let Some(mut callback) = lock.active_status_change_callback.take() else {
            return;
        };
        drop(lock);
        callback(active);
        self.0.lock().active_status_change_callback = Some(callback);
    }

    pub fn simulate_input(&mut self, event: PlatformInput) -> bool {
        let mut lock = self.0.lock();
        // Plays
        if let Some(position) = mouse_in(&event) {
            lock.mouse = Some(lock.bounds.origin + position);
        }
        let Some(mut callback) = lock.input_callback.take() else {
            return false;
        };
        drop(lock);
        let result = callback(event);
        self.0.lock().input_callback = Some(callback);
        !result.propagate
    }
}

/// Plays: where in the window `event` has the mouse, if it says.
fn mouse_in(event: &PlatformInput) -> Option<Point<Pixels>> {
    match event {
        PlatformInput::MouseMove(event) => Some(event.position),
        PlatformInput::MouseDown(event) => Some(event.position),
        PlatformInput::MouseUp(event) => Some(event.position),
        PlatformInput::MouseExited(event) => Some(event.position),
        PlatformInput::ScrollWheel(event) => Some(event.position),
        PlatformInput::Pinch(event) => Some(event.position),
        _ => None,
    }
}

impl PlatformWindow for TestWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.0.lock().bounds
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    // Plays: as `zoom` left it.
    fn is_maximized(&self) -> bool {
        self.0.lock().zoomed
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, size: Size<Pixels>) {
        let mut lock = self.0.lock();
        lock.bounds.size = size;
    }

    fn scale_factor(&self) -> f32 {
        2.0
    }

    fn appearance(&self) -> WindowAppearance {
        self.0.lock().appearance
    }

    fn display(&self) -> Option<std::rc::Rc<dyn crate::PlatformDisplay>> {
        Some(self.0.lock().display.clone())
    }

    // Plays: from where the window is now.
    fn mouse_position(&self) -> Point<Pixels> {
        let lock = self.0.lock();
        lock.mouse
            .map_or_else(Point::default, |mouse| mouse - lock.bounds.origin)
    }

    fn modifiers(&self) -> crate::Modifiers {
        crate::Modifiers::default()
    }

    fn capslock(&self) -> crate::Capslock {
        crate::Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.0.lock().input_handler = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.lock().input_handler.take()
    }

    fn prompt(
        &self,
        _level: crate::PromptLevel,
        msg: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        Some(
            self.0
                .lock()
                .platform
                .upgrade()
                .expect("platform dropped")
                .prompt(msg, detail, answers),
        )
    }

    fn activate(&self) {
        self.0
            .lock()
            .platform
            .upgrade()
            .unwrap()
            .set_active_window(Some(self.clone()))
    }

    fn is_active(&self) -> bool {
        false
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn set_title(&mut self, title: &str) {
        self.0.lock().title = Some(title.to_owned());
    }

    fn set_app_id(&mut self, _app_id: &str) {}

    fn set_background_appearance(&self, _background: WindowBackgroundAppearance) {}

    fn set_edited(&mut self, edited: bool) {
        self.0.lock().edited = edited;
    }

    fn show_character_palette(&self) {
        unimplemented!()
    }

    // Plays: minimized, as a test can tell.
    fn minimize(&self) {
        self.0.lock().minimized = true;
    }

    // Plays: zoomed, or back, with nothing moved.
    fn zoom(&self) {
        let mut lock = self.0.lock();
        lock.zoomed = !lock.zoomed;
    }

    fn toggle_fullscreen(&self) {
        let mut lock = self.0.lock();
        // Plays: at once, unless a test has it take a while.
        let slow = lock.platform.upgrade();
        let slow = slow.is_some_and(|platform| platform.slow_fullscreen.get());
        if slow && !lock.is_fullscreen {
            lock.entering_fullscreen = true;
            return;
        }
        lock.is_fullscreen = !lock.is_fullscreen;
    }

    fn is_fullscreen(&self) -> bool {
        self.0.lock().is_fullscreen
    }

    // Plays.
    fn window_decorations(&self) -> crate::Decorations {
        self.0.lock().decorations
    }

    // Plays.
    fn set_client_inset(&self, inset: Pixels) {
        self.0.lock().client_inset = Some(inset);
    }

    // Plays.
    fn set_client_corner_radius(&self, radius: Pixels) {
        self.0.lock().client_corner_radius = Some(radius);
    }

    // Plays.
    fn start_window_resize(&self, edge: crate::ResizeEdge) {
        self.0.lock().resized_from.push(edge);
    }

    // Plays.
    fn set_on_top(&self, on_top: bool) {
        self.0.lock().on_top = on_top;
    }

    // Plays.
    fn is_on_top(&self) -> bool {
        self.0.lock().on_top
    }

    // Plays.
    fn hold_shape(&self, shape: Option<crate::HeldShape>) {
        self.0.lock().shape_hold.hold(shape);
    }

    // Plays.
    fn set_fullscreen_style(&self, style: crate::FullscreenStyle) {
        self.0.lock().fullscreen_style = style;
    }

    // Plays.
    fn fullscreen_style(&self) -> crate::FullscreenStyle {
        self.0.lock().fullscreen_style
    }

    // Plays.
    fn is_entering_fullscreen(&self) -> bool {
        self.0.lock().entering_fullscreen
    }

    // Plays: full screen on that display, as Linux has it, the move told
    // once the update asking for it is done, as a system tells it.
    fn fullscreen_on(&self, display: crate::DisplayId) {
        let mut lock = self.0.lock();
        lock.is_fullscreen = true;
        let Some(platform) = lock.platform.upgrade() else {
            return;
        };
        let Some(found) = crate::Platform::displays(&*platform)
            .into_iter()
            .find(|found| found.id() == display)
        else {
            return;
        };
        lock.display = found;
        drop(lock);
        let this = self.clone();
        crate::Platform::foreground_executor(&*platform)
            .spawn(async move {
                let callback = this.0.lock().moved_callback.take();
                if let Some(mut callback) = callback {
                    callback();
                    this.0.lock().moved_callback = Some(callback);
                }
            })
            .detach();
    }

    // Plays.
    fn set_frame(&self, bounds: Bounds<Pixels>) {
        self.0.lock().bounds = bounds;
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.lock().request_frame_callback = Some(callback);
    }

    // Plays.
    fn idle(&self, idle: bool) {
        self.0.lock().idle.set(idle);
    }

    // Plays: woken as a platform window stopped while idle would be.
    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let state = self.0.lock();
        let (idle, wakes) = (state.idle.clone(), state.wakes.clone());
        Some(Rc::new(move || {
            if idle.replace(false) {
                wakes.set(wakes.get() + 1);
            }
        }))
    }

    fn on_input(&self, callback: Box<dyn FnMut(crate::PlatformInput) -> DispatchEventResult>) {
        self.0.lock().input_callback = Some(callback)
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.lock().active_status_change_callback = Some(callback)
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.lock().hover_status_change_callback = Some(callback)
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.0.lock().resize_callback = Some(callback)
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.0.lock().moved_callback = Some(callback)
    }

    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.0.lock().should_close_handler = Some(callback);
    }

    fn on_close(&self, _callback: Box<dyn FnOnce()>) {}

    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.0.lock().hit_test_window_control_callback = Some(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.lock().appearance_changed_callback = Some(callback);
    }

    fn draw(&self, _scene: &crate::Scene) {}

    fn set_behind_regions(&self, regions: &[crate::BehindRegion]) {
        self.0.lock().behind_regions = regions.to_vec();
    }

    fn blurs_behind(&self) -> bool {
        self.0.lock().blurs_behind
    }

    fn sprite_atlas(&self) -> sync::Arc<dyn crate::PlatformAtlas> {
        self.0.lock().sprite_atlas.clone()
    }

    fn as_test(&mut self) -> Option<&mut TestWindow> {
        Some(self)
    }

    #[cfg(target_os = "windows")]
    fn get_raw_handle(&self) -> windows::Win32::Foundation::HWND {
        unimplemented!()
    }

    fn show_window_menu(&self, _position: Point<Pixels>) {
        unimplemented!()
    }

    // Plays: nowhere to move it, but a test can tell it was asked.
    fn start_window_move(&self) {
        self.0.lock().moves += 1;
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }
}

pub(crate) struct TestAtlasState {
    next_id: u32,
    tiles: HashMap<AtlasKey, AtlasTile>,
}

pub(crate) struct TestAtlas(Mutex<TestAtlasState>);

impl TestAtlas {
    pub fn new() -> Self {
        TestAtlas(Mutex::new(TestAtlasState {
            next_id: 0,
            tiles: HashMap::default(),
        }))
    }
}

impl PlatformAtlas for TestAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: &crate::AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<
            Option<(Size<crate::DevicePixels>, std::borrow::Cow<'a, [u8]>)>,
        >,
    ) -> anyhow::Result<Option<crate::AtlasTile>> {
        let mut state = self.0.lock();
        if let Some(tile) = state.tiles.get(key) {
            return Ok(Some(tile.clone()));
        }
        drop(state);

        let Some((size, _)) = build()? else {
            return Ok(None);
        };

        let mut state = self.0.lock();
        state.next_id += 1;
        let texture_id = state.next_id;
        state.next_id += 1;
        let tile_id = state.next_id;

        state.tiles.insert(
            key.clone(),
            crate::AtlasTile {
                texture_id: AtlasTextureId {
                    index: texture_id,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: TileId(tile_id),
                padding: 0,
                bounds: crate::Bounds {
                    origin: Point::default(),
                    size,
                },
            },
        );

        Ok(Some(state.tiles[key].clone()))
    }

    fn remove(&self, key: &AtlasKey) {
        let mut state = self.0.lock();
        state.tiles.remove(key);
    }
}
