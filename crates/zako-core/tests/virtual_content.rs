//! Regression tests for virtual-content behavior promised by
//! `docs/virtual-content.md`.

use zako_core::virtuals::{SpanSpec, VirtualAccess};
use zako_core::{Buffer, CharPos, CharRange, Region, SourcePos, TextEdit, VirtualSet};

fn readonly() -> VirtualAccess {
    VirtualAccess::ReadOnly { enterable: true }
}

#[test]
fn failed_replace_between_empty_spans_is_atomic() {
    let mut buffer = Buffer::from_text("t", "abc");
    buffer
        .add_replace_span(SourcePos::new(1), SourcePos::new(2), "", None, readonly())
        .expect("pure fold");
    let before = (buffer.text(), buffer.source_text(), buffer.spans.len());

    let result =
        buffer.add_replace_span(SourcePos::new(0), SourcePos::new(1), "Q", None, readonly());

    assert!(result.is_err(), "the new range starts on an empty span");
    assert_eq!(
        (buffer.text(), buffer.source_text(), buffer.spans.len()),
        before,
        "a failed provider replace must leave display, source and spans untouched"
    );
    assert!(!buffer.modified);
}

#[test]
fn real_line_bounds_stay_ordered_when_the_line_is_all_virtual() {
    let mut buffer = Buffer::from_text("t", "XY\n");
    buffer
        .add_replace_span(SourcePos::new(0), SourcePos::new(2), "XY", None, readonly())
        .expect("replace span");

    let (start, end) = buffer
        .region_line_bounds(CharPos::new(2), Region::Real)
        .expect("real line bounds");

    assert!(
        start <= end,
        "start {start:?} must not be after end {end:?}"
    );
    assert!(end <= CharPos::new(buffer.len()));
}

#[test]
fn source_insertion_after_a_pure_fold_stays_after_the_hidden_text() {
    let mut buffer = Buffer::from_text("t", "abc");
    buffer
        .add_replace_span(SourcePos::new(1), SourcePos::new(3), "", None, readonly())
        .expect("pure fold");
    assert_eq!(buffer.text(), "a");
    assert_eq!(buffer.source_text(), "abc");

    let range = buffer
        .display_range_of_source(SourcePos::new(3), SourcePos::new(3))
        .expect("insertion point");
    buffer
        .apply_edits(&[TextEdit {
            range,
            text: "X".to_string(),
        }])
        .expect("apply edits");

    assert_eq!(
        buffer.source_text(),
        "abcX",
        "an LSP insertion at the end of hidden text must follow it"
    );

    buffer.undo().expect("undo").expect("an undo group");
    assert_eq!(buffer.source_text(), "abc");
    assert_eq!(buffer.text(), "a");
    assert_eq!(buffer.spans.len(), 1, "the fold survives undo");
}

#[test]
fn emptied_insert_span_is_an_invisible_undo_tombstone() {
    let mut buffer = Buffer::from_text("t", "abcd");
    let span = buffer
        .add_insert_span(CharPos::new(2), "XY", None, VirtualAccess::Editable)
        .expect("insert span");

    buffer
        .delete_region(CharPos::new(2), CharPos::new(4), Region::Virtual(span))
        .expect("delete the span text");

    assert!(buffer.spans.is_empty(), "an emptied Insert is not visible");
    assert_eq!(buffer.spans.len(), 0);
    assert!(buffer.spans.get(span).is_some(), "undo can still reach it");

    buffer.undo().expect("undo").expect("an undo group");
    assert_eq!(buffer.text(), "abXYcd");
    assert_eq!(buffer.spans.len(), 1);
}

#[test]
fn lsp_edit_covering_an_insert_span_removes_the_span() {
    let mut buffer = Buffer::from_text("t", "abXYcd");
    buffer
        .add_insert_span(
            CharPos::new(2),
            "XY",
            None,
            VirtualAccess::ReadOnly { enterable: false },
        )
        .expect("insert span");
    let range = buffer
        .display_range_of_source(SourcePos::new(0), SourcePos::new(4))
        .expect("display range");

    buffer
        .apply_edits(&[TextEdit {
            range,
            text: "Q".to_string(),
        }])
        .expect("apply edits");

    assert_eq!(buffer.text(), "Qcd");
    assert_eq!(buffer.source_text(), "Qcd");
    assert!(
        buffer.spans.is_empty(),
        "the covered Insert span must not survive as an empty ghost"
    );
}

