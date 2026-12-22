//! The window: passes on mouse and keyboard, and draws only when something moves.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::app::{App, Ask, Key, Screen, TextKey, TypeKey, worker::Wake};
use crate::audio::output::{Output, Speakers};
use crate::audio::touch::Touch as Sound;
use crate::device::camera::{Pose, View};
use crate::device::model::Model;
use crate::device::render::{PartState, Placement, Renderer, gpu};
use crate::device::seats::Seats;
use crate::device::stage::{Control, GAIN, PORTS, SELECT, Stage, Touch, VOLUME, help, rim_help};
use crate::keys;
use crate::menu::{Action, Bar};
use crate::project::store;
use crate::screen;
use crate::screen::Spot;
use crate::screen::os;

/// A drag this long turns a knob through its whole range.
const KNOB_DRAG: f64 = 220.0;
/// Points of scrolling, or of dragging Select, for one step.
const SCROLL_STEP: f64 = 22.0;
const SELECT_STEP: f64 = 16.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// Moving less than this is still a click.
const STILL: f64 = 5.0;
/// A drag the window's full height turns the device in the hand this far.
const TURN_PER_SCREEN: f32 = 210.0;
/// Pixels of the device's screen to a point of the touch screen drawn on it.
const ON_DEVICE: f32 = 1.2;
/// The touch screen's playhead and fading pads move this often.
const OS_TICK: Duration = Duration::from_millis(33);
/// Detents closer together than this make one click.
const DETENT_GAP: Duration = Duration::from_millis(28);
/// A smooth pot or the fader on its way makes a grain of friction this often at most.
const SLIDE_GAP: Duration = Duration::from_millis(45);
/// Its whole travel in this many seconds is as fast as friction gets; so is a stop at its end.
const SLIDE_FAST: f32 = 0.35;
/// How far off the table the device is before it counts as lifted, and as landed again.
const LIFTED: (f64, f64) = (0.06, 0.03);
/// It comes down this fast (of its whole lift, a second) when it lands hardest.
const LAND_FAST: f64 = 1.2;

/// What stays the same from one start to the next: the volume and the settings on the front.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Prefs {
    volume: f32,
    settings: Vec<bool>,
    /// The folder of your own samples, shown in the Library.
    samples: Option<PathBuf>,
}

const SETTINGS_AT_FIRST: [bool; 5] = [true, true, true, false, false];

impl Default for Prefs {
    fn default() -> Self {
        Self {
            volume: 0.8,
            settings: SETTINGS_AT_FIRST.to_vec(),
            samples: None,
        }
    }
}

impl Prefs {
    fn path() -> PathBuf {
        store::support().join("settings.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn of(app: &App) -> Self {
        Self {
            volume: app.volume,
            settings: (0..SETTINGS_AT_FIRST.len())
                .map(|which| app.setting(which))
                .collect(),
            samples: app.samples().cloned(),
        }
    }

    fn save(&self) {
        let path = Self::path();
        if let (Some(folder), Ok(text)) = (path.parent(), serde_json::to_vec_pretty(self)) {
            let _ = std::fs::create_dir_all(folder);
            let _ = std::fs::write(path, text);
        }
    }
}

/// The name the Linux desktop knows the app by: its .desktop file and icon.
#[cfg(all(unix, not(target_os = "macos")))]
const APP_ID: &str = "com.georgwav.samplermpc";

/// The Dock and app switcher icon. A bundled app takes it from its bundle, but one started
/// from a terminal (`cargo run`) would show a blank "exec" icon: this gives it the same one.
#[cfg(target_os = "macos")]
fn dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(include_bytes!("../assets/icon/SamplerMPC.icns"));
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    // SAFETY: on the main thread, with an image that lives as long as the app holds it.
    unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&image)) };
}

/// A light tap from the trackpad, as a detent clicks under the finger.
fn haptic() {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{
            NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
            NSHapticFeedbackPerformer,
        };
        NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
            NSHapticFeedbackPattern::Alignment,
            NSHapticFeedbackPerformanceTime::Now,
        );
    }
}

enum Event {
    Wake,
    Painted,
    Menu(Action),
}

struct Picture {
    size: (u32, u32),
    pose: Pose,
    place: Placement,
    parts: Vec<PartState>,
    screen: Option<Vec<u8>>,
    /// The full-window screen: shown instead of the device while open, with new pixels when it changed.
    panel_on: bool,
    panel: Option<Vec<u8>>,
}

/// A knob or fader in the hand.
struct Grip {
    touch: Touch,
    from: Vec2,
    last: Vec2,
    /// Where it stands, before any rounding.
    share: f64,
    moved: f64,
}

struct Shown {
    window: Arc<Window>,
    painter: Sender<Picture>,
}

struct Desk {
    app: App,
    stage: Stage,
    model: Option<Model>,
    proxy: EventLoopProxy<Event>,
    shown: Option<Shown>,
    bar: Option<Bar>,
    painting: bool,
    dirty: bool,
    seen: Option<usize>,
    start: Instant,
    last_frame: Option<Instant>,
    pointer: Vec2,
    grip: Option<Grip>,
    pressed: Option<Control>,
    last_click: Option<(Control, Instant)>,
    scroll: f64,
    scrolled: Option<(usize, f64, Instant)>,
    /// One of the screen's three values, held and dragged along its bar.
    screen_dial: Option<usize>,
    /// What on the screen the pointer rests on.
    hovered: Option<Spot>,
    /// What each place on the full-window screen does, as last drawn, and the size it was drawn at.
    os_hits: Vec<os::Hit>,
    os_drawn: Option<(u32, u32)>,
    /// When it was last drawn: what moves by itself is drawn at most thirty times a second.
    os_painted: Instant,
    /// What on it is held down, and where the pointer went down.
    os_held: Option<(os::Hit, Vec2)>,
    os_hover: Option<os::Spot>,
    /// Files dropped on the window since the last look.
    dropped: Vec<PathBuf>,
    /// Where the touch screen was shown last: nowhere, on the device, or over the window.
    os_where: Option<bool>,
    modifiers: ModifiersState,
    /// Pad-mode keys pressed with Alt and not yet let go, so a bare letting go is not felt.
    alt_keys: Vec<KeyCode>,
    /// Turning the device in the hand: where the pointer was, and how far it has gone.
    turning: Option<(Vec2, f32)>,
    last_detent: Instant,
    /// Where each control sits on the device, for its sound.
    seats: Seats,
    /// The velocity of the pad hit the pointer is still down from, for the pads it slides on to.
    slid_from: u8,
    /// How bright the screen's backlight was when last drawn, 0 to 1.
    backlit: f32,
    /// POWER was pressed: the app goes once the device is dark.
    quitting: bool,
    /// When a smooth control last made its friction, and how far it has travelled since.
    slid: (Instant, f32),
    /// The device is off the table.
    aloft: bool,
    /// How fast it was coming down when last seen in the air, of its whole lift a second.
    falling: f64,
    /// Sound lives as long as this does.
    output: Output,
    /// When the screen last said the sound broke up, so it says so once, not on and on.
    broke_up: Option<Instant>,
}

/// Said on the screen when the computer could not keep up and the sound broke up.
const BROKE_UP: &str = "The sound broke up: the computer is busy";
/// Said at most this often.
const BROKE_UP_AGAIN: Duration = Duration::from_secs(20);

