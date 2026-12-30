//! VirtMus core: everything that does not depend on a UI toolkit.
//!
//! Only `workspace` and `repair` write to the music library, and only when
//! asked to.

pub mod annot;
pub mod engine;
pub mod library;
pub mod marks;
pub mod model;
pub mod notation;
pub mod queue;
pub mod render;
pub mod repair;
pub mod track;
pub mod workspace;

pub type Result<T> = std::result::Result<T, String>;
