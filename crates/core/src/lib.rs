//! Platform independent logic. Nothing in this crate touches the operating system, which keeps
//! every rule here testable without a desktop session.

pub mod awake;
pub mod caret;
pub mod config;
pub mod curfile;
pub mod designs;
pub mod games;
pub mod motion;
pub mod pack;
pub mod raster;
pub mod role;
pub mod shake;

pub use role::CursorRole;