/// Said on the screen while nothing can be heard.
const NO_SPEAKERS: &str = "No speakers: plug some in";

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoop::<Event>::with_user_event().build()?;
    let proxy = events.create_proxy();
    let wake: Wake = {
        let proxy = std::sync::Mutex::new(proxy.clone());
        Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(Event::Wake);
            }
        })
    };
    let (remote, output) = Output::open(Arc::clone(&wake));
    let rate = output.rate;
    // A folder named on the command line keeps trials away from your own projects.
    let home = std::env::args_os()
        .nth(1)
        .map_or_else(store::home, PathBuf::from);
    let mut app = App::new(&home, Some(remote), rate, &wake);
    app.reveal = true;
    if !output.sounding() {
        app.say(NO_SPEAKERS);
    }
    app.listen_midi();
    let prefs = Prefs::load();
    app.set_volume(prefs.volume);
    // Coming back to where it was is not a turn.
    app.popup = None;
    app.set_samples(prefs.samples.clone());
    let setting = |which: usize| {
        prefs
            .settings
            .get(which)
            .copied()
            .unwrap_or(SETTINGS_AT_FIRST[which])
    };
    app.touch_sounds = setting(0);
    app.feel = setting(1);
    app.bright = setting(2);
    app.light = setting(3);
    app.big_screen = setting(4);
    let model = Model::load()?;
    let mut stage = Stage::new(&model);
    stage.switch_on();
    let seats = Seats::new(&stage);
    let mut desk = Desk {
        app,
        stage,
        model: Some(model),
        proxy,
        shown: None,
        bar: None,
        painting: false,
        dirty: true,
        seen: None,
        start: Instant::now(),
        last_frame: None,
        pointer: Vec2::ZERO,
        grip: None,
        pressed: None,
        last_click: None,
        scroll: 0.0,
        scrolled: None,
        screen_dial: None,
        hovered: None,
        os_hits: Vec::new(),
        os_drawn: None,
        os_painted: Instant::now(),
        os_held: None,
        os_hover: None,
        dropped: Vec::new(),
        os_where: None,
        modifiers: ModifiersState::empty(),
        alt_keys: Vec::new(),
        turning: None,
        last_detent: Instant::now(),
        seats,
        slid_from: 0,
        backlit: 1.0,
        quitting: false,
        slid: (Instant::now(), 0.0),
        aloft: false,
        falling: 0.0,
        output,
        broke_up: None,
    };
    events.run_app(&mut desk)?;
    Ok(())
}

