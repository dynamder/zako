//! Platform helpers: writable directories, STEEL_HOME, clipboard.

pub mod clipboard;
pub mod paths;

pub use paths::{
    config_dir, core_dir, data_dir, init_file, init_steel_home, prepare_steel_home, steel_home,
};
