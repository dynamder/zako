//! The editor owns all buffers, windows and the single v1 frame. It only ever
//! lives on the owner thread; Rust-side native functions reach it through
//! `Arc<parking_lot::Mutex<Editor>>`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use slotmap::SlotMap;

use crate::buffer::{Buffer, BufferVisibility};
use crate::chrome::Chrome;
use crate::error::{CoreError, Result};
use crate::face::{FaceId, FaceTable};
use crate::frame::Frame;
use crate::ids::{BufferId, ClientId, FrameId, WindowId};
use crate::marker::InsertionType;
use crate::options::DisplayOptions;
use crate::pos::{CellPos, CharPos};
use crate::rect::Rect;
use crate::window::Window;

pub struct Editor {
    buffers: SlotMap<BufferId, Buffer>,
    windows: SlotMap<WindowId, Window>,
    frames: SlotMap<FrameId, Frame>,
    selected_frame: FrameId,
    pub options: DisplayOptions,
    /// Named faces; ids are what overlays and the renderer carry.
    pub faces: FaceTable,
    size: (u16, u16),
    pub chrome: Chrome,
    /// Desired height of the bottom minibuffer window; relayout clamps it to
    /// the frame height, so a later resize restores the configured value.
    minibuffer_height: u16,
}

const MINIBUFFER_DEFAULT_HEIGHT: u16 = 1;

impl Editor {
    pub fn new(size: (u16, u16)) -> Self {
        let mut buffers: SlotMap<BufferId, Buffer> = SlotMap::with_key();
        let scratch = buffers.insert(Buffer::new("*scratch*"));
        let mut minibuffer = Buffer::new("*minibuffer*");
        minibuffer.visibility = BufferVisibility::Internal;
        let minibuffer_buffer = buffers.insert(minibuffer);

        let mut windows: SlotMap<WindowId, Window> = SlotMap::with_key();
        let area = content_area(size, MINIBUFFER_DEFAULT_HEIGHT);
        let window = windows.insert(Window::new(scratch, area));
        let minibuffer_rect = Rect::new(0, area.h, size.0, MINIBUFFER_DEFAULT_HEIGHT.min(size.1));
        let minibuffer_window =
            windows.insert(Window::new_minibuffer(minibuffer_buffer, minibuffer_rect));

        let mut frames: SlotMap<FrameId, Frame> = SlotMap::with_key();
        let mut frame = Frame::new(window);
        frame.set_minibuffer(minibuffer_window);
        let frame = frames.insert(frame);

        let mut editor = Self {
            buffers,
            windows,
            frames,
            selected_frame: frame,
            options: DisplayOptions::new(),
            faces: FaceTable::default(),
            size,
            chrome: Chrome::default(),
            minibuffer_height: MINIBUFFER_DEFAULT_HEIGHT,
        };
        editor.relayout();
        editor
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width, height);
        self.relayout();
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn buffer_count(&self) -> usize {
        self.buffers.len()
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn minibuffer_window_id(&self) -> WindowId {
        self.selected_frame()
            .minibuffer()
            .expect("frame must have a minibuffer window")
    }

    pub fn minibuffer_window(&self) -> &Window {
        let id = self.minibuffer_window_id();
        self.windows.get(id).expect("minibuffer window must exist")
    }

    pub fn minibuffer_buffer_id(&self) -> BufferId {
        self.minibuffer_window().buffer()
    }

    pub fn minibuffer_height(&self) -> u16 {
        self.minibuffer_window().rect().h
    }

    pub fn minibuffer_active(&self) -> bool {
        self.minibuffer_window().minibuffer_active()
    }

    pub fn minibuffer_content(&self) -> Result<String> {
        Ok(self.buffer(self.minibuffer_buffer_id())?.text())
    }

    pub fn minibuffer_state(&self) -> Result<Option<(String, String)>> {
        if !self.minibuffer_active() {
            return Ok(None);
        }
        let buffer = self.buffer(self.minibuffer_buffer_id())?;
        let end = buffer.end();
        let (line_start, line_end) = buffer.line_bounds(0);
        let overlays = buffer.overlays.items();
        let prompt = overlays
            .iter()
            .filter(|overlay| overlay.face == FaceId::MINIBUFFER_PROMPT.0)
            .map(|overlay| (overlay.start.min(end), overlay.end.min(end)))
            .max_by_key(|(_, end)| *end)
            .unwrap_or((line_start, line_start));
        let input_end = overlays
            .iter()
            .filter(|overlay| {
                overlay.face == FaceId::MINIBUFFER.0
                    && overlay.start <= prompt.0
                    && overlay.end >= prompt.1
            })
            .map(|overlay| overlay.end.min(end))
            .max()
            .unwrap_or(line_end)
            .max(prompt.1);
        let rope = buffer.rope();
        let clean = |start: CharPos, finish: CharPos| -> String {
            rope.slice(start.get()..finish.get())
                .chars()
                .filter(|character| *character != '\n' && *character != '\r')
                .collect()
        };
        Ok(Some((
            clean(prompt.0, prompt.1),
            clean(prompt.1, input_end),
        )))
    }

    pub fn set_minibuffer_height(&mut self, height: u16) -> Result<()> {
        if height == 0 || height > self.size.1 {
            return Err(CoreError::MinibufferHeight {
                height,
                frame_height: self.size.1,
            });
        }
        self.minibuffer_height = height;
        self.relayout();
        Ok(())
    }

    fn content_area(&self) -> Rect {
        content_area(self.size, self.minibuffer_height.min(self.size.1))
    }

    pub fn set_minibuffer_content(&mut self, text: &str) -> Result<()> {
        let buffer_id = self.minibuffer_buffer_id();
        let window_id = self.minibuffer_window_id();
        {
            let buffer = self.buffer_mut(buffer_id)?;
            buffer.set_text(text)?;
            let end = buffer.end();
            buffer.set_point(end);
        }
        if let Some(window) = self.windows.get_mut(window_id) {
            window.reset_view();
            window.set_minibuffer_active(!text.is_empty());
        }
        Ok(())
    }

    pub fn set_minibuffer_active(&mut self, active: bool) {
        let window_id = self.minibuffer_window_id();
        if let Some(window) = self.windows.get_mut(window_id) {
            window.set_minibuffer_active(active);
        }
    }

    fn paint_minibuffer_faces(&mut self, prompt_chars: usize, total_chars: usize) -> Result<()> {
        let buffer_id = self.minibuffer_buffer_id();
        let buffer = self.buffer_mut(buffer_id)?;
        buffer.overlays.clear();
        if total_chars > 0 {
            buffer.overlays.add(
                CharPos::ZERO,
                CharPos::new(total_chars),
                FaceId::MINIBUFFER.0,
            );
        }
        if prompt_chars > 0 {
            buffer.overlays.add(
                CharPos::ZERO,
                CharPos::new(prompt_chars.min(total_chars)),
                FaceId::MINIBUFFER_PROMPT.0,
            );
        }
        Ok(())
    }

    /// Compatibility path for `%set-minibuffer!`: show `prompt + input` in the
    /// minibuffer buffer with prompt styling and mark the window active.
    pub fn show_minibuffer(&mut self, prompt: &str, input: &str) -> Result<()> {
        let text = format!("{prompt}{input}");
        let prompt_chars = prompt.chars().count();
        let total_chars = text.chars().count();
        self.set_minibuffer_content(&text)?;
        self.paint_minibuffer_faces(prompt_chars, total_chars)?;
        self.set_minibuffer_active(true);
        Ok(())
    }

    pub fn hide_minibuffer(&mut self) -> Result<()> {
        let buffer_id = self.minibuffer_buffer_id();
        let window_id = self.minibuffer_window_id();
        {
            let buffer = self.buffer_mut(buffer_id)?;
            buffer.set_text("")?;
            buffer.set_point(CharPos::ZERO);
        }
        if let Some(window) = self.windows.get_mut(window_id) {
            window.reset_view();
            window.set_minibuffer_active(false);
        }
        Ok(())
    }

    pub fn has_buffer(&self, id: BufferId) -> bool {
        self.buffers.contains_key(id)
    }

    pub fn has_window(&self, id: WindowId) -> bool {
        self.windows.contains_key(id)
    }

    pub fn buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers.keys()
    }

