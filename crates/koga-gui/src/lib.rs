//! # koga-gui
//!
//! The graphical koga application (P1): winit window + glutin OpenGL
//! context + the shared render model + PTY integration.
//!
//! Verification levels supported (see docs/PLATFORM_SUPPORT.md):
//!
//! 1. Compilation — always
//! 2. Headless logical rendering tests — koga-render tests
//! 3. Offscreen rendering — pixel readback via the GL backend
//! 4. Virtual display runtime — run under Xvfb
//! 5. Software OpenGL — llvmpipe under Xvfb
//! 6. Hardware GPU — requires a physical machine (not available in CI)
//! 7. Real user interaction — driven by xdotool XTEST in smoke scripts
//!
//! Event-driven rendering: frames are produced only on damage
//! (PTY output, input, resize, blink timer) — never a fixed FPS loop.

#[cfg(not(target_os = "macos"))]
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(not(target_os = "macos"))]
use glutin::config::ConfigTemplateBuilder;
#[cfg(not(target_os = "macos"))]
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, Version};
#[cfg(not(target_os = "macos"))]
use glutin::display::GetGlDisplay;
#[cfg(not(target_os = "macos"))]
use glutin::prelude::*;
#[cfg(not(target_os = "macos"))]
use glutin::surface::{SurfaceAttributesBuilder, WindowSurface};
#[cfg(not(target_os = "macos"))]
use raw_window_handle::HasRawWindowHandle;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{Event, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey};
use winit::window::WindowBuilder;

use koga_config::Config;
use koga_core::grid::{Line, Point};
use koga_core::selection::{line_selection_at, semantic_selection_at, Selection, SelectionKind};
use koga_core::terminal::Terminal;
use koga_input::{self, Key as KKey, Modifiers};
use koga_protocol::Processor;
use koga_pty::{PtySession, SpawnOptions};
use koga_render::{build_scene, ImeComposition, RenderConfig, Rgba, ViewState};
#[cfg(not(target_os = "macos"))]
use koga_render_gl::GlRenderer;
use koga_text::FontSystem;

pub mod diag;
#[cfg(target_os = "macos")]
mod macos;

/// User events delivered through the event loop proxy.
enum UserEvent {
    SearchBatch(u64, u64, usize, Box<koga_core::search::Scanner>),
    SearchDone(u64, u64, Vec<koga_core::search::Match>),
    /// PTY output chunk from a tab's reader thread. Empty bytes are a
    /// pure wakeup (drain the tab's channel).
    PtyChunk(u64, Vec<u8>),
    /// A tab's child process exited.
    ChildExited(u64),
    /// Cursor blink tick.
    Blink,
    /// The config file changed on disk (hot reload).
    ConfigReload,
}

/// GUI launch options.
#[derive(Clone, Debug)]
pub struct GuiOptions {
    pub config: Config,
    /// Path the config was loaded from (for hot reload). Empty = no reload.
    pub config_path: std::path::PathBuf,
    /// Preserved load result: `file` or `defaults (file missing)`.
    pub config_source: &'static str,
    /// Requested grid geometry (CLI --cols/--rows or config window.columns/
    /// lines). The window is sized so the grid is exactly this many cells.
    pub cols: u16,
    pub rows: u16,
    pub command: Option<Vec<String>>,
    pub cwd: Option<PathBuf>,
    /// Run for this long then exit (smoke tests under Xvfb). None = run
    /// until the window is closed.
    pub smoke_test_duration: Option<Duration>,
    /// Save a screenshot (PNG path) after the smoke duration.
    pub screenshot_path: Option<PathBuf>,
    /// Execute this script inside the shell after startup (smoke tests).
    pub smoke_script: Option<String>,
}

impl Default for GuiOptions {
    fn default() -> Self {
        GuiOptions {
            config: Config::default(),
            config_path: std::path::PathBuf::new(),
            config_source: "defaults (file missing)",
            cols: 80,
            rows: 24,
            command: None,
            cwd: None,
            smoke_test_duration: None,
            screenshot_path: None,
            smoke_script: None,
        }
    }
}

/// Application state.
/// Rendering backend. OpenGL (glutin) on Linux/Windows/BSD; Metal on
/// macOS, where no OpenGL context is ever created. Both expose the same
/// minimal surface so the event loop code is shared.
#[cfg(not(target_os = "macos"))]
struct Backend {
    gl_context: glutin::context::PossiblyCurrentContext,
    gl_surface: glutin::surface::Surface<WindowSurface>,
    renderer: GlRenderer,
}

#[cfg(target_os = "macos")]
struct Backend {
    surface: macos::MetalSurface,
}

#[cfg(not(target_os = "macos"))]
impl Backend {
    fn resize(&mut self, size: PhysicalSize<u32>, _scale_factor: f64) {
        self.gl_surface.resize(
            &self.gl_context,
            NonZeroU32::new(size.width.max(1)).unwrap(),
            NonZeroU32::new(size.height.max(1)).unwrap(),
        );
        self.renderer.resize(size.width, size.height);
    }

    fn render(&mut self, scene: &koga_render::Scene, fs: &FontSystem) {
        self.renderer.render(scene, fs);
        let _ = self.gl_surface.swap_buffers(&self.gl_context);
    }

    fn read_pixels(&self) -> Option<(u32, u32, Vec<u8>)> {
        Some((
            self.renderer.width(),
            self.renderer.height(),
            self.renderer.read_pixels(),
        ))
    }
}

#[cfg(target_os = "macos")]
impl Backend {
    fn resize(&mut self, size: PhysicalSize<u32>, scale_factor: f64) {
        self.surface.resize(size.width, size.height, scale_factor);
    }

    fn render(&mut self, scene: &koga_render::Scene, fs: &FontSystem) {
        self.surface.render(scene, fs);
    }

    fn read_pixels(&self) -> Option<(u32, u32, Vec<u8>)> {
        // Metal readback is not implemented yet; on macOS use the OS
        // screenshot UI (Cmd+Shift+4) until it is.
        None
    }
}

/// Maximum parser/grid work per GUI event turn. A single read chunk is
/// always accepted, so these limits cannot stall on an oversized chunk.
const MAX_PTY_BYTES_PER_EVENT: usize = 64 * 1024;
const MAX_PTY_CHUNKS_PER_EVENT: usize = 16;

enum PtyNext {
    Chunk(Vec<u8>),
    Empty,
    Deferred,
}

/// FIFO PTY input with one pending chunk when an event-turn budget ends.
struct PtyInbox {
    rx: Receiver<Vec<u8>>,
    pending: Option<Vec<u8>>,
}

impl PtyInbox {
    fn new(rx: Receiver<Vec<u8>>) -> Self {
        Self { rx, pending: None }
    }

    fn next(&mut self, bytes: usize, chunks: usize) -> PtyNext {
        let next = match self.pending.take() {
            Some(chunk) => Ok(chunk),
            None => self.rx.try_recv(),
        };
        match next {
            Ok(chunk)
                if chunks > 0
                    && (chunks >= MAX_PTY_CHUNKS_PER_EVENT
                        || bytes.saturating_add(chunk.len()) > MAX_PTY_BYTES_PER_EVENT) =>
            {
                self.pending = Some(chunk);
                PtyNext::Deferred
            }
            Ok(chunk) => PtyNext::Chunk(chunk),
            Err(_) => PtyNext::Empty,
        }
    }

    /// Recheck after clearing the wake flag. A chunk found here belonged to
    /// a send that may have seen the old flag and therefore not queued a wake.
    fn recheck(&mut self) -> bool {
        if self.pending.is_some() {
            return true;
        }
        match self.rx.try_recv() {
            Ok(chunk) => {
                self.pending = Some(chunk);
                true
            }
            Err(_) => false,
        }
    }
}

/// Coalesce reader wakeups instead of queueing one proxy event per read.
/// The flag stays set during drains and is cleared only after an empty
/// drain plus recheck, so sustained output cannot requeue without bound.
fn send_pty_wake(proxy: &EventLoopProxy<UserEvent>, pending: &AtomicBool, id: u64) {
    if !pending.swap(true, Ordering::AcqRel) {
        let _ = proxy.send_event(UserEvent::PtyChunk(id, Vec::new()));
    }
}

/// One tab: an independent PTY, terminal state, and view state.
/// Hidden tabs keep running (their reader threads keep feeding the
/// terminal) but are never rendered.
struct Tab {
    id: u64,
    title: String,
    term: Terminal,
    processor: Processor,
    pty: PtySession,
    pty_writer: Box<dyn std::io::Write + Send>,
    pty_inbox: PtyInbox,
    pty_wake_pending: Arc<AtomicBool>,
    /// Set when a budget deferred output; child exit waits for this to clear.
    pty_more: bool,
    child_exited: bool,
    selection: Option<Selection>,
    selecting: bool,
    last_click: Option<(Instant, Point)>,
    scroll_offset: usize,
    ime: ImeComposition,
    search: Option<SearchState>,
    search_generation: u64,
    dirty: bool,
    sync_started: Option<Instant>,
}

/// Per-tab scrollback search state (the GUI side of the search UI).
/// Result list is bounded by SEARCH_MATCH_CAP to keep memory and
/// per-frame highlight work bounded on huge scrollback buffers.
struct SearchState {
    query: String,
    case_insensitive: bool,
    matches: Vec<koga_core::search::Match>,
    current: Option<usize>,
    capped: bool,
}

/// Maximum matches held per search; the bar shows "N+" when capped.
const SEARCH_MATCH_CAP: usize = 1000;

impl Tab {
    fn restart_search(&mut self, proxy: &EventLoopProxy<UserEvent>) {
        let Some(state) = self.search.as_mut() else {
            return;
        };
        self.search_generation += 1;
        state.matches.clear();
        state.current = None;
        state.capped = false;
        if !state.query.is_empty() {
            let scanner = koga_core::search::Scanner::new(
                &state.query,
                state.case_insensitive,
                SEARCH_MATCH_CAP + 1,
            );
            let _ = proxy.send_event(UserEvent::SearchBatch(
                self.id,
                self.search_generation,
                0,
                Box::new(scanner),
            ));
        }
    }

