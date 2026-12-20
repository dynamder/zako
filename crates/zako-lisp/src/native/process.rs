//! Process primitives. Handles are integers scoped to the launching viewer;
//! output and exit arrive as async events, or as a task result for finite
//! commands.

use std::path::PathBuf;
use std::sync::Arc;

use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};

use super::register::prim;
use super::{err, i, items, missing_id, n, pair, s, strings, text, vector};
use crate::process::{ProcessSpec, ProcessStatus, spawn_task_process};
use crate::runtime::Runtime;

fn process_key(id: i64) -> Result<u64, SteelErr> {
    u64::try_from(id).map_err(|_| missing_id("process", id))
}

fn parse_env(value: &SteelVal) -> Result<Vec<(String, String)>, SteelErr> {
    let mut env = Vec::new();
    for entry in items(value)? {
        let (key, value) =
            pair(&entry).ok_or_else(|| err("env entry must be a (name . value) pair"))?;
        let key = text(&key)
            .ok_or_else(|| err("expected a string or symbol"))?
            .to_string();
        let value = text(&value)
            .ok_or_else(|| err("expected a string or symbol"))?
            .to_string();
        if key.is_empty() {
            return Err(err("env name must not be empty"));
        }
        env.push((key, value));
    }
    Ok(env)
}

fn resolve_cwd(rt: &Runtime, cwd: &str) -> PathBuf {
    let path = PathBuf::from(cwd);
    if cwd.is_empty() {
        rt.cwd.clone()
    } else if path.is_absolute() {
        path
    } else {
        rt.cwd.join(path)
    }
}

