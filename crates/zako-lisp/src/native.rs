//! Native primitives exposed to the Scheme core. Everything here is a plain
//! data operation: no Scheme values are stored on the Rust side.

mod register;

pub mod buffer;
pub mod display;
pub mod events;
pub mod files;
pub mod lsp;
pub mod syntax;
pub mod system;
pub mod tasks;
pub mod tree;
pub mod window;

use std::sync::Arc;

use steel::rerrs::ErrorKind;
use steel::rvals::SteelVector;
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};

use crate::runtime::Runtime;

pub(crate) fn s(value: impl Into<String>) -> SteelVal {
    SteelVal::StringV(value.into().into())
}

pub(crate) fn n(value: usize) -> SteelVal {
    SteelVal::IntV(value as isize)
}

pub(crate) fn i(value: isize) -> SteelVal {
    SteelVal::IntV(value)
}

pub(crate) fn b(value: bool) -> SteelVal {
    SteelVal::BoolV(value)
}

pub(crate) fn vector(items: Vec<SteelVal>) -> SteelVal {
    let values: SteelVector = items.into_iter().collect();
    SteelVal::VectorV(values)
}

pub(crate) fn err(message: impl Into<String>) -> SteelErr {
    SteelErr::new(ErrorKind::Generic, message.into())
}

pub(crate) fn core_err(error: zako_core::CoreError) -> SteelErr {
    err(error.to_string())
}

pub(crate) fn io_err(error: std::io::Error) -> SteelErr {
    err(format!("io: {error}"))
}

pub fn register(engine: &mut Engine, runtime: Arc<Runtime>) {
    buffer::register(engine, runtime.clone());
    syntax::register(engine, runtime.clone());
    window::register(engine, runtime.clone());
    display::register(engine, runtime.clone());
    events::register(engine, runtime.clone());
    files::register(engine, runtime.clone());
    lsp::register(engine, runtime.clone());
    tree::register(engine, runtime.clone());
    system::register(engine, runtime.clone());
    tasks::register(engine, runtime);
}