impl ApplicationHandler<Event> for Desk {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_some() {
            return;
        }
        let looks = Window::default_attributes()
            .with_title("Georgwav's SamplerMPC")
            .with_inner_size(LogicalSize::new(1080.0, 860.0))
            .with_min_inner_size(LogicalSize::new(560.0, 480.0))
            .with_visible(false);
        #[cfg(target_os = "macos")]
        dock_icon();
        #[cfg(target_os = "macos")]
        let looks = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            looks
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true)
        };
        #[cfg(not(target_os = "macos"))]
        let looks = looks.with_window_icon(icon());
        // On Linux the desktop finds the icon through the .desktop file with this name.
        #[cfg(all(unix, not(target_os = "macos")))]
        let looks = {
            use winit::platform::{
                wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11,
            };
            let looks = WindowAttributesExtWayland::with_name(looks, APP_ID, "samplermpc");
            WindowAttributesExtX11::with_name(looks, APP_ID, "samplermpc")
        };
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        let bar = Bar::new(move |action| {
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(Event::Menu(action));
            }
        });
        bar.list(&self.app.projects());
        self.bar = Some(bar);
        let opened = events.create_window(looks).map(Arc::new);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        // macOS only gives out a window's surface on the main thread.
        let opened = opened.ok().and_then(|window| {
            let surface = instance.create_surface(Arc::clone(&window)).ok()?;
            Some((window, surface))
        });
        if let (Some((window, surface)), Some(model)) = (opened, self.model.take()) {
            let (painter, pictures) = channel();
            let proxy = self.proxy.clone();
            let size = window.inner_size();
            let size = (size.width.max(1), size.height.max(1));
            // How often the display shows a new picture: 60 a second unless it says otherwise.
            let period = window
                .current_monitor()
                .and_then(|monitor| monitor.refresh_rate_millihertz())
                .map_or(1.0 / 60.0, |rate| 1000.0 / f64::from(rate.max(1)));
            std::thread::spawn(move || {
                let pace = Pace::new(period);
                if let Err(error) =
                    paint(&instance, &surface, size, &model, &pictures, &proxy, pace)
                {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            });
            self.shown = Some(Shown { window, painter });
            self.frame();
        } else {
            events.exit();
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        if let Event::Menu(action) = event {
            self.menu(events, action);
        }
        if matches!(event, Event::Painted) {
            if let Some(shown) = self.shown.as_ref().filter(|_| self.painting) {
                shown.window.set_visible(true);
            }
            self.painting = false;
        }
        self.dirty |= matches!(event, Event::Wake | Event::Menu(_));
        self.frame();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(_)
            | WindowEvent::RedrawRequested
            | WindowEvent::Occluded(false) => {
                self.dirty = true;
            }
            // Gathered, so a drop of many files is added as one.
            WindowEvent::DroppedFile(path) => self.dropped.push(path),
            WindowEvent::CursorLeft { .. } => {
                self.stage.point(None);
                self.app.set_help(None);
                if self.app.os.is_some() && self.os_held.is_none() {
                    self.os_hover = None;
                    self.app.os_pointer = None;
                    self.app.changed = true;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self
                    .shown
                    .as_ref()
                    .map_or(1.0, |shown| shown.window.scale_factor());
                let point = position.to_logical::<f32>(scale);
                self.pointer = Vec2::new(point.x, point.y);
                // The viewer leans toward what they reach for, unless they work on the touch screen or drag a bar on the small one.
                let covered = self.app.os.is_some() || self.screen_dial.is_some();
                if let Some((size, _, _)) = self.view() {
                    self.stage.point((!covered).then_some(self.pointer / size));
                }
                self.drag();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => self.mouse_down(),
                ElementState::Released => self.mouse_up(),
            },
            WindowEvent::MouseWheel { delta, .. } => self.wheel(match delta {
                MouseScrollDelta::LineDelta(x, y) => f64::from(x + y) * SCROLL_STEP,
                MouseScrollDelta::PixelDelta(by) => (by.x + by.y) / 2.0,
            }),
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                if state.shift_key() != self.modifiers.shift_key() {
                    self.app.set_shift(state.shift_key());
                    self.stage
                        .press(Control::Key(Key::Shift), state.shift_key(), self.now());
                }
                self.modifiers = state;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key(&event),
            // Nothing stays held when you look away.
            WindowEvent::Focused(false) => {
                self.mouse_up();
                self.stage.press(Control::Knob(SELECT), false, self.now());
                for pad in 0..16 {
                    self.app.release_pad(pad);
                    self.stage.press(Control::Pad(pad), false, self.now());
                }
                // A held REPEAT or ERASE never gets its key-up once the window is left.
                for code in std::mem::take(&mut self.alt_keys) {
                    if let Some(shortcut) = keys::shortcut(code) {
                        self.stage
                            .press(Control::Key(shortcut.key), false, self.now());
                        self.app.let_go(shortcut.key);
                    }
                }
            }
            _ => return,
        }
        self.frame();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: winit::event::StartCause) {
        if matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            self.frame();
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.quitting && self.stage.dark() {
            events.exit();
        }
        if !self.dropped.is_empty() {
            let dropped = std::mem::take(&mut self.dropped);
            self.app.add_files(dropped);
            self.frame();
        }
        let next = self
            .app
            .next_wake()
            .into_iter()
            .chain(self.output.next_look())
            .min();
        events.set_control_flow(match next {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.app.save();
        Prefs::of(&self.app).save();
    }
}

impl Desk {
    fn menu(&mut self, events: &ActiveEventLoop, action: Action) {
        match action {
            Action::NewProject => {
                self.app.choose_project(0);
                self.app.open_project_sheet(true);
            }
            Action::ProjectSheet => self.app.open_project_sheet(false),
            Action::OpenProject(row) => self.app.choose_project(row),
            Action::AddSounds => self.choose_file(),
            Action::Save => {
                self.app.save();
                self.app.say("Saved");
            }
            Action::Export => self.app.open_export(),
            Action::ShowFolder => self.app.port("usb"),
            Action::Undo => self.app.undo(true),
            Action::Redo => self.app.undo(false),
            Action::Quit => events.exit(),
            Action::Press(key) => {
                let now = self.now();
                self.hold(Control::Key(key), true);
                self.stage.press(Control::Key(key), false, now);
                self.app.press(key);
            }
        }
        if let Some(bar) = &self.bar {
            bar.list(&self.app.projects());
        }
    }

    /// A control goes down or comes back up, and clicks as it does: a key or SELECT's push
    /// on the way down and up, a pad as it comes back (its hit is the sound going down).
    fn hold(&mut self, control: Control, down: bool) {
        self.stage.press(control, down, self.now());
        self.click(control, down);
    }

    /// A pad struck with this velocity at this point on it (0 to 1 across and down): it goes
    /// down as hard as it was hit and tips toward the finger.
    fn strike(&mut self, pad: usize, at: Vec2, velocity: u8) {
        let strength = (f32::from(velocity) - 52.0) / 75.0;
        self.stage.hit(Control::Pad(pad), at, strength, self.now());
        self.sound(Sound::PadDown, Control::Pad(pad), strength);
    }

    /// A heavy cap is lower and fuller than a small key, and SELECT's push is a knob's.
    fn click(&mut self, control: Control, down: bool) {
        let heavy = self.seats.of(control).heavy;
        let sound = match (control, down) {
            (Control::Knob(SELECT), true) => Sound::PushDown,
            (Control::Knob(SELECT), false) => Sound::PushUp,
            (Control::Key(_), true) if heavy => Sound::CapDown,
            (Control::Key(_), false) if heavy => Sound::CapUp,
            (Control::Key(_), true) => Sound::KeyDown,
            (Control::Key(_), false) => Sound::KeyUp,
            (Control::Pad(_), false) => Sound::PadUp,
            _ => return,
        };
        self.sound(sound, control, 1.0);
    }

    /// A control makes its small sound, from where it sits on the device.
    fn sound(&mut self, sound: Sound, control: Control, force: f32) {
        let seat = self.seats.of(control);
        self.app.touch(sound, force, seat.side, seat.tune);
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn view(&self) -> Option<(Vec2, f32, Pose)> {
        let window = &self.shown.as_ref()?.window;
        let size = window.inner_size().to_logical::<f32>(window.scale_factor());
        let size = Vec2::new(size.width, size.height).max(Vec2::ONE);
        let aspect = size.x / size.y;
        Some((size, aspect, self.stage.camera(aspect)))
    }

    fn under(&self) -> Option<Touch> {
        let (size, aspect, pose) = self.view()?;
        self.stage.touch(&pose, aspect, self.pointer / size)
    }

    /// Moves everything on and paints, unless the last picture is still being painted.
    fn frame(&mut self) {
        match self.output.check() {
            Some(Speakers::Lost) => self.app.say(NO_SPEAKERS),
            Some(Speakers::Back) => self.app.say("Speakers found"),
            None => {}
        }
        if self.output.take_dropouts() > 0
            && self.broke_up.is_none_or(|at| at.elapsed() > BROKE_UP_AGAIN)
        {
            self.broke_up = Some(Instant::now());
            self.app.say(BROKE_UP);
        }
        self.app.tick();
        if self.painting {
            return;
        }
        if self.shown.is_none() {
            return;
        }
        self.stage.follow(&mut self.app);
        let now = Instant::now();
        // After a rest the clock starts afresh, so nothing leaps.
        let since = self
            .last_frame
            .map_or(1.0 / 60.0, |last| (now - last).as_secs_f64());
        let moving = self.stage.step(self.now(), since.min(1.0 / 30.0));
        self.land_or_lift();
        // The camera as it stands after this step: what is drawn is what the next click is
        // measured against.
        let Some((_, _, pose)) = self.view() else {
            return;
        };
        let zoomed = self.stage.view() == View::Screen;
        if self.app.zoomed != zoomed {
            self.app.zoomed = zoomed;
            self.app.changed = true;
        }
        // While the power comes up or dies the screen's backlight goes with it.
        let backlight = self.stage.backlight();
        if backlight != self.backlit {
            self.backlit = backlight;
            self.app.changed = true;
        }
        let step = self.app.moving();
        let redraw = self.app.changed || step != self.seen;
        self.seen = step;
        self.app.changed = false;
        self.place_os();
        let os_open = self.app.os.is_some();
        let on_device = os_open && !self.app.big_screen;
        let os_moving = os_open && self.app.os_moving();
        if !(moving || redraw || self.dirty || self.app.busy() || os_moving) {
            self.last_frame = None;
            return;
        }
        self.last_frame = Some(now);
        self.dirty = false;
        let Some(shown) = &self.shown else { return };
        let size = shown.window.inner_size();
        let size = (size.width.max(1), size.height.max(1));
        let scale = shown.window.scale_factor() as f32;
        // The touch screen is drawn on the device's screen, or over the whole window.
        let (target, density) = if on_device {
            (screen::SIZE, ON_DEVICE)
        } else {
            (size, scale)
        };
        let drawn = if os_open {
            let ticking = os_moving && self.os_painted.elapsed() >= OS_TICK;
            let due = redraw || ticking || self.os_drawn != Some(target);
            due.then(|| {
                let (pixels, hits) = os::draw(&self.app.os_view(), target, density);
                self.os_hits = hits;
                self.os_drawn = Some(target);
                self.os_painted = Instant::now();
                pixels
            })
        } else {
            self.os_drawn = None;
            self.os_hits.clear();
            None
        };
        let (on_screen, panel) = if on_device {
            (drawn, None)
        } else {
            (
                (redraw && !os_open).then(|| screen::draw(&self.app.page())),
                drawn,
            )
        };
        let on_screen = on_screen.map(|mut pixels| {
            if backlight < 1.0 {
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    for channel in &mut pixel[..3] {
                        *channel = (f32::from(*channel) * backlight) as u8;
                    }
                }
            }
            pixels
        });
        let Some(shown) = &self.shown else { return };
        let picture = Picture {
            size,
            pose,
            place: self.stage.placement(),
            parts: self.stage.states(),
            screen: on_screen,
            panel_on: os_open && !on_device,
            panel,
        };
        self.painting = shown.painter.send(picture).is_ok();
    }

    // ---------- mouse ----------

    fn aspect(&self) -> f32 {
        self.view().map_or(1.0, |(_, aspect, _)| aspect)
    }

    /// A value moved one visible step: a small click, heard and felt.
    fn detent(&mut self, control: Control) {
        if self.last_detent.elapsed() < DETENT_GAP {
            return;
        }
        self.last_detent = Instant::now();
        self.sound(Sound::Detent, control, 1.0);
        if self.app.feel {
            haptic();
        }
    }

    fn share(&self, control: Control) -> f64 {
        match control {
            Control::Knob(VOLUME) => self.app.volume.into(),
            Control::Knob(GAIN) => self.app.gain.into(),
            Control::Knob(SELECT) => 0.0,
            Control::Knob(knob) => self.app.dials()[knob].share.into(),
            _ => self.app.level().into(),
        }
    }

    fn set(&mut self, control: Control, share: f64) {
        let before = self.reading(control);
        let from = self.share(control) as f32;
        match control {
            Control::Knob(VOLUME) => self.app.set_volume(share as f32),
            Control::Knob(GAIN) => self.app.set_gain(share as f32),
            Control::Knob(SELECT) => {}
            Control::Knob(knob) => self.app.set_dial(knob, share),
            _ => self.app.set_fader(share as f32),
        }
        // The three knobs over the pads click from step to step; MAIN VOLUME, REC GAIN and the
        // fader are smooth pots and slide without a click, as real ones do: only their
        // friction is heard, and the soft stop at either end.
        let smooth = matches!(control, Control::Knob(VOLUME | GAIN) | Control::Fader);
        if !smooth && self.reading(control) != before {
            self.detent(control);
        }
        let to = self.share(control) as f32;
        if smooth {
            self.slide_on(control, (to - from).abs());
        }
        let inside = |share: f32| share > 0.0 && share < 1.0;
        if control != Control::Knob(SELECT) && inside(from) && !inside(to) {
            // How hard it arrives: its last move, as if it made sixty of them a second.
            let speed = (to - from).abs() * 60.0 * SLIDE_FAST;
            self.sound(Sound::Stop, control, speed);
        }
    }

    /// A smooth control moved this much of its travel: every so often a grain of friction,
    /// louder the faster it goes.
    fn slide_on(&mut self, control: Control, moved: f32) {
        let (last, travelled) = self.slid;
        let since = last.elapsed();
        // What an earlier drag left over is forgotten.
        let travelled = if since > SLIDE_GAP * 2 {
            moved
        } else {
            travelled + moved
        };
        if since < SLIDE_GAP || travelled <= 0.0 {
            self.slid.1 = travelled;
            return;
        }
        // After a rest only the last move counts, not the time it sat still.
        let seconds = since.as_secs_f32().min(SLIDE_GAP.as_secs_f32() * 2.0);
        self.slid = (Instant::now(), 0.0);
        self.sound(Sound::Slide, control, travelled / seconds * SLIDE_FAST);
    }

    /// The device leaves the table with a faint sound of its feet, and comes back onto them
    /// with a soft thump, harder the faster it comes down.
    fn land_or_lift(&mut self) {
        let lift = self.stage.hand.lift;
        // The table takes its speed the moment it lands, so the last one seen in the air counts.
        if lift.value > 0.0 {
            self.falling = -lift.velocity;
        }
        if !self.aloft && lift.value > LIFTED.0 {
            self.aloft = true;
            self.app.touch(Sound::Lift, 1.0, 0.0, 0.0);
        } else if self.aloft && lift.target <= 0.0 && lift.value < LIFTED.1 {
            self.aloft = false;
            let force = (self.falling / LAND_FAST) as f32;
            self.app.touch(Sound::Land, force, 0.0, 0.0);
        }
    }

    /// What a control reads, as far as anyone can see: the dial's words, or steps of 5 %.
    fn reading(&self, control: Control) -> String {
        match control {
            Control::Knob(knob) if knob < 3 => self.app.dials()[knob].value.clone(),
            _ => format!("{:.0}", self.share(control) * 20.0),
        }
    }

    fn select(&mut self, steps: i32) {
        self.stage.selected += steps;
        self.app.turn_select(steps);
        self.detent(Control::Knob(SELECT));
    }

    /// Something pressed on a wall of the device.
    fn wall(&mut self, control: Control) {
        match control {
            Control::Setting(which) => {
                let on = !self.app.setting(which);
                self.app.set_setting(which, on);
                self.sound(Sound::Switch, control, 1.0);
                if self.app.feel {
                    haptic();
                }
                Prefs::of(&self.app).save();
            }
            // Switched off, its lights die away first; then the app goes.
            Control::Port(port) if PORTS[port] == "power" => {
                self.sound(Sound::Switch, control, 1.0);
                self.stage.switch_off();
                self.quitting = true;
            }
            Control::Port(port) => {
                self.sound(Sound::Jack, control, 1.0);
                self.app.port(PORTS[port]);
            }
            _ => {}
        }
    }

    /// Moves the camera to wherever the touch screen is now shown, and closes it if the camera leaves.
    fn place_os(&mut self) {
        let want = self.app.os.map(|_| self.app.big_screen);
        if want != self.os_where {
            let aspect = self.aspect();
            match (self.os_where, want) {
                (_, Some(false)) => self.stage.look(View::Screen, aspect),
                (Some(false), _) if self.stage.view() == View::Screen => {
                    self.stage.look(View::Top, aspect);
                }
                _ => {}
            }
            self.os_where = want;
            self.os_drawn = None;
            self.app.changed = true;
        }
        if want == Some(false) && self.stage.view() != View::Screen {
            self.release_os_pointer();
            self.app.close_os();
            self.os_where = None;
        }
    }

    /// Window points to one point of the touch screen on the device, seen close.
    fn os_zoom(&self) -> f32 {
        self.view().map_or(1.0, |(size, _, _)| {
            size.x / (screen::SIZE.0 as f32 / ON_DEVICE)
        })
    }

    /// Where the pointer is on the touch screen, in its points.
    fn os_point(&self) -> Option<(f32, f32)> {
        if self.app.big_screen {
            return Some((self.pointer.x, self.pointer.y));
        }
        let touch = self.under()?;
        (touch.control == Control::Screen).then(|| {
            let (wide, tall) = screen::SIZE;
            (
                touch.at.x * wide as f32 / ON_DEVICE,
                touch.at.y * tall as f32 / ON_DEVICE,
            )
        })
    }

    fn mouse_down(&mut self) {
        if self.app.os.is_some() {
            match self.os_point() {
                Some(point) => {
                    if let Some(hit) = os::hit_at(&self.os_hits, point) {
                        self.app.touch(Sound::Glass, 1.0, 0.0, 0.0);
                        self.os_held = Some((hit, self.pointer));
                        match self.app.os_press(hit, point) {
                            Ask::ChooseFile => self.choose_file(),
                            Ask::FindFile(sound) => self.find_file(sound),
                            Ask::ChooseFolder => self.choose_samples(),
                            Ask::Nothing => {}
                        }
                    }
                    return;
                }
                // Off the screen: the keys and pads still work; anywhere else leads back.
                None if self.under().is_none() => {
                    self.app.close_os();
                    return;
                }
                None => {}
            }
        }
        let Some(touch) = self.under() else {
            // The rim below the pads leads down to the settings, the back rim round to the jacks.
            if !self.stage.hand.up()
                && let Some((size, aspect, pose)) = self.view()
                && let Some(wall) = self.stage.rim(&pose, aspect, self.pointer / size)
            {
                self.stage.look(wall, aspect);
                return;
            }
            // Off the controls: take the device up and turn it.
            if !self.stage.hand.up() {
                self.stage.pick_up(self.aspect());
            } else {
                self.stage.hand.grab();
            }
            self.turning = Some((self.pointer, 0.0));
            if let Some(shown) = &self.shown {
                shown.window.set_cursor(CursorIcon::Grabbing);
            }
            return;
        };
        let control = touch.control;
        // A wall's controls are reached by going there first; using the top brings the camera back up.
        let wall = match control {
            Control::Setting(_) => Some(View::Front),
            Control::Port(_) => Some(View::Back),
            _ => None,
        };
        let seen = self.stage.view();
        if !self.stage.hand.up() && wall.is_some_and(|wall| wall != seen) {
            self.stage.look(wall.unwrap_or(View::Top), self.aspect());
            return;
        }
        if wall.is_none() && matches!(seen, View::Front | View::Back) {
            self.stage.look(View::Top, self.aspect());
        }
        let twice = self
            .last_click
            .is_some_and(|(last, at)| last == control && at.elapsed() < DOUBLE_CLICK);
        self.last_click = Some((control, Instant::now()));
        self.pressed = Some(control);
        if !matches!(control, Control::Pad(_)) {
            self.hold(control, true);
        }
        match control {
            Control::Key(key) => self.app.press(key),
            // Higher up on the pad is harder.
            Control::Pad(pad) => {
                let velocity = (127.0 - touch.at.y * 75.0) as u8;
                self.slid_from = velocity;
                self.strike(pad, touch.at, velocity);
                self.app.press_pad(pad, velocity);
            }
            Control::Knob(VOLUME) if twice => self.app.set_volume(0.8),
            Control::Knob(GAIN) if twice => self.app.set_gain(0.5),
            Control::Knob(knob) if twice && knob != SELECT => self.app.reset_dial(knob),
            Control::Screen => {
                self.sound(Sound::Glass, control, 1.0);
                self.touch_screen(touch.at);
            }
            Control::Setting(_) | Control::Port(_) => self.wall(control),
            Control::Knob(_) | Control::Fader => {}
        }
        if matches!(control, Control::Knob(_) | Control::Fader) {
            let share = self.share(control);
            self.grip = Some(Grip {
                touch,
                from: self.pointer,
                last: self.pointer,
                share,
                moved: 0.0,
            });
        }
    }

    /// A finger on the small screen, at this point of it (0 to 1 across and down).
    fn touch_screen(&mut self, at: Vec2) {
        match screen::spot(&self.app.page(), at.x, at.y) {
            // The corner button opens the screen to the whole window.
            Some(Spot::Zoom) => {
                self.release_os_pointer();
                self.app.open_os();
            }
            // The values on the screen move by a click or a drag along their bars, no knob needed.
            Some(Spot::Dial(index, share)) => {
                self.screen_dial = Some(index);
                self.set(Control::Knob(index), share.into());
            }
            _ => {
                if self.app.click_screen(at.x, at.y) {
                    self.choose_file();
                }
            }
        }
    }

    fn drag(&mut self) {
        if self.app.os.is_some() {
            let point = self.os_point();
            if let Some((hit, from)) = self.os_held {
                let by = (self.pointer - from)
                    / if self.app.big_screen {
                        1.0
                    } else {
                        self.os_zoom()
                    };
                if let Some(point) = point {
                    self.app.os_drag(hit, point, (by.x, by.y));
                }
                return;
            }
            let under =
                point.and_then(|point| os::hit_at(&self.os_hits, point).map(|hit| hit.spot));
            // Over the grid and the wave every move shows; elsewhere only a new place does.
            let follows = matches!(
                under,
                Some(os::Spot::Cells { .. } | os::Spot::Wave | os::Spot::CutAdd { .. })
            );
            if under != self.os_hover || follows {
                self.os_hover = under;
                self.app.os_pointer = point;
                self.app.changed = true;
            }
            if let Some(shown) = &self.shown {
                // The tempo slides when dragged up or down, so its pointer says so.
                shown.window.set_cursor(match under {
                    Some(os::Spot::Tempo) => CursorIcon::NsResize,
                    // What slides sideways says so.
                    Some(os::Spot::Trim { .. } | os::Spot::CutMove { .. } | os::Spot::ZoomBar) => {
                        CursorIcon::EwResize
                    }
                    Some(_) => CursorIcon::Pointer,
                    None => CursorIcon::Default,
                });
            }
            return;
        }
        if let Some((last, gone)) = self.turning {
            let height = self.view().map_or(800.0, |(size, _, _)| size.y);
            let by = self.pointer - last;
            let per = TURN_PER_SCREEN.to_radians() / height;
            self.stage.hand.turn(Vec3::Y, by.x * per);
            self.stage.hand.turn(Vec3::X, by.y * per);
            self.turning = Some((self.pointer, gone + by.length()));
            return;
        }
        if let Some(index) = self.screen_dial {
            if let Some(touch) = self
                .under()
                .filter(|touch| touch.control == Control::Screen)
            {
                let share = screen::dial_share(index, touch.at.x);
                self.set(Control::Knob(index), share.into());
            }
            return;
        }
        if let Some(Control::Pad(held)) = self.pressed {
            self.slide_on_pads(held);
        }
        let Some(mut grip) = self.grip.take() else {
            self.hover_screen();
            if let Some(shown) = &self.shown {
                let under = self.under().map(|touch| touch.control);
                // Off the controls, the rims say where a click on them leads.
                let rim = match under {
                    None if !self.stage.hand.up() => {
                        self.view().and_then(|(size, aspect, pose)| {
                            self.stage.rim(&pose, aspect, self.pointer / size)
                        })
                    }
                    _ => None,
                };
                let help = match (under, rim) {
                    (Some(control), _) => Some(keys::hint(control, help(control))),
                    (None, Some(wall)) => rim_help(wall).map(str::to_owned),
                    (None, None) => None,
                };
                self.app.set_help(help);
                let icon = match (under, rim) {
                    (Some(Control::Knob(_) | Control::Fader), _) => CursorIcon::Grab,
                    (Some(_), _) | (None, Some(_)) => CursorIcon::Pointer,
                    (None, None) => CursorIcon::Grab,
                };
                shown.window.set_cursor(icon);
            }
            return;
        };
        let by = (self.pointer - grip.last).as_dvec2();
        grip.last = self.pointer;
        grip.moved = grip.moved.max((self.pointer - grip.from).length().into());
        if grip.moved > STILL {
            let fine = if self.modifiers.alt_key() { 0.2 } else { 1.0 };
            match grip.touch.control {
                Control::Knob(SELECT) => {
                    grip.share += (by.x - by.y) / SELECT_STEP;
                    let steps = grip.share.trunc();
                    grip.share -= steps;
                    if steps != 0.0 {
                        self.select(steps as i32);
                    }
                }
                control => {
                    let turn = if control == Control::Fader {
                        -by.y
                    } else {
                        by.x - by.y
                    };
                    let length = match control {
                        Control::Fader => self.slide(),
                        Control::Knob(knob) if knob < 3 => KNOB_DRAG / self.app.dial_reach(knob),
                        _ => KNOB_DRAG,
                    };
                    grip.share = (grip.share + turn * fine / length).clamp(0.0, 1.0);
                    self.set(control, grip.share);
                }
            }
        }
        self.grip = Some(grip);
    }

    /// How long the fader's slot is in the window.
    fn slide(&self) -> f64 {
        self.view().map_or(200.0, |(size, aspect, _)| {
            f64::from(size.y.min(size.x / aspect)) * 0.18
        })
    }

    /// Lights up what on the screen a click would do.
    fn hover_screen(&mut self) {
        let point = self
            .under()
            .filter(|touch| touch.control == Control::Screen)
            .map(|touch| (touch.at.x, touch.at.y));
        let spot = point
            .and_then(|(x, y)| screen::spot(&self.app.page(), x, y))
            .map(|spot| match spot {
                // Along a bar only which bar counts; along the wave every move shows.
                Spot::Dial(index, _) => Spot::Dial(index, 0.0),
                other => other,
            });
        if spot != self.hovered {
            self.hovered = spot;
            self.app.pointer = point;
            self.app.changed = true;
        }
    }

    /// Forgets the pointer on the full-window screen, and lets go of what it held.
    fn release_os_pointer(&mut self) {
        if let Some((hit, _)) = self.os_held.take() {
            self.app.os_release(hit);
        }
        self.os_hover = None;
        self.app.os_pointer = None;
    }

    /// A finger held down and moved over the pads: the pad under it rocks after it, and when
    /// it crosses onto the next pad that one is struck as hard as the first, as on any pads.
    fn slide_on_pads(&mut self, held: usize) {
        let Some(touch) = self.under() else { return };
        match touch.control {
            Control::Pad(pad) if pad == held => self.stage.lean(touch.control, touch.at),
            Control::Pad(pad) => {
                self.hold(Control::Pad(held), false);
                self.app.release_pad(held);
                self.pressed = Some(touch.control);
                self.strike(pad, touch.at, self.slid_from);
                self.app.press_pad(pad, self.slid_from);
            }
            _ => {}
        }
    }

    fn mouse_up(&mut self) {
        if let Some((hit, _)) = self.os_held.take() {
            self.app.os_release(hit);
            return;
        }
        self.screen_dial = None;
        if let Some((_, gone)) = self.turning.take() {
            // A click without a turn puts it back on the table; after a turn it stays in the hand.
            if f64::from(gone) <= STILL {
                self.stage.put_down(self.aspect());
            } else {
                self.stage.hand.let_go();
            }
            if let Some(shown) = &self.shown {
                shown.window.set_cursor(CursorIcon::Default);
            }
            return;
        }
        let grip = self.grip.take();
        let Some(control) = self.pressed.take() else {
            return;
        };
        self.hold(control, false);
        match control {
            Control::Pad(pad) => self.app.release_pad(pad),
            Control::Key(key) => self.app.let_go(key),
            _ => {}
        }
        let clicked = grip.is_some_and(|grip| grip.moved <= STILL);
        if control == Control::Knob(SELECT) && clicked && self.app.push_select() {
            self.choose_file();
        }
    }

    fn wheel(&mut self, by: f64) {
        if self.app.os.is_some() {
            // Over the Sample tab's wave the wheel zooms; three lines make it twice as close.
            let under = self
                .os_point()
                .and_then(|point| os::hit_at(&self.os_hits, point).map(|hit| (hit, point)));
            if let Some((hit, (x, _))) = under {
                self.app
                    .sample_wheel(hit, x, (by / (SCROLL_STEP * 3.0)) as f32);
            }
            return;
        }
        match self.under().map(|touch| touch.control) {
            Some(control @ (Control::Knob(0..=VOLUME | GAIN) | Control::Fader)) => {
                let id = if let Control::Knob(knob) = control {
                    knob
                } else {
                    9
                };
                // Small scrolls add up, even where the value moves in steps.
                let from = match self.scrolled {
                    Some((last, share, at)) if last == id && at.elapsed() < DOUBLE_CLICK => share,
                    _ => self.share(control),
                };
                let reach = match control {
                    Control::Knob(knob) if knob < 3 => self.app.dial_reach(knob),
                    _ => 1.0,
                };
                let share = (from + by * reach / 600.0).clamp(0.0, 1.0);
                self.scrolled = Some((id, share, Instant::now()));
                self.set(control, share);
            }
            Some(_) => {
                self.scroll -= by / SCROLL_STEP;
                let steps = self.scroll.trunc();
                self.scroll -= steps;
                if steps != 0.0 {
                    self.select(steps as i32);
                }
            }
            None => {}
        }
    }

    /// Asks where a missing sound's file is now.
    fn find_file(&mut self, sound: crate::project::model::SoundId) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Find the missing sound")
            .add_filter("Sound", &crate::media::files::EXTENSIONS);
        if let Some(shown) = &self.shown {
            dialog = dialog.set_parent(&*shown.window);
        }
        self.mouse_up();
        if let Some(path) = dialog.pick_file() {
            self.app.find_file(sound, path);
        }
    }

    /// Asks for the folder of your own samples, for the Library.
    fn choose_samples(&mut self) {
        let mut dialog = rfd::FileDialog::new().set_title("Choose your samples folder");
        if let Some(folder) = self.app.samples() {
            dialog = dialog.set_directory(folder);
        }
        if let Some(shown) = &self.shown {
            dialog = dialog.set_parent(&*shown.window);
        }
        self.mouse_up();
        if let Some(folder) = dialog.pick_folder() {
            self.app.set_samples(Some(folder));
            Prefs::of(&self.app).save();
        }
    }

    fn choose_file(&mut self) {
        let mut dialog =
            rfd::FileDialog::new().add_filter("Sound", &crate::media::files::EXTENSIONS);
        if let Some(shown) = &self.shown {
            dialog = dialog.set_parent(&*shown.window);
        }
        self.mouse_up();
        // The dialog swallows the key's way up: SELECT comes back out by itself.
        self.stage.press(Control::Knob(SELECT), false, self.now());
        self.app.add_files(dialog.pick_files().unwrap_or_default());
    }

    // ---------- keyboard ----------

    fn key(&mut self, event: &KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let down = event.state == ElementState::Pressed;
        // A pad key let go while Cmd/Ctrl is down or words are typed still lets its pad go.
        let busy = self.modifiers.super_key()
            || self.modifiers.control_key()
            || self.app.typing().is_some();
        if !down
            && busy
            && let Some(pad) = keys::pad(code)
        {
            self.stage.press(Control::Pad(pad), false, self.now());
            self.app.release_pad(pad);
            return;
        }
        // So does a held REPEAT or ERASE: Cmd/Ctrl or typing never eats its key-up.
        if !down
            && busy
            && self.alt_keys.contains(&code)
            && let Some(shortcut) = keys::shortcut(code)
        {
            self.alt_keys.retain(|held| *held != code);
            self.hold(Control::Key(shortcut.key), false);
            self.app.let_go(shortcut.key);
            return;
        }
        // Command keys belong to the menu bar.
        #[cfg(target_os = "macos")]
        if self.modifiers.super_key() {
            return;
        }
        // Without a menu bar, Ctrl does what Cmd does on a Mac, and never plays a pad.
        #[cfg(not(target_os = "macos"))]
        if self.modifiers.control_key() {
            if down
                && !event.repeat
                && let Some(action) = crate::menu::shortcut(code, self.modifiers.shift_key())
            {
                let _ = self.proxy.send_event(Event::Menu(action));
            }
            return;
        }
        if self.text_key(event, code, down) || self.tempo_key(code, down) {
            return;
        }
        // On the Sample tab the arrows move the trim handle last touched; SHIFT makes it finer.
        let nudge = match code {
            KeyCode::ArrowLeft => -1,
            KeyCode::ArrowRight => 1,
            _ => 0,
        };
        if nudge != 0 && self.app.nudges() {
            if down {
                self.app.nudge_trim(nudge, self.modifiers.shift_key());
            }
            return;
        }
        if down && code == KeyCode::Escape && self.app.shut_sound_list() {
            return;
        }
        if down && code == KeyCode::Escape && self.app.os.is_some() {
            self.release_os_pointer();
            self.app.close_os();
            return;
        }
        // Any key brings the camera back up from a wall; Escape does only that, from the screen too.
        if down && code == KeyCode::Escape && self.stage.view() == View::Screen {
            self.stage.look(View::Top, self.aspect());
            return;
        }
        if down && matches!(self.stage.view(), View::Front | View::Back) {
            self.stage.look(View::Top, self.aspect());
            if code == KeyCode::Escape {
                return;
            }
        }
        if let Some(pad) = keys::pad(code) {
            if !event.repeat {
                if down {
                    // Alt held for REPEAT or another pad-mode key is not a soft hit.
                    let soft = self.modifiers.alt_key() && self.alt_keys.is_empty();
                    let velocity = keys::velocity(soft);
                    self.strike(pad, Vec2::splat(0.5), velocity);
                    self.app.press_pad(pad, velocity)
                } else {
                    self.hold(Control::Pad(pad), false);
                    self.app.release_pad(pad)
                }
            }
            return;
        }
        if code == KeyCode::Escape && self.stage.hand.up() {
            if down {
                self.stage.put_down(self.aspect());
            }
            return;
        }
        let Some(shortcut) = keys::shortcut(code) else {
            return self.knob_key(code, down, event.repeat);
        };
        let key = shortcut.key;
        // A pad-mode key without Alt is a slip of the finger: it says what to hold and does
        // nothing, and its letting go is only felt if it was pressed for real.
        if shortcut.alt && down && !self.modifiers.alt_key() {
            if !event.repeat {
                self.app.say(format!(
                    "{} needs {} held: press {}",
                    shortcut.name,
                    keys::ALT,
                    shortcut.label
                ));
            }
            return;
        }
        if shortcut.alt && !down && !self.alt_keys.contains(&code) {
            return;
        }
        if shortcut.alt {
            self.alt_keys.retain(|held| *held != code);
            if down {
                self.alt_keys.push(code);
            }
        }
        if !event.repeat {
            self.hold(Control::Key(key), down);
            if down {
                self.app.press(key);
            } else {
                self.app.let_go(key);
            }
        }
    }

    /// Typing a BPM, and stepping it with the arrows on the Tempo page. True if the key was used.
    /// While words are typed, every key goes to them; none plays a pad.
    fn text_key(&mut self, event: &KeyEvent, code: KeyCode, down: bool) -> bool {
        if self.app.typing().is_none() {
            return false;
        }
        if !down {
            return true;
        }
        let key = match code {
            KeyCode::Backspace | KeyCode::Delete => TextKey::Erase,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Tab => TextKey::Done,
            KeyCode::Escape => TextKey::Cancel,
            _ => match &event.text {
                Some(text) => TextKey::Text(text.to_string()),
                None => return !is_modifier(code),
            },
        };
        self.app.type_text(key);
        self.dirty = true;
        true
    }

    fn tempo_key(&mut self, code: KeyCode, down: bool) -> bool {
        let typed = match code {
            KeyCode::Period | KeyCode::Comma | KeyCode::NumpadDecimal | KeyCode::NumpadComma => {
                Some(TypeKey::Point)
            }
            KeyCode::Backspace | KeyCode::Delete => Some(TypeKey::Erase),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(TypeKey::Done),
            KeyCode::Escape => Some(TypeKey::Cancel),
            code => digit(code).map(TypeKey::Digit),
        };
        if self.app.typed_tempo().is_some() {
            return match typed {
                // A pad held when typing began still lets go.
                Some(TypeKey::Digit(_)) if !down => false,
                Some(key) => {
                    if down {
                        self.app.type_tempo(key);
                    }
                    true
                }
                // SHIFT and the like don't end typing; any other key sets what was typed, then works as usual.
                None if is_modifier(code) => false,
                None => {
                    self.app.leave_typing_tempo();
                    false
                }
            };
        }
        if self.app.os.is_some() || self.app.screen != Screen::Tempo {
            return false;
        }
        // Number keys stay pads and knobs here, and SELECT (Enter) is the device's own push:
        // the number pad's digits, played on no pad, start typing the BPM.
        if is_numpad_digit(code) {
            if down {
                self.app.start_typing_tempo();
                if let Some(key) = typed {
                    self.app.type_tempo(key);
                }
            }
            return true;
        }
        let by = match code {
            KeyCode::ArrowUp | KeyCode::ArrowRight => 1,
            KeyCode::ArrowDown | KeyCode::ArrowLeft => -1,
            _ => return false,
        };
        if down {
            let fine = self.modifiers.shift_key() || self.app.fine_tempo();
            self.app.step_tempo(by, fine);
        }
        true
    }

    fn knob_key(&mut self, code: KeyCode, down: bool, again: bool) {
        match code {
            KeyCode::ArrowDown | KeyCode::ArrowRight if down => self.select(1),
            KeyCode::ArrowUp | KeyCode::ArrowLeft if down => self.select(-1),
            KeyCode::Minus if down => self.app.set_volume(self.app.volume - 0.05),
            KeyCode::Equal if down => self.app.set_volume(self.app.volume + 0.05),
            KeyCode::Enter if !again => {
                self.hold(Control::Knob(SELECT), down);
                if down && self.app.push_select() {
                    self.choose_file();
                }
            }
            // 5 6, 7 8 and 9 0 turn the three knobs down and up.
            KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8
            | KeyCode::Digit9
            | KeyCode::Digit0
                if down =>
            {
                let (knob, by) = match code {
                    KeyCode::Digit5 => (0, -1.0),
                    KeyCode::Digit6 => (0, 1.0),
                    KeyCode::Digit7 => (1, -1.0),
                    KeyCode::Digit8 => (1, 1.0),
                    KeyCode::Digit9 => (2, -1.0),
                    _ => (2, 1.0),
                };
                self.app.nudge(knob, by);
            }
            _ => {}
        }
    }
}

/// The number a number key types, on the top row or the keypad.
fn digit(code: KeyCode) -> Option<u8> {
    let digits = [
        (KeyCode::Digit0, KeyCode::Numpad0),
        (KeyCode::Digit1, KeyCode::Numpad1),
        (KeyCode::Digit2, KeyCode::Numpad2),
        (KeyCode::Digit3, KeyCode::Numpad3),
        (KeyCode::Digit4, KeyCode::Numpad4),
        (KeyCode::Digit5, KeyCode::Numpad5),
        (KeyCode::Digit6, KeyCode::Numpad6),
        (KeyCode::Digit7, KeyCode::Numpad7),
        (KeyCode::Digit8, KeyCode::Numpad8),
        (KeyCode::Digit9, KeyCode::Numpad9),
    ];
    digits
        .iter()
        .position(|(top, pad)| code == *top || code == *pad)
        .map(|at| at as u8)
}

fn is_numpad_digit(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Numpad0
            | KeyCode::Numpad1
            | KeyCode::Numpad2
            | KeyCode::Numpad3
            | KeyCode::Numpad4
            | KeyCode::Numpad5
            | KeyCode::Numpad6
            | KeyCode::Numpad7
            | KeyCode::Numpad8
            | KeyCode::Numpad9
    )
}

