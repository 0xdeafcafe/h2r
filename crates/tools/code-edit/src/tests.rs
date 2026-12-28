use crate::{Buffer, FindOptions, Motion, Selection};

fn span(anchor: usize, head: usize) -> Selection {
    Selection { anchor, head }
}

#[test]
fn owner_steps_a_shared_edit_without_losing_local_history() {
    let mut buffer = Buffer::new("hall");
    buffer.jump(4);
    assert!(buffer.insert(" left"));
    assert!(buffer.edit_many(vec![(0..4, "court".into())]));
    buffer.own_last_edit(42);
    assert!(buffer.insert("!"));
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "court left");
    assert!(!buffer.can_undo());
    assert!(buffer.owner_steps(true) && !buffer.owner_steps(false));
    assert!(!buffer.step_owned_edit(41, true));

    assert!(buffer.step_owned_edit(42, true));
    assert_eq!(buffer.text(), "hall left");
    assert!(!buffer.owner_steps(true) && buffer.owner_steps(false));
    assert!(!buffer.redo());
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "hall");
    assert!(buffer.redo());
    assert!(buffer.step_owned_edit(42, false));
    assert_eq!(buffer.text(), "court left");
    assert!(buffer.redo());
    assert_eq!(buffer.text(), "court left!");
}

#[test]
fn edits_use_utf8_bytes_and_reject_invalid_or_overlapping_batches() {
    let mut buffer = Buffer::new("one café 🌊\nβ two");
    let original = buffer.text().to_owned();
    assert!(!buffer.edit_many(vec![(0..3, "new".into()), (10..11, "bad".into())]));
    assert!(!buffer.edit_many(vec![(0..3, "new".into()), (2..4, "bad".into())]));
    assert_eq!(buffer.text(), original);
    assert_eq!(buffer.revision(), 0);

    buffer.set_cursors(vec![span(14, 10), span(0, 3)]);
    assert!(buffer.insert("ü"));
    assert_eq!(buffer.text(), "ü café ü\nβ two");
    assert_eq!(buffer.cursors(), &[Selection::at(11), Selection::at(2)]);
    assert_eq!(buffer.line(0), "ü café ü");
    assert_eq!(buffer.line(1), "β two");
    assert_eq!(buffer.line_of(12), 1);
    assert!(buffer.undo());
    assert_eq!(buffer.text(), original);
    assert_eq!(buffer.cursors(), &[span(14, 10), span(0, 3)]);
    assert!(buffer.redo());
    assert_eq!(buffer.text(), "ü café ü\nβ two");
    assert_eq!(buffer.cursors(), &[Selection::at(11), Selection::at(2)]);
}

#[test]
fn typing_groups_follow_time_and_selection_changes() {
    let mut buffer = Buffer::default();
    buffer.type_text("é", &[], 10);
    buffer.type_text("x", &[], 300);
    buffer.type_text("y", &[], 1_100);
    assert_eq!(buffer.text(), "éxy");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "éx");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "");
    assert!(!buffer.can_undo());
    assert!(buffer.redo());
    assert!(buffer.redo());
    buffer.jump(0);
    buffer.type_text("z", &[], 1_110);
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "éxy");
    assert!(buffer.undo());
    buffer.insert("fresh");
    assert!(!buffer.can_redo());
    assert!(buffer.sync("fresh text"));
    assert_eq!(buffer.text(), "fresh text");
    assert!(!buffer.can_undo());
    assert!(!buffer.sync("fresh text"));
}

#[test]
fn marks_follow_edits_and_restore_through_deleted_text() {
    let mut buffer = Buffer::new("abc\ndef\n");
    buffer.mark(1, 2);
    buffer.mark(2, 4);
    buffer.replace(1..3, "!");
    assert_eq!(buffer.mark_offset(1), Some(2));
    assert_eq!(buffer.mark_offset(2), Some(3));
    buffer.replace(0..3, "");
    assert_eq!(buffer.mark_offset(1), Some(0));
    assert!(buffer.undo());
    assert_eq!(buffer.mark_offset(1), Some(2));
    assert_eq!(buffer.mark_offset(2), Some(3));
    buffer.sync("Xab!\ndef\n");
    assert_eq!(buffer.mark_offset(1), Some(4));
    assert_eq!(buffer.remove_mark(2), Some(5));
    assert_eq!(buffer.mark_offset(2), None);
}

