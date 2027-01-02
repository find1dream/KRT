//! The window: connects the window system, the session and the renderer.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tracing::{debug, error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{self, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{CursorIcon, Window, WindowId};

use crate::banner::{self, Banner};
use crate::bar::{self, Bar};
use crate::clipboard::{self, Board, Clipboard};
use crate::config::{Config, ConfigError, Effects, FontConfig, FontSize, Level, PowerSaving};
use crate::font::{FontError, Fonts};
use crate::frame::{FrameClock, Wake};
use crate::geometry::{Curvature, Layout};
use crate::input::ime::Composer;
use crate::input::keyboard::{Key, Shortcut, Special, Typed, latin_key};
use crate::input::{Modifiers, mouse, paste};
use crate::labels::{Choice, Label, Labels, Target, What};
use crate::notify::{self, Running};
use crate::open;
use crate::pty::{Command, PtyError};
use crate::render::{self, Glyphs, Gpu, Moment, Overlay, RenderError, Renderer, Scene};
use crate::select::{Outcome, Selecting};
use crate::session::{Progress, Session};
use crate::sound::{Player, Sound};
use crate::term::{
    Anchor, Event, Link, MouseMode, Place, Point, Seek, SelectionKind, Size, Terminal,
};
use crate::theme::Theme;
use crate::tube::Tube;
use crate::watch;

