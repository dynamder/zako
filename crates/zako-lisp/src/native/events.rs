//! Event pump. `%next-event` is the only blocking point in the Scheme
//! command loop; everything else is data.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crossbeam_channel::RecvTimeoutError;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::{SteelErr, SteelVal};
use zako_core::event::{InputEvent, KeyKind};

use super::{n, s, vector};
use crate::runtime::Runtime;

pub fn register(engine: &mut Engine, rt: Arc<Runtime>) {
    {
        let rt = rt.clone();
        engine.register_fn("%next-event", move || -> Result<SteelVal, SteelErr> {
            if !rt.run_due_checks() {
                rt.request_quit();
                return Ok(event_value(InputEvent::Quit));
            }
            if rt.is_quit() {
                return Ok(event_value(InputEvent::Quit));
            }
            rt.waiting.store(true, Ordering::SeqCst);
            let event = loop {
                match rt.input.recv_timeout(Duration::from_millis(100)) {
                    Ok(event) => break event,
                    Err(RecvTimeoutError::Timeout) => {
                        if rt.is_quit() {
                            break InputEvent::Quit;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        rt.request_quit();
                        break InputEvent::Quit;
                    }
                }
            };
            rt.waiting.store(false, Ordering::SeqCst);
            rt.advance_session();
            if matches!(event, InputEvent::Quit) {
                rt.request_quit();
            }
            Ok(event_value(event))
        });
    }
    {
        let rt = rt.clone();
        engine.register_fn("%post-async", move |topic: String, payload: String| {
            rt.post(topic, payload);
        });
    }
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
