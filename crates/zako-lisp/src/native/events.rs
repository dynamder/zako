//! Event pump. `%next-event` is the only blocking point in the Scheme
//! command loop; everything else is data.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crossbeam_channel::select;
use steel::steel_vm::engine::Engine;
use steel::{SteelErr, SteelVal};
use zako_core::event::{InputEvent, KeyKind};
use zako_protocol::QueryResult;

use super::register::prim;
use super::{err, n, s, vector};
use crate::runtime::{AsyncEvent, Runtime};

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%next-event", |rt| {
        move || -> Result<SteelVal, SteelErr> {
            // Publish the state produced by the last update before yielding.
            // Extension polling happens here, at the event boundary, never in
            // a view.
            rt.poll_extensions();
            rt.commit();
            if rt.is_quit() {
                rt.set_task_viewer(None);
                return Ok(event_value(&rt, InputEvent::Quit));
            }
            // Async events are dispatched before the next input event, so
            // background work that already arrived is observed first.
            if let Ok(posted) = rt.async_rx.try_recv() {
                return Ok(posted_event_value(&rt, posted));
            }
            while let Ok(envelope) = rt.mailbox.try_recv() {
                if let Some(event) = rt.handle_client(envelope) {
                    rt.set_task_viewer(None);
                    let event = if rt.is_quit() || matches!(event, InputEvent::Quit) {
                        rt.request_quit();
                        InputEvent::Quit
                    } else {
                        event
                    };
                    return Ok(event_value(&rt, event));
                }
            }

            rt.waiting.store(true, Ordering::SeqCst);
            let (event, task_owner) = loop {
                if rt.is_quit() {
                    break (InputEvent::Quit, None);
                }
                if let Ok(posted) = rt.async_rx.try_recv() {
                    break (posted.event, posted.task_owner);
                }
                select! {
                    recv(rt.async_rx) -> message => match message {
                        Ok(posted) => break (posted.event, posted.task_owner),
                        Err(_) => {
                            rt.request_quit();
                            break (InputEvent::Quit, None);
                        }
                    },
                    recv(rt.mailbox) -> message => match message {
                        Ok(envelope) => {
                            if let Some(event) = rt.handle_client(envelope) {
                                break if rt.is_quit() || matches!(event, InputEvent::Quit) {
                                    rt.request_quit();
                                    (InputEvent::Quit, None)
                                } else {
                                    (event, None)
                                };
                            }
                        }
                        Err(_) => {
                            rt.request_quit();
                            break (InputEvent::Quit, None);
                        }
                    },
                    default(Duration::from_millis(100)) => {
                        if rt.poll_extensions() {
                            rt.commit();
                        }
                    }
                }
            };
            rt.waiting.store(false, Ordering::SeqCst);
            rt.set_task_viewer(task_owner);
            let event = if rt.is_quit() || matches!(event, InputEvent::Quit) {
                rt.request_quit();
                InputEvent::Quit
            } else {
                event
            };
            Ok(event_value(&rt, event))
        }
    });
    prim(engine, &rt, "%post-async", |rt| {
        move |topic: String, payload: String| {
            rt.post(topic, payload);
        }
    });
    prim(engine, &rt, "%end-async-event!", |rt| {
        move || {
            rt.set_task_viewer(None);
        }
    });
    prim(engine, &rt, "%async-scope-enter!", |rt| {
        move || {
            rt.enter_non_tui_scope();
        }
    });
    prim(engine, &rt, "%async-scope-leave!", |rt| {
        move || {
            rt.leave_non_tui_scope();
        }
    });
    prim(engine, &rt, "%client-eval-begin!", |rt| {
        move |token: String| -> Result<SteelVal, SteelErr> {
            let token = eval_token(&token)?;
            match rt.begin_client_eval(token).map_err(err)? {
                Some(source) => Ok(s(source)),
                None => Ok(SteelVal::BoolV(false)),
            }
        }
    });
    prim(engine, &rt, "%client-eval-end!", |rt| {
        move |token: String| -> Result<(), SteelErr> {
            let token = eval_token(&token)?;
            rt.end_client_eval(token).map_err(err)
        }
    });
    prim(engine, &rt, "%client-eval-result!", |rt| {
        move |token: String, text: String| -> Result<(), SteelErr> {
            let token = eval_token(&token)?;
            rt.reply_eval(token, QueryResult::Text(text)).map_err(err)
        }
    });
    prim(engine, &rt, "%client-eval-failed!", |rt| {
        move |token: String, text: String| -> Result<(), SteelErr> {
            let token = eval_token(&token)?;
            rt.reply_eval(token, QueryResult::Error(text)).map_err(err)
        }
    });
}

