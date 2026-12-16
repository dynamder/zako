//! Regression tests for open language/rendering issues.

use std::time::{Duration, Instant};

use zako_core::Editor;
use zako_core::Region;
use zako_core::face::FaceId;
use zako_core::ids::BufferId;
use zako_core::pos::CharPos;
use zako_render::build_frame;

fn frame_budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(50)
    } else {
        Duration::from_millis(16)
    }
}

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
    let budget = frame_budget();

    assert!(
        per_frame < budget,
        "{overlays} overlays took {per_frame:?} per frame, budget is {budget:?}"
    );
}

fn line_editor(line_count: usize) -> (Editor, BufferId, usize) {
    let mut editor = Editor::new((120, 100));
    let id = editor.create_buffer("overlay-budget");
    let line = "the quick brown fox jumps over the lazy dog\n";
    let width = line.chars().count();
    editor
        .buffer_mut(id)
        .unwrap()
        .set_text(&line.repeat(line_count))
        .unwrap();
    editor.focus_buffer(id).unwrap();
    (editor, id, width)
}

fn single_frame(editor: &Editor) -> Duration {
    let start = Instant::now();
    std::hint::black_box(build_frame(editor));
    start.elapsed()
}

#[test]
fn issue_53_overlay_cold_and_dense_frames_meet_the_budget() {
    let budget = frame_budget();

    let (mut editor, id, width) = line_editor(2000);
    {
        let buffer = editor.buffer_mut(id).unwrap();
        for index in 0..100_000 {
            let start = (index % 2000) * width;
            buffer
                .overlays
                .add(CharPos::new(start), CharPos::new(start + 1), FaceId(1).0);
        }
    }
    let cold = single_frame(&editor);
    assert!(cold < budget, "sparse cold frame took {cold:?}");
    {
        let buffer = editor.buffer_mut(id).unwrap();
        buffer
            .overlays
            .add(CharPos::new(0), CharPos::new(1), FaceId(1).0);
    }
    let after_add = single_frame(&editor);
    assert!(
        after_add < budget,
        "frame after overlay add took {after_add:?}"
    );
    {
        let buffer = editor.buffer_mut(id).unwrap();
        buffer
            .insert_region(CharPos::new(0), "x", Region::Real)
            .unwrap();
    }
    let after_edit = single_frame(&editor);
    assert!(
        after_edit < budget,
        "frame after text edit took {after_edit:?}"
    );

    let (mut editor, id, width) = line_editor(2000);
    {
        let buffer = editor.buffer_mut(id).unwrap();
        for index in 0..100_000 {
            let start = (index % 100) * width;
            buffer
                .overlays
                .add(CharPos::new(start), CharPos::new(start + 1), FaceId(1).0);
        }
    }
    let cold = single_frame(&editor);
    assert!(cold < budget, "dense visible cold frame took {cold:?}");
    let warm = single_frame(&editor);
    assert!(warm < budget, "dense visible warm frame took {warm:?}");

    let (mut editor, id, _width) = line_editor(2000);
    {
        let buffer = editor.buffer_mut(id).unwrap();
        for index in 0..100_000 {
            let start = index % 20;
            buffer
                .overlays
                .add(CharPos::new(start), CharPos::new(start + 1), FaceId(1).0);
        }
    }
    let cold = single_frame(&editor);
    assert!(cold < budget, "single-line cold frame took {cold:?}");
    let warm = single_frame(&editor);
    assert!(warm < budget, "single-line warm frame took {warm:?}");

    let (mut editor, id, _width) = line_editor(2000);
    let total = editor.buffer(id).unwrap().len();
    {
        let buffer = editor.buffer_mut(id).unwrap();
        for _ in 0..10_000 {
            buffer
                .overlays
                .add(CharPos::new(0), CharPos::new(total), FaceId(1).0);
        }
    }
    let cold = single_frame(&editor);
    assert!(
        cold < budget,
        "full-buffer overlay cold frame took {cold:?}"
    );
}
