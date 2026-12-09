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
use crate::runtime::{Runtime, ScriptStep};

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    prim(engine, &rt, "%next-event", |rt| {
        move || -> Result<SteelVal, SteelErr> {
            // Publish the state produced by the last update before yielding.
            // LSP polling happens here, at the event boundary, never in a view.
            rt.poll_lsp();
            rt.commit();
            // Async events are dispatched before the next scripted step, so a
            // check always observes background work that has already arrived.
            loop {
                if let Some(event) = rt.take_test_input() {
                    return Ok(event_value(event));
                }
                if rt.session_failed() {
                    rt.request_quit();
                    return Ok(event_value(InputEvent::Quit));
                }
                if let Ok(event) = rt.async_rx.try_recv() {
                    return Ok(event_value(event));
                }
                while let Ok(envelope) = rt.mailbox.try_recv() {
                    if let Some(event) = rt.handle_client(envelope) {
                        if matches!(event, InputEvent::Quit) {
                            rt.request_quit();
                        }
                        return Ok(event_value(event));
                    }
                }
                match rt.next_script() {
                    ScriptStep::Continue => continue,
                    ScriptStep::Event(event) => {
                        if matches!(event, InputEvent::Quit) {
                            rt.request_quit();
                        }
                        return Ok(event_value(event));
                    }
                    ScriptStep::Eval { source, .. } => {
                        return Ok(event_value(InputEvent::Async {
                            topic: "zako-session/eval".to_string(),
                            payload: source,
                        }));
                    }
                    ScriptStep::Done => {
                        if rt.has_session() {
                            rt.request_quit();
                            return Ok(event_value(InputEvent::Quit));
                        }
                        break;
                    }
                }
            }

            rt.waiting.store(true, Ordering::SeqCst);
            let event = loop {
                if rt.is_quit() {
                    break InputEvent::Quit;
                }
                if let Ok(event) = rt.async_rx.try_recv() {
                    break event;
                }
                select! {
                    recv(rt.async_rx) -> message => match message {
                        Ok(event) => break event,
                        Err(_) => {
                            rt.request_quit();
                            break InputEvent::Quit;
                        }
                    },
                    recv(rt.mailbox) -> message => match message {
                        Ok(envelope) => {
                            if let Some(event) = rt.handle_client(envelope) {
                                break event;
                            }
                        }
                        Err(_) => {
                            rt.request_quit();
                            break InputEvent::Quit;
                        }
                    },
                    default(Duration::from_millis(100)) => {}
                }
            };
            rt.waiting.store(false, Ordering::SeqCst);
            if matches!(event, InputEvent::Quit) {
                rt.request_quit();
            }
            Ok(event_value(event))
        }
    });
    prim(engine, &rt, "%queue-key!", |rt| {
        move |key: String| {
            rt.queue_test_key(&key);
        }
    });
    prim(engine, &rt, "%queue-paste!", |rt| {
        move |text: String| {
            rt.queue_test_paste(text);
        }
    });
    prim(engine, &rt, "%check-interrupt", |rt| {
        move || -> bool { rt.interrupt_requested() }
    });
    prim(engine, &rt, "%post-async", |rt| {
        move |topic: String, payload: String| {
            rt.post(topic, payload);
        }
    });
    prim(engine, &rt, "%session-eval-failed!", |rt| {
        move |message: String| {
            rt.session_eval_failed(message);
        }
    });
    prim(engine, &rt, "%client-eval-begin!", |rt| {
        move || -> Result<(), SteelErr> { rt.begin_client_eval().map_err(err) }
    });
    prim(engine, &rt, "%client-eval-end!", |rt| {
        move || {
            rt.end_client_eval();
        }
    });
    prim(engine, &rt, "%client-eval-result!", |rt| {
        move |text: String| {
            rt.reply_eval(QueryResult::Text(text));
        }
    });
    prim(engine, &rt, "%client-eval-failed!", |rt| {
        move |text: String| {
            rt.reply_eval(QueryResult::Error(text));
        }
    });
    prim(engine, &rt, "%client-state-result!", |rt| {
        move |value: SteelVal| -> Result<(), SteelErr> { rt.reply_state(&value).map_err(err) }
    });
}

fn event_value(event: InputEvent) -> SteelVal {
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
