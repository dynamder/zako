//! Platform helpers: writable directories and STEEL_HOME.

pub mod paths;
pub mod process;

pub use paths::{
    config_dir, core_dir, data_dir, endpoint, init_file, init_steel_home, prepare_endpoint,
    prepare_steel_home, steel_home, workspace_root,
};