/// Time for program output per turn of the event loop, so that input is never starved.
const OUTPUT_BUDGET: Duration = Duration::from_millis(8);
/// A program that does not finish a synchronized update in this time is ignored.
const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
/// Least time between opening the GPU and opening it again, in case it keeps failing.
const GPU_INTERVAL: Duration = Duration::from_secs(2);
/// Attempts to open a GPU that never shows anything before giving up.
const MAX_GPU_FAILURES: u32 = 5;
/// Time between attempts to draw to a window that cannot be drawn to.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Time for searching between looking for events. Long texts need several of these.
const SEARCH_BUDGET: Duration = Duration::from_millis(5);
/// Keys that are kept while a search goes on.
const MAX_WAITING: usize = 256;
const ZOOM_STEP: f32 = 2.0;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Pty(#[from] PtyError),
    #[error(transparent)]
    Font(#[from] FontError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("cannot start the clipboard thread")]
    Clipboard(#[source] std::io::Error),
    #[error("cannot connect to a Wayland or X11 display")]
    EventLoop(#[from] winit::error::EventLoopError),
    #[error("cannot create a window")]
    Window(#[from] winit::error::OsError),
    #[error("the GPU keeps failing")]
    Gpu,
}

/// Messages from other threads.
enum Message {
    /// The program wrote something or exited.
    Output,
    /// Glyphs from system fonts are ready.
    Glyphs,
    /// For the bar for searching with this number, or for the program.
    Paste(String, Option<u64>),
    /// The configuration file was written.
    Config(Box<Result<NewConfig, String>>),
    /// Whether the computer runs on its battery.
    Power(bool),
    /// The connection to the GPU with this number does not work any more.
    GpuLost(u64),
}

/// Read from the file, with the fonts if other ones are needed.
struct NewConfig {
    config: Config,
    fonts: Option<Fonts>,
}

/// Sends messages to the event loop, which is created after the threads are started.
#[derive(Debug, Clone, Default)]
struct Mailbox(Arc<OnceLock<EventLoopProxy<Message>>>);

impl Mailbox {
    fn send(&self, message: Message) {
        // Messages before the event loop exists are not lost: everything is polled once
        // when the window appears. Afterwards this only fails while shutting down.
        if let Some(proxy) = self.0.get() {
            let _ = proxy.send_event(message);
        }
    }
}

/// Runs the terminal until the program exits or the window is closed. The configuration is
/// read again when the file changes.
pub fn run(
    config: Config,
    config_path: Option<PathBuf>,
    config_file: Option<PathBuf>,
    mut command: Command,
) -> Result<(), AppError> {
    // Someone who runs a specific command wants to see that.
    let with_banner = config.banner && command.argv.is_empty();
    if command.argv.is_empty() {
        command.argv = config.shell.iter().map(OsString::from).collect();
    }
    let theme = Theme::new(&config.screen);
    let mailbox = Mailbox::default();

    // Everything that can fail because of the configuration comes before the window.
    let fonts = load_fonts(&config.font, &mailbox)?;
    let size = Size::new(
        usize::from(config.window.columns),
        usize::from(config.window.rows),
    );
    let notify = mailbox.clone();
    let session = Session::with_cell(
        &command,
        size,
        // Corrected once the scale of the monitor is known. Programs may ask before that.
        fonts.metrics().cell,
        config.scrollback.get(),
        theme.reported_colors(),
        move || notify.send(Message::Output),
    )?;
    let deliver = mailbox.clone();
    let clipboard = Clipboard::start(move |text, bar| deliver.send(Message::Paste(text, bar)))
        .map_err(AppError::Clipboard)?;

    let event_loop = EventLoop::<Message>::with_user_event().build()?;
    // The cell was just created, so this cannot fail.
    let _ = mailbox.0.set(event_loop.create_proxy());

    let mut app = App {
        clock: clock(&config, false),
        curvature: Curvature::new(config.effects.curvature),
        on_battery: None,
        title: String::new(),
        config_error: None,
        font_size: config.font.size,
        config,
        theme,
        session,
        glyphs: Glyphs::new(fonts),
        clipboard,
        mailbox,
        composer: Composer::default(),
        selecting: None,
        waiting: VecDeque::new(),
        labels: None,
        briefly: None,
        key_was_taken: false,
        key_is_done: false,
        ime_allowed: true,
        ime_area: None,
        modifiers: Modifiers::default(),
        pointer: Pointer::default(),
        focused: false,
        running: Running::default(),
        player: None,
        hum: 0.0,
        config_file,
        sync_since: None,
        view: None,
        gpu_number: 0,
        gpu_opened: Instant::now(),
        gpu_lost: false,
        gpu_failures: 0,
        rescaled: false,
        failure: None,
        // Covers everything that happened before the event loop existed.
        output_waiting: true,
        tube: Tube::on(),
        bar: Bar::default(),
        banner: if with_banner {
            Banner::start(Instant::now())
        } else {
            Banner::off()
        },
        started: Instant::now(),
    };
    if let Some(path) = config_path {
        app.watch_config(path);
    }
    app.watch_power();
    event_loop.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

fn load_fonts(config: &FontConfig, mailbox: &Mailbox) -> Result<Fonts, FontError> {
    let notify = mailbox.clone();
    Fonts::new(config, config.size.get(), move || {
        notify.send(Message::Glyphs);
    })
}

fn clock(config: &Config, on_battery: bool) -> FrameClock {
    FrameClock::new(&config.active_effects(on_battery)).limited(config.saves_power(on_battery))
}

/// Window and GPU state, created once the event loop runs.
struct View {
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
    layout: Layout,
    visible: bool,
    /// There was nothing to draw to; not tried again before this.
    retry_at: Option<Instant>,
}

#[derive(Debug, Default)]
struct Pointer {
    /// In the window.
    inside: bool,
    /// It looks like one.
    hand: bool,
    /// Cell under the pointer and whether it is in the right half.
    at: Point,
    right_half: bool,
    buttons: mouse::Buttons,
    /// Time and place, and how many there were in a row.
    last_click: Option<(Instant, Point, u8)>,
    /// Wheel movement that did not make up a whole line yet.
    wheel: mouse::Wheel,
}

/// Selecting that ends once something was chosen.
#[derive(Debug, Clone, Copy)]
struct Briefly {
    /// The view was not scrolled back.
    at_end: bool,
}

struct App {
    config: Config,
    /// Why the file with the configuration was not used when it changed.
    config_error: Option<String>,
    /// Unknown unless something depends on it.
    on_battery: Option<bool>,
    /// Chosen by the program.
    title: String,
    theme: Theme,
    session: Session,
    glyphs: Glyphs,
    clipboard: Clipboard,
    mailbox: Mailbox,
    composer: Composer,
    /// While the keyboard moves a cursor instead of typing.
    selecting: Option<Selecting>,
    /// Keys that came while the cursor was still on its way to a match.
    waiting: VecDeque<(Typed, Modifiers)>,
    labels: Option<Labels>,
    /// Selecting ends once something was chosen.
    briefly: Option<Briefly>,
    /// The last key was pressed while the keyboard selected.
    key_was_taken: bool,
    /// It chose a label and does nothing else while it is held.
    key_is_done: bool,
    ime_allowed: bool,
    /// What the input method knows about the place of the cursor.
    ime_area: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    clock: FrameClock,
    curvature: Curvature,
    font_size: FontSize,
    modifiers: Modifiers,
    pointer: Pointer,
    focused: bool,
    running: Running,
    /// Once there was something to hear.
    player: Option<Player>,
    /// Volume of the hum at the moment.
    hum: f32,
    /// The one that was asked for, for other windows.
    config_file: Option<PathBuf>,
    /// When the program started the synchronized update in progress.
    sync_since: Option<Instant>,
    view: Option<View>,
    /// Number of the current GPU connection.
    gpu_number: u64,
    gpu_opened: Instant,
    /// The GPU has to be opened again.
    gpu_lost: bool,
    /// Connections in a row that did not show a single picture.
    gpu_failures: u32,
    /// The scale of the monitor changed and the window did not get its new size yet.
    rescaled: bool,
    failure: Option<AppError>,
    /// Output has to be processed before waiting for events again. Messages only set this:
    /// winit handles all messages before any input, so work done there could block input.
    output_waiting: bool,
    banner: Banner,
    tube: Tube,
    bar: Bar,
    started: Instant,
}

impl App {
    // ----- Configuration -------------------------------------------------------------

    fn watch_config(&self, path: PathBuf) {
        let (mailbox, file) = (self.mailbox.clone(), path.clone());
        let mut font = self.config.font.clone();
        // In the thread that watches the file, as looking through all fonts takes time.
        let mut read = move || -> Result<NewConfig, String> {
            let config = Config::read(&file).map_err(|error| match &error {
                ConfigError::Read { source, .. } => format!("{error}: {source}"),
                ConfigError::Invalid { .. } => error.to_string(),
            })?;
            let mut fonts = None;
            if config.font != font {
                fonts =
                    Some(load_fonts(&config.font, &mailbox).map_err(|error| error.to_string())?);
                font = config.font.clone();
            }
            Ok(NewConfig { config, fonts })
        };
        let mailbox = self.mailbox.clone();
        let changed = move || mailbox.send(Message::Config(Box::new(read())));
        match watch::file(&path, changed) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                debug!("there is no configuration to watch");
            }
            Err(error) => warn!(%error, "changes of the configuration need a new window"),
        }
    }

    /// Follows the power supply if something depends on it.
    fn watch_power(&mut self) {
        if self.on_battery.is_some() || self.config.power_saving != PowerSaving::OnBattery {
            return;
        }
        // Only once, also if it fails.
        self.on_battery = Some(false);
        let mailbox = self.mailbox.clone();
        if let Err(error) = watch::power(move |on| mailbox.send(Message::Power(on))) {
            warn!(%error, "cannot tell whether the computer runs on its battery");
        }
    }

    /// Takes over a configuration that changed. What only matters for new windows is ignored.
    fn reconfigure(&mut self, new: Result<NewConfig, String>) {
        let error = match new {
            Ok(new) => {
                if new.config != self.config || new.fonts.is_some() {
                    self.adopt(new);
                }
                None
            }
            Err(error) => {
                // It may quote the file, which does not belong into logs.
                warn!("the new configuration has a mistake, see the title of the window");
                Some(error)
            }
        };
        self.config_error = error;
        self.show_title();
    }

    fn adopt(&mut self, NewConfig { config, fonts }: NewConfig) {
        if let Some(fonts) = fonts {
            self.glyphs = Glyphs::new(fonts);
            self.font_size = config.font.size;
        }
        self.theme = Theme::new(&config.screen);
        self.session
            .terminal
            .set_colors(self.theme.reported_colors());
        self.curvature = Curvature::new(config.effects.curvature);
        self.config = config;
        self.watch_power();
        self.refresh();
        info!("the configuration changed");
    }

    /// Prepares drawing with the current configuration.
    fn refresh(&mut self) {
        let on_battery = self.on_battery == Some(true);
        self.clock = clock(&self.config, on_battery);
        let Some(mut view) = self.view.take() else {
            return;
        };
        let transparent = self.theme.opacity() < 1.0;
        view.window.set_transparent(transparent);
        view.window.set_blur(transparent);
        let size = PhysicalSize::new(view.surface_config.width, view.surface_config.height);
        match surface_config(&view.surface, &view.gpu, size, transparent) {
            Ok(config) => {
                view.surface_config = config;
                view.surface
                    .configure(&view.gpu.device, &view.surface_config);
            }
            Err(error) => error!(%error, "cannot prepare the window again"),
        }
        // Also empties the atlas, whose texture is new.
        self.apply_scale(view.window.scale_factor());
        view.renderer = Renderer::new(
            view.gpu.clone(),
            view.surface_config.format,
            (view.surface_config.width, view.surface_config.height),
            self.config.active_effects(on_battery),
        );
        self.view = Some(view);
        self.relayout();
    }

    fn window_title(&self) -> String {
        let title = if self.title.is_empty() {
            "KRT"
        } else {
            &self.title
        };
        match &self.config_error {
            // There is no better place where it would be seen and not be in the way.
            Some(error) => {
                // Window systems do not accept all characters, and the message may quote some.
                let error: String = error.chars().filter(|c| !c.is_control()).collect();
                format!("{error} - {title}")
            }
            None => title.to_owned(),
        }
    }

    fn show_title(&self) {
        if let Some(view) = &self.view {
            view.window.set_title(&self.window_title());
        }
    }

    // ----- Window and GPU ------------------------------------------------------------

    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<View, AppError> {
        let start = Instant::now();
        // The scale of the monitor is not known yet.
        let (width, height) = self.wanted_surface(1.0).into();
        let transparent = self.theme.opacity() < 1.0;
        let attributes = Window::default_attributes()
            .with_title(self.window_title())
            .with_name("krt", "krt")
            .with_transparent(transparent)
            // Only KDE listens to this; niri has window rules.
            .with_blur(transparent)
            .with_inner_size(LogicalSize::<u32>::new(width, height));
        let window = Arc::new(event_loop.create_window(attributes)?);
        window.set_ime_allowed(true);
        self.apply_scale(window.scale_factor());
        // If this does not take effect at once, an event follows.
        let _ = window.request_inner_size(self.wanted_surface(window.scale_factor()));
        let view = self.connect(window)?;
        info!(elapsed = ?start.elapsed(), "window ready");
        Ok(view)
    }

    /// Opens the GPU and prepares everything for drawing to `window`.
    fn connect(&mut self, window: Arc<Window>) -> Result<View, AppError> {
        let instance = wgpu::Instance::new(render::instance_descriptor());
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(RenderError::from)?;
        let gpu = Gpu::open(&instance, Some(&surface))?;
        self.gpu_number += 1;
        self.gpu_opened = Instant::now();
        self.gpu_lost = false;
        let (mailbox, number) = (self.mailbox.clone(), self.gpu_number);
        gpu.on_loss(move || mailbox.send(Message::GpuLost(number)));

        // Also empties the atlas, whose texture is new.
        self.apply_scale(window.scale_factor());
        let surface_config = surface_config(
            &surface,
            &gpu,
            window.inner_size(),
            self.theme.opacity() < 1.0,
        )?;
        surface.configure(&gpu.device, &surface_config);
        let size = (surface_config.width, surface_config.height);
        let view = View {
            renderer: Renderer::new(
                gpu.clone(),
                surface_config.format,
                size,
                self.config.active_effects(self.on_battery == Some(true)),
            ),
            layout: self.layout_for(size),
            window,
            surface,
            surface_config,
            gpu,
            visible: true,
            retry_at: None,
            instance,
        };
        self.fit(view.layout.size);
        Ok(view)
    }

    fn replace_gpu(&mut self, event_loop: &ActiveEventLoop) {
        let Some(view) = self.view.take() else {
            return;
        };
        let window = Arc::clone(&view.window);
        drop(view);
        self.gpu_failures += 1;
        if self.gpu_failures > MAX_GPU_FAILURES {
            self.failure = Some(AppError::Gpu);
            event_loop.exit();
            return;
        }
        match self.connect(window) {
            Ok(view) => {
                self.view = Some(view);
                self.clock.changed();
                // Not through the event loop: it may wait for a frame that the old GPU never
                // finished.
                self.draw();
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    /// Size in pixels that fits the terminal.
    fn wanted_surface(&self, scale: f64) -> PhysicalSize<u32> {
        let cell = self.glyphs.metrics().cell;
        let (width, height) = Layout::surface_for(self.session.terminal.size(), cell, cell.0);
        // Window systems count in logical pixels; rounding to them must not cost a cell.
        let slack = if scale.fract() == 0.0 && scale <= 1.0 {
            0
        } else {
            scale.ceil() as u32
        };
        PhysicalSize::new(width + slack, height + slack)
    }

    fn layout_for(&self, surface: (u32, u32)) -> Layout {
        let cell = self.glyphs.metrics().cell;
        Layout::new(surface, cell, cell.0)
    }

    /// Rasterizes for the scale factor of the monitor.
    fn apply_scale(&mut self, scale: f64) {
        self.glyphs
            .set_size((f64::from(self.font_size.get()) * scale) as f32);
    }

    /// Adapts everything to the current window and cell size.
    fn relayout(&mut self) {
        self.rescaled = false;
        let Some(mut view) = self.view.take() else {
            return;
        };
        let surface = (view.surface_config.width, view.surface_config.height);
        view.layout = self.layout_for(surface);
        view.renderer.resize(surface);
        self.fit(view.layout.size);
        self.view = Some(view);
        self.clock.changed();
    }

    fn fit(&mut self, size: Size) {
        if let Some(labels) = &mut self.labels {
            labels.clear();
        }
        let before = self.session.terminal.size();
        let places = self.selecting.iter_mut().flat_map(Selecting::places);
        let places = places.chain(self.bar.places());
        let cell = self.glyphs.metrics().cell;
        self.session.fit(size, cell, places);
        if let Some(selecting) = &mut self.selecting {
            selecting.restore(&mut self.session.terminal);
        }
        if size != before {
            self.bar.resume(&self.session.terminal);
        }
    }

    fn resized(&mut self, size: PhysicalSize<u32>) {
        let Some(view) = &mut self.view else {
            return;
        };
        // Wayland has no zero sizes, but X11 reports them while minimizing.
        if size.width == 0 || size.height == 0 {
            return;
        }
        let limit = view.gpu.max_texture_size();
        view.surface_config.width = size.width.min(limit);
        view.surface_config.height = size.height.min(limit);
        view.surface
            .configure(&view.gpu.device, &view.surface_config);
        self.relayout();
    }

    /// Processes program output. Returns false when the session is over.
    fn process_output(&mut self) -> bool {
        let progress = self.session.poll(Duration::ZERO, OUTPUT_BUDGET);
        self.output_waiting = progress == Progress::More;
        for event in self.session.terminal.take_events() {
            match event {
                Event::Title(title) => {
                    self.title = title;
                    self.show_title();
                }
                Event::SetClipboard { primary, data } => match clipboard::decode_base64(&data) {
                    Some(text) if primary => self.clipboard.copy(Board::Primary, text),
                    Some(text) => self.clipboard.copy(Board::Clipboard, text),
                    None => debug!("ignored a malformed clipboard request"),
                },
                Event::CommandStarted => self.running.start(Instant::now()),
                Event::CommandEnded { failed } => {
                    let took = self.running.end(Instant::now(), self.config.notify_after);
                    if let Some(took) = took.filter(|_| !self.focused) {
                        notify::notify(took, failed);
                    }
                }
            }
        }
        progress != Progress::Ended
    }

    fn draw(&mut self) {
        // Output may have replaced it.
        self.find_link();
        let terminal = &self.session.terminal;
        if let Some(labels) = &mut self.labels {
            labels.look(terminal);
        }
        let Some(view) = &mut self.view else {
            return;
        };
        let now = Instant::now();
        if view.gpu.has_failed() {
            // Its replacement is on the way.
            self.clock.changed();
            view.retry_at = Some(now + RETRY_INTERVAL);
            return;
        }
        let moment = Moment {
            // Wraps before f32 gets too coarse for 30 steps per second.
            seconds: (now - self.started).as_secs_f64().rem_euclid(3600.0) as f32,
            afterglow: self.clock.begin(now),
            beam: self.tube.beam(now),
        };
        let (frame, suboptimal) = match view.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Outdated => {
                view.surface
                    .configure(&view.gpu.device, &view.surface_config);
                self.clock.changed();
                return;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                warn!("the surface is lost, creating another one");
                match view.instance.create_surface(Arc::clone(&view.window)) {
                    Ok(surface) => {
                        view.surface = surface;
                        view.surface
                            .configure(&view.gpu.device, &view.surface_config);
                    }
                    Err(error) => error!(%error, "cannot create a surface"),
                }
                self.clock.changed();
                view.retry_at = Some(now + RETRY_INTERVAL);
                return;
            }
            wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => {
                debug!("no surface to draw to");
                self.clock.changed();
                view.retry_at = Some(now + RETRY_INTERVAL);
                return;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                // Also the case if the GPU is lost, which polling reports if it did not
                // happen yet.
                let _ = view.gpu.device.poll(wgpu::PollType::Poll);
                debug!("cannot draw to the window");
                self.clock.changed();
                view.retry_at = Some(now + RETRY_INTERVAL);
                return;
            }
        };
        let preedit = self.composer.preedit();
        let (bar, composing_at) = if self.labels.is_some() {
            // It would hide something that has a label.
            (String::new(), None)
        } else {
            self.bar.text(view.layout.size.cols(), preedit)
        };
        let labels = self
            .labels
            .as_ref()
            .map(|labels| labels.visible().collect());
        let labels: Vec<Label<'_>> = labels.unwrap_or_default();
        let sign = match (&self.labels, &self.selecting) {
            (Some(labels), _) => labels.sign(),
            (None, Some(selecting)) => selecting.sign(),
            (None, None) => "",
        };
        let overlay = Overlay {
            focused: self.focused,
            // It is part of the bar if that is open.
            preedit: if self.bar.is_searching() { "" } else { preedit },
            bar: &bar,
            link: self.bar.link().map(|link| link.span),
            cursor: self.selecting.as_ref().map(Selecting::place),
            labels: &labels,
            sign,
        };
        let banner = self
            .banner
            .until()
            .and_then(|_| banner::screen(view.layout.size, self.theme.reported_colors()));
        let scene = Scene::build(
            banner.as_ref().unwrap_or(&self.session.terminal),
            overlay,
            &self.theme,
            &view.layout,
            &mut self.glyphs,
        );
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        view.renderer
            .draw(&scene, &mut self.glyphs, &moment, &target);
        view.window.pre_present_notify();
        view.gpu.queue.present(frame);
        // Reports a GPU that was lost during this frame. Without that, the window system might
        // never ask for another frame.
        let _ = view.gpu.device.poll(wgpu::PollType::Poll);
        if !view.gpu.has_failed() {
            self.gpu_failures = 0;
            match &mut self.labels {
                Some(labels) => labels.was_shown(),
                None => self.bar.was_shown(),
            }
        }
        if suboptimal {
            view.surface
                .configure(&view.gpu.device, &view.surface_config);
        }

        // Input methods show their candidates next to this.
        let cursor = match (scene.bar_row, composing_at) {
            (Some(row), Some(col)) => Point { row, col },
            _ => self.session.terminal.cursor(),
        };
        let (x, y) = view.layout.cell_origin(cursor);
        let (w, h) = (
            view.surface_config.width as f32,
            view.surface_config.height as f32,
        );
        let (x, y) = self.curvature.to_window((x as f32 / w, y as f32 / h));
        let (cell_w, cell_h) = view.layout.cell;
        let area = (
            PhysicalPosition::new((x * w) as i32, (y * h) as i32),
            PhysicalSize::new(cell_w, cell_h),
        );
        // They answer each time.
        if self.ime_area != Some(area) {
            self.ime_area = Some(area);
            view.window.set_ime_cursor_area(area.0, area.1);
        }
    }

    // ----- Keyboard ------------------------------------------------------------------

    fn skip_banner(&mut self) {
        if self.banner.dismiss() {
            self.clock.changed();
        }
    }

    fn key_pressed(&mut self, event: &KeyEvent) {
        self.skip_banner();
        if !event.repeat {
            self.sound(Sound::Key, self.config.sound.keys);
        }
        if self.composer.is_composing() {
            return;
        }
        if event.repeat {
            // It is still the key that chose or ended something, and not meant for the program.
            if self.key_is_done || (self.key_was_taken && self.selecting.is_none()) {
                return;
            }
        } else {
            self.key_was_taken = self.selecting.is_some();
            self.key_is_done = false;
        }
        let text;
        let key = match &event.logical_key {
            // With Ctrl its text is a control byte.
            keyboard::Key::Named(NamedKey::Space) => Key::Text(" "),
            keyboard::Key::Named(named) => match special(*named) {
                Some(special) => Key::Special(special),
                None => match &event.text {
                    Some(typed) => Key::Text(typed),
                    None => return,
                },
            },
            keyboard::Key::Character(character) => {
                // The composed text is right unless Ctrl turned it into a control byte.
                text = match &event.text {
                    Some(typed) if !self.modifiers.ctrl => typed.to_string(),
                    // Ctrl turned the text into a control byte or dropped it.
                    _ => latin_key(character, us_character(event.physical_key)),
                };
                Key::Text(&text)
            }
            keyboard::Key::Dead(_) | keyboard::Key::Unidentified(_) => return,
        };
        // Programs get what was typed with Alt, but shortcuts are Latin.
        if let keyboard::Key::Character(character) = &event.logical_key
            && self.modifiers.alt
        {
            let latin = latin_key(character, us_character(event.physical_key));
            if self.shortcut_for(Key::Text(&latin)).is_some() {
                self.press(Key::Text(&latin));
                return;
            }
        }
        if event.repeat && self.labels.is_some() {
            // The key that made them appear is not meant for them.
            return;
        }
        self.press(key);
    }

    fn shortcut_for(&self, key: Key<'_>) -> Option<Shortcut> {
        let alternate = self.session.terminal.on_alternate_screen();
        let keys = &self.config.keys;
        keys.shortcut(key, self.modifiers, alternate)
    }

    /// A key that was pressed now, or earlier and had to wait.
    fn press(&mut self, key: Key<'_>) {
        match self.shortcut_for(key) {
            // It is meant for what will be selected then.
            Some(Shortcut::Copy) if self.is_moving() => self.wait(key),
            Some(shortcut) => self.shortcut(shortcut),
            None => self.key(key),
        }
    }

    /// The cursor for selecting is on its way to a match.
    fn is_moving(&self) -> bool {
        self.selecting.is_some() && self.bar.is_moving()
    }

    fn wait(&mut self, key: Key<'_>) {
        if self.waiting.len() < MAX_WAITING {
            self.waiting.push_back((key.into(), self.modifiers));
        }
    }

    /// A key that is not a shortcut.
    fn key(&mut self, key: Key<'_>) {
        if self.bar.is_searching() {
            self.search_key(key);
            return;
        }
        if self.selecting.is_some() {
            self.selecting_key(key);
            return;
        }
        let modes = self.session.terminal.modes();
        let bytes = crate::input::keyboard::encode(key, self.modifiers, modes);
        self.type_bytes(bytes);
    }

    /// Sends user input and shows the cursor again if the view was scrolled back.
    fn type_bytes(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.session.terminal.scroll_view(isize::MIN);
        self.session.write(bytes);
    }

    fn shortcut(&mut self, shortcut: Shortcut) {
        let page = self.session.terminal.size().rows() as isize;
        let terminal = &mut self.session.terminal;
        match shortcut {
            Shortcut::Copy => {
                if let Some(text) = terminal.selected_text() {
                    self.clipboard.copy(Board::Clipboard, text);
                }
            }
            Shortcut::Paste => self.ask_to_paste(Board::Clipboard),
            Shortcut::Search => {
                self.labels = None;
                self.waiting.clear();
                let origin = self.selecting.as_ref().map(|cursor| (cursor.place(), true));
                self.open_search(origin);
            }
            Shortcut::Select => match self.selecting {
                Some(_) => {
                    self.waiting.clear();
                    self.leave_selecting();
                }
                None => {
                    self.bar.close_search();
                    terminal.clear_selection();
                    self.selecting = Some(Selecting::new(terminal));
                    self.clock.changed();
                }
            },
            Shortcut::Labels => {
                let Some(labels) = Labels::new(terminal, false) else {
                    return;
                };
                self.waiting.clear();
                self.bar.close_search();
                if self.selecting.is_none() {
                    self.briefly = Some(Briefly {
                        at_end: terminal.view_offset() == 0,
                    });
                    terminal.clear_selection();
                    self.selecting = Some(Selecting::new(terminal));
                }
                self.labels = Some(labels);
                self.clock.changed();
            }
            Shortcut::PreviousPrompt => self.show_prompt(Terminal::show_previous_prompt),
            Shortcut::NextPrompt => self.show_prompt(Terminal::show_next_prompt),
            Shortcut::CopyOutput => {
                if let Some(text) = terminal.last_output() {
                    self.clipboard.copy(Board::Clipboard, text);
                }
            }
            Shortcut::NewWindow => {
                // One is enough, however long the keys are held.
                self.key_is_done = true;
                open::window(self.session.directories(), self.config_file.clone());
            }
            Shortcut::PageUp => self.scroll(page),
            Shortcut::PageDown => self.scroll(-page),
            Shortcut::Top => self.scroll(isize::MAX),
            Shortcut::Bottom => self.scroll(isize::MIN),
            Shortcut::ZoomIn => self.zoom(self.font_size.adjusted(ZOOM_STEP)),
            Shortcut::ZoomOut => self.zoom(self.font_size.adjusted(-ZOOM_STEP)),
            Shortcut::ZoomReset => self.zoom(self.config.font.size),
        }
    }

    /// Scrolls the view for the user.
    fn scroll(&mut self, rows: isize) {
        if rows == 0 {
            return;
        }
        // They are for what was in the view.
        self.drop_labels();
        let terminal = &mut self.session.terminal;
        terminal.scroll_view(rows);
        if let Some(selecting) = &mut self.selecting {
            selecting.stay_in_view(terminal);
        }
    }

    fn show_prompt(&mut self, show: fn(&mut Terminal) -> bool) {
        let terminal = &mut self.session.terminal;
        if !show(terminal) {
            return;
        }
        if let Some(selecting) = &mut self.selecting {
            selecting.stay_in_view(terminal);
        }
        // They are for what was in the view.
        self.drop_labels();
    }

    fn open_search(&mut self, origin: Option<(Place, bool)>) {
        if self.bar.open_search(origin) {
            if self.selecting.is_none() {
                self.session.terminal.clear_selection();
            }
            self.clock.changed();
        }
    }

    /// A key while it selects text.
    fn selecting_key(&mut self, key: Key<'_>) {
        let terminal = &mut self.session.terminal;
        let Some(selecting) = &mut self.selecting else {
            return;
        };
        if self.bar.is_moving() {
            if key == Key::Special(Special::Escape) {
                self.waiting.clear();
                if let Some(origin) = self.bar.close_search() {
                    selecting.go_to(origin, terminal);
                }
            } else {
                // It is meant for the place of the match.
                self.wait(key);
            }
            self.clock.changed();
            return;
        }
        if let Some(labels) = &mut self.labels {
            match labels.press(key, self.modifiers) {
                Choice::Open => {}
                Choice::Chosen(target) => {
                    let copy = labels.copy;
                    self.labels = None;
                    self.choose(target, copy);
                }
                Choice::Cancelled => {
                    self.labels = None;
                    self.end_briefly();
                }
            }
            self.clock.changed();
            return;
        }
        self.bar.dismiss();
        let outcome = selecting.press(key, self.modifiers, terminal);
        let at = selecting.place();
        match outcome {
            Outcome::Moved => {}
            Outcome::Copy(text) => self.clipboard.copy(Board::Clipboard, text),
            Outcome::Search { up } => self.open_search(Some((at, up))),
            Outcome::Next { reverse } => self.bar.repeat(at, reverse, terminal),
            Outcome::Open => {
                // It may have moved since the last picture.
                self.find_link();
                if let Some(address) = self.bar.visible_address() {
                    open::open(address);
                    self.end_briefly();
                }
            }
            Outcome::Labels { copy } => self.labels = Labels::new(terminal, copy),
            Outcome::Leave => self.leave_selecting(),
        }
        self.clock.changed();
    }

    /// Opens or copies what has the label that was typed.
    fn choose(&mut self, target: Target, copy: bool) {
        self.key_is_done = true;
        match target.what {
            What::Address { address, plain } if !copy => {
                if !plain {
                    // The bar says where it leads, and Enter opens it.
                    if let Some(selecting) = &mut self.selecting {
                        selecting.go_to(target.at, &mut self.session.terminal);
                    }
                    return;
                }
                open::open(&address);
            }
            _ => {
                let text = target.text().to_owned();
                self.clipboard.copy(Board::Clipboard, text);
            }
        }
        self.end_briefly();
    }

    /// Goes on with what waited for the end of a search.
    fn use_waiting_keys(&mut self) {
        let modifiers = self.modifiers;
        while !self.bar.is_moving()
            && let Some((key, modifiers)) = self.waiting.pop_front()
        {
            self.modifiers = modifiers;
            self.press(key.as_key());
        }
        self.modifiers = modifiers;
    }

    /// Ends it and returns to the cursor of the program.
    fn leave_selecting(&mut self) {
        if self.briefly.is_some() {
            self.end_briefly();
            return;
        }
        self.stop_selecting();
        self.session.terminal.scroll_view(isize::MIN);
    }

    /// Ends what the shortcut for labels started, with the view where it was.
    fn end_briefly(&mut self) {
        if let Some(Briefly { at_end }) = self.briefly {
            self.stop_selecting();
            if at_end {
                self.session.terminal.scroll_view(isize::MIN);
            }
        }
    }

    /// For when the text below them moves.
    fn drop_labels(&mut self) {
        if self.labels.take().is_some() && self.briefly.is_some() {
            self.stop_selecting();
        }
    }

    /// Ends it, but the view stays.
    fn stop_selecting(&mut self) {
        if self.selecting.take().is_some() {
            self.labels = None;
            self.briefly = None;
            self.bar.close_search();
            self.session.terminal.clear_selection();
            self.find_link();
            self.clock.changed();
        }
    }

    /// The keys for selecting are not for the input method, but what is searched for is.
    fn update_ime(&mut self) {
        let allowed = self.selecting.is_none() || self.bar.is_searching();
        if let Some(view) = self.view.as_ref().filter(|_| allowed != self.ime_allowed) {
            self.ime_allowed = allowed;
            view.window.set_ime_allowed(allowed);
        }
    }

    /// A key while the bar for searching is open.
    fn search_key(&mut self, key: Key<'_>) {
        let Modifiers { shift, alt, ctrl } = self.modifiers;
        match key {
            Key::Special(Special::Escape) => {
                // The view and the match stay, for copying.
                let origin = self.bar.close_search();
                if let (Some(selecting), Some(origin)) = (&mut self.selecting, origin) {
                    selecting.go_to(origin, &mut self.session.terminal);
                }
                self.clock.changed();
            }
            Key::Special(Special::Enter) if self.selecting.is_some() => {
                self.bar.settle();
                self.clock.changed();
            }
            Key::Special(Special::Up | Special::Down) if self.selecting.is_some() => {
                let at = self.selecting.as_ref().map(Selecting::place);
                if let Some(at) = at.filter(|_| !self.bar.is_running()) {
                    let up = key == Key::Special(Special::Up);
                    self.bar.look(at, up, &self.session.terminal);
                    self.clock.changed();
                }
            }
            Key::Special(Special::Enter) if shift => self.seek(Seek::Down),
            Key::Special(Special::Enter | Special::Up) => self.seek(Seek::Up),
            Key::Special(Special::Down) => self.seek(Seek::Down),
            Key::Special(Special::Backspace) => {
                self.bar.erase(&self.session.terminal);
                self.clock.changed();
            }
            Key::Text(text) if !ctrl && !alt => self.search_for(text),
            _ => {}
        }
    }

    /// Adds to what is looked for.
    fn search_for(&mut self, text: &str) {
        self.bar.insert(text, &self.session.terminal);
        self.clock.changed();
    }

    fn seek(&mut self, seek: Seek) {
        self.bar.seek(seek, &self.session.terminal);
        self.clock.changed();
    }

    fn zoom(&mut self, size: FontSize) {
        self.font_size = size;
        if let Some(view) = &self.view {
            self.apply_scale(view.window.scale_factor());
            self.relayout();
        }
    }

    /// The text arrives later and then belongs to what was open when it was asked for.
    fn ask_to_paste(&self, board: Board) {
        self.clipboard.paste(board, self.bar.target());
    }

    fn paste(&mut self, text: &str, bar: Option<u64>) {
        if bar.is_some() {
            if self.bar.target() == bar {
                self.search_for(text);
            }
            return;
        }
        self.waiting.clear();
        self.stop_selecting();
        let bracketed = self.session.terminal.modes().bracketed_paste;
        self.type_bytes(paste::encode(text, bracketed));
    }

    fn compose(&mut self, event: Ime) {
        let typed = matches!(event, Ime::Preedit(..) | Ime::Commit(_));
        if typed && self.selecting.is_some() && !self.bar.is_searching() {
            // It was on its way when the input method was turned off.
            return;
        }
        let composing = self.composer.is_composing();
        let changed = match event {
            Ime::Enabled => {
                // It does not know the place yet.
                self.ime_area = None;
                true
            }
            Ime::Preedit(text, _) => {
                if !text.is_empty() {
                    // Keys do not arrive by themselves then.
                    self.sound(Sound::Key, self.config.sound.keys);
                    self.skip_banner();
                    if !self.bar.is_searching() {
                        // It is shown at the cursor.
                        self.session.terminal.scroll_view(isize::MIN);
                    }
                }
                self.composer.set_preedit(text)
            }
            Ime::Commit(text) => {
                self.sound(Sound::Key, self.config.sound.keys);
                self.skip_banner();
                let bytes = self.composer.commit(&text);
                if self.bar.is_searching() {
                    self.search_for(&text);
                } else {
                    self.type_bytes(bytes);
                }
                composing
            }
            Ime::Disabled => {
                self.composer.cancel();
                composing
            }
        };
        if changed {
            self.clock.changed();
        }
    }

    // ----- Mouse ---------------------------------------------------------------------

    /// Whether mouse events go to the program. Shift always selects text instead.
    fn program_wants_mouse(&self) -> bool {
        self.session.terminal.modes().mouse != MouseMode::Off && !self.modifiers.shift
    }

    fn report_mouse(&self, action: mouse::Action) {
        let modes = self.session.terminal.modes();
        if let Some(bytes) = mouse::encode(action, self.pointer.at, self.modifiers, modes) {
            self.session.write(bytes);
        }
    }

    fn anchor(&self) -> Anchor {
        Anchor {
            line: self.session.terminal.view_line(self.pointer.at.row),
            col: self.pointer.at.col,
            right_half: self.pointer.right_half,
        }
    }

    fn pointer_moved(&mut self, position: PhysicalPosition<f64>) {
        let Some(view) = &self.view else {
            return;
        };
        let (w, h) = (
            view.surface_config.width as f32,
            view.surface_config.height as f32,
        );
        let (x, y) = self
            .curvature
            .to_picture((position.x as f32 / w, position.y as f32 / h));
        let (at, right_half) = view.layout.cell_at(x * w, y * h);
        let moved = at != self.pointer.at;
        self.pointer.at = at;
        self.pointer.right_half = right_half;
        if self.pointer.buttons.selecting() {
            if y < 0.0 {
                self.session.terminal.scroll_view(1);
            } else if y > 1.0 {
                self.session.terminal.scroll_view(-1);
            }
            let anchor = self.anchor();
            self.session.terminal.extend_selection(anchor);
        } else if moved {
            self.find_link();
            let held = self.pointer.buttons.reported();
            if held.is_some() || self.program_wants_mouse() {
                self.report_mouse(mouse::Action::Move(held));
            }
        }
    }

    fn button(&mut self, state: ElementState, button: MouseButton) {
        let button = match button {
            MouseButton::Left => mouse::Button::Left,
            MouseButton::Middle => mouse::Button::Middle,
            MouseButton::Right => mouse::Button::Right,
            _ => return,
        };
        if state == ElementState::Released {
            let selecting = self.pointer.buttons.selecting();
            if self.pointer.buttons.release(button) {
                self.report_mouse(mouse::Action::Release(button));
            } else if button == mouse::Button::Left
                && selecting
                && let Some(text) = self.session.terminal.selected_text()
            {
                self.clipboard.copy(Board::Primary, text);
            }
            return;
        }
        let reported = self.program_wants_mouse();
        if button == mouse::Button::Left && !reported {
            self.waiting.clear();
            self.stop_selecting();
        }
        // Before the button counts as selecting text.
        self.find_link();
        self.pointer.buttons.press(button, reported);
        match button {
            _ if reported => self.report_mouse(mouse::Action::Press(button)),
            mouse::Button::Left => match self.bar.link() {
                Some(_) => {
                    if let Some(address) = self.bar.visible_address() {
                        open::open(address);
                    }
                    // Moving on does not select anything.
                    self.pointer.buttons.release(button);
                }
                None => self.start_selection(),
            },
            mouse::Button::Middle => self.ask_to_paste(Board::Primary),
            mouse::Button::Right => {}
        }
    }

    /// Looks for a link under the pointer.
    fn find_link(&mut self) {
        let wanted = self.modifiers.ctrl
            && self.pointer.inside
            && self.focused
            && !self.pointer.buttons.selecting()
            && !self.program_wants_mouse();
        let link = if wanted {
            self.session.terminal.link_at(self.pointer.at)
        } else {
            None
        };
        self.show_hand(link.is_some());
        if link.is_some() && self.bar.is_in_vain() {
            // Its message would hide where the link leads.
            self.bar.dismiss();
            self.clock.changed();
        }
        let link = link.or_else(|| self.link_at_cursor());
        if self.bar.set_link(link) {
            self.clock.changed();
        }
    }

    /// The link where the cursor for selecting is.
    fn link_at_cursor(&self) -> Option<Link> {
        let at = self.selecting.as_ref()?.place();
        let terminal = &self.session.terminal;
        let row = at.line.checked_sub(terminal.view_line(0))?;
        let point = Point {
            row: usize::try_from(row).ok()?,
            col: at.col,
        };
        (!self.bar.is_searching()).then(|| terminal.link_at(point))?
    }

    /// Changes the pointer over something that a click opens.
    fn show_hand(&mut self, hand: bool) {
        if let Some(view) = self.view.as_ref().filter(|_| hand != self.pointer.hand) {
            self.pointer.hand = hand;
            view.window.set_cursor(if hand {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            });
        }
    }

    fn start_selection(&mut self) {
        let now = Instant::now();
        let clicks = match self.pointer.last_click {
            Some((then, at, clicks)) if at == self.pointer.at && now - then < DOUBLE_CLICK => {
                clicks % 3 + 1
            }
            _ => 1,
        };
        self.pointer.last_click = Some((now, self.pointer.at, clicks));
        let kind = match clicks {
            1 => SelectionKind::Character,
            2 => SelectionKind::Word,
            _ => SelectionKind::Line,
        };
        let anchor = self.anchor();
        self.session.terminal.select(kind, anchor);
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * mouse::WHEEL_LINES,
            MouseScrollDelta::PixelDelta(position) => {
                position.y as f32 / self.glyphs.metrics().cell.1 as f32
            }
        };
        if self.selecting.is_some() {
            let lines = self.pointer.wheel.lines(lines);
            self.scroll(lines);
            return;
        }
        if self.program_wants_mouse() {
            let notches = self.pointer.wheel.notches(lines);
            let action = if notches > 0 {
                mouse::Action::WheelUp
            } else {
                mouse::Action::WheelDown
            };
            for _ in 0..notches.unsigned_abs() {
                self.report_mouse(action);
            }
            return;
        }
        let lines = self.pointer.wheel.lines(lines);
        let modes = *self.session.terminal.modes();
        if !self.session.terminal.on_alternate_screen() {
            self.scroll(lines);
        } else if modes.alternate_scroll && lines != 0 {
            let keys = mouse::wheel_as_keys(lines > 0, lines.unsigned_abs(), &modes);
            self.session.write(keys);
        }
    }

    fn focus(&mut self, focused: bool) {
        self.focused = focused;
        self.clock.changed();
        if !focused {
            self.composer.cancel();
        }
        if self.session.terminal.modes().focus_events {
            let report: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
            self.session.write(report.to_vec());
        }
    }

    fn sound(&mut self, sound: fn(f32) -> Sound, volume: Level) {
        if volume.is_on() {
            self.play(sound(volume.get()));
        }
    }

    fn play(&mut self, sound: Sound) -> bool {
        if self.player.is_none() {
            match Player::start() {
                Ok(player) => self.player = Some(player),
                Err(error) => warn!(%error, "no sound"),
            }
        }
        self.player
            .as_ref()
            .is_some_and(|player| player.play(sound))
    }

    /// Several windows that hum would be too much, and so would one that nobody looks at.
    fn adjust_hum(&mut self) {
        let heard = self.focused
            && !self.tube.is_closing()
            && !self.config.saves_power(self.on_battery == Some(true));
        let wanted = if heard {
            self.config.sound.hum.get()
        } else {
            0.0
        };
        if wanted != self.hum && self.play(Sound::Hum(wanted)) {
            self.hum = wanted;
        }
    }

    fn is_animated(&self) -> bool {
        // Without any effect there is no tube.
        self.config.animation
            && !self.config.saves_power(self.on_battery == Some(true))
            && self.config.effects != Effects::NONE
    }

    /// Ends the program, after the picture collapsed if it can be seen.
    fn close(&mut self, event_loop: &ActiveEventLoop) {
        let seen = self.view.as_ref().is_some_and(|view| view.visible);
        if self.is_animated() && seen && !self.tube.is_closing() {
            self.tube.close(Instant::now());
        } else {
            // Also if the user is not willing to wait for the animation.
            event_loop.exit();
        }
    }

    /// Requests a frame if one is due and returns when to look again.
    fn schedule(&mut self, now: Instant) -> Option<Instant> {
        let terminal = &mut self.session.terminal;
        if terminal.modes().synchronized {
            let until = *self.sync_since.get_or_insert(now) + SYNC_TIMEOUT;
            if now < until {
                return Some(until);
            }
            debug!("synchronized update took too long");
            terminal.end_synchronized();
        }
        self.sync_since = None;
        let view = self.view.as_ref().filter(|view| view.visible);
        let retry_at = view.and_then(|view| view.retry_at);
        let retry_at = retry_at.filter(|at| now < *at);
        // Nothing moves while nobody can see it.
        let next_picture = if view.is_some() && retry_at.is_none() {
            terminal.animate(now)
        } else {
            None
        };
        if terminal.take_dirty() {
            self.clock.changed();
        }
        let view = view?;
        if retry_at.is_some() {
            return retry_at;
        }
        if let Some(until) = self.tube.until() {
            view.window.request_redraw();
            // Once it is over, the last picture of it is drawn as soon as the window is visible.
            return Some(until).filter(|until| now < *until);
        }
        let missing = view.renderer.retry_at();
        if missing.is_some_and(|at| at <= now) {
            self.clock.changed();
        }
        let draw_now = match self.clock.wake() {
            Wake::Idle => false,
            Wake::At(at) => at <= now,
            Wake::Now => true,
        };
        if draw_now {
            view.window.request_redraw();
            return None;
        }
        let next = self.clock.next_look(next_picture);
        next.into_iter().chain(missing).min()
    }
}

impl ApplicationHandler<Message> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        match self.open_window(event_loop) {
            Ok(view) => {
                self.view = Some(view);
                if self.banner.dismiss() {
                    // Its time starts when there is something to see.
                    self.banner = Banner::start(Instant::now());
                }
                self.sound(Sound::Start, self.config.sound.start);
                if self.is_animated() {
                    self.tube = Tube::open(Instant::now());
                }
                // In case the fonts were faster than the event loop.
                self.mailbox.send(Message::Glyphs);
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, message: Message) {
        match message {
            Message::Output => self.output_waiting = true,
            Message::Glyphs => {
                if self.glyphs.receive() {
                    self.clock.changed();
                }
            }
            Message::Paste(text, bar) => self.paste(&text, bar),
            Message::Config(config) => self.reconfigure(*config),
            Message::Power(on_battery) => {
                debug!(on_battery, "power supply");
                let before = self.config.saves_power(self.on_battery == Some(true));
                self.on_battery = Some(on_battery);
                if self.config.saves_power(on_battery) != before {
                    self.refresh();
                }
            }
            Message::GpuLost(number) => {
                // Giving up a connection may report it as lost once more.
                self.gpu_lost |= number == self.gpu_number;
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close(event_loop),
            WindowEvent::Destroyed => event_loop.exit(),
            // The program is gone.
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) if self.tube.is_closing() => {}
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) => self.resized(size),
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                self.apply_scale(scale_factor);
                // Cells are whole pixels, so scaling the window would change their number.
                // Fails for windows whose size is not ours to choose.
                let _ = inner_size_writer.request_inner_size(self.wanted_surface(scale_factor));
                // The new size usually follows at once. Until then the program should not
                // see the new cells in the old window.
                self.rescaled = true;
            }
            WindowEvent::Focused(focused) => self.focus(focused),
            WindowEvent::Occluded(occluded) => {
                if let Some(view) = &mut self.view {
                    view.visible = !occluded;
                    self.clock.changed();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = convert_modifiers(modifiers.state());
                self.find_link();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed => self.key_pressed(&event),
            WindowEvent::Ime(event) => self.compose(event),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer.inside = true;
                self.pointer_moved(position);
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer.inside = false;
                self.find_link();
            }
            WindowEvent::MouseInput { state, button, .. } => self.button(state, button),
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.adjust_hum();
        let now = Instant::now();
        if self.tube.is_closing() {
            // Nothing else matters any more.
            if self.tube.is_off(now) || self.gpu_lost {
                event_loop.exit();
                return;
            }
            if let Some(view) = &self.view {
                view.window.request_redraw();
            }
            let until = self.tube.until();
            event_loop.set_control_flow(until.map_or(ControlFlow::Poll, ControlFlow::WaitUntil));
            return;
        }
        let drained = self.session.deadline();
        let due = drained.is_some_and(|deadline| Instant::now() >= deadline);
        if (self.output_waiting || due) && !self.process_output() {
            self.close(event_loop);
            // In case nothing else wakes it up.
            self.mailbox.send(Message::Glyphs);
            return;
        }
        let now = Instant::now();
        if self.banner.expire(now) {
            self.clock.changed();
        }
        if std::mem::take(&mut self.rescaled) {
            self.relayout();
        }
        if let Some(selecting) = &mut self.selecting {
            selecting.follow(&mut self.session.terminal);
            self.find_link();
        }
        self.update_ime();
        let until = now + SEARCH_BUDGET;
        let searching = self.bar.advance(&mut self.session.terminal, until);
        if searching == bar::Progress::Done {
            let found = self.bar.has_found();
            let start = self.session.terminal.selection().map(|span| span.start);
            let origin = self.bar.origin();
            if let Some(selecting) = &mut self.selecting {
                let place = match start {
                    Some((line, col)) if found => Some(Place { line, col }),
                    _ => origin,
                };
                selecting.go_to(
                    place.unwrap_or(selecting.place()),
                    &mut self.session.terminal,
                );
            }
            self.use_waiting_keys();
            self.clock.changed();
        }
        let gpu_due = self.gpu_lost.then(|| self.gpu_opened + GPU_INTERVAL);
        if gpu_due.is_some_and(|due| now >= due) {
            self.replace_gpu(event_loop);
        }
        let wakeups = [
            gpu_due.filter(|due| now < *due),
            self.schedule(now),
            self.session.deadline(),
            self.banner.until(),
        ];
        event_loop.set_control_flow(if self.output_waiting || self.bar.is_running() {
            ControlFlow::Poll
        } else {
            let next = wakeups.into_iter().flatten().min();
            next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // The surface must go before the connection to the display does.
        if self.view.take().is_none() {
            warn!("closing without a window");
        }
    }
}

fn surface_config(
    surface: &wgpu::Surface<'_>,
    gpu: &Gpu,
    size: PhysicalSize<u32>,
    transparent: bool,
) -> Result<wgpu::SurfaceConfiguration, RenderError> {
    let limit = gpu.max_texture_size();
    let config = surface
        .get_default_config(
            &gpu.adapter,
            size.width.clamp(1, limit),
            size.height.clamp(1, limit),
        )
        .ok_or(RenderError::NoFormat)?;
    let capabilities = surface.get_capabilities(&gpu.adapter);
    let blended = wgpu::CompositeAlphaMode::PreMultiplied;
    let alpha_mode = if !transparent {
        config.alpha_mode
    } else if capabilities.alpha_modes.contains(&blended) {
        blended
    } else {
        warn!("the desktop or the GPU driver does not support transparent windows");
        config.alpha_mode
    };
    let format = capabilities
        .formats
        .into_iter()
        .find(|format| format.remove_srgb_suffix() != *format)
        .ok_or(RenderError::NoFormat)?;
    // Copying to the window saves drawing what did not change, where that is possible.
    let copy = capabilities.usages & wgpu::TextureUsages::COPY_DST;
    Ok(wgpu::SurfaceConfiguration {
        usage: config.usage | copy,
        format,
        alpha_mode,
        present_mode: wgpu::PresentMode::AutoVsync,
        desired_maximum_frame_latency: 1,
        ..config
    })
}

fn convert_modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        alt: state.alt_key(),
        ctrl: state.control_key(),
    }
}

/// What a key types on a US keyboard, for keys that matter together with Ctrl.
fn us_character(key: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    Some(match code {
        KeyCode::KeyA => 'a',
        KeyCode::KeyB => 'b',
        KeyCode::KeyC => 'c',
        KeyCode::KeyD => 'd',
        KeyCode::KeyE => 'e',
        KeyCode::KeyF => 'f',
        KeyCode::KeyG => 'g',
        KeyCode::KeyH => 'h',
        KeyCode::KeyI => 'i',
        KeyCode::KeyJ => 'j',
        KeyCode::KeyK => 'k',
        KeyCode::KeyL => 'l',
        KeyCode::KeyM => 'm',
        KeyCode::KeyN => 'n',
        KeyCode::KeyO => 'o',
        KeyCode::KeyP => 'p',
        KeyCode::KeyQ => 'q',
        KeyCode::KeyR => 'r',
        KeyCode::KeyS => 's',
        KeyCode::KeyT => 't',
        KeyCode::KeyU => 'u',
        KeyCode::KeyV => 'v',
        KeyCode::KeyW => 'w',
        KeyCode::KeyX => 'x',
        KeyCode::KeyY => 'y',
        KeyCode::KeyZ => 'z',
        KeyCode::BracketLeft => '[',
        KeyCode::BracketRight => ']',
        KeyCode::Backslash => '\\',
        KeyCode::Slash => '/',
        _ => return None,
    })
}

fn special(key: NamedKey) -> Option<Special> {
    Some(match key {
        NamedKey::Enter => Special::Enter,
        NamedKey::Tab => Special::Tab,
        NamedKey::Backspace => Special::Backspace,
        NamedKey::Escape => Special::Escape,
        NamedKey::ArrowUp => Special::Up,
        NamedKey::ArrowDown => Special::Down,
        NamedKey::ArrowRight => Special::Right,
        NamedKey::ArrowLeft => Special::Left,
        NamedKey::Home => Special::Home,
        NamedKey::End => Special::End,
        NamedKey::Insert => Special::Insert,
        NamedKey::Delete => Special::Delete,
        NamedKey::PageUp => Special::PageUp,
        NamedKey::PageDown => Special::PageDown,
        NamedKey::F1 => Special::Function(1),
        NamedKey::F2 => Special::Function(2),
        NamedKey::F3 => Special::Function(3),
        NamedKey::F4 => Special::Function(4),
        NamedKey::F5 => Special::Function(5),
        NamedKey::F6 => Special::Function(6),
        NamedKey::F7 => Special::Function(7),
        NamedKey::F8 => Special::Function(8),
        NamedKey::F9 => Special::Function(9),
        NamedKey::F10 => Special::Function(10),
        NamedKey::F11 => Special::Function(11),
        NamedKey::F12 => Special::Function(12),
        _ => return None,
    })
}
