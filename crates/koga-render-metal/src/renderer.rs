//! Metal renderer implementation (macOS only). See `lib.rs` for status.

use core::ffi::c_void;
use core::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::ns_string;
use objc2_metal::{
    MTLBlendFactor, MTLBlendOperation, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandBufferStatus, MTLCommandEncoder as _, MTLCommandQueue, MTLCreateSystemDefaultDevice,
    MTLDevice, MTLDrawable, MTLLibrary as _, MTLLoadAction, MTLOrigin, MTLPixelFormat,
    MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSize,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
    MTLVertexDescriptor, MTLVertexFormat, MTLVertexStepFunction, MTLViewport,
};

use koga_render::{
    push_glyph_verts, push_rect_verts, RenderItem, Scene, GLYPH_VERTEX_FLOATS, RECT_VERTEX_FLOATS,
};
use koga_text::FontSystem;

/// Limit queued frames. Each command buffer retains its own immutable
/// vertex data and the texture versions it references.
const MAX_IN_FLIGHT_FRAMES: usize = 3;

/// Metal Shading Language source, compiled at runtime.
///
/// Vertex layouts (must match `koga-render`'s shared helpers):
/// - rect:  `float2 pos [[attribute(0)]], float4 color [[attribute(1)]]` (24 bytes)
/// - glyph: `float2 pos [[attribute(0)]], float2 uv [[attribute(1)]], float4 color [[attribute(2)]]` (32 bytes)
///
/// Buffer index 0 = vertices, buffer index 1 = `Uniforms`.
const SHADER_SOURCE: &str = r#"
#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float2 screen_size;
    float2 atlas_size;
};

struct RectIn {
    float2 pos   [[attribute(0)]];
    float4 color [[attribute(1)]];
};

struct RectOut {
    float4 position [[position]];
    float4 color;
};

vertex RectOut rect_vertex(RectIn in [[stage_in]],
                           constant Uniforms& u [[buffer(1)]]) {
    RectOut out;
    float2 clip = float2(in.pos.x / u.screen_size.x * 2.0 - 1.0,
                         1.0 - in.pos.y / u.screen_size.y * 2.0);
    out.position = float4(clip, 0.0, 1.0);
    out.color = in.color;
    return out;
}

fragment float4 rect_fragment(RectOut in [[stage_in]]) {
    return in.color;
}

struct GlyphIn {
    float2 pos   [[attribute(0)]];
    float2 uv    [[attribute(1)]];
    float4 color [[attribute(2)]];
};

struct GlyphOut {
    float4 position [[position]];
    float2 uv;
    float4 color;
};

vertex GlyphOut glyph_vertex(GlyphIn in [[stage_in]],
                             constant Uniforms& u [[buffer(1)]]) {
    GlyphOut out;
    float2 clip = float2(in.pos.x / u.screen_size.x * 2.0 - 1.0,
                         1.0 - in.pos.y / u.screen_size.y * 2.0);
    out.position = float4(clip, 0.0, 1.0);
    out.uv = in.uv / u.atlas_size;
    out.color = in.color;
    return out;
}

fragment float4 glyph_fragment(GlyphOut in [[stage_in]],
                               texture2d<float> atlas [[texture(0)]]) {
    constexpr sampler s(address::clamp_to_edge, filter::linear);
    float coverage = atlas.sample(s, in.uv).r;
    return float4(in.color.rgb, in.color.a * coverage);
}

// Images reuse the glyph vertex layout (pos + uv-in-pixels + color);
// the fragment samples full RGBA and multiplies alpha by the vertex
// color alpha, which carries the configured opacity.
fragment float4 image_fragment(GlyphOut in [[stage_in]],
                               texture2d<float> tex [[texture(0)]]) {
    constexpr sampler s(address::clamp_to_edge, filter::linear);
    float4 t = tex.sample(s, in.uv);
    return float4(t.rgb, t.a * in.color.a);
}
"#;

/// Uniform block passed at vertex buffer index 1.
#[repr(C)]
struct Uniforms {
    screen_size: [f32; 2],
    atlas_size: [f32; 2],
}

#[derive(Debug)]
pub struct MetalError(pub String);

impl std::fmt::Display for MetalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MetalError {}

fn ns_error(context: &str, e: &objc2_foundation::NSError) -> MetalError {
    MetalError(format!("{context}: {}", e.localizedDescription()))
}

