//! Platform helpers: writable directories, STEEL_HOME, clipboard.

pub mod clipboard;
pub mod paths;

pub use paths::{config_dir, core_dir, data_dir, init_file, prepare_steel_home, steel_home};