fn parse_spec(
    rt: &Runtime,
    command: String,
    args: SteelVal,
    cwd: String,
    env: SteelVal,
) -> Result<ProcessSpec, SteelErr> {
    Ok(ProcessSpec {
        command,
        args: strings(&args)?,
        cwd: resolve_cwd(rt, &cwd),
        env: parse_env(&env)?,
    })
}

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%process-start", |rt| {
        move |command: String,
              args: SteelVal,
              cwd: String,
              env: SteelVal|
              -> Result<usize, SteelErr> {
            let spec = parse_spec(&rt, command, args, cwd, env)?;
            let id = rt.process_start(spec).map_err(err)?;
            Ok(id as usize)
        }
    });
    prim(engine, &rt, "%process-write", |rt| {
        move |id: i64, text: String| -> Result<(), SteelErr> {
            let id = process_key(id)?;
            rt.process_write(id, &text).map_err(err)
        }
    });
    prim(engine, &rt, "%process-kill", |rt| {
        move |id: i64| -> Result<(), SteelErr> {
            let id = process_key(id)?;
            rt.process_kill(id).map_err(err)
        }
    });
    prim(engine, &rt, "%process-list", |rt| {
        move || -> SteelVal {
            let rows: Vec<SteelVal> = rt
                .process_list()
                .into_iter()
                .map(|row| {
                    let (status, exit_code) = match row.status {
                        ProcessStatus::Running => ("running", -1),
                        ProcessStatus::Exited { code } => {
                            ("exited", code.map(i64::from).unwrap_or(-1))
                        }
                    };
                    vector(vec![
                        n(row.id as usize),
                        s(row.command),
                        s(status),
                        i(exit_code as isize),
                    ])
                })
                .collect();
            vector(rows)
        }
    });
    prim(engine, &rt, "%task-spawn-process", |rt| {
        move |command: String,
              args: SteelVal,
              cwd: String,
              env: SteelVal|
              -> Result<usize, SteelErr> {
            let spec = parse_spec(&rt, command, args, cwd, env)?;
            let id = spawn_task_process(&rt, spec).map_err(err)?;
            Ok(id as usize)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use parking_lot::Mutex;
    use steel::SteelVal;
    use zako_core::{ClientId, Editor, InputEvent};
    use zako_protocol::ReplyRoutes;
    use zako_render::RenderSlot;

    fn test_runtime() -> Arc<Runtime> {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _rx) = crossbeam_channel::unbounded();
        Runtime::new(
            editor,
            mailbox,
            replies,
            ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            std::env::current_dir().unwrap_or_default(),
            Default::default(),
        )
    }

    fn run_value(engine: &mut Engine, source: String) -> SteelVal {
        engine
            .run(source.clone())
            .unwrap_or_else(|error| panic!("{source}: {error}"))
            .pop()
            .expect("one value")
    }

    fn vector_items(value: SteelVal) -> Vec<SteelVal> {
        match value {
            SteelVal::VectorV(values) => values.iter().cloned().collect(),
            other => panic!("expected vector, got {other:?}"),
        }
    }

    fn int_value(value: &SteelVal) -> isize {
        match value {
            SteelVal::IntV(number) => *number,
            other => panic!("expected integer, got {other:?}"),
        }
    }

    fn string_value(value: &SteelVal) -> String {
        match value {
            SteelVal::StringV(text) => text.to_string(),
            other => panic!("expected string, got {other:?}"),
        }
    }

    fn scheme_string(text: &str) -> String {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    }

    fn scheme_args(args: &[String]) -> String {
        let items: Vec<String> = args.iter().map(|arg| scheme_string(arg)).collect();
        format!("'({})", items.join(" "))
    }

    fn echo_command() -> (String, Vec<String>) {
        if cfg!(windows) {
            (
                "cmd".to_string(),
                vec![
                    "/C".to_string(),
                    "echo out & echo err 1>&2 & exit /b 3".to_string(),
                ],
            )
        } else {
            (
                "sh".to_string(),
                vec![
                    "-c".to_string(),
                    "printf out; printf err >&2; exit 3".to_string(),
                ],
            )
        }
    }

    fn long_command() -> (String, Vec<String>) {
        if cfg!(windows) {
            (
                "cmd".to_string(),
                vec!["/C".to_string(), "ping -n 6 127.0.0.1 > NUL".to_string()],
            )
        } else {
            ("sleep".to_string(), vec!["10".to_string()])
        }
    }

    #[test]
    fn task_process_captures_output_exit_code_and_env() {
        let runtime = test_runtime();
        let mut engine = crate::engine::create_engine(&runtime);
        let (command, args) = echo_command();
        let task_id = int_value(&run_value(
            &mut engine,
            format!(
                "(%task-spawn-process {} {} \"\" '())",
                scheme_string(&command),
                scheme_args(&args)
            ),
        ));
        let row = vector_items(run_value(&mut engine, format!("(%task-await {task_id})")));
        assert_eq!(string_value(&row[0]), "process");
        assert_eq!(string_value(&row[1]), "ok");
        assert_eq!(int_value(&row[2]), 3);
        assert_eq!(string_value(&row[3]).trim(), "out");
        assert_eq!(string_value(&row[4]).trim(), "err");

        let cwd = std::env::temp_dir().join(format!("zako-proc-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&cwd).expect("create cwd");
        let script = if cfg!(windows) {
            "echo %ZAKO_PROC_ENV% & cd"
        } else {
            "printf %s \"$ZAKO_PROC_ENV\"; echo; pwd"
        };
        let command = if cfg!(windows) {
            (
                "cmd".to_string(),
                vec!["/C".to_string(), script.to_string()],
            )
        } else {
            ("sh".to_string(), vec!["-c".to_string(), script.to_string()])
        };
        let task_id = int_value(&run_value(
            &mut engine,
            format!(
                "(%task-spawn-process {} {} {} '((\"ZAKO_PROC_ENV\" . \"ok\")))",
                scheme_string(&command.0),
                scheme_args(&command.1),
                scheme_string(&cwd.to_string_lossy()),
            ),
        ));
        let row = vector_items(run_value(&mut engine, format!("(%task-await {task_id})")));
        assert_eq!(int_value(&row[2]), 0);
        let stdout = string_value(&row[3]);
        let mut lines = stdout.lines().map(str::trim);
        assert_eq!(lines.next(), Some("ok"));
        let actual = PathBuf::from(lines.next().expect("cwd line"));
        assert_eq!(
            actual.canonicalize().expect("canonical cwd"),
            cwd.canonicalize().expect("canonical expected cwd")
        );
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn stream_process_posts_stdout_stderr_and_exit_events() {
        let runtime = test_runtime();
        let mut engine = crate::engine::create_engine(&runtime);
        let (command, args) = echo_command();
        let id = int_value(&run_value(
            &mut engine,
            format!(
                "(%process-start {} {} \"\" '())",
                scheme_string(&command),
                scheme_args(&args)
            ),
        )) as usize;
        let mut stdout = String::new();
        let mut stderr = String::new();
        let mut exit = None;
        let deadline = Instant::now() + Duration::from_secs(10);
        while exit.is_none() {
            assert!(Instant::now() < deadline, "process events timed out");
            match runtime.async_rx.try_recv() {
                Ok(event) => match event.event {
                    InputEvent::Async { topic, payload } => {
                        let (pid, body) = payload.split_once('\t').expect("process payload");
                        assert_eq!(pid.parse::<usize>().expect("process id"), id);
                        match topic.as_str() {
                            "zako-process/stdout" => stdout.push_str(body),
                            "zako-process/stderr" => stderr.push_str(body),
                            "zako-process/exit" => {
                                exit = Some(body.parse::<i64>().expect("exit code"));
                            }
                            other => panic!("unexpected topic: {other}"),
                        }
                    }
                    other => panic!("unexpected event: {other:?}"),
                },
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert_eq!(exit, Some(3));
        assert_eq!(stdout.trim(), "out");
        assert_eq!(stderr.trim(), "err");
    }

    #[test]
    fn process_handles_are_viewer_scoped_and_killable() {
        let runtime = test_runtime();
        let mut engine = crate::engine::create_engine(&runtime);
        runtime.set_task_viewer(Some(ClientId(1)));
        let (command, args) = long_command();
        let source = format!(
            "(%process-start {} {} \"\" '())",
            scheme_string(&command),
            scheme_args(&args)
        );
        let id = int_value(&run_value(&mut engine, source)) as usize;

        let rows = vector_items(run_value(&mut engine, "(%process-list)".to_string()));
        assert_eq!(rows.len(), 1);
        let row = vector_items(rows[0].clone());
        assert_eq!(int_value(&row[0]) as usize, id);
        assert_eq!(string_value(&row[1]), command);
        assert_eq!(string_value(&row[2]), "running");
        assert_eq!(int_value(&row[3]), -1);

        run_value(&mut engine, format!("(%process-write {id} \"hello\")"));

        runtime.set_task_viewer(Some(ClientId(2)));
        let other_rows = vector_items(run_value(&mut engine, "(%process-list)".to_string()));
        assert!(other_rows.is_empty());
        let error = engine
            .run(format!("(%process-kill {id})"))
            .expect_err("other viewer cannot kill")
            .to_string();
        assert!(error.contains("no such process"), "error: {error}");

        runtime.set_task_viewer(Some(ClientId(1)));
        run_value(&mut engine, format!("(%process-kill {id})"));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let rows = vector_items(run_value(&mut engine, "(%process-list)".to_string()));
            let row = vector_items(rows[0].clone());
            if string_value(&row[2]) == "exited" {
                break;
            }
            assert!(Instant::now() < deadline, "process did not exit after kill");
            std::thread::sleep(Duration::from_millis(5));
        }
        let error = engine
            .run(format!("(%process-write {id} \"x\")"))
            .expect_err("write after exit")
            .to_string();
        assert!(error.contains("process stdin is closed"), "error: {error}");
        run_value(&mut engine, format!("(%process-kill {id})"));
    }

    #[test]
    fn process_primitives_reject_invalid_inputs() {
        let runtime = test_runtime();
        let mut engine = crate::engine::create_engine(&runtime);
        let empty = engine
            .run("(%process-start \"\" '() \"\" '())".to_string())
            .expect_err("empty command")
            .to_string();
        assert!(
            empty.contains("process command must not be empty"),
            "error: {empty}"
        );
        let cwd = engine
            .run("(%process-start \"cmd\" '() \"no-such-dir\" '())".to_string())
            .expect_err("missing cwd")
            .to_string();
        assert!(
            cwd.contains("process cwd is not a directory"),
            "error: {cwd}"
        );
        let env = engine
            .run("(%process-start \"cmd\" '() \"\" '(1))".to_string())
            .expect_err("invalid env")
            .to_string();
        assert!(
            env.contains("env entry must be a (name . value) pair"),
            "error: {env}"
        );
        let missing = engine
            .run("(%process-kill 9999)".to_string())
            .expect_err("unknown process")
            .to_string();
        assert!(
            missing.contains("no such process: 9999"),
            "error: {missing}"
        );
        let missing_task = engine
            .run("(%task-spawn-process \"\" '() \"\" '())".to_string())
            .expect_err("empty task command")
            .to_string();
        assert!(
            missing_task.contains("process command must not be empty"),
            "error: {missing_task}"
        );
    }
}