    pub fn window_ids(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.windows.keys()
    }

    pub fn buffers(&self) -> impl Iterator<Item = (BufferId, &Buffer)> + '_ {
        self.buffers.iter()
    }

    pub fn buffers_mut(&mut self) -> impl Iterator<Item = (BufferId, &mut Buffer)> + '_ {
        self.buffers.iter_mut()
    }

    pub fn windows(&self) -> impl Iterator<Item = (WindowId, &Window)> + '_ {
        self.windows.iter()
    }

    pub fn windows_mut(&mut self) -> impl Iterator<Item = (WindowId, &mut Window)> + '_ {
        self.windows.iter_mut()
    }

    pub fn frames(&self) -> impl Iterator<Item = (FrameId, &Frame)> + '_ {
        self.frames.iter()
    }

    pub fn relayout(&mut self) {
        self.materialize_window_starts();
        let area = self.content_area();
        let height = self.minibuffer_height.min(self.size.1);
        let minibuffer = self.selected_frame().minibuffer();
        if let Some(id) = minibuffer
            && let Some(window) = self.windows.get_mut(id)
        {
            window.set_rect(Rect::new(0, area.h, self.size.0, height));
        }
        let root = self.frames[self.selected_frame].root.clone();
        root.assign_rects(area, &mut self.windows);
        self.clamp_floating(area);
        let selected = self.selected_window_id();
        self.follow_point(selected);
    }

    fn clamp_floating(&mut self, area: Rect) {
        let floating: Vec<WindowId> = self.selected_frame().floating().to_vec();
        for window in floating {
            if let Some(window) = self.windows.get_mut(window) {
                let rect = clamp_rect(window.rect(), area);
                window.set_rect(rect);
            }
        }
    }

    pub fn buffer(&self, id: BufferId) -> Result<&Buffer> {
        self.buffers
            .get(id)
            .ok_or_else(|| CoreError::NoSuchBuffer(crate::ids::key_to_u64(id)))
    }

    pub fn buffer_mut(&mut self, id: BufferId) -> Result<&mut Buffer> {
        self.buffers
            .get_mut(id)
            .ok_or_else(|| CoreError::NoSuchBuffer(crate::ids::key_to_u64(id)))
    }

    pub fn window(&self, id: WindowId) -> Result<&Window> {
        self.windows
            .get(id)
            .ok_or_else(|| CoreError::NoSuchWindow(crate::ids::key_to_u64(id)))
    }

    pub fn window_mut(&mut self, id: WindowId) -> Result<&mut Window> {
        self.windows
            .get_mut(id)
            .ok_or_else(|| CoreError::NoSuchWindow(crate::ids::key_to_u64(id)))
    }

    /// Move the viewport start, clamped to the buffer end.
    pub fn set_window_start(&mut self, window: WindowId, start: CharPos) -> Result<()> {
        self.place_window_start(window, start)?;
        Ok(())
    }

    /// Current viewport start resolved through its marker, clamped to the
    /// buffer end. Does not mutate the window.
    pub fn resolved_window_start(&self, window: WindowId) -> Result<CharPos> {
        let w = self.window(window)?;
        let buffer = self.buffer(w.buffer())?;
        let end = buffer.end();
        Ok(
            match w.start_marker().and_then(|id| buffer.markers.get(id)) {
                Some(pos) => pos.min(end),
                None => w.start().min(end),
            },
        )
    }

    /// Refresh a window's materialized start from its marker, creating the
    /// marker when it is missing (for example after the buffer text was reset).
    pub fn materialize_window_start(&mut self, window: WindowId) -> Result<CharPos> {
        let start = self.resolved_window_start(window)?;
        self.place_window_start(window, start)
    }

    /// Rendering reads the materialized `Window::start`, so every window must
    /// be synced before a frame is built.
    pub fn materialize_window_starts(&mut self) {
        let windows: Vec<WindowId> = self.windows.keys().collect();
        for window in windows {
            let _ = self.materialize_window_start(window);
        }
    }

    fn place_window_start(&mut self, window: WindowId, start: CharPos) -> Result<CharPos> {
        let buffer_id = self.window(window)?.buffer();
        let end = self.buffer(buffer_id)?.end();
        let start = start.min(end);
        let existing = self.window(window)?.start_marker();
        let marker = {
            let buffer = self.buffer_mut(buffer_id)?;
            match existing {
                Some(id) if buffer.markers.get(id).is_some() => {
                    buffer.markers.set(id, start, end);
                    id
                }
                _ => buffer.markers.add(start, InsertionType::Before),
            }
        };
        if let Some(window) = self.windows.get_mut(window) {
            window.set_start(start);
            window.set_start_marker(Some(marker));
        }
        Ok(start)
    }

    pub fn selected_frame(&self) -> &Frame {
        self.frames
            .get(self.selected_frame)
            .expect("selected frame must exist")
    }

    pub(crate) fn selected_frame_mut(&mut self) -> &mut Frame {
        self.frames
            .get_mut(self.selected_frame)
            .expect("selected frame must exist")
    }

    pub fn selected_window_id(&self) -> WindowId {
        self.selected_frame().selected
    }

    pub fn selected_window(&self) -> &Window {
        let id = self.selected_window_id();
        self.windows.get(id).expect("selected window must exist")
    }

    /// The buffer shown in the selected window; the window is the only owner
    /// of this fact.
    pub fn current_buffer_id(&self) -> BufferId {
        self.selected_window().buffer()
    }

    pub fn current_buffer(&self) -> &Buffer {
        self.buffers
            .get(self.current_buffer_id())
            .expect("current buffer must exist")
    }

    pub fn current_buffer_mut(&mut self) -> &mut Buffer {
        let id = self.current_buffer_id();
        self.buffers.get_mut(id).expect("current buffer must exist")
    }

    pub fn create_buffer(&mut self, name: &str) -> BufferId {
        let name = self.unique_buffer_name(name);
        self.buffers.insert(Buffer::new(name))
    }

    /// Create the real, owner-only scratch buffer used as a client's eval
    /// context. It is hidden from every other client by `visibility`.
    pub fn create_client_buffer(&mut self, owner: ClientId, name: &str) -> BufferId {
        let name = self.unique_buffer_name(name);
        let mut buffer = Buffer::new(name);
        buffer.visibility = BufferVisibility::Private(owner);
        self.buffers.insert(buffer)
    }

    /// `None` is the daemon/internal view and sees shared buffers. A client
    /// sees shared buffers plus its own private context.
    pub fn buffer_visible_to(&self, id: BufferId, viewer: Option<ClientId>) -> bool {
        match self.buffers.get(id).map(|buffer| buffer.visibility) {
            Some(BufferVisibility::Shared | BufferVisibility::Internal) => true,
            Some(BufferVisibility::Private(owner)) => viewer == Some(owner),
            None => false,
        }
    }

    /// Buffers shown in user-facing listings, state and completion: shared
    /// buffers only. Private eval contexts never enter the shared namespace.
    pub fn listed_buffer_ids(&self) -> Vec<BufferId> {
        self.buffers
            .iter()
            .filter(|(_, buffer)| buffer.visibility == BufferVisibility::Shared)
            .map(|(id, _)| id)
            .collect()
    }

    pub fn unique_buffer_name(&self, base: &str) -> String {
        self.unique_buffer_name_except(base, None)
    }

    fn unique_buffer_name_except(&self, base: &str, except: Option<BufferId>) -> String {
        let prefix = format!("{base}<");
        let mut base_taken = false;
        let mut used = HashSet::new();
        for (id, buffer) in &self.buffers {
            if Some(id) == except || buffer.visibility != BufferVisibility::Shared {
                continue;
            }
            if buffer.name == base {
                base_taken = true;
            } else if let Some(number) = buffer
                .name
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix('>'))
                .and_then(|number| number.parse::<usize>().ok())
                && number >= 2
            {
                used.insert(number);
            }
        }
        if !base_taken {
            return base.to_string();
        }
        let mut index = 2;
        while used.contains(&index) {
            index += 1;
        }
        format!("{base}<{index}>")
    }

    /// Find a shared buffer by name. Private eval contexts are not part of the
    /// user-facing buffer namespace.
    pub fn find_buffer_by_name(&self, name: &str) -> Option<BufferId> {
        self.buffers
            .iter()
            .find(|(_, buffer)| {
                buffer.visibility == BufferVisibility::Shared && buffer.name == name
            })
            .map(|(id, _)| id)
    }

    /// Rename a buffer, applying the same `<n>` suffix policy as
    /// `create_buffer` when the requested name is already taken. A buffer may
    /// always keep its own name.
    pub fn rename_buffer(&mut self, id: BufferId, name: &str) -> Result<()> {
        let unique = self.unique_buffer_name_except(name, Some(id));
        self.buffer_mut(id)?.name = unique;
        Ok(())
    }

    /// Find a shared buffer visiting `path`. A private context visiting the
    /// same path must never be reused by a shared file operation.
    pub fn find_buffer_by_file(&self, path: &Path) -> Option<BufferId> {
        self.buffers
            .iter()
            .find(|(_, buffer)| {
                buffer.visibility == BufferVisibility::Shared
                    && buffer.file.as_deref() == Some(path)
            })
            .map(|(id, _)| id)
    }

    /// Load `path` into a shared buffer (or reuse the shared visitor) without
    /// changing the selected window. Used by background edits such as LSP
    /// workspace edits.
    pub fn load_file(&mut self, path: &Path) -> Result<BufferId> {
        if let Some(id) = self.find_buffer_by_file(path) {
            return Ok(id);
        }
        let buffer = if path.exists() {
            Buffer::open(path)?
        } else {
            // Emacs `find-file` creates an empty visiting buffer for a new
            // path instead of failing.
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            let mut buffer = Buffer::new(name);
            buffer.file = Some(path.to_path_buf());
            buffer
        };
        let unique = self.unique_buffer_name(&buffer.name);
        let mut buffer = buffer;
        buffer.name = unique;
        Ok(self.buffers.insert(buffer))
    }

    /// Load `path` into a shared buffer (or reuse the shared visitor) and focus
    /// it in the selected window.
    pub fn open_file(&mut self, path: &Path) -> Result<BufferId> {
        let id = self.load_file(path)?;
        self.focus_buffer(id)?;
        Ok(id)
    }

    /// Show `id` in the selected window. Only shared buffers qualify: the frame
    /// is shared by every client, so a private eval context must never reach it.
    pub fn focus_buffer(&mut self, id: BufferId) -> Result<()> {
        self.require_shared_buffer(id)?;
        let selected = self.selected_window_id();
        if let Some(window) = self.windows.get_mut(selected) {
            window.set_buffer(id);
            window.reset_view();
        }
        Ok(())
    }

    /// Kill a buffer as the daemon/internal view, which sees every buffer.
    pub fn kill_buffer(&mut self, id: BufferId) -> Result<()> {
        self.kill_buffer_for(id, None)
    }

    /// Kill `id` on behalf of `viewer`. Windows showing a shared buffer fall back
    /// to another shared buffer; when none remains a fresh `*scratch*` is created
    /// so the shared frame always has a buffer. Private contexts never occupy a
    /// window, so killing one leaves windows untouched.
    pub fn kill_buffer_for(&mut self, id: BufferId, viewer: Option<ClientId>) -> Result<()> {
        if !self.buffer_visible_to(id, viewer) {
            return Err(CoreError::NoSuchBuffer(crate::ids::key_to_u64(id)));
        }
        if self
            .buffers
            .get(id)
            .is_some_and(|buffer| buffer.visibility == BufferVisibility::Internal)
        {
            return Err(CoreError::InternalBuffer);
        }
        let affected: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, window)| window.buffer() == id)
            .map(|(window, _)| window)
            .collect();
        self.buffers.remove(id);
        if affected.is_empty() {
            return Ok(());
        }
        let fallback = self
            .buffers
            .iter()
            .find(|(_, buffer)| buffer.visibility == BufferVisibility::Shared)
            .map(|(id, _)| id);
        let fallback = fallback.unwrap_or_else(|| self.create_buffer("*scratch*"));
        for window in affected {
            if let Some(window) = self.windows.get_mut(window) {
                window.set_buffer(fallback);
                window.reset_view();
            }
        }
        Ok(())
    }

    pub fn split_window(&mut self, window: WindowId, side_by_side: bool) -> Result<WindowId> {
        let source = self.window(window)?;
        let buffer = source.buffer();
        let rect = source.rect();
        let modeline_rows = if source.modeline() { 1 } else { 0 };
        let fits = if side_by_side {
            rect.w >= 2
        } else {
            rect.h >= 2 * (1 + modeline_rows)
        };
        if !fits {
            return Err(CoreError::WindowTooSmall);
        }
        let start = self.resolved_window_start(window)?;
        let hscroll = source.hscroll();
        let new = self.windows.insert(Window::new(buffer, rect));
        self.place_window_start(new, start)?;
        if let Some(window) = self.windows.get_mut(new) {
            window.set_hscroll(hscroll);
        }
        let frame = self.selected_frame_mut();
        if !frame.root.split(window, new, side_by_side) {
            self.windows.remove(new);
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        }
        frame.selected = new;
        self.relayout();
        Ok(new)
    }

    pub fn delete_window(&mut self, window: WindowId) -> Result<()> {
        if self.windows.get(window).is_some_and(Window::is_minibuffer) {
            return Err(CoreError::MinibufferNotDeletable);
        }
        let leaves = self.selected_frame().leaves();
        if !leaves.contains(&window) {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        }
        if leaves.len() <= 1 {
            return Err(CoreError::LastWindow);
        }
        let removed = self.selected_frame_mut().root.remove(window);
        if !removed {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        }
        self.windows.remove(window);
        let leaves = self.selected_frame().leaves();
        if self.selected_frame().selected == window
            && let Some(first) = leaves.first().copied()
        {
            self.select_window(first)?;
        }
        self.relayout();
        Ok(())
    }

    pub fn other_window(&mut self) -> Result<WindowId> {
        let next = self.selected_frame().next_window();
        self.select_window(next)?;
        Ok(next)
    }

    pub fn select_window(&mut self, window: WindowId) -> Result<()> {
        let Some(target) = self.windows.get(window) else {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        };
        if target.floating().is_some() {
            return Err(CoreError::FloatingNotSelectable);
        }
        if target.is_minibuffer() {
            return Err(CoreError::MinibufferNotSelectable);
        }
        if !self.selected_frame().contains(window) {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        }
        self.selected_frame_mut().selected = window;
        Ok(())
    }

    fn require_shared_buffer(&self, buffer: BufferId) -> Result<()> {
        match self.buffers.get(buffer).map(|buffer| buffer.visibility) {
            Some(BufferVisibility::Shared) => Ok(()),
            Some(_) => Err(CoreError::PrivateBuffer),
            None => Err(CoreError::NoSuchBuffer(crate::ids::key_to_u64(buffer))),
        }
    }

    /// Show `buffer` in `window`. Only shared buffers qualify: the frame is
    /// shared by every client, so a private eval context must never reach it.
    pub fn set_window_buffer(&mut self, window: WindowId, buffer: BufferId) -> Result<()> {
        self.require_shared_buffer(buffer)?;
        let Some(w) = self.windows.get_mut(window) else {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        };
        if w.is_minibuffer() {
            return Err(CoreError::MinibufferBufferFixed);
        }
        w.set_buffer(buffer);
        w.reset_view();
        Ok(())
    }

    pub fn open_float_window(&mut self, buffer: BufferId, rect: Rect, z: u16) -> Result<WindowId> {
        self.require_shared_buffer(buffer)?;
        self.validate_float_rect(rect)?;
        let window = self.windows.insert(Window::new_floating(buffer, rect, z));
        self.selected_frame_mut().floating.push(window);
        Ok(window)
    }

    pub fn move_float_window(&mut self, window: WindowId, rect: Rect) -> Result<()> {
        let Some(target) = self.windows.get(window) else {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        };
        if target.floating().is_none() {
            return Err(CoreError::WindowNotFloating);
        }
        self.validate_float_rect(rect)?;
        if let Some(window) = self.windows.get_mut(window) {
            window.set_rect(rect);
        }
        Ok(())
    }

    pub fn close_float_window(&mut self, window: WindowId) -> Result<()> {
        let Some(target) = self.windows.get(window) else {
            return Err(CoreError::NoSuchWindow(crate::ids::key_to_u64(window)));
        };
        if target.floating().is_none() {
            return Err(CoreError::WindowNotFloating);
        }
        self.selected_frame_mut()
            .floating
            .retain(|floating| *floating != window);
        self.windows.remove(window);
        Ok(())
    }

    fn validate_float_rect(&self, rect: Rect) -> Result<()> {
        if rect.is_empty() {
            return Err(CoreError::EmptyFloatingRect);
        }
        let area = self.content_area();
        if rect.right() > area.w || rect.bottom() > area.h {
            return Err(CoreError::FloatingRectOutsideFrame {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                frame_w: area.w,
                frame_h: area.h,
            });
        }
        Ok(())
    }

    /// Scroll the selected window so the buffer point is visible.
    pub fn ensure_point_visible(&mut self, window: WindowId) {
        self.materialize_window_starts();
        let Some(w) = self.windows.get(window) else {
            return;
        };
        let buffer_id = w.buffer();
        let rect = w.rect();
        let start = w.start();
        let hscroll = w.hscroll();
        let modeline = w.modeline();
        let tab_width = self.options.tab_width;

        let Some(buffer) = self.buffers.get(buffer_id) else {
            return;
        };
        let point = buffer.point();
        let rows = rect.h.saturating_sub(if modeline { 1 } else { 0 }) as usize;
        let width = rect.w as usize;

        let new_start = vertical_start(buffer, start, point, rows);
        let column = buffer.display_col(point, tab_width);
        let point_width = grapheme_width_at(buffer, point, tab_width);
        let mut new_hscroll = hscroll;
        if width > 0 {
            if column < hscroll {
                // Bring point back into view. Reset to the line start whenever
                // it fits in the first screenful; otherwise centre it, so the
                // view never stops one glyph after the beginning.
                new_hscroll = if column.get() < width {
                    CellPos::ZERO
                } else {
                    CellPos::new(column.get().saturating_sub(width / 2))
                };
            } else if column.get() + point_width > hscroll.get() + width {
                new_hscroll = CellPos::new(column.get() + point_width - width);
            }
        }
        if new_hscroll != hscroll {
            new_hscroll = CellPos::new(snap_hscroll(
                buffer,
                point,
                new_hscroll.get(),
                column.get(),
                tab_width,
            ));
        }

        let _ = self.place_window_start(window, new_start);
        if let Some(w) = self.windows.get_mut(window) {
            w.set_hscroll(new_hscroll);
        }
    }

    /// Keep the window's vertical start on the point without touching hscroll.
    pub fn follow_point(&mut self, window: WindowId) {
        let start = match self.resolved_window_start(window) {
            Ok(start) => start,
            Err(_) => return,
        };
        let Some(w) = self.windows.get(window) else {
            return;
        };
        let buffer_id = w.buffer();
        let rows = w.text_rows();
        let Some(buffer) = self.buffers.get(buffer_id) else {
            return;
        };
        let new_start = vertical_start(buffer, start, buffer.point(), rows);
        if new_start != start {
            let _ = self.place_window_start(window, new_start);
        }
    }

    /// Line-aligned char range currently shown by `window`, including the
    /// trailing newline of the last visible line.
    pub fn visible_range(&self, window: WindowId) -> Result<(CharPos, CharPos)> {
        let w = self.window(window)?;
        let buffer = self.buffer(w.buffer())?;
        let rows = w.text_rows();
        let start = self.resolved_window_start(window)?;
        if rows == 0 {
            return Ok((start, start));
        }
        let start_line = buffer.char_line(start);
        let last_line = (start_line + rows - 1).min(buffer.line_count().saturating_sub(1));
        let start = buffer.line_bounds(start_line).0;
        let end = if last_line + 1 < buffer.line_count() {
            buffer.line_bounds(last_line + 1).0
        } else {
            CharPos::new(buffer.len())
        };
        Ok((start, end))
    }

    /// Put the point line at the vertical centre of the window.
    pub fn recenter(&mut self, window: WindowId) {
        let Some(w) = self.windows.get(window) else {
            return;
        };
        let buffer_id = w.buffer();
        let rows = w.text_rows();
        let Some(buffer) = self.buffers.get(buffer_id) else {
            return;
        };
        if rows == 0 {
            return;
        }
        let line = buffer.char_line(buffer.point());
        let target = line.saturating_sub(rows / 2);
        let start = buffer.line_bounds(target).0;
        let _ = self.place_window_start(window, start);
    }

    /// Scroll the view by one screenful in `direction` (+1 forward), keeping
    /// `context` rows of overlap with the previous view. Point only moves when
    /// the scroll leaves it outside the new view.
    pub fn scroll_window(&mut self, window: WindowId, direction: i64, context: usize) -> bool {
        let Some(w) = self.windows.get(window) else {
            return false;
        };
        let buffer_id = w.buffer();
        let rows = w.text_rows() as i64;
        let start = match self.resolved_window_start(window) {
            Ok(start) => start,
            Err(_) => return false,
        };
        let Some(buffer) = self.buffers.get(buffer_id) else {
            return false;
        };
        let last_line = buffer.line_count().saturating_sub(1);
        if rows <= 0 || last_line == 0 {
            return false;
        }
        let step = (rows - context as i64).max(1) * direction.signum();
        let target = (buffer.char_line(start) as i64 + step).clamp(0, last_line as i64) as usize;
        let new_start = buffer.line_bounds(target).0;
        let point_line = buffer.char_line(buffer.point());
        let point_column = buffer.char_col(buffer.point());
        let point_moved_off = point_line < target || point_line >= target + rows as usize;
        let new_point = buffer.pos_at_grapheme_col(target, point_column);
        let _ = self.place_window_start(window, new_start);
        if point_moved_off && let Some(buffer) = self.buffers.get_mut(buffer_id) {
            buffer.set_point(new_point);
        }
        true
    }

    pub fn buffer_names(&self) -> Vec<(BufferId, String)> {
        self.buffers
            .iter()
            .map(|(id, buffer)| (id, buffer.name.clone()))
            .collect()
    }

    pub fn save_buffer(&mut self, id: BufferId) -> Result<usize> {
        let buffer = self.buffer_mut(id)?;
        buffer.save()
    }

    pub fn save_buffer_force(&mut self, id: BufferId) -> Result<usize> {
        let buffer = self.buffer_mut(id)?;
        buffer.save_force()
    }

    pub fn save_buffer_as(&mut self, id: BufferId, path: &Path) -> Result<usize> {
        let written = self.buffer_mut(id)?.save_as(path)?;
        let base = self.buffer(id)?.name.clone();
        let unique = self.unique_buffer_name_except(&base, Some(id));
        self.buffer_mut(id)?.name = unique;
        Ok(written)
    }

    pub fn window_file_path(&self, window: WindowId) -> Option<PathBuf> {
        self.windows
            .get(window)
            .and_then(|w| self.buffers.get(w.buffer()))
            .and_then(|b| b.file.clone())
    }
}