#[test]
fn an_empty_span_allows_a_neighbour_starting_at_its_gap() {
    let mut spans = VirtualSet::default();
    spans
        .add(
            SpanSpec::replace(
                CharRange::new(CharPos::new(1), CharPos::new(1)),
                "x",
                None,
                VirtualAccess::ReadOnly { enterable: true },
            ),
            2,
        )
        .expect("empty replace");
    spans
        .add(
            SpanSpec::insert(
                CharRange::new(CharPos::new(1), CharPos::new(2)),
                None,
                VirtualAccess::ReadOnly { enterable: false },
            ),
            2,
        )
        .expect("adjacent spans are allowed");
}

#[test]
fn a_replace_that_hides_and_shows_nothing_is_rejected() {
    let mut buffer = Buffer::from_text("t", "ac");
    let result =
        buffer.add_replace_span(SourcePos::new(1), SourcePos::new(1), "", None, readonly());

    assert!(
        result.is_err(),
        "a zero-width Replace with empty hidden text is not a fold"
    );
    assert_eq!(buffer.spans.len(), 0);
}

#[test]
fn failed_replace_does_not_lose_an_absorbed_insert_span() {
    let mut buffer = Buffer::from_text("t", "abc");
    let hint = buffer
        .add_insert_span(
            CharPos::new(1),
            "H",
            None,
            VirtualAccess::ReadOnly { enterable: false },
        )
        .expect("insert span");
    buffer
        .add_replace_span(SourcePos::new(2), SourcePos::new(3), "", None, readonly())
        .expect("empty replace over c");
    assert_eq!(buffer.text(), "aHb");
    let before = (buffer.text(), buffer.source_text(), buffer.spans.len());

    let result =
        buffer.add_replace_span(SourcePos::new(0), SourcePos::new(3), "Q", None, readonly());

    assert!(result.is_err(), "the new range ends on an empty span");
    assert_eq!(
        (buffer.text(), buffer.source_text(), buffer.spans.len()),
        before,
        "the absorbed Insert span must be restored when the replace fails"
    );
    assert!(buffer.spans.get(hint).is_some(), "hint must survive");
}

#[test]
fn growing_one_of_two_collapsed_replaces_keeps_spans_sorted() {
    let mut buffer = Buffer::from_text("t", "abcdefg");
    let first = buffer
        .add_replace_span(
            SourcePos::new(3),
            SourcePos::new(3),
            "X",
            None,
            VirtualAccess::Editable,
        )
        .expect("first replace");
    buffer
        .add_replace_span(
            SourcePos::new(2),
            SourcePos::new(2),
            "X",
            None,
            VirtualAccess::Editable,
        )
        .expect("second replace");
    buffer
        .delete(CharPos::new(2), CharPos::new(7))
        .expect("delete between spans");
    assert_eq!(
        buffer.set_point_region(CharPos::new(2), Region::Virtual(first)),
        CharPos::new(2)
    );

    buffer
        .insert_region(CharPos::new(2), "Z", Region::Virtual(first))
        .expect("grow empty replace");

    assert_eq!(buffer.text(), "abZfg");
    assert_eq!(buffer.source_text(), "abfg");
    assert!(buffer.spans.first_overlap().is_none());
    let spans: Vec<_> = buffer.spans.iter().collect();
    assert!(
        spans
            .windows(2)
            .all(|pair| pair[0].range.start <= pair[1].range.start)
    );
}

#[test]
fn collapsed_replace_spans_keep_hidden_source_order_and_source_flags() {
    let mut buffer = Buffer::from_text("t", "abcd");
    buffer.modified = false;
    let first = buffer
        .add_replace_span(
            SourcePos::new(1),
            SourcePos::new(2),
            "X",
            None,
            VirtualAccess::Editable,
        )
        .expect("first replace");
    let second = buffer
        .add_replace_span(
            SourcePos::new(2),
            SourcePos::new(3),
            "Y",
            None,
            VirtualAccess::Editable,
        )
        .expect("second replace");
    buffer
        .delete(CharPos::new(1), CharPos::new(3))
        .expect("collapse replaces");
    assert_eq!(buffer.source_text(), "abcd");
    let source_version = buffer.source_version;
    let modified = buffer.modified;

    buffer
        .insert_region(CharPos::new(1), "Q", Region::Virtual(second))
        .expect("grow collapsed replace");

    assert_eq!(buffer.text(), "aQd");
    assert_eq!(buffer.source_text(), "abcd");
    assert_eq!(buffer.source_version, source_version);
    assert_eq!(buffer.modified, modified);
    assert_eq!(
        buffer.span(first).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(1))
    );
    assert_eq!(
        buffer.span(second).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(2))
    );

    let mut buffer = Buffer::from_text("t", "abcdef");
    let first = buffer
        .add_replace_span(
            SourcePos::new(1),
            SourcePos::new(2),
            "X",
            None,
            VirtualAccess::Editable,
        )
        .expect("first replace");
    let second = buffer
        .add_replace_span(
            SourcePos::new(3),
            SourcePos::new(4),
            "Y",
            None,
            VirtualAccess::Editable,
        )
        .expect("second replace");
    buffer
        .delete(CharPos::new(1), CharPos::new(4))
        .expect("delete through collapsed gap");
    assert_eq!(buffer.source_text(), "abdef");
    let source_version = buffer.source_version;
    let modified = buffer.modified;

    buffer
        .insert_region(CharPos::new(1), "Q", Region::Virtual(second))
        .expect("grow second replace");

    assert_eq!(buffer.text(), "aQef");
    assert_eq!(buffer.source_text(), "abdef");
    assert_eq!(buffer.source_version, source_version);
    assert_eq!(buffer.modified, modified);
    assert_eq!(
        buffer.span(first).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(1))
    );
    assert_eq!(
        buffer.span(second).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(2))
    );
}