    fn write_input(&mut self, bytes: &[u8]) {
        use std::io::Write;
        match self.pty_writer.write_all(bytes) {
            Ok(()) if diag::trace_input() => eprintln!("tab={} TX {:02x?}", self.id, bytes),
            Err(error) => eprintln!("PTY write failed: {error}"),
            _ => {}
        }
        let _ = self.pty_writer.flush();
    }
}

struct App {
    window: winit::window::Window,
    backend: Backend,
    fs: FontSystem,
    render_cfg: RenderConfig,
    config: Config,
    tabs: Vec<Tab>,
    active: usize,
    next_tab_id: u64,
    proxy: EventLoopProxy<UserEvent>,
    /// Config file path for hot reload (empty = disabled).
    config_path: std::path::PathBuf,
    /// Decoded background image (None = disabled; zero runtime cost).
    background_image: Option<koga_render::SceneImage>,
    next_image_id: u64,
    /// cwd inherited by newly created tabs (the app's initial cwd;
    /// per-tab cwd tracking via OSC 7 is future work).
    spawn_cwd: Option<PathBuf>,
    /// Set when the last tab is closed; the event loop exits.
    quit: bool,
    modifiers: ModifiersState,
    /// Physical mouse button bitmask: 1=left, 2=middle, 4=right.
    held_mouse_buttons: u8,
    ime_enabled: bool,
    focused: bool,
    start_time: Instant,
    clipboard: Option<arboard::Clipboard>,
    smoke_deadline: Option<Instant>,
    screenshot_path: Option<PathBuf>,
    screenshot_taken: bool,
    scale_factor: f64,
    base_px_size: f32,
    /// Loaded configuration size, preserved across temporary Ctrl+/- changes.
    configured_font_size: f32,
    cursor_pos: Cell<Option<PhysicalPosition<f64>>>,
}

/// Run the GUI application. Blocks until the window closes.
pub fn run(options: GuiOptions) -> Result<(), String> {
    diag::init_from_env();
    diag!(
        "run: os={} arch={}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    diag!(
        "run: font={:?} size={} fallbacks={}",
        options.config.font.family,
        options.config.font.size,
        options.config.font.fallback.len()
    );
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| format!("event loop build: {e}"))?;
    diag!("event loop created");
    let proxy = event_loop.create_proxy();

    let cfg = &options.config;
    // Provisional size only; replaced with a metrics-exact size once the
    // font system is up (below). Derived from the requested geometry so
    // the window never shows a wrong size even for a moment.
    let width = options.cols as u32 * 10 + 8;
    let height = options.rows as u32 * 20 + 8;

    let window_builder = WindowBuilder::new()
        .with_title("koga")
        .with_inner_size(LogicalSize::new(width as f64, height as f64))
        .with_resizable(true);

    // -- Backend creation -------------------------------------------------
    // OpenGL path (Linux/Windows/BSD): glutin 0.31 + winit 0.29.
    #[cfg(not(target_os = "macos"))]
    let (window, backend) = {
        let template = ConfigTemplateBuilder::new()
            .with_alpha_size(8)
            .with_transparency(cfg.window.opacity < 1.0);
        let display_builder =
            glutin_winit::DisplayBuilder::new().with_window_builder(Some(window_builder));
        let (window, gl_config) = display_builder
            .build(&event_loop, template, |configs| {
                configs
                    .reduce(|accum, config| {
                        if config.num_samples() > accum.num_samples() {
                            config
                        } else {
                            accum
                        }
                    })
                    .expect("glutin guarantees at least one config")
            })
            .map_err(|e| format!("display build: {e}"))?;
        let window = window.ok_or("no window created")?;
        let raw_handle = window.raw_window_handle();

        let gl_display = gl_config.display();
        let context_attrs = ContextAttributesBuilder::new()
            .with_profile(GlProfile::Core)
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .build(Some(raw_handle));
        let fallback_attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
            .build(Some(raw_handle));
        let not_current = unsafe {
            gl_display
                .create_context(&gl_config, &context_attrs)
                .or_else(|_| gl_display.create_context(&gl_config, &fallback_attrs))
        }
        .map_err(|e| format!("GL context: {e}"))?;

        let size = window.inner_size();
        let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            raw_handle,
            NonZeroU32::new(size.width.max(1)).unwrap(),
            NonZeroU32::new(size.height.max(1)).unwrap(),
        );
        let surface = unsafe {
            gl_display
                .create_window_surface(&gl_config, &attrs)
                .map_err(|e| format!("GL surface: {e}"))?
        };
        let gl_context = not_current
            .make_current(&surface)
            .map_err(|e| format!("make current: {e}"))?;

        // VSync: swap interval 1 (block on vblank). Falls back silently.
        surface
            .set_swap_interval(
                &gl_context,
                glutin::surface::SwapInterval::Wait(NonZeroU32::new(1).unwrap()),
            )
            .ok();

        let gl = unsafe {
            glow::Context::from_loader_function(|s| {
                gl_display.get_proc_address(std::ffi::CString::new(s).unwrap().as_c_str())
            })
        };
        let mut renderer = unsafe { GlRenderer::new(gl) }.map_err(|e| e.to_string())?;
        diag!("GL renderer: {}", renderer.renderer_string());
        diag!("GL version: {}", renderer.version_string());
        diag!("GL surface: {}x{}", size.width, size.height);
        renderer.resize(size.width, size.height);
        (
            window,
            Backend {
                gl_context,
                gl_surface: surface,
                renderer,
            },
        )
    };

    // Metal path (macOS): no OpenGL context is created.
    #[cfg(target_os = "macos")]
    let (window, backend) = {
        let window = window_builder
            .build(&event_loop)
            .map_err(|e| format!("window build: {e}"))?;
        let size = window.inner_size();
        let scale = window.scale_factor();
        let surface = macos::MetalSurface::new(&window, size.width, size.height, scale)?;
        diag!("metal device: {}", surface.device_name());
        (window, Backend { surface })
    };

    let size = window.inner_size();
    diag!(
        "window: physical={}x{} scale={}",
        size.width,
        size.height,
        window.scale_factor()
    );

    // -- Terminal + PTY ----------------------------------------------------
    let scale_factor = window.scale_factor();
    let base_px_size = cfg.font.size * scale_factor as f32 * (96.0 / 72.0);
    let mut fs = FontSystem::new(
        &cfg.font.family,
        &cfg.font.fallback,
        base_px_size,
        cfg.font.line_height,
    );
    fs.set_ligatures(cfg.font.ligatures);
    fs.set_letter_spacing(cfg.font.letter_spacing * scale_factor as f32);
    report_font_resolution(
        &options.config_path,
        options.config_source,
        cfg,
        &mut fs,
        scale_factor,
    );
    let metrics = fs.metrics();
    diag!(
        "font: px={} cell={}x{} baseline={} scale={}",
        base_px_size,
        metrics.cell_width,
        metrics.cell_height,
        metrics.baseline,
        scale_factor
    );
    let pad_x = cfg.window.padding[0] * scale_factor as f32;
    let pad_y = cfg.window.padding[1] * scale_factor as f32;
    // Tab bar height at startup (single tab), matching App::tab_bar_height.
    let bar_h = if cfg.tabs.hide_when_single {
        0.0
    } else {
        metrics.cell_height + 4.0
    };
    // Size the window so the grid is exactly the requested geometry:
    // cols*cell + padding (+ tab bar). Font metrics are in physical
    // pixels, so request a physical size. Ceil guarantees the grid
    // computation below — and the resize event that follows — yields
    // exactly cols x rows (cell >= 1px keeps the floor exact).
    let target_w = (options.cols as f32 * metrics.cell_width + pad_x * 2.0).ceil() as u32;
    let target_h = (options.rows as f32 * metrics.cell_height + pad_y * 2.0 + bar_h).ceil() as u32;
    if size.width != target_w || size.height != target_h {
        diag!(
            "resize window to fit {}x{} grid: {}x{} -> {}x{}",
            options.cols,
            options.rows,
            size.width,
            size.height,
            target_w,
            target_h
        );
        let _ = window.request_inner_size(PhysicalSize::new(target_w, target_h));
    }
    let cols = ((target_w as f32 - pad_x * 2.0) / metrics.cell_width).max(2.0) as usize;
    let rows = ((target_h as f32 - pad_y * 2.0 - bar_h) / metrics.cell_height).max(1.0) as usize;

    let mut render_cfg = make_render_config(cfg, scale_factor);
    let background_image = load_background_image(cfg, scale_factor, 1);
    if let Some(img) = &background_image {
        render_cfg.background_image = Some(img.clone());
    }

    // First tab: uses the CLI-provided command/cwd when present.
    let first_tab = spawn_tab(
        cfg,
        1,
        cols,
        rows,
        options.command.clone(),
        options.cwd.clone(),
        proxy.clone(),
    )?;
    let first_tab_id = first_tab.id;

    // Smoke-test script: type it into the first tab's shell after a
    // short delay.
    if let Some(script) = &options.smoke_script {
        let script = script.clone();
        let proxy_smoke = proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            // Append Enter so the shell actually executes the command.
            let mut bytes = script.into_bytes();
            bytes.push(b'\r');
            let _ = proxy_smoke.send_event(UserEvent::PtyChunk(first_tab_id, bytes));
        });
    }

    window.set_ime_allowed(true);

    let smoke_deadline = options.smoke_test_duration.map(|d| Instant::now() + d);

    let mut app = App {
        window,
        backend,
        fs,
        render_cfg,
        config: cfg.clone(),
        background_image,
        next_image_id: 2,
        tabs: vec![first_tab],
        active: 0,
        next_tab_id: 2,
        proxy: proxy.clone(),
        config_path: options.config_path.clone(),
        spawn_cwd: options.cwd.clone(),
        quit: false,
        modifiers: ModifiersState::empty(),
        held_mouse_buttons: 0,
        ime_enabled: false,
        focused: true,
        start_time: Instant::now(),
        clipboard: arboard::Clipboard::new().ok(),
        smoke_deadline,
        screenshot_path: options.screenshot_path.clone(),
        screenshot_taken: false,
        scale_factor,
        base_px_size,
        configured_font_size: cfg.font.size,
        cursor_pos: Cell::new(None),
    };

    // Blink timer thread (only wakes the loop; rendering stays
    // event-driven in the main thread).
    let proxy_blink = proxy.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(530));
        if proxy_blink.send_event(UserEvent::Blink).is_err() {
            break;
        }
    });

    // Config hot-reload watcher: polls the file mtime (no inotify
    // dependency; 500ms granularity is imperceptible for config edits).
    if config_hot_reload_enabled(cfg, &options.config_path) {
        let path = options.config_path.clone();
        let proxy_cfg = proxy.clone();
        std::thread::spawn(move || {
            let mut last = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                if now != last {
                    last = now;
                    if proxy_cfg.send_event(UserEvent::ConfigReload).is_err() {
                        break;
                    }
                }
            }
        });
    }

    let mut cleared_preedit = false;
    let mut committed = false;
    event_loop
        .run(move |event, elwt| {
            elwt.set_control_flow(ControlFlow::Wait);
            match event {
                Event::UserEvent(UserEvent::PtyChunk(tab_id, script_bytes)) => {
                    // Schedule a bounded drain in AboutToWait (hidden tabs
                    // too: their state advances, they just are not rendered).
                    if let Some(idx) = app.tab_index_by_id(tab_id) {
                        app.tabs[idx].pty_more = true;
                        elwt.set_control_flow(ControlFlow::Poll);
                        // Smoke-script bytes are written to the PTY as input.
                        if !script_bytes.is_empty() {
                            app.tabs[idx].write_input(&script_bytes);
                        }
                        // AboutToWait coalesces all dirty tabs into one redraw.
                    }
                }
                Event::UserEvent(UserEvent::SearchBatch(id, generation, start, scanner)) => {
                    if let Some(idx) = app.tab_index_by_id(id) {
                        app.search_batch(idx, generation, start, scanner);
                    }
                }
                Event::UserEvent(UserEvent::SearchDone(id, generation, mut matches)) => {
                    if let Some(idx) = app.tab_index_by_id(id) {
                        let tab = &mut app.tabs[idx];
                        if let Some(state) = tab
                            .search
                            .as_mut()
                            .filter(|_| tab.search_generation == generation)
                        {
                            state.capped = matches.len() > SEARCH_MATCH_CAP;
                            matches.truncate(SEARCH_MATCH_CAP);
                            state.current = (!matches.is_empty()).then_some(0);
                            state.matches = matches;
                            tab.dirty = true;
                            if idx == app.active {
                                app.window.request_redraw();
                            }
                        }
                    }
                }
                Event::UserEvent(UserEvent::ChildExited(tab_id)) => {
                    if let Some(idx) = app.tab_index_by_id(tab_id) {
                        app.tabs[idx].child_exited = true;
                        app.tabs[idx].pty_more = true;
                        elwt.set_control_flow(ControlFlow::Poll);
                    }
                }
                Event::UserEvent(UserEvent::ConfigReload) => {
                    app.reload_config();
                }
                Event::UserEvent(UserEvent::Blink) => {
                    let tab = &app.tabs[app.active];
                    if tab.sync_started.is_some()
                        || tab.term.cursor().style.blinking() && app.render_cfg.cursor_blinking
                    {
                        app.window.request_redraw();
                    }
                }
                Event::WindowEvent { event, .. } => match event {
                    WindowEvent::CloseRequested => elwt.exit(),
                    WindowEvent::Resized(size) => {
                        app.resize(size);
                    }
                    WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                        app.scale_factor = scale_factor;
                        let size = app.window.inner_size();
                        app.apply_scale(scale_factor);
                        app.resize(size);
                    }
                    WindowEvent::RedrawRequested => {
                        app.tabs[app.active].dirty = false;
                        app.redraw();
                        if let Some(deadline) = app.smoke_deadline {
                            if Instant::now() >= deadline && !app.screenshot_taken {
                                app.take_screenshot();
                                app.screenshot_taken = true;
                                elwt.exit();
                            }
                        }
                    }
                    WindowEvent::Focused(f) => {
                        let tab = &mut app.tabs[app.active];
                        if app.focused != f && tab.term.modes.focus_reporting {
                            tab.write_input(if f { b"\x1b[I" } else { b"\x1b[O" });
                        }
                        if !f {
                            tab.ime = ImeComposition::default();
                            app.held_mouse_buttons = 0;
                        }
                        app.focused = f;
                        app.tabs[app.active].dirty = true;
                        app.window.request_redraw();
                    }
                    WindowEvent::ModifiersChanged(m) => {
                        app.modifiers = m.state();
                    }
                    WindowEvent::KeyboardInput { event, .. } => {
                        if diag::trace_input() {
                            eprintln!("key {event:?}");
                        }
                        let consumed = (std::mem::take(&mut cleared_preedit)
                            && matches!(
                                event.logical_key,
                                Key::Named(NamedKey::Escape | NamedKey::Backspace)
                            ))
                            || (std::mem::take(&mut committed)
                                && matches!(event.logical_key, Key::Named(NamedKey::Enter)));
                        if !consumed && event.state == winit::event::ElementState::Pressed {
                            #[cfg(target_os = "macos")]
                            app.backend.surface.record_input("key");
                            app.on_key(&event);
                        }
                    }
                    WindowEvent::Ime(ime) => {
                        // AppKit can clear marked text before forwarding the
                        // command that cancelled it in the same event batch.
                        cleared_preedit = cfg!(target_os = "macos")
                            && matches!(&ime, Ime::Preedit(text, _) if text.is_empty())
                            && !app.tabs[app.active].ime.preedit.is_empty();
                        committed = cfg!(target_os = "macos") && matches!(&ime, Ime::Commit(_));
                        #[cfg(target_os = "macos")]
                        app.backend.surface.record_input("ime");
                        app.on_ime(ime);
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        app.on_mouse_input(state, button);
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        app.on_cursor_moved(position);
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        #[cfg(target_os = "macos")]
                        app.backend.surface.record_input("wheel");
                        app.on_mouse_wheel(delta);
                    }
                    _ => {}
                },
                Event::AboutToWait => {
                    cleared_preedit = false;
                    committed = false;
                    for idx in 0..app.tabs.len() {
                        if app.tabs[idx].pty_more || app.tabs[idx].child_exited {
                            app.drain_pty(idx);
                        }
                    }
                    let exited: Vec<u64> = app
                        .tabs
                        .iter()
                        .filter(|tab| tab.child_exited && !tab.pty_more)
                        .map(|tab| tab.id)
                        .collect();
                    for id in exited {
                        app.close_tab_by_id(id);
                    }
                    if app.quit {
                        elwt.exit();
                        return;
                    }
                    if app.tabs[app.active].dirty {
                        app.tabs[app.active].dirty = false;
                        app.window.request_redraw();
                    }
                    if let Some(deadline) = app.smoke_deadline {
                        if Instant::now() >= deadline && !app.screenshot_taken {
                            app.window.request_redraw();
                        }
                    }
                    if app.tabs.iter().any(|tab| tab.pty_more) {
                        elwt.set_control_flow(ControlFlow::Poll);
                    }
                }
                _ => {}
            }
        })
        .map_err(|e| format!("event loop run: {e}"))
}

