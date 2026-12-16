//! Native primitives exposed to the Scheme core. Everything here is a plain
//! data operation: no Scheme values are stored on the Rust side.

mod register;

pub mod buffer;
pub mod display;
pub mod events;
pub mod files;
pub mod language;
pub mod search;
pub mod syntax;
pub mod system;
pub mod tasks;
pub mod tree;
pub mod virtuals;
pub mod window;

pub use register::prim;

use std::sync::Arc;

use steel::rerrs::ErrorKind;
use steel::rvals::SteelVector;
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};

use crate::runtime::Runtime;

pub fn s(value: impl Into<String>) -> SteelVal {
    SteelVal::StringV(value.into().into())
}

pub fn n(value: usize) -> SteelVal {
    SteelVal::IntV(value as isize)
}

pub fn i(value: isize) -> SteelVal {
    SteelVal::IntV(value)
}

pub fn b(value: bool) -> SteelVal {
    SteelVal::BoolV(value)
}

pub fn vector(items: Vec<SteelVal>) -> SteelVal {
    let values: SteelVector = items.into_iter().collect();
    SteelVal::VectorV(values)
}

pub fn err(message: impl Into<String>) -> SteelErr {
    SteelErr::new(ErrorKind::Generic, message.into())
}

pub fn core_err(error: zako_core::CoreError) -> SteelErr {
    err(error.to_string())
}

/// The shared contract for ids that do not name a live object: report a Scheme
/// error naming the kind and id instead of returning a sentinel like `#f`,
/// `#()` or `#<void>`.
pub fn missing_id(kind: &str, id: impl std::fmt::Display) -> SteelErr {
    err(zako_core::error::missing_id(kind, id))
}

pub fn usize_arg(name: &str, value: i64) -> Result<usize, SteelErr> {
    usize::try_from(value).map_err(|_| err(format!("{name} out of range: {value}")))
}

pub fn buffer_id(value: i64) -> Result<zako_core::BufferId, SteelErr> {
    let raw = u64::try_from(value).map_err(|_| missing_id("buffer", value))?;
    zako_core::ids::buffer_from_u64(raw).ok_or_else(|| missing_id("buffer", value))
}

pub fn window_id(value: i64) -> Result<zako_core::WindowId, SteelErr> {
    let raw = u64::try_from(value).map_err(|_| missing_id("window", value))?;
    zako_core::ids::window_from_u64(raw).ok_or_else(|| missing_id("window", value))
}

pub fn io_err(error: std::io::Error) -> SteelErr {
    err(format!("io: {error}"))
}

pub fn register(engine: &mut Engine, runtime: Arc<Runtime>) {
    buffer::register(engine, runtime.clone());
    virtuals::register(engine, runtime.clone());
    syntax::register(engine, runtime.clone());
    window::register(engine, runtime.clone());
    display::register(engine, runtime.clone());
    events::register(engine, runtime.clone());
    files::register(engine, runtime.clone());
    tree::register(engine, runtime.clone());
    language::register(engine, runtime.clone());
    system::register(engine, runtime.clone());
    search::register(engine, runtime.clone());
    tasks::register(engine, runtime);
}
