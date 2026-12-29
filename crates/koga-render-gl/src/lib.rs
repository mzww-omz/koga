//! # koga-render-gl
//!
//! OpenGL backend for the shared render model. Targets **OpenGL 3.3
//! core** (GLSL 330): VAOs, VBOs, R8 textures, instancing-free batched
//! quads. Rationale for 3.3: it is the newest version supported by
//! Mesa llvmpipe (software rendering, used in VMs/CI), Intel HD 4000-era
//! hardware, and virtually every GPU from the last 15 years — while
//! still providing everything this renderer needs. No compute shaders,
//! no bindless, no extensions required.
//!
//! Rendering strategy per frame:
//! - One draw call for all solid rects (single interleaved VBO).
//! - One draw call per glyph atlas page (usually exactly one).
//! - Atlas textures uploaded only when a page's generation changes
//!   (new glyphs rasterized or page evicted).
//! - Alpha blending: `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`.
//!
//! The renderer is event-driven by construction: `render()` is only
//! called when the app has damage; nothing runs on a fixed FPS loop.

use glow::HasContext;
use koga_render::{RenderItem, Scene};
use koga_text::FontSystem;

/// Minimum GL version this backend requires (documented rationale above).
pub const MIN_GL_MAJOR: u8 = 3;
pub const MIN_GL_MINOR: u8 = 3;

const RECT_VS: &str = r#"#version 330 core
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec4 a_color;
uniform vec2 u_screen;
out vec4 v_color;
void main() {
    vec2 clip = vec2(a_pos.x / u_screen.x * 2.0 - 1.0,
                     1.0 - a_pos.y / u_screen.y * 2.0);
    gl_Position = vec4(clip, 0.0, 1.0);
    v_color = a_color;
}
"#;

const RECT_FS: &str = r#"#version 330 core
in vec4 v_color;
out vec4 out_color;
void main() {
    out_color = v_color;
}
"#;

const GLYPH_VS: &str = r#"#version 330 core
layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
uniform vec2 u_screen;
uniform vec2 u_atlas_size;
out vec2 v_uv;
out vec4 v_color;
void main() {
    vec2 clip = vec2(a_pos.x / u_screen.x * 2.0 - 1.0,
                     1.0 - a_pos.y / u_screen.y * 2.0);
    gl_Position = vec4(clip, 0.0, 1.0);
    v_uv = a_uv / u_atlas_size;
    v_color = a_color;
}
"#;

const GLYPH_FS: &str = r#"#version 330 core
in vec2 v_uv;
in vec4 v_color;
uniform sampler2D u_atlas;
out vec4 out_color;
void main() {
    float coverage = texture(u_atlas, v_uv).r;
    out_color = vec4(v_color.rgb, v_color.a * coverage);
}
"#;

/// Image fragment shader: samples RGBA and multiplies alpha by the
/// vertex color's alpha (which carries the configured opacity). The
/// vertex shader is GLYPH_VS: uv arrives in image pixel coordinates and
/// u_atlas_size carries the image dimensions.
const IMAGE_FS: &str = r#"#version 330 core
in vec2 v_uv;
in vec4 v_color;
uniform sampler2D u_atlas;
out vec4 out_color;
void main() {
    vec4 t = texture(u_atlas, v_uv);
    out_color = vec4(t.rgb, t.a * v_color.a);
}
"#;