fn eval_token(token: &str) -> Result<u64, SteelErr> {
    token
        .parse()
        .map_err(|_| err(format!("invalid eval event token: {token}")))
}

fn posted_event_value(rt: &Runtime, posted: AsyncEvent) -> SteelVal {
    rt.set_task_viewer(posted.task_owner);
    event_value(rt, posted.event)
}

fn event_value(rt: &Runtime, event: InputEvent) -> SteelVal {
    if let InputEvent::Async { topic, payload } = &event
        && topic == "zako-client/eval"
        && let Ok(token) = payload.parse::<u64>()
    {
        rt.mark_eval_notified(token);
    }
    match event {
        InputEvent::Key(key) => {
            let kind = match key.kind {
                KeyKind::Press => "press",
                KeyKind::Repeat => "repeat",
                KeyKind::Release => "release",
            };
            vector(vec![s("key"), s(key.key), s(kind)])
        }
        InputEvent::Resize(width, height) => {
            vector(vec![s("resize"), n(width as usize), n(height as usize)])
        }
        InputEvent::Paste(text) => vector(vec![s("paste"), s(text)]),
        InputEvent::Focus(focused) => {
            vector(vec![s("focus"), s(if focused { "in" } else { "out" })])
        }
        InputEvent::Mouse { x, y, kind } => vector(vec![
            s("mouse"),
            n(x as usize),
            n(y as usize),
            s(kind.as_str()),
        ]),
        InputEvent::Quit => vector(vec![s("quit")]),
        InputEvent::Async { topic, payload } => vector(vec![s("async"), s(topic), s(payload)]),
    }
}

/// Kept for the batch harness: a synthetic key event.
pub fn key_event(key: &str) -> InputEvent {
    InputEvent::Key(zako_core::KeyInput::press(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    use parking_lot::Mutex;
    use steel::SteelVal;
    use zako_core::Editor;
    use zako_protocol::{
        ClientEnvelope, ClientId, ClientMessage, ClientRole, ReplyRoutes, SessionId,
    };
    use zako_render::RenderSlot;

    #[test]
    fn client_eval_lifecycle_primitives_are_not_global_procedures() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _reply_rx) = crossbeam_channel::unbounded();
        let runtime = Runtime::new(
            editor,
            mailbox,
            replies,
            ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        let mut engine = crate::engine::create_engine(&runtime);
        crate::engine::load_core(&mut engine, None).expect("core from disk");
        for name in [
            "%client-eval-begin!",
            "%client-eval-end!",
            "%client-eval-result!",
            "%client-eval-failed!",
        ] {
            let value = engine
                .run(format!("(procedure? {name})"))
                .expect("procedure check")
                .pop()
                .expect("one value");
            assert_eq!(value, SteelVal::BoolV(false), "{name} is still exposed");
            assert!(engine.run(format!("({name})")).is_err());
        }
    }

    #[test]
    fn quit_during_client_eval_handling_wins_over_starting_the_eval() {
        zako_platform::prepare_steel_home().expect("STEEL_HOME");
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (request_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _reply_rx) = crossbeam_channel::unbounded();
        let waiting = Arc::new(AtomicBool::new(false));
        let quit = Arc::new(AtomicBool::new(false));
        let runtime = Runtime::new(
            editor,
            mailbox,
            replies,
            ReplyRoutes::new(),
            RenderSlot::new(),
            waiting.clone(),
            quit,
            PathBuf::from("."),
            Default::default(),
        );
        runtime.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Attach {
                role: ClientRole::Cli,
                cwd: PathBuf::from("."),
                name: "cli".to_string(),
            },
        });

        let worker_runtime = runtime.clone();
        let worker = std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                let mut engine = crate::engine::create_engine(&worker_runtime);
                crate::engine::load_core(&mut engine, None).expect("core from disk");
                let value = engine
                    .run("(vector-ref (%next-event) 0)".to_string())
                    .expect("event pump")
                    .pop()
                    .expect("event kind");
                match value {
                    SteelVal::StringV(text) => text.to_string(),
                    other => format!("{other:?}"),
                }
            })
            .expect("spawn owner");

        let deadline = Instant::now() + Duration::from_secs(10);
        while !waiting.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "event pump never blocked");
            std::thread::sleep(Duration::from_millis(1));
        }

        let mut source = " ".repeat(8 * 1024 * 1024);
        source.push('1');
        request_tx
            .send(ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Eval { id: 1, source },
            })
            .expect("queue eval");

        let deadline = Instant::now() + Duration::from_secs(10);
        while !runtime.mailbox.is_empty() {
            assert!(Instant::now() < deadline, "eval envelope was not received");
            std::thread::yield_now();
        }
        runtime.request_quit();

        let event = worker.join().expect("owner thread");
        assert_eq!(event, "quit");
    }
}