#[test]
fn adjacent_insert_gaps_are_editable_real_positions() {
    let mut buffer = Buffer::from_text("t", "abcd");
    let x = buffer
        .add_insert_span(
            CharPos::new(1),
            "X",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("X span");
    let y = buffer
        .add_insert_span(
            CharPos::new(2),
            "Y",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("Y span");
    assert_eq!(buffer.text(), "aXYbcd");
    assert_eq!(buffer.source_text(), "abcd");
    assert_eq!(buffer.set_point(CharPos::new(2)), CharPos::new(2));
    assert_eq!(buffer.point_region(), Region::Real);

    buffer
        .insert_region(CharPos::new(0), "Z", Region::Real)
        .expect("editing elsewhere with point at an insert gap");
    assert_eq!(buffer.text(), "ZaXYbcd");
    assert_eq!(buffer.source_text(), "Zabcd");
    assert!(buffer.spans.get(x).is_some());
    assert!(buffer.spans.get(y).is_some());

    let mut buffer = Buffer::from_text("t", "abcd");
    let x = buffer
        .add_insert_span(
            CharPos::new(1),
            "X",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("X span");
    let y = buffer
        .add_insert_span(
            CharPos::new(2),
            "Y",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("Y span");
    buffer.set_point(CharPos::new(2));
    buffer
        .insert_region(CharPos::new(2), "Q", Region::Real)
        .expect("real insert between adjacent insert spans");
    assert_eq!(buffer.text(), "aXQYbcd");
    assert_eq!(buffer.source_text(), "aQbcd");
    assert_eq!(
        buffer.span(x).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(2))
    );
    assert_eq!(
        buffer.span(y).unwrap().range,
        CharRange::new(CharPos::new(3), CharPos::new(4))
    );

    buffer.undo().expect("undo").expect("undo group");
    assert_eq!(buffer.text(), "aXYbcd");
    assert_eq!(buffer.source_text(), "abcd");
    assert_eq!(
        buffer.span(y).unwrap().range,
        CharRange::new(CharPos::new(2), CharPos::new(3))
    );
    buffer.redo().expect("redo").expect("redo group");
    assert_eq!(buffer.text(), "aXQYbcd");
    assert_eq!(buffer.source_text(), "aQbcd");
    assert_eq!(
        buffer.span(y).unwrap().range,
        CharRange::new(CharPos::new(3), CharPos::new(4))
    );
}

#[test]
fn real_delete_between_two_insert_spans_roundtrips() {
    let mut buffer = Buffer::from_text("t", "abc");
    let x = buffer
        .add_insert_span(
            CharPos::new(1),
            "X",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("X span");
    let y = buffer
        .add_insert_span(
            CharPos::new(3),
            "Y",
            None,
            VirtualAccess::ReadOnly { enterable: true },
        )
        .expect("Y span");
    assert_eq!(buffer.text(), "aXbYc");
    assert_eq!(buffer.source_text(), "abc");

    buffer
        .delete_region(CharPos::new(2), CharPos::new(3), Region::Real)
        .expect("delete real text between inserts");
    assert_eq!(buffer.text(), "aXYc");
    assert_eq!(buffer.source_text(), "ac");
    assert_eq!(
        buffer.span(x).unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(2))
    );
    assert_eq!(
        buffer.span(y).unwrap().range,
        CharRange::new(CharPos::new(2), CharPos::new(3))
    );

    buffer.undo().expect("undo").expect("undo group");
    assert_eq!(buffer.text(), "aXbYc");
    assert_eq!(buffer.source_text(), "abc");
    assert_eq!(
        buffer.span(y).unwrap().range,
        CharRange::new(CharPos::new(3), CharPos::new(4))
    );

    buffer.redo().expect("redo").expect("redo group");
    assert_eq!(buffer.text(), "aXYc");
    assert_eq!(buffer.source_text(), "ac");
}

#[test]
fn raw_delete_around_a_fold_preserves_hidden_source_and_undo() {
    let mut buffer = Buffer::from_text("t", "abc");
    buffer
        .add_replace_span(SourcePos::new(1), SourcePos::new(2), "", None, readonly())
        .expect("fold b");
    assert_eq!(buffer.text(), "ac");

    assert_eq!(
        buffer.delete(CharPos::new(0), CharPos::new(2)).unwrap(),
        "ac"
    );
    assert_eq!(buffer.text(), "");
    assert_eq!(buffer.source_text(), "b");
    assert_eq!(buffer.spans.len(), 1);

    buffer.undo().unwrap().unwrap();
    assert_eq!(buffer.text(), "ac");
    assert_eq!(buffer.source_text(), "abc");
    assert_eq!(
        buffer.spans.iter().next().unwrap().range,
        CharRange::new(CharPos::new(1), CharPos::new(1))
    );
}

#[test]
fn exact_delete_keeps_a_trailing_pure_fold() {
    let mut buffer = Buffer::from_text("t", "(a)(b)");
    buffer
        .add_replace_span(SourcePos::new(3), SourcePos::new(6), "", None, readonly())
        .expect("fold second sexp");
    assert_eq!(buffer.text(), "(a)");
    assert_eq!(buffer.source_text(), "(a)(b)");

    buffer
        .delete_region_exact(CharPos::new(0), CharPos::new(3), Region::Real)
        .expect("delete real sexp");
    assert_eq!(buffer.text(), "");
    assert_eq!(buffer.source_text(), "(b)");
    assert_eq!(buffer.spans.len(), 1);

    buffer.undo().expect("undo").expect("undo group");
    assert_eq!(buffer.text(), "(a)");
    assert_eq!(buffer.source_text(), "(a)(b)");
    assert_eq!(buffer.spans.len(), 1);
    assert_eq!(
        buffer.spans.iter().next().unwrap().range,
        CharRange::new(CharPos::new(3), CharPos::new(3))
    );
}

#[test]
fn set_text_success_clears_editing_state() {
    use zako_core::marker::InsertionType;

    let mut buffer = Buffer::from_text("t", "abc");
    let span = buffer
        .add_insert_span(CharPos::new(1), "XY", None, VirtualAccess::Editable)
        .expect("insert span");
    buffer.set_point_region(CharPos::new(2), Region::Virtual(span));
    buffer.set_mark(CharPos::new(1));
    let marker = buffer.add_marker(CharPos::new(2), InsertionType::Before);
    buffer.overlays.add(CharPos::new(0), CharPos::new(1), 1);
    buffer.insert(CharPos::new(0), "z").expect("source edit");
    assert!(buffer.modified);
    assert!(buffer.can_undo());

    buffer.set_text("fresh").expect("set text");
    assert_eq!(buffer.text(), "fresh");
    assert_eq!(buffer.source_text(), "fresh");
    assert_eq!(buffer.point(), CharPos::ZERO);
    assert_eq!(buffer.point_region(), Region::Real);
    assert_eq!(buffer.mark(), None);
    assert_eq!(buffer.markers.get(marker), None);
    assert!(buffer.overlays.items().is_empty());
    assert_eq!(buffer.spans.len(), 0);
    assert!(!buffer.can_undo());
    assert!(!buffer.can_redo());
    assert!(!buffer.modified);
    assert!(buffer.undo().unwrap().is_none());
}

#[test]
fn replace_before_a_longer_following_insert_shifts_the_insert() {
    let mut buffer = Buffer::from_text("t", "ab");
    let insert = buffer
        .add_insert_span(
            CharPos::new(1),
            "X",
            None,
            VirtualAccess::ReadOnly { enterable: false },
        )
        .expect("insert span");
    let source_version = buffer.source_version;
    let replace = buffer
        .add_replace_span(
            SourcePos::new(0),
            SourcePos::new(1),
            "LONG",
            None,
            VirtualAccess::ReadOnly { enterable: false },
        )
        .expect("replace before insert");
    assert_eq!(buffer.text(), "LONGXb");
    assert_eq!(buffer.source_text(), "ab");
    assert_eq!(
        buffer.span(replace).unwrap().range,
        CharRange::new(CharPos::new(0), CharPos::new(4))
    );
    assert_eq!(
        buffer.span(insert).unwrap().range,
        CharRange::new(CharPos::new(4), CharPos::new(5))
    );
    assert_eq!(buffer.source_version, source_version);
    assert!(!buffer.modified);
}
