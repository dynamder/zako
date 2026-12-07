//! Shared owner-thread state. Natives capture `Arc<Runtime>` so they can lock
//! the editor, read input and publish frames.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crossbeam_channel::Receiver;
use parking_lot::Mutex;
use zako_core::{Editor, InputEvent};
use zako_render::{Chrome, FrameDisplay, RenderSlot, build_frame};

pub struct Runtime {
    pub editor: Arc<Mutex<Editor>>,
    pub input: Receiver<InputEvent>,
    pub render: Arc<RenderSlot>,
    /// True while the owner is blocked in `%next-event`.
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    chrome: Mutex<ChromeState>,
    pub started: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct ChromeState {
    pub minibuffer: Option<(String, String)>,
    pub echo: Option<String>,
    pub echo_error: bool,
}

impl Runtime {
    pub fn new(
        editor: Arc<Mutex<Editor>>,
        input: Receiver<InputEvent>,
        render: Arc<RenderSlot>,
        waiting: Arc<AtomicBool>,
        quit: Arc<AtomicBool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            editor,
            input,
            render,
            waiting,
            quit,
            chrome: Mutex::new(ChromeState::default()),
            started: Instant::now(),
        })
    }

    pub fn set_minibuffer(&self, state: Option<(String, String)>) {
        self.chrome.lock().minibuffer = state;
    }

    pub fn set_echo(&self, message: Option<String>, error: bool) {
        let mut chrome = self.chrome.lock();
        chrome.echo = message.filter(|text| !text.is_empty());
        chrome.echo_error = error;
    }

    pub fn chrome(&self) -> Chrome {
        let chrome = self.chrome.lock().clone();
        Chrome {
            minibuffer: chrome.minibuffer,
            echo: chrome.echo,
            echo_error: chrome.echo_error,
            title: None,
        }
    }

    pub fn request_quit(&self) {
        self.quit
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_quit(&self) -> bool {
        self.quit.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn redisplay(&self) {
        let chrome = self.chrome();
        let frame = {
            let mut editor = self.editor.lock();
            let selected = editor.selected_window_id();
            editor.ensure_point_visible(selected);
            build_frame(&editor, &chrome)
        };
        self.render.publish(Arc::new(frame));
    }
}

/// Draw an empty frame once the owner is ready.
pub fn empty_frame(editor: &Editor) -> FrameDisplay {
    zako_render::build_frame(editor, &Chrome::default())
}