fn is_modifier(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
            | KeyCode::CapsLock
    )
}

/// The app's icon for the title bar and task bar; macOS takes it from the app bundle.
#[cfg(not(target_os = "macos"))]
fn icon() -> Option<winit::window::Icon> {
    /// Big enough for any task bar, small enough for every window system to take.
    const SIDE: u32 = 256;
    let bytes: &[u8] = include_bytes!("../assets/icon/icon.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let (width, height) = (info.width, info.height);
    if info.color_type != png::ColorType::Rgba || width == 0 || height == 0 {
        return None;
    }
    // Each pixel of the small icon is the average of the square of big ones it covers.
    let (small_width, small_height) = (width.min(SIDE), height.min(SIDE));
    let mut small = Vec::with_capacity((small_width * small_height * 4) as usize);
    for y in 0..small_height {
        let rows = y * height / small_height
            ..((y + 1) * height / small_height).max(y * height / small_height + 1);
        for x in 0..small_width {
            let columns = x * width / small_width
                ..((x + 1) * width / small_width).max(x * width / small_width + 1);
            let mut sum = [0u64; 4];
            for row in rows.clone() {
                for column in columns.clone() {
                    let at = ((row * width + column) * 4) as usize;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u64::from(pixels[at + channel]);
                    }
                }
            }
            let count = u64::from(rows.len() as u32 * columns.len() as u32);
            small.extend(sum.map(|total| (total / count) as u8));
        }
    }
    winit::window::Icon::from_rgba(small, small_width, small_height).ok()
}