pub struct GlRenderer {
    gl: glow::Context,
    rect_program: glow::Program,
    glyph_program: glow::Program,
    image_program: glow::Program,
    rect_vao: glow::VertexArray,
    rect_vbo: glow::Buffer,
    glyph_vao: glow::VertexArray,
    glyph_vbo: glow::Buffer,
    rect_screen_uniform: glow::UniformLocation,
    glyph_screen_uniform: glow::UniformLocation,
    glyph_atlas_size_uniform: glow::UniformLocation,
    glyph_atlas_uniform: glow::UniformLocation,
    image_screen_uniform: glow::UniformLocation,
    image_size_uniform: glow::UniformLocation,
    image_tex_uniform: glow::UniformLocation,
    /// Uploaded atlas textures, indexed by page.
    atlas_textures: Vec<Option<glow::Texture>>,
    /// Write counter of each uploaded page (re-upload on change).
    atlas_uploaded_writes: Vec<u64>,
    /// Font-cache generation for the monochrome upload counters.
    atlas_uploaded_epoch: u64,
    /// Uploaded COLOR atlas textures (RGBA), indexed by page.
    color_atlas_textures: Vec<Option<glow::Texture>>,
    /// Write counter of each uploaded color page.
    color_atlas_uploaded_writes: Vec<u64>,
    /// Font-cache generation for the color upload counters.
    color_atlas_uploaded_epoch: u64,
    /// Uploaded image textures keyed by SceneImage id.
    image_textures: std::collections::HashMap<u64, glow::Texture>,
    width: u32,
    height: u32,
    /// Stats for diagnostics.
    pub last_rect_vertices: usize,
    pub last_glyph_vertices: usize,
    pub last_draw_calls: usize,
}

#[derive(Debug)]
pub struct GlError(pub String);

impl std::fmt::Display for GlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GL error: {}", self.0)
    }
}

impl std::error::Error for GlError {}

impl GlRenderer {
    /// Create the renderer. `gl` must be a current OpenGL 3.3+ core
    /// context. `loader` is used to query the version string for
    /// diagnostics.
    ///
    /// # Safety
    /// `gl` must be created from a current context on the calling
    /// thread; all subsequent calls must happen on the same thread with
    /// the context current.
    pub unsafe fn new(gl: glow::Context) -> Result<GlRenderer, GlError> {
        let rect_program = create_program(&gl, RECT_VS, RECT_FS)?;
        let glyph_program = create_program(&gl, GLYPH_VS, GLYPH_FS)?;
        let image_program = create_program(&gl, GLYPH_VS, IMAGE_FS)?;

        let rect_vao = gl
            .create_vertex_array()
            .map_err(|e| GlError(e.to_string()))?;
        let rect_vbo = gl.create_buffer().map_err(|e| GlError(e.to_string()))?;
        gl.bind_vertex_array(Some(rect_vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(rect_vbo));
        // pos(2) + color(4) = 6 floats = 24 bytes
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 24, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, 24, 8);

        let glyph_vao = gl
            .create_vertex_array()
            .map_err(|e| GlError(e.to_string()))?;
        let glyph_vbo = gl.create_buffer().map_err(|e| GlError(e.to_string()))?;
        gl.bind_vertex_array(Some(glyph_vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(glyph_vbo));
        // pos(2) + uv(2) + color(4) = 8 floats = 32 bytes
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 32, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, 32, 8);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, 32, 16);
        gl.bind_vertex_array(None);

        let rect_screen_uniform = gl
            .get_uniform_location(rect_program, "u_screen")
            .ok_or_else(|| GlError("u_screen not found".into()))?;
        let glyph_screen_uniform = gl
            .get_uniform_location(glyph_program, "u_screen")
            .ok_or_else(|| GlError("u_screen not found".into()))?;
        let glyph_atlas_size_uniform = gl
            .get_uniform_location(glyph_program, "u_atlas_size")
            .ok_or_else(|| GlError("u_atlas_size not found".into()))?;
        let glyph_atlas_uniform = gl
            .get_uniform_location(glyph_program, "u_atlas")
            .ok_or_else(|| GlError("u_atlas not found".into()))?;
        let image_screen_uniform = gl
            .get_uniform_location(image_program, "u_screen")
            .ok_or_else(|| GlError("u_screen not found".into()))?;
        let image_size_uniform = gl
            .get_uniform_location(image_program, "u_atlas_size")
            .ok_or_else(|| GlError("u_atlas_size not found".into()))?;
        let image_tex_uniform = gl
            .get_uniform_location(image_program, "u_atlas")
            .ok_or_else(|| GlError("u_atlas not found".into()))?;