fn content_area(size: (u16, u16), minibuffer_height: u16) -> Rect {
    Rect::new(0, 0, size.0, size.1.saturating_sub(minibuffer_height))
}

fn clamp_rect(rect: Rect, area: Rect) -> Rect {
    let w = rect.w.min(area.w);
    let h = rect.h.min(area.h);
    let x = rect.x.min(area.w.saturating_sub(w));
    let y = rect.y.min(area.h.saturating_sub(h));
    Rect::new(x, y, w, h)
}

fn vertical_start(buffer: &Buffer, start: CharPos, point: CharPos, rows: usize) -> CharPos {
    if rows == 0 {
        return start;
    }
    let start_line = buffer.char_line(start);
    let line = buffer.char_line(point);
    if line < start_line {
        buffer.line_bounds(line).0
    } else if line >= start_line + rows {
        buffer.line_bounds(line + 1 - rows).0
    } else {
        start
    }
}

/// Display width of the grapheme at `pos`; the cursor at end of line counts as
/// one cell so the caret stays on screen.
fn grapheme_width_at(buffer: &Buffer, pos: CharPos, tab_width: usize) -> usize {
    let next = buffer.next_boundary(pos);
    if next <= pos {
        return 1;
    }
    crate::grapheme::display_width_with_tabs(
        &buffer.rope().slice(pos.get()..next.get()).to_string(),
        tab_width,
    )
    .max(1)
}