/// Spawn a new tab: PTY + terminal + reader thread. The reader thread
/// tags every wakeup with the tab id so the event loop can route output
/// to the right terminal even for hidden tabs.
fn spawn_tab(
    cfg: &Config,
    id: u64,
    cols: usize,
    rows: usize,
    command: Option<Vec<String>>,
    cwd: Option<PathBuf>,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<Tab, String> {
    let mut term = Terminal::new(cols, rows, cfg.scrolling.history);
    // The GUI build enables koga-protocol's `images` feature, so
    // advertise SIXEL in DA1.
    term.set_sixel_capable(true);
    term.set_reflow_on_resize(cfg.scrolling.reflow_on_resize);
    cfg.apply_colors(&mut term);

    let spawn = SpawnOptions {
        command: command.or_else(|| {
            if cfg.shell.program.is_empty() {
                None
            } else {
                let mut argv = vec![cfg.shell.program.clone()];
                argv.extend(cfg.shell.args.iter().cloned());
                Some(argv)
            }
        }),
        cwd,
        cols: cols as u16,
        rows: rows as u16,
        env: cfg
            .terminal
            .env
            .iter()
            .filter_map(|e| {
                e.split_once('=')
                    .map(|(k, v)| (k.to_string(), v.to_string()))
            })
            .collect(),
        term: cfg.terminal.term.clone(),
    };
    // Title defaults to the program name ($SHELL when no command was
    // given); OSC 0/2 title reports from the child update it later
    // (synced in feed_pty from term.title).
    let title = spawn
        .command
        .as_ref()
        .and_then(|c| c.first())
        .cloned()
        .or_else(|| std::env::var("SHELL").ok())
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "shell".to_string());

    diag!(
        "pty: spawning cmd={:?} cwd={:?} {}x{}",
        spawn.command,
        spawn.cwd,
        cols,
        rows
    );
    let mut pty = PtySession::spawn(&spawn).map_err(|e| e.to_string())?;
    diag!("pty: spawned ok (title={:?})", title);
    let mut reader = pty.take_reader();
    let pty_writer = pty.take_writer();

    // Reader thread → bounded channel → coalesced proxy wakeups. Backpressure
    // bounds queued memory (64 × 16 KiB per tab) without dropping output.
    let (tx, pty_rx) = sync_channel::<Vec<u8>>(64);
    let pty_wake_pending = Arc::new(AtomicBool::new(false));
    let reader_wake_pending = Arc::clone(&pty_wake_pending);
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match std::io::Read::read(&mut reader, &mut buf) {
                Ok(0) => {
                    let _ = proxy.send_event(UserEvent::ChildExited(id));
                    break;
                }
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                    send_pty_wake(&proxy, &reader_wake_pending, id);
                }
                Err(_) => {
                    let _ = proxy.send_event(UserEvent::ChildExited(id));
                    break;
                }
            }
        }
    });

    Ok(Tab {
        id,
        title,
        term,
        processor: Processor::new(),
        pty,
        pty_writer,
        pty_inbox: PtyInbox::new(pty_rx),
        pty_wake_pending,
        pty_more: false,
        child_exited: false,
        selection: None,
        selecting: false,
        last_click: None,
        scroll_offset: 0,
        ime: ImeComposition::default(),
        search: None,
        search_generation: 0,
        dirty: true,
        sync_started: None,
    })
}

