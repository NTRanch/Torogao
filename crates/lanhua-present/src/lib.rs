//! lanhua-present — the clean-room presentation layer for
//! 藍華絢濫 (lanhua-xuanlan): CPU-framebuffer rendering of tile
//! maps, event sprites, pictures, and message/choice UI from
//! `lanhua-runtime` state, plus the asset-pack and string-table
//! access the renderer binds through.
//!
//! Text binds through the leg-1 string table (B4): strings are
//! looked up by stable location id, so the B4 English table slots
//! in without code changes. Until it lands, rendering shows the
//! best available language per string and the debug overlay names
//! the source language of the text on screen.

pub mod assets;
pub mod fb;
pub mod font;
pub mod pages;
pub mod render;
pub mod strings;
pub mod tiles;

pub use assets::{AssetPack, ImageCache, data_path};
pub use fb::{Framebuffer, Rect};
pub use font::TextDraw;
pub use render::{OverlayInfo, Scene, render_map, render_title};
pub use strings::{StringTable, lang_label};
