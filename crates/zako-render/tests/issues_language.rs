//! Regression tests for open language/rendering issues.

use std::time::{Duration, Instant};

use zako_core::Editor;
use zako_core::face::FaceId;
use zako_core::pos::CharPos;
use zako_render::build_frame;

#[test]
fn issue_53_many_overlays_meet_the_frame_budget() {
    let mut editor = Editor::new((120, 100));
    let id = editor.create_buffer("overlay-heavy");
    let line = "the quick brown fox jumps over the lazy dog\n";
    let line_width = line.chars().count();
    let line_count = 2000;
    editor
        .buffer_mut(id)
        .unwrap()
        .set_text(&line.repeat(line_count))
        .unwrap();
    editor.focus_buffer(id).unwrap();

    let overlays = 100_000;
    {
        let buffer = editor.buffer_mut(id).unwrap();
        for index in 0..overlays {
            let start = (index % line_count) * line_width;
            buffer
                .overlays
                .add(CharPos::new(start), CharPos::new(start + 1), FaceId(1).0);
        }
    }

    let _ = build_frame(&editor);
    let frames = 5;
    let start = Instant::now();
    for _ in 0..frames {
        std::hint::black_box(build_frame(&editor));
    }
    let per_frame = start.elapsed() / frames;

    assert!(
        per_frame < Duration::from_millis(16),
        "{overlays} overlays took {per_frame:?} per frame, budget is 16ms"
    );
}