/// Decode the configured background image once (startup / config
/// reload — never per frame). Enforces decoded-size limits so a hostile
/// or accidental huge image cannot exhaust memory; blur is applied here
/// (three box passes approximate a Gaussian) when configured.
fn load_background_image(cfg: &Config, scale: f64, id: u64) -> Option<koga_render::SceneImage> {
    let path = cfg.background.image.trim();
    if path.is_empty() {
        return None;
    }
    const MAX_DIM: u32 = 4096;
    const MAX_BYTES: usize = 64 * 1024 * 1024;
    let img = match image::open(path) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("koga: background image '{path}' failed to decode: {e}");
            return None;
        }
    };
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
        eprintln!("koga: background image '{path}' rejected: dimensions {w}x{h} exceed limits");
        return None;
    }
    let rgba = img.to_rgba8().into_raw();
    if rgba.len() > MAX_BYTES {
        eprintln!("koga: background image '{path}' rejected: decoded size too large");
        return None;
    }
    let mut pixels = rgba;
    let radius = cfg.background.blur_radius * scale as f32;
    if radius >= 1.0 {
        box_blur_rgba(&mut pixels, w as usize, h as usize, radius);
    }
    Some(koga_render::SceneImage {
        id,
        width: w,
        height: h,
        rgba: std::sync::Arc::new(pixels),
    })
}

/// Separable box blur, three passes (approximates a Gaussian blur).
/// Runs once at decode time, never per frame.
fn box_blur_rgba(pixels: &mut [u8], w: usize, h: usize, radius: f32) {
    let r = (radius.round() as usize).clamp(1, 64);
    for _ in 0..3 {
        box_blur_pass(pixels, w, h, r, true);
        box_blur_pass(pixels, w, h, r, false);
    }
}

fn box_blur_pass(pixels: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
    let mut tmp = vec![0u8; inner * 4];
    for o in 0..outer {
        // Gather one row/column into tmp.
        for i in 0..inner {
            let idx = if horizontal {
                (o * w + i) * 4
            } else {
                (i * w + o) * 4
            };
            tmp[i * 4..i * 4 + 4].copy_from_slice(&pixels[idx..idx + 4]);
        }
        // Sliding-window average per channel.
        let mut acc = [0u32; 4];
        for i in 0..inner {
            let add = i + r;
            if add < inner {
                for c in 0..4 {
                    acc[c] += tmp[add * 4 + c] as u32;
                }
            }
            if i > r {
                let sub = i - r - 1;
                for c in 0..4 {
                    acc[c] -= tmp[sub * 4 + c] as u32;
                }
            }
            let count = (i + r).min(inner - 1) - i.saturating_sub(r) + 1;
            let idx = if horizontal {
                (o * w + i) * 4
            } else {
                (i * w + o) * 4
            };
            for c in 0..4 {
                pixels[idx + c] = (acc[c] / count as u32) as u8;
            }
        }
    }
}

fn config_hot_reload_enabled(cfg: &Config, path: &std::path::Path) -> bool {
    cfg.general.hot_reload && !path.as_os_str().is_empty()
}

fn changed_font_size(current: f32, configured: f32, delta: f32) -> f32 {
    if delta == 0.0 {
        configured
    } else {
        (current + delta).clamp(koga_config::MIN_FONT_SIZE, koga_config::MAX_FONT_SIZE)
    }
}

fn report_font_resolution(
    config_path: &std::path::Path,
    config_source: &str,
    cfg: &Config,
    fs: &mut FontSystem,
    scale: f64,
) {
    let requested = fs.requested_family();
    let resolved = fs.resolved_family().map(str::to_string);
    if fs.primary_was_substituted() {
        eprintln!(
            "koga: requested font family {requested:?} is unavailable; using {:?} (resolved {})",
            fs.primary_family(),
            resolved.as_deref().unwrap_or("unavailable")
        );
    } else if resolved.is_none() {
        eprintln!(
            "koga: requested font family {requested:?} is unavailable; no font could be loaded"
        );
    }
    if !diag::enabled() {
        return;
    }
    diag!(
        "config: path={} source={} requested_size={}pt scale={}",
        config_path.display(),
        config_source,
        cfg.font.size,
        scale
    );
    for line in fs.diagnostics().lines() {
        diag!("font: {line}");
    }
}

fn make_render_config(cfg: &Config, scale: f64) -> RenderConfig {
    let hex =
        |s: &str| koga_config::parse_hex_color(s).unwrap_or(koga_core::color::Rgb::new(0, 0, 0));
    let mut palette = koga_core::color::DEFAULT_PALETTE;
    for (i, c) in cfg.colors.palette.iter().enumerate() {
        palette[i] = hex(c);
    }
    let cursor_style = match cfg.cursor.style.as_str() {
        "underline" => {
            if cfg.cursor.blinking {
                koga_core::cursor::CursorStyle::BlinkingUnderline
            } else {
                koga_core::cursor::CursorStyle::Underline
            }
        }
        "beam" => {
            if cfg.cursor.blinking {
                koga_core::cursor::CursorStyle::BlinkingBeam
            } else {
                koga_core::cursor::CursorStyle::Beam
            }
        }
        _ => {
            if cfg.cursor.blinking {
                koga_core::cursor::CursorStyle::BlinkingBlock
            } else {
                koga_core::cursor::CursorStyle::Block
            }
        }
    };
    RenderConfig {
        foreground: hex(&cfg.colors.foreground),
        background: hex(&cfg.colors.background),
        cursor_color: hex(&cfg.colors.cursor),
        cursor_text_color: hex(&cfg.colors.background),
        selection_background: Rgba::from_rgb(hex(&cfg.colors.selection_background), 0.6),
        selection_foreground: Some(hex(&cfg.colors.selection_foreground)),
        palette,
        padding: [
            cfg.window.padding[0] * scale as f32,
            cfg.window.padding[1] * scale as f32,
        ],
        bold_uses_bright_colors: cfg.appearance.bold_uses_bright_colors,
        dim_opacity: cfg.appearance.dim_opacity,
        cursor_style,
        cursor_blinking: cfg.cursor.blinking,
        background_opacity: cfg.window.opacity,
        background_image: None, // attached by the caller after decode
        background_image_opacity: cfg.background.opacity,
        background_image_scaling: match cfg.background.scaling.as_str() {
            "contain" => koga_render::ImageScaling::Contain,
            "stretch" => koga_render::ImageScaling::Stretch,
            "center" => koga_render::ImageScaling::Center,
            "tile" => koga_render::ImageScaling::Tile,
            _ => koga_render::ImageScaling::Cover,
        },
        background_image_position: match cfg.background.position.as_str() {
            "top" => koga_render::ImagePosition::Top,
            "bottom" => koga_render::ImagePosition::Bottom,
            "left" => koga_render::ImagePosition::Left,
            "right" => koga_render::ImagePosition::Right,
            "top-left" => koga_render::ImagePosition::TopLeft,
            "top-right" => koga_render::ImagePosition::TopRight,
            "bottom-left" => koga_render::ImagePosition::BottomLeft,
            "bottom-right" => koga_render::ImagePosition::BottomRight,
            _ => koga_render::ImagePosition::Center,
        },
    }
}

