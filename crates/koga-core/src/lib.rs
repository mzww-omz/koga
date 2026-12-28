//! # koga-core
//!
//! Terminal emulation core: grid, cells, cursor, modes, scrollback, reflow,
//! selection and search. This crate has **no** OS, windowing, or GPU
//! dependencies, so the complete terminal state machine is testable
//! headlessly (`cargo test -p koga-core`).
//!
//! Line/column model: cells are addressed by [`grid::Line`] (negative =
//! scrollback) and [`grid::Column`]. A cell stores one `char` plus
//! attributes; zero-width grapheme continuations live in the row, so cell
//! width never equals character count by construction.

pub mod cell;
pub mod charset;
pub mod color;
pub mod cursor;
pub mod grid;
pub mod image;
pub mod mode;
pub mod row;
pub mod search;
pub mod selection;
pub mod tabs;
pub mod terminal;
pub mod unicode;

pub use cell::{Cell, Flags, UnderlineStyle};
pub use color::{Color, Rgb};
pub use cursor::{Cursor, CursorStyle, Pen};
pub use grid::{Column, Grid, Line, LineRange, Point};
pub use mode::{Modes, MouseEncoding, MouseMode};
pub use row::{LineMarker, Row};
pub use terminal::{Damage, GridKind, Terminal};
pub use unicode::{AmbiguousWidth, WidthPolicy};