/// Keeps movement smooth on a slower graphics card: while the device or the camera moves and
/// pictures come later than the display wants them, moving views are drawn smaller; once they
/// keep up for a good while, a size larger is tried again.
struct Pace {
    /// Seconds between two pictures on the display.
    period: f64,
    last: Option<Instant>,
    late: u32,
    on_time: u32,
    scale: f32,
    /// The largest size still worth trying: one that was tried and fell behind again soon
    /// is not tried again.
    ceiling: f32,
    raised: bool,
}

impl Pace {
    /// Late pictures in a row, less on-time ones, before moving views are drawn smaller.
    const LATE: u32 = 6;
    /// Moving pictures in a row on time before a larger size is tried again.
    const ON_TIME: u32 = 240;
    const STEP: f32 = 0.125;

    fn new(period: f64) -> Self {
        Self {
            period: period.clamp(1.0 / 360.0, 1.0 / 24.0),
            last: None,
            late: 0,
            on_time: 0,
            scale: 1.0,
            ceiling: 1.0,
            raised: false,
        }
    }

    /// A picture went to the display. Gives back the new size to draw moving views at,
    /// when it changes.
    fn shown(&mut self, moved: bool, now: Instant) -> Option<f32> {
        let last = self.last.replace(now).filter(|_| moved);
        if !moved {
            self.last = None;
            return None;
        }
        let gap = now.duration_since(last?).as_secs_f64();
        // A pause between moves, not a slow picture.
        if gap > 0.5 {
            return None;
        }
        if gap > self.period * 1.5 {
            self.late += 1;
            self.on_time = 0;
        } else {
            self.late = self.late.saturating_sub(1);
            self.on_time += 1;
        }
        let smallest = crate::device::render::SMALLEST;
        if self.late >= Self::LATE && self.scale > smallest {
            if self.raised {
                self.ceiling = self.scale - Self::STEP;
            }
            self.raised = false;
            self.scale = (self.scale - Self::STEP).max(smallest);
        } else if self.on_time >= Self::ON_TIME && self.raised {
            // The larger size held up: it stays.
            self.raised = false;
            self.on_time = 0;
            return None;
        } else if self.on_time >= Self::ON_TIME && self.scale < self.ceiling {
            self.scale = (self.scale + Self::STEP).min(self.ceiling);
            self.raised = true;
        } else {
            return None;
        }
        self.late = 0;
        self.on_time = 0;
        Some(self.scale)
    }
}