impl App {
    fn tab_index_by_id(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Height of the tab bar in physical pixels (0 = hidden).
    fn tab_bar_height(&self) -> f32 {
        let show = !self.config.tabs.hide_when_single || self.tabs.len() > 1;
        if show {
            self.fs.metrics().cell_height + 4.0
        } else {
            0.0
        }
    }

    /// Drain one bounded FIFO budget in `AboutToWait`. Deferred work uses
    /// `ControlFlow::Poll`, never a self-queued user event. When empty, clear
    /// the reader flag and recheck so a concurrent send cannot lose its wake.
    fn drain_pty(&mut self, idx: usize) -> bool {
        let mut bytes = 0usize;
        let mut chunks = 0usize;
        let more = loop {
            match self.tabs[idx].pty_inbox.next(bytes, chunks) {
                PtyNext::Chunk(chunk) => {
                    bytes = bytes.saturating_add(chunk.len());
                    chunks += 1;
                    self.feed_pty(idx, &chunk);
                }
                PtyNext::Empty => {
                    let tab = &mut self.tabs[idx];
                    tab.pty_wake_pending.store(false, Ordering::Release);
                    if tab.pty_inbox.recheck() {
                        tab.pty_wake_pending.store(true, Ordering::Release);
                        break true;
                    }
                    break false;
                }
                PtyNext::Deferred => break true,
            }
        };
        self.tabs[idx].pty_more = more;
        more
    }

    /// Feed PTY output of tab `idx` through its protocol processor.
    fn feed_pty(&mut self, idx: usize, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let tab = &mut self.tabs[idx];
        let events = tab.processor.feed(chunk, &mut tab.term);
        if !tab.term.modes.synchronized_output && tab.sync_started.take().is_some() {
            tab.dirty = true;
        }
        if diag::trace_input() {
            let point = tab.term.cursor().point;
            eprintln!(
                "tab={} RX {:02x?} cursor={:?} row={:?}",
                tab.id,
                chunk,
                point,
                tab.term.grid().screen_line(point.line).text()
            );
        }
        for ev in events {
            use koga_protocol::performer::AppEvent;
            match ev {
                AppEvent::ClipboardWrite { data, .. } => {
                    if self.config.security.osc52 != koga_config::Osc52Policy::Deny {
                        if let Some(cb) = &mut self.clipboard {
                            if let Ok(text) = String::from_utf8(data) {
                                let _ = cb.set_text(text);
                            }
                        }
                    }
                }
                AppEvent::ClipboardRead { .. } => {
                    // Default deny: never answer without explicit policy.
                    if self.config.security.osc52 == koga_config::Osc52Policy::ReadWrite {
                        if let Some(cb) = &mut self.clipboard {
                            if let Ok(text) = cb.get_text() {
                                let encoded = base64_encode(text.as_bytes());
                                let resp = format!("\x1b]52;c;{encoded}\x07");
                                tab.term.queue_response(resp.as_bytes());
                            }
                        }
                    }
                }
                AppEvent::Notify { .. } => {}
            }
        }
        // Sync the tab title from OSC 0/2 window-title reports.
        if tab.term.damage().title && !tab.term.title.is_empty() {
            tab.title = tab.term.title.clone();
        }
        // Send query responses back to the child.
        let response = tab.term.take_response();
        if !response.is_empty() {
            tab.write_input(&response);
        }
        if tab.term.damage().is_damaged() {
            tab.term.take_damage();
            tab.dirty = true;
            // New output snaps the view back to the live bottom, unless
            // the user is inspecting scrollback via the search UI.
            if tab.search.is_none() {
                tab.scroll_offset = 0;
            } else {
                tab.scroll_offset = tab.scroll_offset.min(tab.term.grid().history_size());
                tab.restart_search(&self.proxy);
            }
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.backend.resize(size, self.window.scale_factor());
        let m = self.fs.metrics();
        let pad_x = self.render_cfg.padding[0];
        let pad_y = self.render_cfg.padding[1];
        let bar_h = self.tab_bar_height();
        let cols = ((size.width as f32 - pad_x * 2.0) / m.cell_width).max(2.0) as usize;
        let rows = ((size.height as f32 - pad_y * 2.0 - bar_h) / m.cell_height).max(1.0) as usize;
        // All tabs resize, so a background tab has the correct geometry
        // when it becomes active.
        for tab in &mut self.tabs {
            if tab.term.resize(cols, rows) {
                tab.restart_search(&self.proxy);
                let _ = tab.pty.resize(cols as u16, rows as u16);
            }
            tab.dirty = true;
        }
        self.window.request_redraw();
    }

    fn apply_scale(&mut self, scale: f64) {
        let px = self.config.font.size * scale as f32 * (96.0 / 72.0);
        self.base_px_size = px;
        self.fs.set_px_size(px);
        self.fs
            .set_letter_spacing(self.config.font.letter_spacing * scale as f32);
        self.render_cfg = make_render_config(&self.config, scale);
        for tab in &mut self.tabs {
            tab.dirty = true;
        }
    }

    fn redraw(&mut self) {
        let tab = &mut self.tabs[self.active];
        if tab.term.modes.synchronized_output {
            let started = tab.sync_started.get_or_insert_with(Instant::now);
            if started.elapsed() < Duration::from_millis(150) {
                return;
            }
            tab.term.modes.synchronized_output = false;
        }
        tab.sync_started = None;
        let bar_h = self.tab_bar_height();
        let tab_bar = if bar_h > 0.0 {
            Some(koga_render::TabBar {
                tabs: self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| koga_render::TabInfo {
                        title: t.title.clone(),
                        active: i == self.active,
                    })
                    .collect(),
                height_px: bar_h,
            })
        } else {
            None
        };
        let tab = &self.tabs[self.active];
        let view = ViewState {
            scroll_offset: tab.scroll_offset,
            selection: tab.selection,
            ime: if tab.ime.preedit.is_empty() {
                None
            } else {
                Some(tab.ime.clone())
            },
            time_seconds: self.start_time.elapsed().as_secs_f32(),
            focused: self.focused,
            tab_bar,
            search: self.search_view(),
        };
        let start = Instant::now();
        #[cfg(target_os = "macos")]
        {
            self.backend.surface.model_time = objc2_quartz_core::CACurrentMediaTime();
        }
        let scene = build_scene(&tab.term, &mut self.fs, &self.render_cfg, &view);
        let model = start.elapsed();
        self.backend.render(&scene, &self.fs);
        diag!(
            "frame elapsed_us={} model_us={} submit_us={} glyphs={} cached={}",
            self.start_time.elapsed().as_micros(),
            model.as_micros(),
            (start.elapsed() - model).as_micros(),
            scene.glyph_count(),
            self.fs.cached_glyph_count()
        );
        self.update_ime_cursor_area();
    }

    fn update_ime_cursor_area(&self) {
        if !self.ime_enabled {
            return;
        }
        let m = self.fs.metrics();
        let tab = &self.tabs[self.active];
        let cursor = tab.term.cursor();
        let caret = tab.ime.caret_column(tab.term.width_policy()).unwrap_or(0);
        let col = (cursor.point.col + caret).min(tab.term.cols() - 1);
        let x = self.render_cfg.padding[0] + col as f32 * m.cell_width;
        let y = self.render_cfg.padding[1]
            + self.tab_bar_height()
            + cursor.point.line.0.max(0) as f32 * m.cell_height;
        let pos = PhysicalPosition::new(x as f64, y as f64);
        let size = PhysicalSize::new(m.cell_width as f64, m.cell_height as f64);
        self.window.set_ime_cursor_area(pos, size);
    }

    /// Hot-reload the TOML config from disk. Shell sessions, terminal
    /// state, scrollback and selection are NOT touched; only appearance
    /// and font metrics are re-applied. Invalid configs are reported and
    /// the previous config stays active.
    fn reload_config(&mut self) {
        let path = self.config_path.clone();
        if !config_hot_reload_enabled(&self.config, &path) {
            return;
        }
        match koga_config::Config::load(&path) {
            Ok(new_cfg) => {
                let font_changed = new_cfg.font != self.config.font;
                self.config = new_cfg;
                // The file is the reset baseline even when it equals a
                // temporarily zoomed active size (so font_changed is false).
                self.configured_font_size = self.config.font.size;
                let scale = self.window.scale_factor();
                self.scale_factor = scale;
                if font_changed {
                    // Rebuild the font system (family/size/fallback may
                    // have changed); glyph cache starts fresh.
                    let px = self.config.font.size * scale as f32 * (96.0 / 72.0);
                    let mut fs = FontSystem::new(
                        &self.config.font.family,
                        &self.config.font.fallback,
                        px,
                        self.config.font.line_height,
                    );
                    fs.set_ligatures(self.config.font.ligatures);
                    fs.set_letter_spacing(self.config.font.letter_spacing * scale as f32);
                    report_font_resolution(&path, "file", &self.config, &mut fs, scale);
                    self.fs = fs;
                    self.base_px_size = px;
                }
                self.render_cfg = make_render_config(&self.config, scale);
                // Re-decode the background image if the path changed
                // (decode happens here, never per frame).
                let new_image = load_background_image(&self.config, scale, self.next_image_id);
                if new_image.is_some() || !self.config.background.image.is_empty() {
                    self.next_image_id += 1;
                }
                self.background_image = new_image;
                self.render_cfg.background_image = self.background_image.clone();
                for tab in &mut self.tabs {
                    self.config.apply_colors(&mut tab.term);
                    tab.dirty = true;
                }
                // Cell metrics may have changed; re-derive the grid.
                let size = self.window.inner_size();
                self.resize(size);
                eprintln!("koga: config reloaded from {}", path.display());
            }
            Err(e) => {
                eprintln!("koga: config reload failed (keeping previous): {e}");
            }
        }
    }

    fn take_screenshot(&mut self) {
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        // Render one more frame, then read pixels back.
        self.redraw();
        let Some((w, h, pixels)) = self.backend.read_pixels() else {
            eprintln!("koga: screenshots are not yet supported on this backend");
            return;
        };
        if let Err(e) = save_png(&path, w, h, &pixels) {
            eprintln!("koga: screenshot failed: {e}");
        } else {
            eprintln!("koga: screenshot saved to {}", path.display());
        }
    }

    // -- tabs ---------------------------------------------------------------

    fn new_tab(&mut self) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let (cols, rows) = {
            let t = &self.tabs[self.active];
            (t.term.cols(), t.term.rows())
        };
        match spawn_tab(
            &self.config,
            id,
            cols,
            rows,
            None,
            self.spawn_cwd.clone(),
            self.proxy.clone(),
        ) {
            Ok(tab) => {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                // The tab bar may have appeared; re-derive the grid.
                let size = self.window.inner_size();
                self.resize(size);
            }
            Err(e) => eprintln!("koga: failed to open tab: {e}"),
        }
    }

    fn close_tab_at(&mut self, idx: usize) {
        if self.tabs.len() <= 1 {
            // Last tab closed: exit the application.
            self.quit = true;
            return;
        }
        // Dropping the Tab drops the PtySession, which kills the child.
        self.tabs.remove(idx);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if self.active > idx {
            self.active -= 1;
        }
        // The tab bar may have disappeared; re-derive the grid.
        let size = self.window.inner_size();
        self.resize(size);
        self.tabs[self.active].dirty = true;
        self.window.request_redraw();
    }

    fn close_tab_by_id(&mut self, id: u64) {
        if let Some(idx) = self.tab_index_by_id(id) {
            self.close_tab_at(idx);
        }
    }