#[test]
fn nested_folds_skip_hidden_rows_and_keep_their_anchors_on_edits() {
    let mut buffer = Buffer::new("{\n  [\n    a\n  ]\n}\nlast\n");
    let outer = 0..buffer.line_start(5);
    let inner = buffer.line_start(1) + 2..buffer.line_start(4);
    buffer.set_folds(vec![outer, inner]);
    assert!(buffer.is_foldable(0));
    assert!(buffer.toggle_fold(1));
    assert_eq!(buffer.visible_lines(), [0, 1, 4, 5, 6]);
    assert!(buffer.toggle_fold(0));
    assert_eq!(buffer.visible_lines(), [0, 5, 6]);
    buffer.move_cursors(Motion::Down, false);
    assert_eq!(buffer.line_of(buffer.primary().head), 5);
    buffer.replace(0..0, "title\n");
    buffer.set_folds(vec![
        6..buffer.line_start(6),
        buffer.line_start(2) + 2..buffer.line_start(5),
    ]);
    assert!(buffer.is_folded(1));
    assert!(buffer.is_folded(2));
    assert!(buffer.reveal(3));
    assert!(!buffer.reveal(3));
    assert_eq!(buffer.visible_lines(), [0, 1, 2, 3, 4, 5, 6, 7]);

    buffer.jump(buffer.line_start(4));
    assert!(buffer.toggle_fold(2));
    assert_eq!(buffer.line_of(buffer.primary().head), 2);
    assert!(buffer.is_folded(2));
}

#[test]
fn large_paste_keeps_line_and_history_queries_usable() {
    let mut buffer = Buffer::new("first\nlast");
    buffer.jump(buffer.line_start(1));
    let paste = "α new line 🌊\n".repeat(70_000);
    assert!(buffer.insert(&paste));
    assert_eq!(buffer.line_count(), 70_002);
    assert_eq!(buffer.visible_lines().len(), 70_002);
    assert_eq!(buffer.line(42_000), "α new line 🌊");
    assert_eq!(buffer.line(70_001), "last");
    assert_eq!(buffer.line_of(buffer.primary().head), 70_001);
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "first\nlast");
    assert!(buffer.redo());
    assert_eq!(buffer.line_count(), 70_002);
}

#[test]
fn line_actions_keep_selections_marks_and_line_endings() {
    let mut buffer = Buffer::new("a\r\nβ\r\nc");
    buffer.set_cursors(vec![span(3, 5)]);
    buffer.mark(1, 3);
    assert!(buffer.move_lines(false));
    assert_eq!(buffer.text(), "a\r\nc\r\nβ");
    assert_eq!(buffer.primary(), span(6, 8));
    assert_eq!(buffer.mark_offset(1), Some(6));
    assert!(buffer.duplicate_lines());
    assert_eq!(buffer.text(), "a\r\nc\r\nβ\r\nβ");
    assert_eq!(buffer.primary(), span(10, 12));
    assert!(buffer.delete_lines());
    assert_eq!(buffer.text(), "a\r\nc\r\nβ");
    assert!(buffer.undo());
    assert!(buffer.undo());
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "a\r\nβ\r\nc");
    assert_eq!(buffer.mark_offset(1), Some(3));

    buffer.set_cursors(vec![span(3, 7)]);
    assert!(buffer.indent(false));
    assert_eq!(buffer.text(), "a\r\n    β\r\nc");
    assert!(buffer.comment("//"));
    assert_eq!(buffer.text(), "a\r\n    // β\r\nc");
    assert!(buffer.comment("//"));
    assert!(buffer.indent(true));
    assert_eq!(buffer.text(), "a\r\nβ\r\nc");

    buffer.sync("first\r\nsecond\nthird");
    buffer.set_cursors(vec![span(7, 14)]);
    assert!(buffer.move_lines(true));
    assert_eq!(buffer.text(), "second\r\nfirst\nthird");
    assert_eq!(buffer.primary(), span(0, 8));
}