/// Move `desired` left to the start of the grapheme containing it, so a wide
/// glyph is never cut in half at the left edge.
fn snap_hscroll(
    buffer: &Buffer,
    point: CharPos,
    desired: usize,
    column: usize,
    tab_width: usize,
) -> usize {
    if desired >= column {
        return desired;
    }
    let (line_start, _) = buffer.line_bounds(buffer.char_line(point));
    let mut pos = point;
    let mut col = column;
    while pos > line_start {
        if col <= desired {
            return col;
        }
        let prev = buffer.prev_boundary(pos);
        if prev >= pos {
            break;
        }
        let advance = {
            let text = buffer.rope().slice(prev.get()..pos.get()).to_string();
            if text == "\t" {
                tab_width
            } else {
                crate::grapheme::display_width_with_tabs(&text, tab_width)
            }
        };
        pos = prev;
        col = col.saturating_sub(advance);
    }
    if col <= desired { col } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_scratch_and_minibuffer_window() {
        let editor = Editor::new((80, 24));
        assert_eq!(editor.buffers.len(), 2);
        assert_eq!(editor.listed_buffer_ids().len(), 1);
        assert_eq!(editor.windows.len(), 2);
        assert_eq!(editor.current_buffer().name, "*scratch*");
        assert_eq!(editor.selected_window().rect().h, 23);
        assert_eq!(editor.minibuffer_height(), 1);
        assert_eq!(editor.minibuffer_window().rect(), Rect::new(0, 23, 80, 1));
        assert_eq!(
            editor.minibuffer_window().buffer(),
            editor.minibuffer_buffer_id()
        );
        assert!(editor.minibuffer_window().is_minibuffer());
    }

    #[test]
    fn minibuffer_height_shrinks_content_and_clamps_floating() {
        let mut editor = Editor::new((80, 24));
        let tiled = editor.selected_window_id();
        let buffer = editor.current_buffer_id();
        let floating = editor
            .open_float_window(buffer, Rect::new(0, 12, 10, 5), 1)
            .unwrap();
        assert_eq!(
            editor.window(tiled).unwrap().rect(),
            Rect::new(0, 0, 80, 23)
        );

        editor.set_minibuffer_height(8).unwrap();
        assert_eq!(editor.minibuffer_height(), 8);
        assert_eq!(editor.minibuffer_window().rect(), Rect::new(0, 16, 80, 8));
        assert_eq!(
            editor.window(tiled).unwrap().rect(),
            Rect::new(0, 0, 80, 16)
        );
        assert_eq!(
            editor.window(floating).unwrap().rect(),
            Rect::new(0, 11, 10, 5)
        );

        let mb = editor.minibuffer_window_id();
        assert!(matches!(
            editor.select_window(mb),
            Err(CoreError::MinibufferNotSelectable)
        ));
        assert!(matches!(
            editor.delete_window(mb),
            Err(CoreError::MinibufferNotDeletable)
        ));
        assert!(matches!(
            editor.set_window_buffer(mb, buffer),
            Err(CoreError::MinibufferBufferFixed)
        ));
        assert!(matches!(
            editor.kill_buffer(editor.minibuffer_buffer_id()),
            Err(CoreError::InternalBuffer)
        ));
        assert!(matches!(
            editor.set_minibuffer_height(0),
            Err(CoreError::MinibufferHeight { .. })
        ));
        assert!(matches!(
            editor.set_minibuffer_height(25),
            Err(CoreError::MinibufferHeight { .. })
        ));

        editor.set_minibuffer_height(1).unwrap();
        assert_eq!(editor.minibuffer_height(), 1);
        assert_eq!(
            editor.window(tiled).unwrap().rect(),
            Rect::new(0, 0, 80, 23)
        );
        assert_eq!(editor.minibuffer_window().rect(), Rect::new(0, 23, 80, 1));
    }

    #[test]
    fn minibuffer_buffer_tracks_prompt_input_state() {
        let mut editor = Editor::new((80, 24));
        assert_eq!(editor.minibuffer_state().unwrap(), None);
        assert_eq!(editor.minibuffer_content().unwrap(), "");

        editor.show_minibuffer("M-x ", "sav").unwrap();
        assert!(editor.minibuffer_active());
        assert_eq!(editor.minibuffer_content().unwrap(), "M-x sav");
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some(("M-x ".to_string(), "sav".to_string()))
        );
        let buffer = editor.buffer(editor.minibuffer_buffer_id()).unwrap();
        assert_eq!(buffer.overlays.items().len(), 2);

        editor.set_minibuffer_content("typed").unwrap();
        assert!(editor.minibuffer_active());
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some((String::new(), "typed".to_string()))
        );

        editor.hide_minibuffer().unwrap();
        assert!(!editor.minibuffer_active());
        assert_eq!(editor.minibuffer_state().unwrap(), None);
        assert_eq!(editor.minibuffer_content().unwrap(), "");
    }

    #[test]
    fn minibuffer_state_ignores_candidate_lines_and_count_prefix() {
        let mut editor = Editor::new((80, 24));
        editor
            .set_minibuffer_content("1/3    Pick: al\nalpha\nbeta")
            .unwrap();
        {
            let buffer = editor.buffer_mut(editor.minibuffer_buffer_id()).unwrap();
            buffer.overlays.add(
                CharPos::new(7),
                CharPos::new(13),
                FaceId::MINIBUFFER_PROMPT.0,
            );
        }
        editor.set_minibuffer_active(true);
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some(("Pick: ".to_string(), "al".to_string()))
        );

        editor.set_minibuffer_content("*/0    ").unwrap();
        {
            let buffer = editor.buffer_mut(editor.minibuffer_buffer_id()).unwrap();
            buffer.overlays.add(
                CharPos::new(7),
                CharPos::new(7),
                FaceId::MINIBUFFER_PROMPT.0,
            );
        }
        editor.set_minibuffer_active(true);
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some((String::new(), String::new()))
        );
    }

    #[test]
    fn minibuffer_state_reads_prompt_after_wrapped_count_prefix() {
        let mut editor = Editor::new((7, 24));
        editor
            .set_minibuffer_content("1/2    \nPick: \nalpha")
            .unwrap();
        {
            let buffer = editor.buffer_mut(editor.minibuffer_buffer_id()).unwrap();
            buffer
                .overlays
                .add(CharPos::ZERO, CharPos::new(20), FaceId::MINIBUFFER.0);
            buffer.overlays.add(
                CharPos::new(8),
                CharPos::new(15),
                FaceId::MINIBUFFER_PROMPT.0,
            );
        }
        editor.set_minibuffer_active(true);
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some(("Pick: ".to_string(), "alpha".to_string()))
        );
    }

    #[test]
    fn minibuffer_state_reads_wrapped_prompt_lines() {
        let mut editor = Editor::new((80, 24));
        let text = "1/1    LongPrompt\nRest: input";
        editor.set_minibuffer_content(text).unwrap();
        {
            let buffer = editor.buffer_mut(editor.minibuffer_buffer_id()).unwrap();
            buffer
                .overlays
                .add(CharPos::ZERO, CharPos::new(29), FaceId::MINIBUFFER.0);
            buffer.overlays.add(
                CharPos::new(7),
                CharPos::new(24),
                FaceId::MINIBUFFER_PROMPT.0,
            );
        }
        editor.set_minibuffer_active(true);
        assert_eq!(
            editor.minibuffer_state().unwrap(),
            Some(("LongPromptRest: ".to_string(), "input".to_string()))
        );
    }

    #[test]
    fn split_delete_and_other_window() {
        let mut editor = Editor::new((80, 24));
        let first = editor.selected_window_id();
        let second = editor.split_window(first, false).unwrap();
        assert_eq!(editor.windows.len(), 3);
        assert_eq!(editor.selected_frame().leaves(), vec![first, second]);
        assert_eq!(editor.selected_window_id(), second);
        editor.other_window().unwrap();
        assert_eq!(editor.selected_window_id(), first);
        editor.delete_window(second).unwrap();
        assert_eq!(editor.windows.len(), 2);
        assert_eq!(editor.selected_window_id(), first);
        assert!(editor.delete_window(first).is_err());
    }

    #[test]
    fn window_start_clamps_to_buffer_end() {
        let mut editor = Editor::new((80, 24));
        let window = editor.selected_window_id();
        editor
            .buffer_mut(editor.current_buffer_id())
            .unwrap()
            .set_text("one\ntwo\n")
            .unwrap();
        let end = editor.current_buffer().end();
        editor.set_window_start(window, CharPos::new(999)).unwrap();
        assert_eq!(editor.window(window).unwrap().start(), end);
    }

    #[test]
    fn window_start_marker_follows_edits_above_the_viewport() {
        let mut editor = Editor::new((80, 24));
        let buffer = editor.current_buffer_id();
        let window = editor.selected_window_id();
        let text: String = (0..40).map(|line| format!("line{line}\n")).collect();
        editor.buffers[buffer].set_text(&text).unwrap();
        let start = editor.buffers[buffer].line_bounds(29).0;
        editor.set_window_start(window, start).unwrap();
        editor.buffers[buffer]
            .insert(CharPos::ZERO, "NEW\n")
            .unwrap();
        let shifted = editor.resolved_window_start(window).unwrap();
        assert_eq!(editor.buffers[buffer].char_line(shifted), 30);
        editor.materialize_window_start(window).unwrap();
        assert_eq!(editor.window(window).unwrap().start(), shifted);
    }

    #[test]
    fn split_refuses_windows_that_cannot_hold_two_text_rows() {
        let mut editor = Editor::new((80, 7));
        let first = editor.selected_window_id();
        let second = editor.split_window(first, false).unwrap();
        assert_eq!(editor.window(second).unwrap().text_rows(), 2);
        assert!(matches!(
            editor.split_window(second, false),
            Err(CoreError::WindowTooSmall)
        ));

        let mut narrow = Editor::new((1, 24));
        let window = narrow.selected_window_id();
        assert!(matches!(
            narrow.split_window(window, true),
            Err(CoreError::WindowTooSmall)
        ));
    }

    #[test]
    fn kill_buffer_switches_windows() {
        let mut editor = Editor::new((80, 24));
        let other = editor.create_buffer("other");
        editor.focus_buffer(other).unwrap();
        assert_eq!(editor.selected_window().buffer(), other);
        editor.kill_buffer(other).unwrap();
        assert_eq!(editor.current_buffer().name, "*scratch*");
        assert_eq!(
            editor.selected_window().buffer(),
            editor.current_buffer_id()
        );
    }

    #[test]
    fn kill_buffer_without_a_shared_fallback_creates_scratch() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let first = editor.create_client_buffer(ClientId(1), " *client-1*");
        let second = editor.create_client_buffer(ClientId(2), " *client-2*");

        editor.kill_buffer_for(shared, Some(ClientId(2))).unwrap();

        assert_eq!(
            editor.selected_window().buffer(),
            editor.current_buffer_id()
        );
        assert_eq!(editor.current_buffer().name, "*scratch*");
        assert!(editor.has_buffer(first));
        assert!(editor.has_buffer(second));
        assert_eq!(editor.buffer_count(), 4);
    }

    #[test]
    fn kill_private_context_leaves_windows_alone() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");

        editor.kill_buffer_for(private, Some(ClientId(1))).unwrap();

        assert!(!editor.has_buffer(private));
        assert_eq!(editor.selected_window().buffer(), shared);
        assert_eq!(editor.buffer_count(), 2);
    }

    #[test]
    fn private_buffers_are_not_listed_or_found_by_name() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");

        assert_eq!(editor.listed_buffer_ids(), vec![shared]);
        assert_eq!(editor.find_buffer_by_name(" *client-1*"), None);
        assert!(editor.buffer_visible_to(private, Some(ClientId(1))));
        assert!(!editor.buffer_visible_to(private, Some(ClientId(2))));
        assert!(!editor.buffer_visible_to(private, None));
    }

    #[test]
    fn windows_reject_private_context_buffers() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let window = editor.selected_window_id();
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");

        assert!(matches!(
            editor.focus_buffer(private),
            Err(CoreError::PrivateBuffer)
        ));
        assert_eq!(editor.selected_window().buffer(), shared);
        assert!(matches!(
            editor.set_window_buffer(window, private),
            Err(CoreError::PrivateBuffer)
        ));
        assert_eq!(editor.window(window).unwrap().buffer(), shared);
    }

    #[test]
    fn kill_buffer_for_rejects_buffers_the_viewer_cannot_see() {
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");

        let error = editor
            .kill_buffer_for(private, Some(ClientId(2)))
            .unwrap_err();

        assert!(matches!(error, CoreError::NoSuchBuffer(_)));
        assert!(editor.has_buffer(private));
    }

    #[test]
    fn kill_buffer_keeps_a_shared_buffer_for_the_window() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();

        editor.kill_buffer_for(shared, Some(ClientId(1))).unwrap();

        assert!(!editor.has_buffer(shared));
        assert_eq!(editor.buffer_count(), 2);
        assert_eq!(
            editor.selected_window().buffer(),
            editor.current_buffer_id()
        );
        assert_eq!(editor.current_buffer().name, "*scratch*");
    }

    #[test]
    fn private_names_do_not_participate_in_shared_uniqueness() {
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(ClientId(1), "hidden-name");
        editor.buffer_mut(private).unwrap().name = "hidden-name".to_string();

        let shared = editor.create_buffer("hidden-name");

        assert_eq!(editor.buffer(shared).unwrap().name, "hidden-name");
        assert_eq!(editor.find_buffer_by_name("hidden-name"), Some(shared));
        editor.kill_buffer_for(shared, None).unwrap();

        editor.buffer_mut(private).unwrap().name = "*scratch*".to_string();
        let scratch = editor.current_buffer_id();
        editor.kill_buffer_for(scratch, Some(ClientId(1))).unwrap();
        let fallback = editor.current_buffer_id();
        assert_eq!(editor.buffer(fallback).unwrap().name, "*scratch*");
        assert_eq!(editor.find_buffer_by_name("*scratch*"), Some(fallback));
    }

    #[test]
    fn load_file_does_not_change_the_selected_buffer() {
        let dir = crate::test_support::dir("editor-load-background");
        let path = dir.join("background.txt");
        std::fs::write(&path, "background").unwrap();
        let mut editor = Editor::new((80, 24));
        let selected = editor.current_buffer_id();
        let loaded = editor.load_file(&path).unwrap();
        assert_eq!(editor.current_buffer_id(), selected);
        assert_eq!(editor.buffer(loaded).unwrap().text(), "background");
    }

    #[test]
    fn open_file_creates_a_shared_buffer_instead_of_reusing_a_private_context() {
        let dir = crate::test_support::dir("editor-private-file");
        let path = dir.join("notes.txt");
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");
        editor
            .buffer_mut(private)
            .unwrap()
            .set_text("secret")
            .unwrap();
        editor.save_buffer_as(private, &path).unwrap();

        let shared = editor.open_file(&path).unwrap();

        assert_ne!(shared, private);
        assert_eq!(
            editor.buffer(shared).unwrap().visibility,
            BufferVisibility::Shared
        );
        assert_eq!(editor.buffer(shared).unwrap().text(), "secret");
        assert_eq!(editor.current_buffer_id(), shared);
        assert_eq!(editor.buffer(private).unwrap().text(), "secret");
        assert!(editor.has_buffer(private));
    }

    #[test]
    fn load_file_ignores_private_context_visiting_the_same_path() {
        let dir = crate::test_support::dir("editor-private-load");
        let path = dir.join("notes.txt");
        std::fs::write(&path, "disk").unwrap();
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");
        editor.buffer_mut(private).unwrap().file = Some(path.clone());

        let loaded = editor.load_file(&path).unwrap();

        assert_ne!(loaded, private);
        assert_eq!(editor.buffer(loaded).unwrap().text(), "disk");
    }

    #[test]
    fn save_as_keeps_buffer_names_unique() {
        let dir = crate::test_support::dir("editor-save-as-unique");
        let first_dir = dir.join("one");
        let second_dir = dir.join("two");
        std::fs::create_dir(&first_dir).unwrap();
        std::fs::create_dir(&second_dir).unwrap();
        let first_file = first_dir.join("same.txt");
        let second_file = second_dir.join("same.txt");
        std::fs::write(&first_file, "one").unwrap();
        std::fs::write(&second_file, "two").unwrap();
        let mut editor = Editor::new((80, 24));
        let first = editor.open_file(&first_file).unwrap();
        let second = editor.open_file(&second_file).unwrap();
        assert_ne!(
            editor.buffer(first).unwrap().name,
            editor.buffer(second).unwrap().name
        );

        let target_dir = dir.join("elsewhere");
        std::fs::create_dir(&target_dir).unwrap();
        let target = target_dir.join("same.txt");
        editor.save_buffer_as(second, &target).unwrap();

        assert_eq!(editor.buffer(first).unwrap().name, "same.txt");
        assert_eq!(editor.buffer(second).unwrap().name, "same.txt<2>");
        assert_eq!(editor.buffer(second).unwrap().file, Some(target.clone()));
        assert_eq!(editor.find_buffer_by_name("same.txt"), Some(first));
        assert_eq!(editor.find_buffer_by_name("same.txt<2>"), Some(second));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "two");
    }

    #[test]
    fn renaming_keeps_buffer_names_unique() {
        let mut editor = Editor::new((80, 24));
        let first = editor.create_buffer("first");
        let second = editor.create_buffer("second");

        editor.rename_buffer(first, "same").unwrap();
        editor.rename_buffer(second, "same").unwrap();

        assert_eq!(editor.buffer(first).unwrap().name, "same");
        assert_eq!(editor.buffer(second).unwrap().name, "same<2>");
        assert_eq!(editor.find_buffer_by_name("same"), Some(first));
        assert_eq!(editor.find_buffer_by_name("same<2>"), Some(second));

        editor.rename_buffer(second, "same<2>").unwrap();
        assert_eq!(editor.buffer(second).unwrap().name, "same<2>");
    }

    #[test]
    fn scrolling_keeps_point_visible() {
        let mut editor = Editor::new((20, 6));
        let id = editor.current_buffer_id();
        let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
        editor.buffers[id].set_text(&text).unwrap();
        let len = editor.buffers[id].len();
        editor.buffers[id].set_point(CharPos::new(len));
        let window = editor.selected_window_id();
        editor.ensure_point_visible(window);
        let window = editor.window(window).unwrap();
        let start_line = editor.buffer(id).unwrap().char_line(window.start());
        let point_line = editor
            .buffer(id)
            .unwrap()
            .char_line(editor.buffers[id].point());
        assert!(point_line >= start_line);
        assert!(point_line < start_line + 4);
    }

    #[test]
    fn scrolling_preserves_the_point_column() {
        let mut editor = Editor::new((20, 6));
        let id = editor.current_buffer_id();
        let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
        editor.buffers[id].set_text(&text).unwrap();
        let start = editor.buffer(id).unwrap().line_bounds(10).0;
        let window = editor.selected_window_id();
        editor.set_window_start(window, start).unwrap();
        editor.buffers[id].set_point(CharPos::new(start.get() + 5));
        assert!(editor.scroll_window(window, 1, 2));
        let buffer = editor.buffer(id).unwrap();
        assert!(buffer.char_line(buffer.point()) > 10);
        assert_eq!(buffer.char_col(buffer.point()), 5);
    }

    #[test]
    fn follow_point_moves_only_the_vertical_start() {
        let mut editor = Editor::new((20, 6));
        let id = editor.current_buffer_id();
        let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
        editor.buffers[id].set_text(&text).unwrap();
        let len = editor.buffers[id].len();
        editor.buffers[id].set_point(CharPos::new(len));
        let window = editor.selected_window_id();
        editor.follow_point(window);
        let start_line = editor
            .buffer(id)
            .unwrap()
            .char_line(editor.buffer(id).unwrap().point());
        let window_start = editor.window(window).unwrap().start();
        assert_eq!(
            editor.buffer(id).unwrap().char_line(window_start),
            start_line - 3
        );
        assert_eq!(editor.window(window).unwrap().hscroll(), CellPos::ZERO);
    }

    #[test]
    fn visible_range_covers_the_window_lines() {
        let mut editor = Editor::new((20, 6));
        let id = editor.current_buffer_id();
        let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
        editor.buffers[id].set_text(&text).unwrap();
        let window = editor.selected_window_id();
        let start = editor.buffer(id).unwrap().line_bounds(10).0;
        editor.set_window_start(window, start).unwrap();
        let (range_start, range_end) = editor.visible_range(window).unwrap();
        assert_eq!(range_start, start);
        assert_eq!(range_end, editor.buffer(id).unwrap().line_bounds(14).0);
    }

    #[test]
    fn floating_window_survives_relayout_and_does_not_join_the_tree() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let tiled = editor.selected_window_id();
        let rect = Rect::new(5, 2, 20, 3);
        let floating = editor.open_float_window(shared, rect, 7).unwrap();
        assert_eq!(editor.window(floating).unwrap().rect(), rect);
        assert_eq!(editor.selected_frame().floating(), &[floating]);
        assert!(!editor.selected_frame().leaves().contains(&floating));

        editor.split_window(tiled, false).unwrap();
        editor.relayout();

        assert_eq!(editor.window(floating).unwrap().rect(), rect);
        assert!(!editor.selected_frame().leaves().contains(&floating));
    }

    #[test]
    fn floating_rect_is_clamped_on_resize() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let floating = editor
            .open_float_window(shared, Rect::new(60, 10, 18, 10), 3)
            .unwrap();
        editor.resize(40, 12);
        assert_eq!(
            editor.window(floating).unwrap().rect(),
            Rect::new(22, 1, 18, 10)
        );
        let tiled = editor.selected_window_id();
        assert_eq!(
            editor.window(tiled).unwrap().rect(),
            Rect::new(0, 0, 40, 11)
        );

        editor.resize(80, 24);
        assert_eq!(
            editor.window(floating).unwrap().rect(),
            Rect::new(22, 1, 18, 10)
        );
        assert_eq!(
            editor.window(tiled).unwrap().rect(),
            Rect::new(0, 0, 80, 23)
        );
    }

    #[test]
    fn closing_floating_window_leaves_tiled_layout_untouched() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let first = editor.selected_window_id();
        let second = editor.split_window(first, false).unwrap();
        editor.relayout();
        let leaves_before = editor.selected_frame().leaves();
        let rects: Vec<Rect> = leaves_before
            .iter()
            .map(|id| editor.window(*id).unwrap().rect())
            .collect();
        let floating = editor
            .open_float_window(shared, Rect::new(3, 3, 10, 2), 1)
            .unwrap();

        editor.close_float_window(floating).unwrap();

        assert_eq!(editor.selected_frame().leaves(), leaves_before);
        assert_eq!(editor.selected_window_id(), second);
        assert!(editor.selected_frame().floating().is_empty());
        assert!(!editor.has_window(floating));
        for (id, rect) in leaves_before.iter().zip(rects) {
            assert_eq!(editor.window(*id).unwrap().rect(), rect);
        }
    }

    #[test]
    fn deleting_last_tiled_window_still_reports_last_window_with_floating_open() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let tiled = editor.selected_window_id();
        let floating = editor
            .open_float_window(shared, Rect::new(1, 1, 10, 2), 1)
            .unwrap();
        assert!(matches!(
            editor.delete_window(tiled),
            Err(CoreError::LastWindow)
        ));
        assert!(editor.has_window(tiled));
        assert!(editor.has_window(floating));
    }

    #[test]
    fn floating_window_cannot_be_selected() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let tiled = editor.selected_window_id();
        let floating = editor
            .open_float_window(shared, Rect::new(1, 1, 10, 2), 1)
            .unwrap();
        assert!(matches!(
            editor.select_window(floating),
            Err(CoreError::FloatingNotSelectable)
        ));
        assert_eq!(editor.selected_window_id(), tiled);
    }

    #[test]
    fn floating_window_rejects_private_buffers() {
        let mut editor = Editor::new((80, 24));
        let private = editor.create_client_buffer(ClientId(1), " *client-1*");
        assert!(matches!(
            editor.open_float_window(private, Rect::new(1, 1, 5, 2), 1),
            Err(CoreError::PrivateBuffer)
        ));
        assert!(editor.selected_frame().floating().is_empty());
    }

    #[test]
    fn floating_window_operations_validate_target_and_rect() {
        let mut editor = Editor::new((80, 24));
        let shared = editor.current_buffer_id();
        let tiled = editor.selected_window_id();
        assert!(matches!(
            editor.move_float_window(tiled, Rect::new(0, 0, 5, 2)),
            Err(CoreError::WindowNotFloating)
        ));
        assert!(matches!(
            editor.close_float_window(tiled),
            Err(CoreError::WindowNotFloating)
        ));
        assert!(matches!(
            editor.open_float_window(shared, Rect::new(70, 0, 20, 2), 1),
            Err(CoreError::FloatingRectOutsideFrame { .. })
        ));
        assert!(matches!(
            editor.open_float_window(shared, Rect::new(0, 0, 0, 2), 1),
            Err(CoreError::EmptyFloatingRect)
        ));
        let floating = editor
            .open_float_window(shared, Rect::new(1, 1, 8, 2), 1)
            .unwrap();
        editor
            .move_float_window(floating, Rect::new(4, 5, 8, 3))
            .unwrap();
        assert_eq!(
            editor.window(floating).unwrap().rect(),
            Rect::new(4, 5, 8, 3)
        );
        assert!(matches!(
            editor.move_float_window(floating, Rect::new(75, 0, 8, 2)),
            Err(CoreError::FloatingRectOutsideFrame { .. })
        ));
    }
}