    fn cycle_tab(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n <= 1 {
            return;
        }
        self.active = (self.active as isize + delta).rem_euclid(n) as usize;
        self.tabs[self.active].dirty = true;
        self.window.request_redraw();
    }

    /// Move the active tab left (-1) or right (+1) in the tab order.
    fn reorder_tab(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n <= 1 {
            return;
        }
        let from = self.active as isize;
        let to = (from + delta).rem_euclid(n) as usize;
        let tab = self.tabs.remove(self.active);
        self.tabs.insert(to, tab);
        self.active = to;
        self.tabs[self.active].dirty = true;
        self.window.request_redraw();
    }

    // -- input ------------------------------------------------------------

    fn mods(&self) -> Modifiers {
        Modifiers {
            shift: self.modifiers.shift_key(),
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            super_key: self.modifiers.super_key(),
        }
    }

    fn on_key(&mut self, event: &winit::event::KeyEvent) {
        let mods = self.mods();
        if !self.tabs[self.active].ime.preedit.is_empty() {
            return;
        }
        // Tab cycling: Ctrl+Tab / Ctrl+Shift+Tab on all platforms.
        if mods.ctrl && !mods.alt && matches!(event.logical_key.as_ref(), Key::Named(NamedKey::Tab))
        {
            self.cycle_tab(if mods.shift { -1 } else { 1 });
            return;
        }
        // Tab reordering: Ctrl+Shift+PageUp / Ctrl+Shift+PageDown.
        if mods.ctrl && mods.shift && !mods.alt {
            match event.logical_key.as_ref() {
                Key::Named(NamedKey::PageUp) => {
                    self.reorder_tab(-1);
                    return;
                }
                Key::Named(NamedKey::PageDown) => {
                    self.reorder_tab(1);
                    return;
                }
                _ => {}
            }
        }
        // GUI-level shortcuts (Ctrl+Shift+... / Cmd+... on macOS).
        let command_mod = if cfg!(target_os = "macos") {
            mods.super_key
        } else {
            mods.ctrl && mods.shift
        };
        if command_mod {
            match event.logical_key.as_ref() {
                Key::Character(c) if c.eq_ignore_ascii_case("c") => {
                    self.copy_selection();
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("v") => {
                    self.paste_clipboard();
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("t") => {
                    self.new_tab();
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    let active = self.active;
                    self.close_tab_at(active);
                    return;
                }
                Key::Character(c) if c == "+" || c == "=" => {
                    self.change_font_size(1.0);
                    return;
                }
                Key::Character("-") => {
                    self.change_font_size(-1.0);
                    return;
                }
                Key::Named(NamedKey::Space) => {
                    self.change_font_size(0.0);
                    return;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("f") => {
                    self.open_search();
                    return;
                }
                _ => {}
            }
        }

        // Search bar open: keys go to the search input, never the PTY.
        if self.tabs[self.active].search.is_some() {
            self.on_search_key(event, mods);
            return;
        }

        let (key, text) = map_key(event);
        let tab = &mut self.tabs[self.active];
        let protocol = koga_input::keyboard_protocol(
            &tab.term.modes,
            tab.processor.modify_other_keys,
            0,
            false,
        );
        if let Some(k) = key {
            if let Some(bytes) =
                koga_input::encode_key(k, mods, text.as_deref(), &tab.term.modes, protocol)
            {
                tab.write_input(&bytes);
            }
        } else if let Some(t) = text {
            if !t.is_empty() && !mods.ctrl && !mods.super_key {
                let bytes = koga_input::encode_text(&t, mods.alt);
                tab.write_input(&bytes);
            }
        }
        // Any key press snaps back to the live view.
        if tab.scroll_offset > 0 {
            tab.scroll_offset = 0;
            tab.dirty = true;
        }
    }

    // -- search ------------------------------------------------------------

    /// Open the search bar for the active tab (Ctrl+Shift+F / Cmd+F).
    fn open_search(&mut self) {
        let tab = &mut self.tabs[self.active];
        if tab.search.is_none() {
            tab.search = Some(SearchState {
                query: String::new(),
                case_insensitive: false,
                matches: Vec::new(),
                current: None,
                capped: false,
            });
        }
        tab.dirty = true;
        self.window.request_redraw();
    }

    /// Close the search bar; keyboard focus returns to the terminal.
    fn close_search(&mut self) {
        let tab = &mut self.tabs[self.active];
        tab.search = None;
        tab.dirty = true;
        self.window.request_redraw();
    }

    /// Handle one key while the search bar is open. Search keys never
    /// reach the PTY.
    fn on_search_key(&mut self, event: &winit::event::KeyEvent, mods: Modifiers) {
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::Escape) => self.close_search(),
            Key::Named(NamedKey::Enter) => self.step_search(if mods.shift { -1 } else { 1 }),
            Key::Named(NamedKey::ArrowDown) => self.step_search(1),
            Key::Named(NamedKey::ArrowUp) => self.step_search(-1),
            Key::Named(NamedKey::Backspace) => {
                {
                    let tab = &mut self.tabs[self.active];
                    if let Some(s) = &mut tab.search {
                        if let Some((last, _)) = tab.term.width_policy().segment(&s.query).last() {
                            s.query.truncate(s.query.len() - last.len());
                        }
                    }
                }
                self.run_search();
            }
            Key::Character(c) if mods.alt && c.eq_ignore_ascii_case("c") => {
                {
                    let tab = &mut self.tabs[self.active];
                    if let Some(s) = &mut tab.search {
                        s.case_insensitive = !s.case_insensitive;
                    }
                }
                self.run_search();
            }
            Key::Character(c) if !mods.ctrl && !mods.super_key => {
                {
                    let tab = &mut self.tabs[self.active];
                    if let Some(s) = &mut tab.search {
                        s.query.push_str(c);
                    }
                }
                self.run_search();
            }
            _ => {}
        }
    }

    fn run_search(&mut self) {
        let tab = &mut self.tabs[self.active];
        tab.restart_search(&self.proxy);
        tab.dirty = true;
        self.window.request_redraw();
    }

    /// Copy a bounded batch on the event thread. Only the worker scans text.
    /// Each batch must return through the event loop before the next starts.
    fn search_batch(
        &self,
        idx: usize,
        generation: u64,
        start: usize,
        mut scanner: Box<koga_core::search::Scanner>,
    ) {
        let tab = &self.tabs[idx];
        if tab.search.is_none() || tab.search_generation != generation {
            return;
        }
        let grid = tab.term.grid();
        let end = (start + 256).min(grid.total_lines());
        let rows: Vec<_> = (start..end)
            .map(|abs| {
                let line = grid.absolute_to_line(abs);
                (line, grid.line(line).unwrap().clone())
            })
            .collect();
        let last = end == grid.total_lines();
        let id = tab.id;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let complete = rows.iter().any(|(line, row)| !scanner.push(*line, row));
            let event = if complete || last {
                UserEvent::SearchDone(id, generation, scanner.finish())
            } else {
                UserEvent::SearchBatch(id, generation, end, scanner)
            };
            let _ = proxy.send_event(event);
        });
    }

    /// Move to the next/previous match, scrolling it into view when it
    /// is off-screen.
    fn step_search(&mut self, delta: isize) {
        {
            let tab = &mut self.tabs[self.active];
            let Some(s) = &mut tab.search else { return };
            if s.matches.is_empty() {
                return;
            }
            let n = s.matches.len();
            let cur = s.current.unwrap_or(0) as isize;
            let next = (cur + delta).rem_euclid(n as isize) as usize;
            s.current = Some(next);
            let m = s.matches[next];
            let rows = tab.term.rows() as isize;
            let scroll = tab.scroll_offset as isize;
            let line = m.start.line.0;
            let visible = line >= -scroll && line < rows - scroll;
            if !visible {
                // Center the match line; clamp to the scrollback depth.
                let off = (-line + rows / 2).max(0) as usize;
                tab.scroll_offset = off.min(tab.term.grid().history_size());
            }
            tab.dirty = true;
        }
        self.window.request_redraw();
    }

    /// Build the render-side search view for the active tab.
    fn search_view(&self) -> Option<koga_render::SearchView> {
        let s = self.tabs[self.active].search.as_ref()?;
        Some(koga_render::SearchView {
            ranges: s.matches.clone(),
            current: s.current,
            query: s.query.clone(),
            total: s.matches.len(),
            capped: s.capped,
            case_insensitive: s.case_insensitive,
        })
    }

    fn on_ime(&mut self, ime: Ime) {
        if diag::trace_input() {
            eprintln!("ime {ime:?}");
        }
        let tab = &mut self.tabs[self.active];
        let commit = apply_ime_event(&mut self.ime_enabled, &mut tab.ime, ime);
        tab.dirty = true;
        if let Some(text) = commit {
            if let Some(search) = &mut tab.search {
                search.query.push_str(&text);
                self.run_search();
            } else {
                tab.write_input(&koga_input::encode_text(&text, false));
            }
        }
    }

    /// Cell coordinates for a physical cursor position (active tab).
    fn cell_at(&self, pos: PhysicalPosition<f64>) -> Point {
        let m = self.fs.metrics();
        let tab = &self.tabs[self.active];
        let col = ((pos.x - self.render_cfg.padding[0] as f64) / m.cell_width as f64)
            .floor()
            .max(0.0) as usize;
        let row = ((pos.y - self.render_cfg.padding[1] as f64 - self.tab_bar_height() as f64)
            / m.cell_height as f64)
            .floor()
            .max(0.0) as usize;
        let col = col.min(tab.term.cols() - 1);
        let row = row.min(tab.term.rows() - 1);
        Point::new(Line(row as isize - tab.scroll_offset as isize), col)
    }

    fn on_mouse_input(&mut self, state: winit::event::ElementState, button: MouseButton) {
        update_held_mouse_buttons(&mut self.held_mouse_buttons, button, state);
        let mods = self.mods();
        // Mouse reporting to the child takes priority when enabled.
        if self.tabs[self.active].term.modes.mouse_mode != koga_core::mode::MouseMode::None {
            if let Some(pos) = self.last_cursor_pos() {
                let cell = self.cell_at(pos);
                let mb = match (button, state) {
                    (MouseButton::Left, winit::event::ElementState::Pressed) => {
                        koga_input::MouseButton::Left
                    }
                    (MouseButton::Middle, winit::event::ElementState::Pressed) => {
                        koga_input::MouseButton::Middle
                    }
                    (MouseButton::Right, winit::event::ElementState::Pressed) => {
                        koga_input::MouseButton::Right
                    }
                    (MouseButton::Left, winit::event::ElementState::Released) => {
                        koga_input::MouseButton::Release(0)
                    }
                    (MouseButton::Middle, winit::event::ElementState::Released) => {
                        koga_input::MouseButton::Release(1)
                    }
                    (MouseButton::Right, winit::event::ElementState::Released) => {
                        koga_input::MouseButton::Release(2)
                    }
                    _ => return,
                };
                let tab = &mut self.tabs[self.active];
                if let Some(bytes) = koga_input::encode_mouse(
                    mb,
                    mods,
                    cell.col,
                    cell.line.0.max(0) as usize,
                    &tab.term.modes,
                ) {
                    tab.write_input(&bytes);
                }
                return;
            }
        }

        if button != MouseButton::Left {
            return;
        }
        match state {
            winit::event::ElementState::Pressed => {
                let Some(pos) = self.last_cursor_pos() else {
                    return;
                };
                let cell = self.cell_at(pos);
                let now = Instant::now();
                let tab = &mut self.tabs[self.active];
                let multi = tab
                    .last_click
                    .map(|(t, p)| now.duration_since(t) < Duration::from_millis(400) && p == cell)
                    .unwrap_or(false);
                let click_count = if multi {
                    tab.last_click.map(|_| 2).unwrap_or(1) + 1
                } else {
                    1
                };
                tab.last_click = Some((now, cell));
                match click_count {
                    1 => {
                        tab.selection = Some(Selection::new(cell, cell, SelectionKind::Simple));
                        tab.selecting = true;
                    }
                    2 => {
                        tab.selection = Some(semantic_selection_at(tab.term.grid(), cell));
                        tab.selecting = false;
                    }
                    _ => {
                        tab.selection = Some(line_selection_at(tab.term.grid(), cell));
                        tab.selecting = false;
                        tab.last_click = None;
                    }
                }
                tab.dirty = true;
                self.window.request_redraw();
            }
            winit::event::ElementState::Released => {
                self.tabs[self.active].selecting = false;
            }
        }
    }

    fn on_cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.set_last_cursor_pos(position);
        if self.tabs[self.active].selecting {
            let cell = self.cell_at(position);
            let tab = &mut self.tabs[self.active];
            if let Some(sel) = &mut tab.selection {
                sel.end = cell;
                tab.dirty = true;
                self.window.request_redraw();
            }
            return;
        }
        // Motion reporting for mouse-enabled applications.
        if matches!(
            self.tabs[self.active].term.modes.mouse_mode,
            koga_core::mode::MouseMode::ButtonEvent | koga_core::mode::MouseMode::AnyEvent
        ) {
            let cell = self.cell_at(position);
            let buttons = self.held_mouse_buttons();
            let any_event = self.tabs[self.active].term.modes.mouse_mode
                == koga_core::mode::MouseMode::AnyEvent;
            if buttons != 0 || any_event {
                let mods = self.mods();
                let tab = &mut self.tabs[self.active];
                if let Some(bytes) = koga_input::encode_mouse(
                    koga_input::MouseButton::Motion(buttons),
                    mods,
                    cell.col,
                    cell.line.0.max(0) as usize,
                    &tab.term.modes,
                ) {
                    tab.write_input(&bytes);
                }
            }
        }
    }

    fn held_mouse_buttons(&self) -> u8 {
        self.held_mouse_buttons
    }

    fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => (p.y / self.fs.metrics().cell_height as f64) as f32,
        };
        let multiplier = self.config.scrolling.multiplier;
        let amount = (lines * multiplier) as isize;

        // Mouse reporting gets wheel events as button 4/5.
        if self.tabs[self.active].term.modes.mouse_mode != koga_core::mode::MouseMode::None {
            if let Some(pos) = self.last_cursor_pos() {
                let cell = self.cell_at(pos);
                let mb = if amount > 0 {
                    koga_input::MouseButton::WheelUp
                } else {
                    koga_input::MouseButton::WheelDown
                };
                let mods = self.mods();
                let tab = &mut self.tabs[self.active];
                for _ in 0..amount.abs().min(5) {
                    if let Some(bytes) = koga_input::encode_mouse(
                        mb,
                        mods,
                        cell.col,
                        cell.line.0.max(0) as usize,
                        &tab.term.modes,
                    ) {
                        tab.write_input(&bytes);
                    }
                }
                return;
            }
        }

        // Viewport scrolling into scrollback.
        let max_offset = self.tabs[self.active].term.grid().history_size();
        let tab = &mut self.tabs[self.active];
        if amount > 0 {
            tab.scroll_offset = (tab.scroll_offset + amount as usize).min(max_offset);
        } else {
            tab.scroll_offset = tab.scroll_offset.saturating_sub((-amount) as usize);
        }
        tab.dirty = true;
        self.window.request_redraw();
    }

    fn copy_selection(&mut self) {
        let tab = &self.tabs[self.active];
        let Some(sel) = tab.selection else {
            return;
        };
        let text = sel.to_text(tab.term.grid());
        if text.is_empty() {
            return;
        }
        if let Some(cb) = &mut self.clipboard {
            let _ = cb.set_text(text);
        }
    }

    fn paste_clipboard(&mut self) {
        let Some(cb) = &mut self.clipboard else {
            return;
        };
        if let Ok(text) = cb.get_text() {
            let tab = &mut self.tabs[self.active];
            let framed =
                koga_input::bracketed_paste(text.as_bytes(), tab.term.modes.bracketed_paste);
            tab.write_input(&framed);
        }
    }

    fn change_font_size(&mut self, delta: f32) {
        let new_size = changed_font_size(self.config.font.size, self.configured_font_size, delta);
        if (new_size - self.config.font.size).abs() < 0.01 {
            return;
        }
        self.config.font.size = new_size;
        self.apply_scale(self.scale_factor);
        let size = self.window.inner_size();
        self.resize(size);
    }

    // Last cursor position storage (winit doesn't retain it for us).
    fn last_cursor_pos(&self) -> Option<PhysicalPosition<f64>> {
        self.cursor_pos.get()
    }

    fn set_last_cursor_pos(&mut self, pos: PhysicalPosition<f64>) {
        self.cursor_pos.set(Some(pos));
    }
}