#[test]
fn paired_typing_reveal_and_indentation_preserve_undo_steps() {
    let pairs = [('(', ')'), ('"', '"')];
    let mut buffer = Buffer::new("  ");
    buffer.jump(2);
    buffer.type_text("(", &pairs, 0);
    assert_eq!(buffer.text(), "  ()");
    assert_eq!(buffer.primary(), Selection::at(3));
    assert_eq!(buffer.matching_bracket(3, &pairs), Some((2, 3)));
    buffer.newline(&pairs);
    assert_eq!(buffer.text(), "  (\n      \n  )");
    assert_eq!(buffer.primary(), Selection::at(10));
    assert!(buffer.undo());
    buffer.type_text(")", &pairs, 3);
    assert_eq!(buffer.text(), "  ()");
    assert_eq!(buffer.primary(), Selection::at(4));
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "  ");

    buffer.sync("(\")\" b)");
    assert_eq!(buffer.matching_bracket(0, &pairs), Some((0, 6)));
    assert_eq!(buffer.matching_bracket(1, &pairs), Some((1, 3)));
}

#[test]
fn motion_and_select_next_consider_unicode_and_wrap() {
    let mut buffer = Buffer::new("cat β\nx\ncat β\ncat β");
    buffer.jump(6);
    buffer.move_cursors(Motion::Down, false);
    assert_eq!(buffer.primary().head, 8);
    buffer.move_cursors(Motion::Down, false);
    assert_eq!(buffer.primary().head, 15);
    buffer.jump(10);
    assert!(buffer.select_next());
    assert!(buffer.select_next());
    assert!(buffer.select_next());
    assert!(!buffer.select_next());
    assert_eq!(buffer.cursors(), &[span(9, 12), span(16, 19), span(0, 3)]);
}

#[test]
fn search_can_wrap_in_selection_and_replace_capture_groups() {
    let mut buffer = Buffer::new("β one β TWO β one");
    let options = FindOptions {
        in_selection: true,
        whole_word: true,
        ..FindOptions::default()
    };
    buffer.set_cursors(vec![span(0, 15)]);
    assert_eq!(
        buffer.find_all("β", options).unwrap(),
        [0..2, 7..9, 14..16][..2]
    );
    assert!(buffer.find_next("β", options, false).unwrap());
    assert_eq!(buffer.primary().range(), 0..2);
    assert!(buffer.find_next("β", options, false).unwrap());
    assert_eq!(buffer.primary().range(), 7..9);
    assert!(buffer.find_next("β", options, false).unwrap());
    assert_eq!(buffer.primary().range(), 0..2);
    assert!(buffer.replace_one("β", "BETA", options).unwrap());
    assert_eq!(buffer.text(), "BETA one β TWO β one");
    let options = FindOptions {
        regex: true,
        ..FindOptions::default()
    };
    assert_eq!(
        buffer
            .replace_all("(β) (one|two)", "$2:$1", options)
            .unwrap(),
        2
    );
    assert_eq!(buffer.text(), "BETA one TWO:β one:β");
    assert!(buffer.undo());
    assert_eq!(buffer.text(), "BETA one β TWO β one");
    assert!(buffer.find_all("[", options).is_err());
}

#[test]
fn completion_can_restore_a_placeholder_on_redo() {
    let mut buffer = Buffer::new("pr");
    buffer.jump(2);
    assert!(buffer.replace_with_cursors(0..2, "print(value)", vec![span(6, 11)]));
    assert_eq!(buffer.primary(), span(6, 11));
    assert!(buffer.undo());
    assert_eq!(buffer.primary(), Selection::at(2));
    assert!(buffer.redo());
    assert_eq!(buffer.primary(), span(6, 11));
}

#[test]
fn explicitly_pinned_find_scope_survives_cursor_changes() {
    let mut buffer = Buffer::new("zero\none\ntwo");
    let options = FindOptions {
        regex: true,
        in_selection: true,
        ..FindOptions::default()
    };
    buffer.set_cursors(vec![span(5, 9), span(9, 12)]);
    buffer.set_find_scope();
    buffer.jump(0);
    assert_eq!(buffer.find_all("^", options).unwrap(), [5..5, 9..9]);
    assert_eq!(buffer.replace_all("^|$", ":", options).unwrap(), 4);
    assert_eq!(buffer.text(), "zero\n:one:\n:two:");
    buffer.clear_find_scope();
    assert!(buffer.find_all("^", options).unwrap().is_empty());
}