/// Metal backend for the shared render model.
///
/// Not `Send`/`Sync`: like all Objective-C object graphs, it must stay on
/// the thread that created it (the main thread in koga's case).
pub struct MetalRenderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    rect_pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    glyph_pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    image_pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// Uploaded atlas textures, indexed by page.
    atlas_textures: Vec<Option<Retained<ProtocolObject<dyn MTLTexture>>>>,
    /// Write counter of each uploaded page (re-upload on change).
    atlas_uploaded_writes: Vec<u64>,
    /// Font-cache generation for the monochrome upload counters.
    atlas_uploaded_epoch: u64,
    /// Uploaded COLOR atlas textures (RGBA8), indexed by page.
    color_atlas_textures: Vec<Option<Retained<ProtocolObject<dyn MTLTexture>>>>,
    /// Write counter of each uploaded color page.
    color_atlas_uploaded_writes: Vec<u64>,
    /// Font-cache generation for the color upload counters.
    color_atlas_uploaded_epoch: u64,
    /// Uploaded image textures keyed by SceneImage id.
    image_textures: std::collections::HashMap<u64, Retained<ProtocolObject<dyn MTLTexture>>>,
    /// Optional host timestamps for input, model start and drawable acquisition.
    pub timing: Option<(u64, u64, u64, f64, f64, f64)>,
    /// Committed command buffers not yet known to have completed.
    in_flight: Vec<Retained<ProtocolObject<dyn MTLCommandBuffer>>>,
    width: u32,
    height: u32,
    /// Stats for diagnostics.
    pub last_rect_vertices: usize,
    pub last_glyph_vertices: usize,
    pub last_draw_calls: usize,
}

impl MetalRenderer {
    /// Create a renderer for the given drawable pixel format
    /// (normally `MTLPixelFormat::BGRA8Unorm` from the CAMetalLayer).
    pub fn new(pixel_format: MTLPixelFormat) -> Result<Self, MetalError> {
        let device = MTLCreateSystemDefaultDevice()
            .ok_or_else(|| MetalError("no default Metal device".into()))?;
        let queue = device
            .newCommandQueue()
            .ok_or_else(|| MetalError("failed to create command queue".into()))?;

        let library = device
            .newLibraryWithSource_options_error(ns_string!(SHADER_SOURCE), None)
            .map_err(|e| ns_error("shader compile", &e))?;

        let rect_vs = library
            .newFunctionWithName(ns_string!("rect_vertex"))
            .ok_or_else(|| MetalError("missing rect_vertex function".into()))?;
        let rect_fs = library
            .newFunctionWithName(ns_string!("rect_fragment"))
            .ok_or_else(|| MetalError("missing rect_fragment function".into()))?;
        let glyph_vs = library
            .newFunctionWithName(ns_string!("glyph_vertex"))
            .ok_or_else(|| MetalError("missing glyph_vertex function".into()))?;
        let glyph_fs = library
            .newFunctionWithName(ns_string!("glyph_fragment"))
            .ok_or_else(|| MetalError("missing glyph_fragment function".into()))?;
        let image_fs = library
            .newFunctionWithName(ns_string!("image_fragment"))
            .ok_or_else(|| MetalError("missing image_fragment function".into()))?;

        let rect_pipeline = Self::make_pipeline(
            &device,
            pixel_format,
            Some(&rect_vs),
            Some(&rect_fs),
            &Self::rect_vertex_descriptor(),
        )?;
        let glyph_pipeline = Self::make_pipeline(
            &device,
            pixel_format,
            Some(&glyph_vs),
            Some(&glyph_fs),
            &Self::glyph_vertex_descriptor(),
        )?;
        let image_pipeline = Self::make_pipeline(
            &device,
            pixel_format,
            Some(&glyph_vs),
            Some(&image_fs),
            &Self::glyph_vertex_descriptor(),
        )?;

        Ok(Self {
            device,
            queue,
            rect_pipeline,
            glyph_pipeline,
            image_pipeline,
            atlas_textures: Vec::new(),
            atlas_uploaded_writes: Vec::new(),
            atlas_uploaded_epoch: 0,
            color_atlas_textures: Vec::new(),
            color_atlas_uploaded_writes: Vec::new(),
            color_atlas_uploaded_epoch: 0,
            image_textures: std::collections::HashMap::new(),
            timing: None,
            in_flight: Vec::new(),
            width: 1,
            height: 1,
            last_rect_vertices: 0,
            last_glyph_vertices: 0,
            last_draw_calls: 0,
        })
    }