fn update_held_mouse_buttons(
    held: &mut u8,
    button: MouseButton,
    state: winit::event::ElementState,
) {
    let (mask, pressed) = match (button, state) {
        (MouseButton::Left, winit::event::ElementState::Pressed) => (1, true),
        (MouseButton::Left, winit::event::ElementState::Released) => (1, false),
        (MouseButton::Middle, winit::event::ElementState::Pressed) => (2, true),
        (MouseButton::Middle, winit::event::ElementState::Released) => (2, false),
        (MouseButton::Right, winit::event::ElementState::Pressed) => (4, true),
        (MouseButton::Right, winit::event::ElementState::Released) => (4, false),
        _ => return,
    };
    if pressed {
        *held |= mask;
    } else {
        *held &= !mask;
    }
}

fn apply_ime_event(enabled: &mut bool, state: &mut ImeComposition, event: Ime) -> Option<String> {
    match event {
        Ime::Enabled => *enabled = true,
        Ime::Disabled => {
            *enabled = false;
            *state = ImeComposition::default();
        }
        Ime::Preedit(text, cursor) => {
            state.preedit = text;
            state.cursor_byte = cursor.map(|(start, _)| start);
        }
        Ime::Commit(text) => {
            *state = ImeComposition::default();
            return (!text.is_empty()).then_some(text);
        }
    }
    None
}

#[cfg(test)]
mod mouse_tests {
    use super::*;

    #[test]
    fn physical_button_mask_tracks_press_drag_and_release() {
        use winit::event::ElementState::{Pressed, Released};
        let mut held = 0;
        update_held_mouse_buttons(&mut held, MouseButton::Left, Pressed);
        assert_eq!(held, 1);
        update_held_mouse_buttons(&mut held, MouseButton::Middle, Pressed);
        assert_eq!(held, 3);
        update_held_mouse_buttons(&mut held, MouseButton::Left, Released);
        assert_eq!(held, 2);
        update_held_mouse_buttons(&mut held, MouseButton::Right, Pressed);
        assert_eq!(held, 6);
        update_held_mouse_buttons(&mut held, MouseButton::Middle, Released);
        assert_eq!(held, 4);
        update_held_mouse_buttons(&mut held, MouseButton::Right, Released);
        assert_eq!(held, 0);
        update_held_mouse_buttons(&mut held, MouseButton::Other(9), Pressed);
        assert_eq!(held, 0);
    }
}

#[cfg(test)]
mod pty_inbox_tests {
    use super::*;

    fn drain(inbox: &mut PtyInbox) -> (bool, Vec<Vec<u8>>) {
        let mut bytes = 0usize;
        let mut chunks = 0usize;
        let mut output = Vec::new();
        loop {
            match inbox.next(bytes, chunks) {
                PtyNext::Chunk(chunk) => {
                    bytes = bytes.saturating_add(chunk.len());
                    chunks += 1;
                    output.push(chunk);
                }
                PtyNext::Empty => return (false, output),
                PtyNext::Deferred => return (true, output),
            }
        }
    }

