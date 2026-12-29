//! macOS platform layer: CAMetalLayer + Metal renderer.
//!
//! Compiled only on macOS. On other platforms koga-gui uses the
//! glutin/OpenGL path instead; macOS deliberately does NOT create an
//! OpenGL context (Metal is the primary backend there).
//!
//! Status: compile-verified via `cargo check --target aarch64-apple-darwin`
//! (and x86_64), but not yet run on macOS hardware. See docs/MACOS.md.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::ClassType;
use objc2_app_kit::NSView;
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{kCGColorSpaceSRGB, CGColorSpace};
use objc2_metal::{
    MTLCreateSystemDefaultDevice, MTLDevice as _, MTLDrawable, MTLPixelFormat, MTLTexture as _,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use raw_window_handle::{HasRawWindowHandle, RawWindowHandle};

use koga_render::Scene;
use koga_render_metal::MetalRenderer;
use koga_text::FontSystem;

use crate::diag;

/// Owns the CAMetalLayer attached to the winit window's content view and
/// the Metal renderer that draws into its drawables.
pub struct MetalSurface {
    layer: Retained<CAMetalLayer>,
    renderer: MetalRenderer,
    frames_presented: u64,
    pub input_time: Option<f64>,
    pub model_time: f64,
    pub profile: bool,
}

impl MetalSurface {
    /// Attach a new CAMetalLayer to the window and create the renderer.
    ///
    /// `width`/`height` are the initial drawable size in physical pixels.
    /// Must be called on the main thread.
    pub fn new(
        window: &winit::window::Window,
        width: u32,
        height: u32,
        scale_factor: f64,
    ) -> Result<Self, String> {
        let handle = window.raw_window_handle();
        let RawWindowHandle::AppKit(appkit) = handle else {
            return Err("koga: expected an AppKit window handle on macOS".into());
        };
        if appkit.ns_view.is_null() {
            return Err("koga: window has a null ns_view".into());
        }

        // SAFETY: `ns_view` is owned by the winit window and valid for its
        // lifetime; we only send it messages on the main thread while the
        // window exists. `MetalSurface` never outlives the window because
        // both are dropped together when the event loop exits.
        let view: &NSView = unsafe { &*(appkit.ns_view as *const NSView) };

        let device = MTLCreateSystemDefaultDevice()
            .ok_or_else(|| "koga: no default Metal device available".to_string())?;
        diag!("metal: device created: {}", device.name());

        let layer = CAMetalLayer::layer();
        layer.setDevice(Some(&device));
        layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        // We always draw every pixel of the drawable each frame.
        layer.setFramebufferOnly(true);
        // Retina: contentsScale is in "points vs pixels" units; the
        // drawable size itself is always physical pixels.
        layer.setContentsScale(scale_factor);
        layer.setDrawableSize(CGSize::new(width.max(1) as f64, height.max(1) as f64));
        // VSync: display-synchronized presentation (matches the GL
        // backend's SwapInterval::Wait(1)).
        layer.setDisplaySyncEnabled(true);
        // Interpret drawable values as sRGB. Without this, CAMetalLayer
        // falls back to the window's color space (Display P3 on
        // wide-gamut Macs), which would shift every configured color
        // relative to the sRGB values used by the GL backend and the
        // TOML config.
        // SAFETY: kCGColorSpaceSRGB is a constant CFString exported by
        // CoreGraphics; reading it is side-effect free.
        let srgb = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
        layer.setColorspace(srgb.as_deref());
        diag!("metal: layer pixelFormat=BGRA8Unorm colorspace=sRGB drawable={}x{} contentsScale={} displaySync=true framebufferOnly=true",
            width, height, scale_factor);

        view.setWantsLayer(true);
        // CAMetalLayer is a CALayer subclass; upcast for setLayer.
        view.setLayer(Some(layer.as_super()));

        let renderer = MetalRenderer::new(MTLPixelFormat::BGRA8Unorm).map_err(|e| e.to_string())?;
        diag!("metal: renderer ready (command queue, shader library, 3 pipelines)");

        Ok(Self {
            layer,
            renderer,
            frames_presented: 0,
            input_time: None,
            model_time: 0.0,
            profile: std::env::var("KOGA_PROFILE").as_deref() == Ok("1"),
        })
    }

    /// Update the drawable size after a window resize or DPI change.
    pub fn resize(&mut self, width: u32, height: u32, scale_factor: f64) {
        if width == 0 || height == 0 {
            return;
        }
        self.layer.setContentsScale(scale_factor);
        self.layer
            .setDrawableSize(CGSize::new(width as f64, height as f64));
        self.renderer.resize(width, height);
    }

    /// Render one frame and present it. Called only when the app has
    /// damage (event-driven; no fixed FPS loop).
    pub fn render(&mut self, scene: &Scene, fs: &FontSystem) {
        let acquire = objc2_quartz_core::CACurrentMediaTime();
        let Some(drawable) = self.layer.nextDrawable() else {
            // No drawable available right now (e.g. window occluded);
            // skip the frame rather than blocking.
            if self.frames_presented == 0 {
                diag!("metal: nextDrawable returned nil (occluded or not yet visible)");
            }
            return;
        };
        if self.frames_presented == 0 {
            diag!(
                "metal: first drawable acquired {}x{}",
                drawable.texture().width(),
                drawable.texture().height()
            );
        }
        let texture = drawable.texture();
        // Upcast CAMetalDrawable -> MTLDrawable for presentDrawable.
        let drawable_ref: &ProtocolObject<dyn CAMetalDrawable> = &drawable;
        let md: &ProtocolObject<dyn MTLDrawable> = drawable_ref.as_ref();
        if self.profile {
            self.renderer.timing = Some((
                self.input_time.take().unwrap_or_default(),
                self.model_time,
                acquire,
            ));
        }
        self.renderer.render(scene, fs, &texture, md);
        self.frames_presented += 1;
        if self.frames_presented == 1 {
            diag!(
                "metal: first frame presented (draw_calls={} rect_verts={} glyph_verts={})",
                self.renderer.last_draw_calls,
                self.renderer.last_rect_vertices,
                self.renderer.last_glyph_vertices
            );
        }
    }

    pub fn device_name(&self) -> String {
        self.renderer.device_name()
    }
}
