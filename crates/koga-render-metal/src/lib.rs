//! # koga-render-metal
//!
//! Metal backend for the shared render model (`koga-render::Scene`).
//! macOS only; the crate compiles to an empty library on other platforms.
//!
//! ## Status: compile-verified, NOT run-verified
//!
//! The crate is type-checked on every supported macOS target in CI and
//! during development via `cargo check --target aarch64-apple-darwin`
//! (and `x86_64-apple-darwin`), which runs on any host — no macOS SDK is
//! needed for `cargo check`. Every Objective-C API call was additionally
//! verified by hand against the generated bindings of `objc2-metal 0.3.2`
//! / `objc2 0.6.5` (the exact versions in `Cargo.lock`).
//!
//! It has **not** been linked or executed on macOS hardware yet: actual
//! rendering, present/commit behavior and performance are unverified
//! until run on a Mac. See `docs/MACOS.md` and
//! `docs/PLATFORM_SUPPORT.md` for the verification matrix.
//!
//! ## Design
//!
//! Mirrors `koga-render-gl` exactly so both backends produce identical
//! output from the same `Scene`:
//!
//! - One draw call for all solid rects, one per glyph atlas page.
//! - Vertex geometry comes from the shared `koga-render::push_*_verts`
//!   helpers (same vertex layout as the GL backend).
//! - Atlas pages are R8 textures re-uploaded only when the page's
//!   `write_counter` changes.
//! - Alpha blending matches GL's `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`.
//! - Y axis is flipped in the vertex shader (top-left origin scenes,
//!   same as the GL backend).
//! - Event-driven: `render()` is only called when the app has damage.
//!
//! The renderer does not own a `CAMetalLayer`; the platform layer
//! (`koga-gui`'s macOS module) obtains the current drawable and passes
//! its texture + drawable to [`MetalRenderer::render`]. This keeps
//! QuartzCore types out of the renderer and lets the same code be
//! driven by tests with an offscreen texture.
//!
//! ## Safety
//!
//! All `unsafe` is confined to Objective-C message sends that the
//! bindings mark unsafe (indexed-subscript accessors, raw pointer
//! uploads). Buffers are written through `contents()` only while the
//! CPU holds the only reference and before the command buffer is
//! committed; atlas uploads copy from `AtlasPage::data` which outlives
//! the call.

#[cfg(target_os = "macos")]
mod renderer;

#[cfg(target_os = "macos")]
pub use renderer::{MetalError, MetalRenderer};