    #[test]
    fn chunk_budget_preserves_fifo_order() {
        let (tx, rx) = std::sync::mpsc::channel();
        for i in 0..1000usize {
            tx.send(vec![(i % 256) as u8; 1024]).unwrap();
        }
        let mut inbox = PtyInbox::new(rx);
        let mut received = Vec::new();
        let mut calls = 0;
        loop {
            let (more, batch) = drain(&mut inbox);
            assert!(batch.len() <= MAX_PTY_CHUNKS_PER_EVENT);
            assert!(batch.iter().map(Vec::len).sum::<usize>() <= MAX_PTY_BYTES_PER_EVENT);
            received.extend(batch);
            calls += 1;
            if !more {
                break;
            }
            assert!(calls < 100, "drain failed to make progress");
        }
        assert_eq!(calls, 63);
        assert_eq!(received.len(), 1000);
        for (i, chunk) in received.iter().enumerate() {
            assert_eq!(chunk, &vec![(i % 256) as u8; 1024]);
        }
    }

    #[test]
    fn byte_budget_preserves_split_escape_and_utf8() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut chunks: Vec<Vec<u8>> = (0..4).map(|i| vec![b'A' + i as u8; 16 * 1024]).collect();
        let last = chunks[3].len();
        chunks[3][last - 2] = 0x1b;
        chunks[3][last - 1] = b'[';
        chunks.push(b"31m\xe2\x82\xac".to_vec());
        let expected = chunks.concat();
        for chunk in chunks {
            tx.send(chunk).unwrap();
        }
        let mut inbox = PtyInbox::new(rx);
        let (more, first) = drain(&mut inbox);
        assert!(more);
        assert_eq!(first.len(), 4);
        let (more, second) = drain(&mut inbox);
        assert!(!more);
        assert_eq!(second.len(), 1);
        assert_eq!([first, second].concat().concat(), expected);
    }

    #[test]
    fn single_oversized_chunk_is_accepted() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(vec![0x5a; MAX_PTY_BYTES_PER_EVENT + 1]).unwrap();
        drop(tx);
        let mut inbox = PtyInbox::new(rx);
        let (more, batch) = drain(&mut inbox);
        assert!(!more);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].len(), MAX_PTY_BYTES_PER_EVENT + 1);
    }

    #[test]
    fn recheck_preserves_a_chunk_that_arrived_after_empty() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut inbox = PtyInbox::new(rx);
        assert!(matches!(inbox.next(0, 0), PtyNext::Empty));
        tx.send(b"later".to_vec()).unwrap();
        assert!(inbox.recheck());
        match inbox.next(0, 0) {
            PtyNext::Chunk(chunk) => assert_eq!(chunk, b"later"),
            _ => panic!("rechecked chunk was lost"),
        }
    }

    #[test]
    fn empty_disconnected_inbox_is_drained() {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        drop(tx);
        let mut inbox = PtyInbox::new(rx);
        let (more, batch) = drain(&mut inbox);
        assert!(!more);
        assert!(batch.is_empty());
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn hot_reload_requires_enabled_config_and_a_path() {
        let mut cfg = Config::default();
        let path = PathBuf::from("/tmp/koga-test/koga.toml");
        assert!(config_hot_reload_enabled(&cfg, &path));
        assert!(!config_hot_reload_enabled(&cfg, PathBuf::new().as_path()));
        cfg.general.hot_reload = false;
        assert!(!config_hot_reload_enabled(&cfg, &path));
    }

    #[test]
    fn font_size_reset_uses_loaded_configuration() {
        let increased = changed_font_size(12.0, 12.0, 1.0);
        assert_eq!(increased, 13.0);
        assert_eq!(changed_font_size(increased, 12.0, 1.0), 14.0);
        assert_eq!(changed_font_size(14.0, 12.0, 0.0), 12.0);
        assert_eq!(changed_font_size(128.0, 128.0, 1.0), 129.0);
        assert_eq!(changed_font_size(3.0, 3.0, -1.0), 2.0);
        assert_eq!(changed_font_size(512.0, 12.0, 1.0), 512.0);
        assert_eq!(changed_font_size(1.0, 12.0, -1.0), 1.0);
    }
}

#[cfg(test)]
mod ime_tests {
    use super::*;

    #[test]
    fn preedit_deletion_cancel_and_commit() {
        let mut enabled = false;
        let mut state = ImeComposition::default();
        for event in [
            Ime::Enabled,
            Ime::Preedit("かな".into(), Some((6, 6))),
            Ime::Preedit("か".into(), Some((3, 3))),
            Ime::Preedit(String::new(), None),
            Ime::Preedit("日本".into(), Some((6, 6))),
            Ime::Preedit(String::new(), None),
        ] {
            assert_eq!(apply_ime_event(&mut enabled, &mut state, event), None);
        }
        assert!(enabled);
        assert_eq!(
            apply_ime_event(&mut enabled, &mut state, Ime::Commit("日本".into())).as_deref(),
            Some("日本")
        );
        assert!(state.preedit.is_empty());
        assert_eq!(state.cursor_byte, None);
        apply_ime_event(&mut enabled, &mut state, Ime::Disabled);
        assert!(!enabled);
    }
}

/// Map a winit key event to a koga-input Key + committed text.
fn map_key(event: &winit::event::KeyEvent) -> (Option<KKey>, Option<String>) {
    let text = match &event.logical_key {
        Key::Character(s) => Some(s.to_string()),
        Key::Named(NamedKey::Enter) => None,
        Key::Named(NamedKey::Tab) => None,
        Key::Named(NamedKey::Space) => Some(" ".to_string()),
        Key::Named(NamedKey::Backspace) => None,
        _ => None,
    };
    let key = match &event.logical_key {
        Key::Character(s) => s.chars().next().map(KKey::Char),
        Key::Named(named) => match named {
            NamedKey::Enter => Some(KKey::Enter),
            NamedKey::Backspace => Some(KKey::Backspace),
            NamedKey::Tab => Some(KKey::Tab),
            NamedKey::Escape => Some(KKey::Escape),
            NamedKey::ArrowUp => Some(KKey::Up),
            NamedKey::ArrowDown => Some(KKey::Down),
            NamedKey::ArrowLeft => Some(KKey::Left),
            NamedKey::ArrowRight => Some(KKey::Right),
            NamedKey::Home => Some(KKey::Home),
            NamedKey::End => Some(KKey::End),
            NamedKey::Insert => Some(KKey::Insert),
            NamedKey::Delete => Some(KKey::Delete),
            NamedKey::PageUp => Some(KKey::PageUp),
            NamedKey::PageDown => Some(KKey::PageDown),
            NamedKey::Space => Some(KKey::Space),
            NamedKey::F1 => Some(KKey::F(1)),
            NamedKey::F2 => Some(KKey::F(2)),
            NamedKey::F3 => Some(KKey::F(3)),
            NamedKey::F4 => Some(KKey::F(4)),
            NamedKey::F5 => Some(KKey::F(5)),
            NamedKey::F6 => Some(KKey::F(6)),
            NamedKey::F7 => Some(KKey::F(7)),
            NamedKey::F8 => Some(KKey::F(8)),
            NamedKey::F9 => Some(KKey::F(9)),
            NamedKey::F10 => Some(KKey::F(10)),
            NamedKey::F11 => Some(KKey::F(11)),
            NamedKey::F12 => Some(KKey::F(12)),
            _ => {
                // Fall back to physical key codes for keys without a
                // logical mapping.
                match event.physical_key {
                    winit::keyboard::PhysicalKey::Code(code) => match code {
                        KeyCode::F13 => Some(KKey::F(13)),
                        KeyCode::F14 => Some(KKey::F(14)),
                        KeyCode::F15 => Some(KKey::F(15)),
                        KeyCode::F16 => Some(KKey::F(16)),
                        KeyCode::F17 => Some(KKey::F(17)),
                        KeyCode::F18 => Some(KKey::F(18)),
                        KeyCode::F19 => Some(KKey::F(19)),
                        KeyCode::F20 => Some(KKey::F(20)),
                        _ => None,
                    },
                    _ => None,
                }
            }
        },
        _ => None,
    };
    (key, text)
}

/// Save RGBA pixels (top-down) as a PNG without external crates.
fn save_png(path: &PathBuf, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    // Minimal PNG encoder: 8-bit RGBA, no filtering, zlib stored blocks.
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0u8); // filter: none
        let row = &rgba[y * width as usize * 4..(y + 1) * width as usize * 4];
        raw.extend_from_slice(row);
    }
    let compressed = zlib_store(&raw);
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    write_chunk(&mut png, b"IHDR", &ihdr_data(width, height));
    write_chunk(&mut png, b"IDAT", &compressed);
    write_chunk(&mut png, b"IEND", &[]);
    let mut f = std::fs::File::create(path)?;
    f.write_all(&png)?;
    Ok(())
}

fn ihdr_data(width: u32, height: u32) -> Vec<u8> {
    let mut d = Vec::with_capacity(13);
    d.extend_from_slice(&width.to_be_bytes());
    d.extend_from_slice(&height.to_be_bytes());
    d.push(8); // bit depth
    d.push(6); // color type RGBA
    d.push(0); // compression
    d.push(0); // filter
    d.push(0); // interlace
    d
}

fn write_chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(name);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// zlib stream with stored (uncompressed) deflate blocks + adler32.
fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01]; // zlib header: deflate, 32K window
    let chunks = data.chunks(65535);
    let n = chunks.len();
    for (i, chunk) in chunks.enumerate() {
        let last = i + 1 == n;
        out.push(if last { 1 } else { 0 }); // BFINAL + BTYPE=00
        out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    if data.is_empty() {
        out.push(1);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

/// Base64 encode (standard alphabet with padding).
mod base64_encode {
    pub fn base64_encode(data: &[u8]) -> String {
        const CHARS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(CHARS[(n >> 18) as usize & 63] as char);
            out.push(CHARS[(n >> 12) as usize & 63] as char);
            if chunk.len() > 1 {
                out.push(CHARS[(n >> 6) as usize & 63] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(CHARS[n as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
        out
    }
}

use base64_encode::base64_encode;
use std::cell::Cell;