        gl.enable(glow::BLEND);
        // Straight-alpha "over" compositing. The alpha channel uses
        // ONE/ONE_MINUS_SRC_ALPHA (not SRC_ALPHA) so that drawing over an
        // opaque clear keeps the framebuffer alpha at exactly 1.0; with
        // SRC_ALPHA on alpha, antialiased glyph edges would end up with
        // alpha < 1, which compositors (e.g. macOS CAMetalLayer) would
        // blend with the desktop behind the window. RGB factors match the
        // Metal backend exactly.
        gl.blend_func_separate(
            glow::SRC_ALPHA,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
        );
        // Glyph atlas rows are top-down; UNPACK_ALIGNMENT 1 for R8.
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);

        Ok(GlRenderer {
            gl,
            rect_program,
            glyph_program,
            image_program,
            rect_vao,
            rect_vbo,
            glyph_vao,
            glyph_vbo,
            rect_screen_uniform,
            glyph_screen_uniform,
            glyph_atlas_size_uniform,
            glyph_atlas_uniform,
            image_screen_uniform,
            image_size_uniform,
            image_tex_uniform,
            atlas_textures: Vec::new(),
            atlas_uploaded_writes: Vec::new(),
            atlas_uploaded_epoch: 0,
            color_atlas_textures: Vec::new(),
            color_atlas_uploaded_writes: Vec::new(),
            color_atlas_uploaded_epoch: 0,
            image_textures: std::collections::HashMap::new(),
            width: 1,
            height: 1,
            last_rect_vertices: 0,
            last_glyph_vertices: 0,
            last_draw_calls: 0,
        })
    }

    /// Resize the viewport (physical pixels).
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        unsafe {
            self.gl
                .viewport(0, 0, self.width as i32, self.height as i32);
        }
    }

    /// Render a scene. Uploads changed atlas pages, batches rects into
    /// one draw call and glyphs into one draw call per atlas page.
    pub fn render(&mut self, scene: &Scene, fs: &FontSystem) {
        // NOTE: the viewport/framebuffer size comes from resize() only.
        // The scene may be smaller than the window (cell rounding); it is
        // drawn top-left aligned within the framebuffer.

        // Collect draw batches first (no GL calls, no borrows held).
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
                    push_rect(&mut rect_verts, *x, *y, *w, *h, *color);
                }
                RenderItem::OverlayRect { x, y, w, h, color } => {
                    push_rect(&mut overlay_rect_verts, *x, *y, *w, *h, *color);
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
                    push_glyph(verts, *x, *y, *w, *h, *u0, *v0, *u1, *v1, *color);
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
                    push_glyph(verts, *x, *y, *w, *h, *u0, *v0, *u1, *v1, *color);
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
                    // color; the image shader multiplies by vertex alpha
                    // (1.0), so the texel passes through unchanged.
                    let verts = color_glyphs_by_page.entry(*page).or_default();
                    push_glyph(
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

        let mut draw_calls = 0usize;
        let mut glyph_vertices = 0usize;
        unsafe {
            let gl = &self.gl;
            let cc = scene.clear_color;
            gl.clear_color(cc.r, cc.g, cc.b, cc.a);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.viewport(0, 0, self.width as i32, self.height as i32);
        }

        // -- background images: one draw call per placed image ----------
        // (after the clear, before all cell content; own borrow scope)
        if scene
            .images
            .iter()
            .any(|p| p.layer == koga_render::ImageLayer::Background)
        {
            draw_calls += self.draw_images(scene, koga_render::ImageLayer::Background);
        }

        unsafe {
            let gl = &self.gl;

            // -- rects: one batched draw call --------------------------
            if !rect_verts.is_empty() {
                gl.use_program(Some(self.rect_program));
                gl.uniform_2_f32(
                    Some(&self.rect_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.bind_vertex_array(Some(self.rect_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.rect_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(&rect_verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, (rect_verts.len() / 6) as i32);
                draw_calls += 1;
                self.last_rect_vertices = rect_verts.len() / 6;
            } else {
                self.last_rect_vertices = 0;
            }

            // -- glyphs: one draw call per atlas page -------------------
            for (page, verts) in &glyphs_by_page {
                if verts.is_empty() {
                    continue;
                }
                let Some(Some(tex)) = self.atlas_textures.get(*page as usize) else {
                    continue;
                };
                gl.use_program(Some(self.glyph_program));
                gl.uniform_2_f32(
                    Some(&self.glyph_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.uniform_2_f32(
                    Some(&self.glyph_atlas_size_uniform),
                    koga_text::atlas::PAGE_SIZE as f32,
                    koga_text::atlas::PAGE_SIZE as f32,
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(*tex));
                gl.uniform_1_i32(Some(&self.glyph_atlas_uniform), 0);
                gl.bind_vertex_array(Some(self.glyph_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.glyph_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 8) as i32);
                draw_calls += 1;
                glyph_vertices += verts.len() / 8;
            }

            // -- color glyphs (emoji): one draw call per color page ------
            // Reuses the image program (RGBA texture × vertex alpha);
            // uv is in color-atlas pixels, so u_atlas_size is the color
            // page size.
            for (page, verts) in &color_glyphs_by_page {
                if verts.is_empty() {
                    continue;
                }
                let Some(Some(tex)) = self.color_atlas_textures.get(*page as usize) else {
                    continue;
                };
                gl.use_program(Some(self.image_program));
                gl.uniform_2_f32(
                    Some(&self.image_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.uniform_2_f32(
                    Some(&self.image_size_uniform),
                    koga_text::cbdt::COLOR_PAGE_SIZE as f32,
                    koga_text::cbdt::COLOR_PAGE_SIZE as f32,
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(*tex));
                gl.uniform_1_i32(Some(&self.image_tex_uniform), 0);
                gl.bind_vertex_array(Some(self.glyph_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.glyph_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 8) as i32);
                draw_calls += 1;
                glyph_vertices += verts.len() / 8;
            }

            gl.bind_vertex_array(None);
        }

        // -- terminal inline images (above text) ----------------------
        // Outside the `gl` borrow scope: draw_images needs &mut self.
        if scene
            .images
            .iter()
            .any(|p| p.layer == koga_render::ImageLayer::AboveText)
        {
            draw_calls += self.draw_images(scene, koga_render::ImageLayer::AboveText);
        }

        // -- overlay rects (top z-order) -------------------------------
        // UI overlays (search bar) whose background must cover text.
        if !overlay_rect_verts.is_empty() {
            unsafe {
                let gl = &self.gl;
                gl.use_program(Some(self.rect_program));
                gl.uniform_2_f32(
                    Some(&self.rect_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.bind_vertex_array(Some(self.rect_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.rect_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(&overlay_rect_verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, (overlay_rect_verts.len() / 6) as i32);
                gl.bind_vertex_array(None);
            }
            draw_calls += 1;
        }

        // -- overlay glyphs (top z-order, after overlay rects) ----------
        // UI overlay text (search bar) on top of its own background.
        for (page, verts) in &overlay_glyphs_by_page {
            if verts.is_empty() {
                continue;
            }
            let Some(Some(tex)) = self.atlas_textures.get(*page as usize) else {
                continue;
            };
            unsafe {
                let gl = &self.gl;
                gl.use_program(Some(self.glyph_program));
                gl.uniform_2_f32(
                    Some(&self.glyph_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.uniform_2_f32(
                    Some(&self.glyph_atlas_size_uniform),
                    koga_text::atlas::PAGE_SIZE as f32,
                    koga_text::atlas::PAGE_SIZE as f32,
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(*tex));
                gl.uniform_1_i32(Some(&self.glyph_atlas_uniform), 0);
                gl.bind_vertex_array(Some(self.glyph_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.glyph_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 8) as i32);
                gl.bind_vertex_array(None);
            }
            draw_calls += 1;
            glyph_vertices += verts.len() / 8;
        }
        self.last_glyph_vertices = glyph_vertices;
        self.last_draw_calls = draw_calls;
    }

    /// Draw placed images of one layer. Uploads each image's texture
    /// on first use or when its id changed; evicts textures not used by
    /// this frame so memory stays bounded by the current scene.
    fn draw_images(&mut self, scene: &Scene, layer: koga_render::ImageLayer) -> usize {
        use koga_render::Rgba;
        // Evict textures not referenced by this frame.
        let used: std::collections::HashSet<u64> =
            scene.images.iter().map(|p| p.image.id).collect();
        let stale: Vec<u64> = self
            .image_textures
            .keys()
            .filter(|id| !used.contains(id))
            .copied()
            .collect();
        for id in stale {
            if let Some(tex) = self.image_textures.remove(&id) {
                unsafe { self.gl.delete_texture(tex) };
            }
        }

        let mut drawn = 0usize;
        for placed in scene.images.iter().filter(|p| p.layer == layer) {
            let img = &placed.image;
            if !self.ensure_image_texture(img) {
                continue;
            }
            let Some(tex) = self.image_textures.get(&img.id).copied() else {
                continue;
            };
            // One quad per placed image; uv in image pixel coordinates,
            // color alpha carries the opacity (white rgb).
            let mut verts: Vec<f32> = Vec::with_capacity(48);
            let color = Rgba::new(1.0, 1.0, 1.0, placed.opacity);
            push_glyph(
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
            unsafe {
                let gl = &self.gl;
                gl.use_program(Some(self.image_program));
                gl.uniform_2_f32(
                    Some(&self.image_screen_uniform),
                    self.width as f32,
                    self.height as f32,
                );
                gl.uniform_2_f32(
                    Some(&self.image_size_uniform),
                    img.width as f32,
                    img.height as f32,
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.uniform_1_i32(Some(&self.image_tex_uniform), 0);
                gl.bind_vertex_array(Some(self.glyph_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.glyph_vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    slice_as_bytes(&verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, 6);
                drawn += 1;
            }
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
        unsafe {
            let gl = &self.gl;
            let Ok(tex) = gl.create_texture() else {
                return false;
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                img.width as i32,
                img.height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                Some(&img.rgba),
            );
            self.image_textures.insert(img.id, tex);
        }
        true
    }

    /// Upload a COLOR atlas page (RGBA) if it changed. Mirrors
    /// ensure_atlas_texture; row bytes are PAGE_SIZE*4 (aligned).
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
        if needs_upload {
            unsafe {
                let gl = &self.gl;
                let tex = match self.color_atlas_textures[idx] {
                    Some(t) => t,
                    None => gl
                        .create_texture()
                        .map_err(|e| GlError(e.to_string()))
                        .expect("create texture"),
                };
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA as i32,
                    koga_text::cbdt::COLOR_PAGE_SIZE as i32,
                    koga_text::cbdt::COLOR_PAGE_SIZE as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    Some(&atlas_page.data),
                );
                self.color_atlas_textures[idx] = Some(tex);
                self.color_atlas_uploaded_writes[idx] = atlas_page.write_counter;
            }
        }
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
        // Re-upload when the page was written since the last upload
        // (new glyphs rasterized, or the page was cleared on eviction).
        let needs_upload = self.atlas_textures[idx].is_none()
            || self.atlas_uploaded_writes[idx] != atlas_page.write_counter;
        if needs_upload {
            unsafe {
                let gl = &self.gl;
                let tex = match self.atlas_textures[idx] {
                    Some(t) => t,
                    None => gl
                        .create_texture()
                        .map_err(|e| GlError(e.to_string()))
                        .expect("create texture"),
                };
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::R8 as i32,
                    koga_text::atlas::PAGE_SIZE as i32,
                    koga_text::atlas::PAGE_SIZE as i32,
                    0,
                    glow::RED,
                    glow::UNSIGNED_BYTE,
                    Some(&atlas_page.data),
                );
                self.atlas_textures[idx] = Some(tex);
                self.atlas_uploaded_writes[idx] = atlas_page.write_counter;
            }
        }
        true
    }

    /// Current framebuffer width in pixels (set by resize()).
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Current framebuffer height in pixels (set by resize()).
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Read back the framebuffer as RGBA pixels (top-down rows).
    /// Used by offscreen/screenshot verification tests.
    pub fn read_pixels(&self) -> Vec<u8> {
        unsafe {
            let gl = &self.gl;
            let w = self.width as usize;
            let h = self.height as usize;
            let mut buf = vec![0u8; w * h * 4];
            gl.read_pixels(
                0,
                0,
                self.width as i32,
                self.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(&mut buf),
            );
            // GL reads bottom-up; flip to top-down.
            let row_bytes = w * 4;
            let mut flipped = vec![0u8; buf.len()];
            for y in 0..h {
                let src = (h - 1 - y) * row_bytes;
                flipped[y * row_bytes..(y + 1) * row_bytes]
                    .copy_from_slice(&buf[src..src + row_bytes]);
            }
            flipped
        }
    }

    /// GL renderer string for diagnostics.
    pub fn renderer_string(&self) -> String {
        unsafe {
            format!(
                "{} / {}",
                self.gl.get_parameter_string(glow::VENDOR),
                self.gl.get_parameter_string(glow::RENDERER)
            )
        }
    }

    /// GL version string for diagnostics.
    pub fn version_string(&self) -> String {
        unsafe { self.gl.get_parameter_string(glow::VERSION) }
    }
}

impl Drop for GlRenderer {
    fn drop(&mut self) {
        unsafe {
            let gl = &self.gl;
            gl.delete_program(self.rect_program);
            gl.delete_program(self.glyph_program);
            gl.delete_program(self.image_program);
            for (_, tex) in self.image_textures.drain() {
                gl.delete_texture(tex);
            }
            gl.delete_vertex_array(self.rect_vao);
            gl.delete_vertex_array(self.glyph_vao);
            gl.delete_buffer(self.rect_vbo);
            gl.delete_buffer(self.glyph_vbo);
            for tex in self.atlas_textures.drain(..).flatten() {
                gl.delete_texture(tex);
            }
        }
    }
}

fn create_program(
    gl: &glow::Context,
    vs_src: &str,
    fs_src: &str,
) -> Result<glow::Program, GlError> {
    unsafe {
        let vs = gl
            .create_shader(glow::VERTEX_SHADER)
            .map_err(|e| GlError(e.to_string()))?;
        gl.shader_source(vs, vs_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            return Err(GlError(format!("vertex shader: {log}")));
        }
        let fs = gl
            .create_shader(glow::FRAGMENT_SHADER)
            .map_err(|e| GlError(e.to_string()))?;
        gl.shader_source(fs, fs_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            return Err(GlError(format!("fragment shader: {log}")));
        }
        let program = gl.create_program().map_err(|e| GlError(e.to_string()))?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            return Err(GlError(format!("link: {log}")));
        }
        gl.detach_shader(program, vs);
        gl.detach_shader(program, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        Ok(program)
    }
}

/// Push a rectangle as two triangles (6 vertices × 6 floats).
use koga_render::push_rect_verts as push_rect;

use koga_render::push_glyph_verts as push_glyph;

fn slice_as_bytes(v: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 4) }
}
