//! VirtMus core: everything that does not depend on a UI toolkit.
//!
//! Only `workspace` writes to the music library, and only when asked to save.

pub mod annot;
pub mod engine;
pub mod library;
pub mod marks;
pub mod model;
pub mod queue;
pub mod render;
pub mod workspace;

pub type Result<T> = std::result::Result<T, String>;