/// Runs on its own thread, so the pads never wait for the picture.
fn paint(
    instance: &wgpu::Instance,
    surface: &wgpu::Surface,
    size: (u32, u32),
    model: &Model,
    pictures: &Receiver<Picture>,
    proxy: &EventLoopProxy<Event>,
    mut pace: Pace,
) -> Result<(), Box<dyn std::error::Error>> {
    let (adapter, device, queue) = gpu(instance, Some(surface))?;
    let card = adapter.get_info();
    eprintln!("Drawing with {} ({:?})", card.name, card.backend);
    let mut config = surface.get_default_config(&adapter, size.0, size.1).ok_or(
        if cfg!(target_os = "macos") {
            "This Mac can't show the device"
        } else {
            "This computer can't show the device"
        },
    )?;
    config.format = config.format.add_srgb_suffix();
    config.present_mode = wgpu::PresentMode::AutoVsync;
    config.desired_maximum_frame_latency = 1;
    surface.configure(&device, &config);
    let mut renderer = Renderer::new(device, queue, config.format, model);
    let mut last: Option<Picture> = None;
    loop {
        // While the view holds still, its last picture is drawn again, a little finer each time.
        let (mut picture, refine) = match last.take() {
            Some(old) if !old.panel_on && renderer.refining() => match pictures.try_recv() {
                Ok(picture) => (picture, false),
                Err(TryRecvError::Empty) => (old, true),
                Err(TryRecvError::Disconnected) => break,
            },
            _ => match pictures.recv() {
                Ok(picture) => (picture, false),
                Err(_) => break,
            },
        };
        if let Some(screen) = picture.screen.take() {
            renderer.show(&screen);
        }
        if let Some(panel) = picture.panel.take() {
            renderer.show_panel(picture.size, &panel);
        }
        if (config.width, config.height) != picture.size {
            (config.width, config.height) = picture.size;
            surface.configure(&renderer.device, &config);
        }
        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                let view = texture.texture.create_view(&Default::default());
                if picture.panel_on {
                    renderer.draw_panel(&view);
                } else {
                    renderer.draw(
                        &view,
                        picture.size,
                        &picture.pose,
                        &picture.place,
                        &picture.parts,
                    );
                }
                renderer.queue.present(texture);
                let moved = !picture.panel_on && renderer.moved();
                if let Some(scale) = pace.shown(moved, Instant::now()) {
                    renderer.set_scale(scale);
                }
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&renderer.device, &config);
                let _ = proxy.send_event(Event::Wake);
            }
            // Hidden: go slowly until it shows again.
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
        if !refine && proxy.send_event(Event::Painted).is_err() {
            break;
        }
        last = Some(picture);
    }
    Ok(())
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    /// Feeds `count` moving pictures `gap` seconds apart; gives back the last new size.
    fn feed(pace: &mut Pace, at: &mut Instant, gap: f64, count: usize) -> Option<f32> {
        let mut scale = None;
        for _ in 0..count {
            *at += Duration::from_secs_f64(gap);
            scale = pace.shown(true, *at).or(scale);
        }
        scale
    }

    #[test]
    fn a_card_that_keeps_up_draws_at_full_size() {
        let (mut pace, mut at) = (Pace::new(1.0 / 60.0), Instant::now());
        assert_eq!(feed(&mut pace, &mut at, 1.0 / 60.0, 1000), None);
        assert_eq!(pace.scale, 1.0);
    }

    #[test]
    fn late_pictures_shrink_moving_views_down_to_the_smallest() {
        let (mut pace, mut at) = (Pace::new(1.0 / 60.0), Instant::now());
        assert_eq!(feed(&mut pace, &mut at, 1.0 / 30.0, 8), Some(0.875));
        feed(&mut pace, &mut at, 1.0 / 20.0, 200);
        assert_eq!(pace.scale, crate::device::render::SMALLEST);
    }

    #[test]
    fn pauses_and_still_pictures_are_not_late() {
        let (mut pace, mut at) = (Pace::new(1.0 / 60.0), Instant::now());
        for _ in 0..50 {
            feed(&mut pace, &mut at, 1.0 / 60.0, 1);
            at += Duration::from_secs(1);
            assert_eq!(pace.shown(false, at), None);
        }
        assert_eq!(pace.scale, 1.0);
    }

    #[test]
    fn a_larger_size_that_falls_behind_again_is_not_tried_again() {
        let (mut pace, mut at) = (Pace::new(1.0 / 60.0), Instant::now());
        feed(&mut pace, &mut at, 1.0 / 30.0, 8);
        assert_eq!(pace.scale, 0.875);
        // Keeps up at the smaller size, so the full size is tried, and falls behind again.
        assert_eq!(feed(&mut pace, &mut at, 1.0 / 60.0, 240), Some(1.0));
        assert_eq!(feed(&mut pace, &mut at, 1.0 / 30.0, 8), Some(0.875));
        assert_eq!(feed(&mut pace, &mut at, 1.0 / 60.0, 2000), None);
        assert_eq!(pace.scale, 0.875);
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    #[test]
    fn the_window_icon_comes_from_the_bundled_picture() {
        assert!(super::icon().is_some());
    }
}
