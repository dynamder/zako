//! File and path primitives.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::ids::key_to_u64;

use super::register::prim;
use super::{core_err, err, io_err, s, vector};
use crate::runtime::Runtime;

fn absolute(path: &str, cwd: &Path) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%find-file", |rt| {
        move |path: String| -> Result<usize, SteelErr> {
            let path = absolute(&path, &rt.cwd);
            let id = rt.editor.lock().open_file(&path).map_err(core_err)?;
            Ok(key_to_u64(id) as usize)
        }
    });
    prim(engine, &rt, "%load-path-enter!", |rt| {
        move |path: String| -> String {
            let full = rt.resolve_load_path(&path);
            rt.push_load_path(full.clone());
            full.to_string_lossy().into_owned()
        }
    });
    prim(engine, &rt, "%load-path-leave!", |rt| {
        move || {
            rt.pop_load_path();
        }
    });
    prim(engine, &rt, "%expand-file-name", |rt| {
        move |path: String| -> String { absolute(&path, &rt.cwd).to_string_lossy().into_owned() }
    });
    prim(engine, &rt, "%getcwd", |rt| {
        move || -> String { rt.cwd.to_string_lossy().into_owned() }
    });
    engine.register_fn("%file-exists?", |path: String| -> bool {
        Path::new(&path).exists()
    });
    engine.register_fn("%read-file", |path: String| -> Result<String, SteelErr> {
        std::fs::read_to_string(&path).map_err(io_err)
    });
    engine.register_fn("%file-directory?", |path: String| -> bool {
        Path::new(&path).is_dir()
    });
    engine.register_fn(
        "%ensure-file-depth",
        |path: String| -> Result<bool, SteelErr> {
            crate::engine::ensure_file_depth(Path::new(&path)).map_err(err)?;
            Ok(true)
        },
    );
    engine.register_fn(
        "%make-directory",
        |path: String| -> Result<bool, SteelErr> {
            std::fs::create_dir_all(&path).map_err(io_err)?;
            Ok(true)
        },
    );
    prim(engine, &rt, "%read-directory", |rt| {
        move |path: String| -> Result<SteelVal, SteelErr> {
            let dir = if path.is_empty() {
                rt.cwd.clone()
            } else {
                absolute(&path, &rt.cwd)
            };
            let mut names: Vec<String> = Vec::new();
            let entries = std::fs::read_dir(&dir).map_err(io_err)?;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    names.push(format!("{name}/"));
                } else {
                    names.push(name);
                }
            }
            names.sort();
            Ok(vector(names.into_iter().map(s).collect()))
        }
    });
    engine.register_fn("%basename", |path: String| -> String {
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    engine.register_fn("%dirname", |path: String| -> String {
        Path::new(&path)
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    engine.register_fn("%current-time-ms", || -> usize {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as usize)
            .unwrap_or(0)
    });
}