    fn vertex_buffer(&self, verts: &[f32]) -> Option<Retained<ProtocolObject<dyn MTLBuffer>>> {
        let bytes = std::mem::size_of_val(verts);
        let buffer = self
            .device
            .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)?;
        // The new buffer is exclusively owned until encoded into the draw.
        unsafe {
            std::ptr::copy_nonoverlapping(
                verts.as_ptr(),
                buffer.contents().cast::<f32>().as_ptr(),
                verts.len(),
            );
        }
        Some(buffer)
    }

    fn rect_vertex_descriptor() -> Retained<MTLVertexDescriptor> {
        let vd = MTLVertexDescriptor::new();
        unsafe {
            let attrs = vd.attributes();
            let a0 = attrs.objectAtIndexedSubscript(0);
            a0.setFormat(MTLVertexFormat::Float2);
            a0.setOffset(0);
            a0.setBufferIndex(0);
            let a1 = attrs.objectAtIndexedSubscript(1);
            a1.setFormat(MTLVertexFormat::Float4);
            a1.setOffset(8);
            a1.setBufferIndex(0);
            let layouts = vd.layouts();
            let l0 = layouts.objectAtIndexedSubscript(0);
            l0.setStride(RECT_VERTEX_FLOATS * 4);
            l0.setStepFunction(MTLVertexStepFunction::PerVertex);
        }
        vd
    }

    fn glyph_vertex_descriptor() -> Retained<MTLVertexDescriptor> {
        let vd = MTLVertexDescriptor::new();
        unsafe {
            let attrs = vd.attributes();
            let a0 = attrs.objectAtIndexedSubscript(0);
            a0.setFormat(MTLVertexFormat::Float2);
            a0.setOffset(0);
            a0.setBufferIndex(0);
            let a1 = attrs.objectAtIndexedSubscript(1);
            a1.setFormat(MTLVertexFormat::Float2);
            a1.setOffset(8);
            a1.setBufferIndex(0);
            let a2 = attrs.objectAtIndexedSubscript(2);
            a2.setFormat(MTLVertexFormat::Float4);
            a2.setOffset(16);
            a2.setBufferIndex(0);
            let layouts = vd.layouts();
            let l0 = layouts.objectAtIndexedSubscript(0);
            l0.setStride(GLYPH_VERTEX_FLOATS * 4);
            l0.setStepFunction(MTLVertexStepFunction::PerVertex);
        }
        vd
    }

    fn make_pipeline(
        device: &ProtocolObject<dyn MTLDevice>,
        pixel_format: MTLPixelFormat,
        vertex_fn: Option<&ProtocolObject<dyn objc2_metal::MTLFunction>>,
        fragment_fn: Option<&ProtocolObject<dyn objc2_metal::MTLFunction>>,
        vertex_descriptor: &MTLVertexDescriptor,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>, MetalError> {
        let desc = MTLRenderPipelineDescriptor::new();
        desc.setVertexFunction(vertex_fn);
        desc.setFragmentFunction(fragment_fn);
        desc.setVertexDescriptor(Some(vertex_descriptor));
        unsafe {
            let ca = desc.colorAttachments().objectAtIndexedSubscript(0);
            ca.setPixelFormat(pixel_format);
            // Straight-alpha "over" compositing, matching the GL backend
            // (glBlendFuncSeparate(SRC_ALPHA, ONE_MINUS_SRC_ALPHA, ONE,
            // ONE_MINUS_SRC_ALPHA)). The alpha channel uses One rather than
            // SourceAlpha so drawing over an opaque clear keeps the
            // drawable alpha at exactly 1.0; otherwise antialiased glyph
            // edges would get alpha < 1 and CAMetalLayer (non-opaque by
            // default) would composite the desktop through them.
            ca.setBlendingEnabled(true);
            ca.setSourceRGBBlendFactor(MTLBlendFactor::SourceAlpha);
            ca.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            ca.setRgbBlendOperation(MTLBlendOperation::Add);
            ca.setSourceAlphaBlendFactor(MTLBlendFactor::One);
            ca.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            ca.setAlphaBlendOperation(MTLBlendOperation::Add);
        }
        device
            .newRenderPipelineStateWithDescriptor_error(&desc)
            .map_err(|e| ns_error("pipeline creation", &e))
    }

    /// Set the drawable size in physical pixels. Like the GL backend,
    /// this is the only place the framebuffer size is defined.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Name of the Metal device, for diagnostics.
    pub fn device_name(&self) -> String {
        self.device.name().to_string()
    }

    /// Render a scene into `target` (the current drawable's texture) and
    /// present `drawable`.
    ///
    /// The viewport comes from `resize()` only; the scene may be smaller
    /// than the drawable (cell rounding) and is drawn top-left aligned,
    /// exactly like the GL backend.
    pub fn render(
        &mut self,
        scene: &Scene,
        fs: &FontSystem,
        target: &ProtocolObject<dyn MTLTexture>,
        drawable: &ProtocolObject<dyn MTLDrawable>,
    ) {
        // Before touching any shared (CPU-visible) GPU resource, make
        // sure earlier frames have released theirs.
        self.wait_for_resource_slot();

        // Collect draw batches first (no Metal calls, no borrows held).
        let mut rect_verts: Vec<f32> = Vec::new();
        let mut overlay_rect_verts: Vec<f32> = Vec::new();
        let mut glyphs_by_page: std::collections::BTreeMap<u32, Vec<f32>> =
            std::collections::BTreeMap::new();
        let mut overlay_glyphs_by_page: std::collections::BTreeMap<u32, Vec<f32>> =
            std::collections::BTreeMap::new();
        let mut color_glyphs_by_page: std::collections::BTreeMap<u32, Vec<f32>> =
            std::collections::BTreeMap::new();
        for item in &scene.items {
            match item {
                RenderItem::Rect { x, y, w, h, color } => {
                    push_rect_verts(&mut rect_verts, *x, *y, *w, *h, *color);
                }
                RenderItem::OverlayRect { x, y, w, h, color } => {
                    push_rect_verts(&mut overlay_rect_verts, *x, *y, *w, *h, *color);
                }
                RenderItem::Glyph {
                    page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x,
                    y,
                    w,
                    h,
                    color,
                } => {
                    let verts = glyphs_by_page.entry(*page).or_default();
                    push_glyph_verts(verts, *x, *y, *w, *h, *u0, *v0, *u1, *v1, *color);
                }
                RenderItem::OverlayGlyph {
                    page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x,
                    y,
                    w,
                    h,
                    color,
                } => {
                    let verts = overlay_glyphs_by_page.entry(*page).or_default();
                    push_glyph_verts(verts, *x, *y, *w, *h, *u0, *v0, *u1, *v1, *color);
                }
                RenderItem::ColorGlyph {
                    page,
                    u0,
                    v0,
                    u1,
                    v1,
                    x,
                    y,
                    w,
                    h,
                } => {
                    // White vertex color: the RGBA texture carries the
                    // color (image shader multiplies by vertex alpha=1).
                    let verts = color_glyphs_by_page.entry(*page).or_default();
                    push_glyph_verts(
                        verts,
                        *x,
                        *y,
                        *w,
                        *h,
                        *u0,
                        *v0,
                        *u1,
                        *v1,
                        koga_render::Rgba::new(1.0, 1.0, 1.0, 1.0),
                    );
                }
            }
        }

        // Upload changed atlas pages before drawing.
        for page in glyphs_by_page.keys().chain(overlay_glyphs_by_page.keys()) {
            self.ensure_atlas_texture(*page, fs);
        }
        for page in color_glyphs_by_page.keys() {
            self.ensure_color_atlas_texture(*page, fs);
        }

        let Some(command_buffer) = self.queue.commandBuffer() else {
            return;
        };
        let pass = MTLRenderPassDescriptor::new();
        let cc = scene.clear_color;
        unsafe {
            let ca = pass.colorAttachments().objectAtIndexedSubscript(0);
            ca.setTexture(Some(target));
            ca.setLoadAction(MTLLoadAction::Clear);
            ca.setClearColor(MTLClearColor {
                red: cc.r as f64,
                green: cc.g as f64,
                blue: cc.b as f64,
                alpha: cc.a as f64,
            });
            ca.setStoreAction(MTLStoreAction::Store);
        }
        let Some(encoder) = command_buffer.renderCommandEncoderWithDescriptor(&pass) else {
            return;
        };
        encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: self.width as f64,
            height: self.height as f64,
            znear: 0.0,
            zfar: 1.0,
        });

        let uniforms = Uniforms {
            screen_size: [self.width as f32, self.height as f32],
            atlas_size: [koga_text::atlas::PAGE_SIZE as f32; 2],
        };
        unsafe {
            encoder.setVertexBytes_length_atIndex(
                NonNull::from(&uniforms).cast::<c_void>(),
                core::mem::size_of::<Uniforms>(),
                1,
            );
        }

        let mut draw_calls = 0usize;

        // -- background images: one draw call per placed image ----------
        if scene
            .images
            .iter()
            .any(|p| p.layer == koga_render::ImageLayer::Background)
        {
            draw_calls += self.draw_images(&encoder, scene, koga_render::ImageLayer::Background);
        }

        // -- rects: one batched draw call ------------------------------
        if !rect_verts.is_empty() {
            let Some(buffer) = self.vertex_buffer(&rect_verts) else {
                encoder.endEncoding();
                return;
            };
            encoder.setRenderPipelineState(&self.rect_pipeline);
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    rect_verts.len() / RECT_VERTEX_FLOATS,
                );
            }
            draw_calls += 1;
            self.last_rect_vertices = rect_verts.len() / RECT_VERTEX_FLOATS;
        } else {
            self.last_rect_vertices = 0;
        }

        // -- glyphs: one draw call per atlas page -----------------------
        let mut glyph_vertices = 0usize;
        for (page, verts) in &glyphs_by_page {
            if verts.is_empty() {
                continue;
            }
            let Some(tex) = self
                .atlas_textures
                .get(*page as usize)
                .and_then(|t| t.as_ref())
                .cloned()
            else {
                continue;
            };
            let Some(buffer) = self.vertex_buffer(verts) else {
                continue;
            };
            encoder.setRenderPipelineState(&self.glyph_pipeline);
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.setFragmentTexture_atIndex(Some(&*tex), 0);
                encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    verts.len() / GLYPH_VERTEX_FLOATS,
                );
            }
            draw_calls += 1;
            glyph_vertices += verts.len() / GLYPH_VERTEX_FLOATS;
        }

        // -- color glyphs (emoji): one draw call per color page --------
        // Reuses the image pipeline (RGBA texture x vertex alpha); uv is
        // in color-atlas pixels.
        for (page, verts) in &color_glyphs_by_page {
            if verts.is_empty() {
                continue;
            }
            let Some(tex) = self
                .color_atlas_textures
                .get(*page as usize)
                .and_then(|t| t.as_ref())
                .cloned()
            else {
                continue;
            };
            let Some(buffer) = self.vertex_buffer(verts) else {
                continue;
            };
            encoder.setRenderPipelineState(&self.image_pipeline);
            let color_uniforms = Uniforms {
                atlas_size: [koga_text::cbdt::COLOR_PAGE_SIZE as f32; 2],
                ..uniforms
            };
            unsafe {
                encoder.setVertexBytes_length_atIndex(
                    NonNull::from(&color_uniforms).cast::<c_void>(),
                    core::mem::size_of::<Uniforms>(),
                    1,
                );
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.setFragmentTexture_atIndex(Some(&*tex), 0);
                encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    verts.len() / GLYPH_VERTEX_FLOATS,
                );
            }
            draw_calls += 1;
            glyph_vertices += verts.len() / GLYPH_VERTEX_FLOATS;
        }

        if !color_glyphs_by_page.is_empty() {
            unsafe {
                encoder.setVertexBytes_length_atIndex(
                    NonNull::from(&uniforms).cast::<c_void>(),
                    core::mem::size_of::<Uniforms>(),
                    1,
                );
            }
        }
        // -- terminal inline images (above text) ----------------------
        if scene
            .images
            .iter()
            .any(|p| p.layer == koga_render::ImageLayer::AboveText)
        {
            draw_calls += self.draw_images(&encoder, scene, koga_render::ImageLayer::AboveText);
        }

        // -- overlay rects (top z-order) -------------------------------
        // UI overlays (search bar) whose background must cover text.
        if !overlay_rect_verts.is_empty() {
            let Some(buffer) = self.vertex_buffer(&overlay_rect_verts) else {
                encoder.endEncoding();
                return;
            };
            encoder.setRenderPipelineState(&self.rect_pipeline);
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    overlay_rect_verts.len() / RECT_VERTEX_FLOATS,
                );
            }
            draw_calls += 1;
        }

        // -- overlay glyphs (top z-order, after overlay rects) ----------
        // UI overlay text (search bar) on top of its own background.
        for (page, verts) in &overlay_glyphs_by_page {
            if verts.is_empty() {
                continue;
            }
            let Some(tex) = self
                .atlas_textures
                .get(*page as usize)
                .and_then(|t| t.as_ref())
                .cloned()
            else {
                continue;
            };
            let Some(buffer) = self.vertex_buffer(verts) else {
                continue;
            };
            encoder.setRenderPipelineState(&self.glyph_pipeline);
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.setFragmentTexture_atIndex(Some(&*tex), 0);
                encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    verts.len() / GLYPH_VERTEX_FLOATS,
                );
            }
            draw_calls += 1;
            glyph_vertices += verts.len() / GLYPH_VERTEX_FLOATS;
        }

        encoder.endEncoding();
        command_buffer.presentDrawable(drawable);
        if let Some((seq, first, last, model, acquire, acquired)) = self.timing.take() {
            use objc2_quartz_core::CACurrentMediaTime as now;
            let id = drawable.drawableID();

            let completed = block2::RcBlock::new(
                move |buffer: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                    // Metal supplies a live command buffer for this callback.
                    let buffer = unsafe { buffer.as_ref() };
                    eprintln!(
                        "gpu {seq} {:.9} {:.9} {:.9}",
                        now(),
                        buffer.GPUStartTime(),
                        buffer.GPUEndTime()
                    );
                },
            );
            let presented =
                block2::RcBlock::new(move |frame: NonNull<ProtocolObject<dyn MTLDrawable>>| {
                    // The drawable is valid for the duration of the handler.
                    let drawable = unsafe { frame.as_ref() };
                    let time = drawable.presentedTime();
                    eprintln!(
                        "present {seq} {} {time:.9} {:.9}",
                        drawable.drawableID(),
                        now()
                    );
                });
            eprintln!(
                "submit {seq} {id} {first} {last} {model:.9} {acquire:.9} {acquired:.9} {:.9}",
                now()
            );
            // Metal copies both blocks and owns them until invocation.
            unsafe {
                command_buffer.addCompletedHandler(block2::RcBlock::as_ptr(&completed));
                drawable.addPresentedHandler(block2::RcBlock::as_ptr(&presented));
            }
        }
        command_buffer.commit();
        self.in_flight.push(command_buffer.clone());

        self.last_glyph_vertices = glyph_vertices;
        self.last_draw_calls = draw_calls;
    }

    /// Draw all placed images. Uploads each image's texture on first use;
    /// evicts textures not referenced by this frame so GPU memory stays
    /// bounded by the current scene.
    fn draw_images(
        &mut self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        scene: &Scene,
        layer: koga_render::ImageLayer,
    ) -> usize {
        let used: std::collections::HashSet<u64> =
            scene.images.iter().map(|p| p.image.id).collect();
        self.image_textures.retain(|id, _| used.contains(id));

        let mut drawn = 0usize;
        for placed in scene.images.iter().filter(|p| p.layer == layer) {
            let img = &placed.image;
            if !self.ensure_image_texture(img) {
                continue;
            }
            let Some(tex) = self.image_textures.get(&img.id).cloned() else {
                continue;
            };
            // One quad; uv in image pixel coordinates, color alpha
            // carries the opacity (white rgb).
            let mut verts: Vec<f32> = Vec::with_capacity(48);
            let color = koga_render::Rgba::new(1.0, 1.0, 1.0, placed.opacity);
            push_glyph_verts(
                &mut verts,
                placed.x,
                placed.y,
                placed.w,
                placed.h,
                placed.uv[0],
                placed.uv[1],
                placed.uv[2],
                placed.uv[3],
                color,
            );
            let Some(buffer) = self.vertex_buffer(&verts) else {
                continue;
            };
            encoder.setRenderPipelineState(&self.image_pipeline);
            // u_atlas_size must be the image size for this draw; the
            // shared Uniforms block carries the atlas size, so images
            // use a per-draw uniform update via setVertexBytes.
            let uniforms = Uniforms {
                screen_size: [self.width as f32, self.height as f32],
                atlas_size: [img.width as f32, img.height as f32],
            };
            unsafe {
                encoder.setVertexBytes_length_atIndex(
                    NonNull::from(&uniforms).cast::<c_void>(),
                    core::mem::size_of::<Uniforms>(),
                    1,
                );
                encoder.setVertexBuffer_offset_atIndex(Some(&*buffer), 0, 0);
                encoder.setFragmentTexture_atIndex(Some(&*tex), 0);
                encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 6);
            }
            drawn += 1;
        }
        // Restore the atlas-size uniforms for the glyph pass.
        let uniforms = Uniforms {
            screen_size: [self.width as f32, self.height as f32],
            atlas_size: [koga_text::atlas::PAGE_SIZE as f32; 2],
        };
        unsafe {
            encoder.setVertexBytes_length_atIndex(
                NonNull::from(&uniforms).cast::<c_void>(),
                core::mem::size_of::<Uniforms>(),
                1,
            );
        }
        drawn
    }

    /// Upload an image texture if not already cached for this id.
    fn ensure_image_texture(&mut self, img: &koga_render::SceneImage) -> bool {
        if self.image_textures.contains_key(&img.id) {
            return true;
        }
        if img.rgba.len() != (img.width as usize) * (img.height as usize) * 4 {
            return false;
        }
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::RGBA8Unorm,
                img.width as usize,
                img.height as usize,
                false,
            )
        };
        desc.setStorageMode(MTLStorageMode::Shared);
        desc.setUsage(MTLTextureUsage::ShaderRead);
        let Some(tex) = self.device.newTextureWithDescriptor(&desc) else {
            return false;
        };
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width: img.width as usize,
                height: img.height as usize,
                depth: 1,
            },
        };
        // Apple-silicon Metal validation requires the bytesPerRow of a
        // replaceRegion upload to be a multiple of 64 bytes. Pad rows
        // when width*4 is not already aligned (the padding is never
        // sampled: the region width is the image width).
        let row_bytes = (img.width as usize) * 4;
        let aligned_row_bytes = (row_bytes + 63) & !63;
        let padded;
        let (src_ptr, src_row_bytes) = if aligned_row_bytes == row_bytes {
            (img.rgba.as_ptr(), row_bytes)
        } else {
            padded = pad_rows(&img.rgba, row_bytes, aligned_row_bytes, img.height as usize);
            (padded.as_ptr(), aligned_row_bytes)
        };
        // SAFETY: the source buffer is row_bytes*height (or its padded
        // equivalent) RGBA8 bytes that outlive this call; the region
        // matches the image dimensions exactly.
        unsafe {
            tex.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                0,
                NonNull::new(src_ptr as *mut c_void).expect("rgba non-empty"),
                src_row_bytes,
            );
        }
        self.image_textures.insert(img.id, tex);
        true
    }

    /// Drop command buffers that have completed (or errored).
    fn reap_in_flight(&mut self) {
        self.in_flight.retain(|cb| {
            !matches!(
                cb.status(),
                MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
            )
        });
    }

    /// Block until fewer than MAX_IN_FLIGHT_FRAMES command buffers are
    /// outstanding, so CPU writes to shared buffers/textures cannot
    /// race a frame the GPU is still reading. Poll interval 1 ms; the
    /// wait ends as soon as the oldest frame completes (typically
    /// sub-millisecond for terminal workloads).
    fn wait_for_resource_slot(&mut self) {
        while self.in_flight.len() >= MAX_IN_FLIGHT_FRAMES {
            self.reap_in_flight();
            if self.in_flight.len() >= MAX_IN_FLIGHT_FRAMES {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// Upload a COLOR atlas page (RGBA8) if it changed. Row bytes are
    /// COLOR_PAGE_SIZE*4 = 4096, a multiple of 64 (Apple-silicon
    /// replaceRegion alignment requirement).
    fn ensure_color_atlas_texture(&mut self, page: u32, fs: &FontSystem) -> bool {
        let Some(atlas_page) = fs.color_atlas_page(page) else {
            return false;
        };
        let idx = page as usize;
        if self.color_atlas_textures.len() <= idx {
            self.color_atlas_textures.resize(idx + 1, None);
            self.color_atlas_uploaded_writes.resize(idx + 1, u64::MAX);
        }
        let epoch = fs.cache_epoch();
        if self.color_atlas_uploaded_epoch != epoch {
            self.color_atlas_uploaded_writes.fill(u64::MAX);
            self.color_atlas_uploaded_epoch = epoch;
        }
        let needs_upload = self.color_atlas_textures[idx].is_none()
            || self.color_atlas_uploaded_writes[idx] != atlas_page.write_counter;
        if !needs_upload {
            return true;
        }
        let tex = {
            let desc = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::RGBA8Unorm,
                    koga_text::cbdt::COLOR_PAGE_SIZE,
                    koga_text::cbdt::COLOR_PAGE_SIZE,
                    false,
                )
            };
            desc.setStorageMode(MTLStorageMode::Shared);
            desc.setUsage(MTLTextureUsage::ShaderRead);
            match self.device.newTextureWithDescriptor(&desc) {
                Some(t) => t,
                None => return false,
            }
        };
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width: koga_text::cbdt::COLOR_PAGE_SIZE,
                height: koga_text::cbdt::COLOR_PAGE_SIZE,
                depth: 1,
            },
        };
        // SAFETY: `atlas_page.data` is a COLOR_PAGE_SIZE^2*4 RGBA bitmap
        // that outlives this call; the region matches its dimensions.
        unsafe {
            tex.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                0,
                NonNull::new(atlas_page.data.as_ptr() as *mut c_void)
                    .expect("color atlas data is non-empty"),
                koga_text::cbdt::COLOR_PAGE_SIZE * 4,
            );
        }
        self.color_atlas_textures[idx] = Some(tex);
        self.color_atlas_uploaded_writes[idx] = atlas_page.write_counter;
        true
    }

    /// Upload an atlas page if its generation changed. Returns false if
    /// the page doesn't exist.
    fn ensure_atlas_texture(&mut self, page: u32, fs: &FontSystem) -> bool {
        let Some(atlas_page) = fs.atlas_page(page) else {
            return false;
        };
        let idx = page as usize;
        if self.atlas_textures.len() <= idx {
            self.atlas_textures.resize(idx + 1, None);
            self.atlas_uploaded_writes.resize(idx + 1, u64::MAX);
        }
        let epoch = fs.cache_epoch();
        if self.atlas_uploaded_epoch != epoch {
            self.atlas_uploaded_writes.fill(u64::MAX);
            self.atlas_uploaded_epoch = epoch;
        }
        let needs_upload = self.atlas_textures[idx].is_none()
            || self.atlas_uploaded_writes[idx] != atlas_page.write_counter;
        if !needs_upload {
            return true;
        }

        let tex = {
            let desc = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::R8Unorm,
                    koga_text::atlas::PAGE_SIZE,
                    koga_text::atlas::PAGE_SIZE,
                    false,
                )
            };
            desc.setStorageMode(MTLStorageMode::Shared);
            desc.setUsage(MTLTextureUsage::ShaderRead);
            match self.device.newTextureWithDescriptor(&desc) {
                Some(t) => t,
                None => return false,
            }
        };

        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width: koga_text::atlas::PAGE_SIZE,
                height: koga_text::atlas::PAGE_SIZE,
                depth: 1,
            },
        };
        // SAFETY: `atlas_page.data` is a PAGE_SIZE*PAGE_SIZE R8 bitmap that
        // outlives this call; the region matches its dimensions exactly.
        unsafe {
            tex.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                0,
                NonNull::new(atlas_page.data.as_ptr() as *mut c_void)
                    .expect("atlas data is non-empty"),
                koga_text::atlas::PAGE_SIZE,
            );
        }
        self.atlas_textures[idx] = Some(tex);
        self.atlas_uploaded_writes[idx] = atlas_page.write_counter;
        true
    }
}

/// Pad RGBA rows to `aligned_row_bytes` (a multiple of 64) for Metal
/// texture uploads on Apple silicon.
fn pad_rows(rgba: &[u8], row_bytes: usize, aligned_row_bytes: usize, height: usize) -> Vec<u8> {
    let mut padded = vec![0u8; aligned_row_bytes * height];
    for y in 0..height {
        let src = &rgba[y * row_bytes..(y + 1) * row_bytes];
        padded[y * aligned_row_bytes..y * aligned_row_bytes + row_bytes].copy_from_slice(src);
    }
    padded
}
