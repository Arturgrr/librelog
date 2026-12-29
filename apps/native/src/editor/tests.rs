use std::sync::Arc;

use gpui::AppContext as _;
use serde_json::{Value, json};

use super::{
    clipboard,
    document::{Document, Text, utf8},
    model::{EditorModel, Selection},
    surface::ProjectedBlock,
};

#[test]
fn vertical_navigation_crosses_virtual_blocks_at_safe_utf16_columns() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"abc"}]},
        {"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"😀xy"}]}]}]},
        {"type":"paragraph","content":[{"type":"text","text":"last"}]}
    ]}));
    let first = caret_at(&editor, &[0], 1);
    editor.select(Selection::caret(first));
    editor.move_vertical_blocks(true, 1, true).unwrap();
    assert_eq!(editor.selection.anchor, first);
    assert_eq!(editor.selection.head, caret_at(&editor, &[1, 0, 0], 0));
    editor.move_vertical_blocks(true, 20, false).unwrap();
    assert_eq!(
        editor.selection,
        Selection::caret(caret_at(&editor, &[2], 0))
    );
    editor.move_vertical_blocks(false, 20, false).unwrap();
    assert_eq!(
        editor.selection,
        Selection::caret(caret_at(&editor, &[0], 0))
    );
}

#[test]
fn hard_break_replaces_cross_container_selection_in_one_undo_step() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"ab"}]},
        {"type":"blockquote","attrs":{"future":"preserved"},"content":[{"type":"paragraph","content":[{"type":"text","text":"cdef"}]}]}
    ]}));
    let original = editor.document.root.value();
    editor.select(Selection {
        anchor: caret_at(&editor, &[0], 1),
        head: caret_at(&editor, &[1, 0], 2),
    });
    editor
        .insert_inline_atom("hardBreak", Default::default())
        .unwrap();
    assert!(editor.document.serialize().unwrap().contains("hardBreak"));
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    editor.redo().unwrap();
    assert!(editor.document.serialize().unwrap().contains("hardBreak"));
}

#[test]
fn code_conversion_removes_known_marks_and_preserves_future_marks_on_failure() {
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"paragraph","content":[
            {"type":"text","text":"bold","marks":[{"type":"bold"}]},
            {"type":"hardBreak"},{"type":"text","text":"line"}
        ]}]}),
    );
    let original = editor.document.root.value();
    editor.set_block("codeBlock", None).unwrap();
    Document::parse(editor.document.serialize().unwrap()).unwrap();
    assert_eq!(
        super::document::inline_text(&editor.document.node(&[0]).unwrap().children),
        "bold\nline"
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"paragraph","content":[
            {"type":"text","text":"future","marks":[{"type":"future","attrs":{"keep":true}}]}
        ]}]}),
    );
    let original = editor.document.root.value();
    assert!(editor.set_block("codeBlock", None).is_err());
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn future_inline_nodes_block_destructive_replacement_without_blocking_adjacent_edits() {
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"paragraph","content":[
        {"type":"text","text":"a"},{"type":"future-inline","attrs":{"secret":"preserve"}},
        {"type":"text","text":"b"}
    ]},{"type":"paragraph","content":[{"type":"text","text":"next"}]}]}),
    );
    let original = editor.document.root.value();
    let start = caret_at(&editor, &[0], 1);
    let end = caret_at(&editor, &[0], 2);
    assert!(editor.replace(start..end, "").is_err());
    let across = caret_at(&editor, &[1], 1);
    assert!(editor.replace(start..across, "").is_err());
    editor.select(Selection {
        anchor: start,
        head: end,
    });
    assert!(
        editor
            .insert_inline_atom("hardBreak", Default::default())
            .is_err()
    );
    let fragment = Document::parse(Arc::from(r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"paste"}]}]}"#)).unwrap();
    assert!(editor.insert_slice(fragment, true).is_err());
    assert_eq!(editor.document.root.value(), original);
    editor.replace(start..start, "safe").unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn rich_paste_into_code_uses_plain_lines_in_one_undo_step() {
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"codeBlock","content":[{"type":"text","text":"code"}]}]}),
    );
    let original = editor.document.root.value();
    let (fragment, _) = super::html::parse("<p><strong>one</strong></p><p>two</p>").unwrap();
    editor.insert_slice(fragment, false).unwrap();
    assert_eq!(
        super::document::inline_text(&editor.document.node(&[0]).unwrap().children),
        "one\ntwocode"
    );
    Document::parse(editor.document.serialize().unwrap()).unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn deleting_into_a_code_block_keeps_the_saved_document_valid() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"codeBlock","content":[{"type":"text","text":"code"}]},
        {"type":"paragraph","content":[
            {"type":"text","text":"bold","marks":[{"type":"bold"}]},
            {"type":"hardBreak"},{"type":"text","text":"line"}
        ]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0], 4)));
    editor.delete(true).unwrap();
    Document::parse(editor.document.serialize().unwrap()).unwrap();
    assert_eq!(editor.document.root.children.len(), 1);
    assert_eq!(
        super::document::inline_text(&editor.document.node(&[0]).unwrap().children),
        "codebold\nline"
    );
}

#[test]
fn formatting_applies_to_a_select_all_selection() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"one"}]},
        {"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}
    ]}));
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    editor.toggle_mark("bold").unwrap();
    editor.set_link("https://example.com").unwrap();
    for path in [&[0][..], &[1, 0][..]] {
        let marks = editor
            .document
            .node(path)
            .unwrap()
            .children
            .get(0)
            .unwrap()
            .marks()
            .to_vec();
        assert!(marks.iter().any(|mark| mark["type"] == "bold"), "{marks:?}");
        assert!(marks.iter().any(|mark| mark["type"] == "link"), "{marks:?}");
    }
    assert!(editor.mark_active("bold"));
}

fn model(text: &str) -> EditorModel {
    EditorModel::new(Document::parse(serde_json::json!({
        "type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]
    }).to_string().into()).unwrap())
}

fn fixture(value: Value) -> EditorModel {
    EditorModel::new(Document::parse(value.to_string().into()).unwrap())
}

fn caret_at(editor: &EditorModel, path: &[usize], offset: usize) -> usize {
    editor.document.position_at_path(path).unwrap() + 1 + offset
}

#[test]
fn replacement_across_quote_and_nested_list_preserves_siblings_and_history() {
    let paragraph = |text| json!({"type":"paragraph","content":[{"type":"text","text":text}]});
    let original = json!({"type":"doc","attrs":{"future":true},"content":[
        {"type":"blockquote","attrs":{"future":"quote"},"content":[paragraph("alpha"),paragraph("remove")]},
        {"type":"bulletList","content":[
            {"type":"listItem","content":[paragraph("beta")]},
            {"type":"listItem","content":[paragraph("keep")]}
        ]}, paragraph("outside")
    ]});
    let mut editor = fixture(original.clone());
    let shared = editor.document.root.children.get(2).unwrap().clone();
    let from = caret_at(&editor, &[0, 0], 2);
    let to = caret_at(&editor, &[1, 0, 0], 2);
    editor.replace(from..to, "😀").unwrap();
    let changed = editor.document.root.value();
    assert_eq!(
        changed["content"][0]["content"][0]["content"][0]["text"],
        "al😀ta"
    );
    assert_eq!(
        changed["content"][1]["content"][0]["content"][0],
        paragraph("keep")
    );
    assert!(Arc::ptr_eq(
        &shared,
        editor.document.root.children.get(2).unwrap()
    ));
    editor.replace(editor.selection.range(), "!").unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), changed);
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    editor.redo().unwrap();
    assert_eq!(editor.document.root.value(), changed);
}

#[test]
fn opaque_intersection_rolls_back_selected_split_and_history() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"before"}]},
        {"type":"future-widget","attrs":{"payload":{"must":"survive"}}},
        {"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"after"}]}]}
    ]}));
    let original = editor.document.root.clone();
    editor.select(Selection {
        anchor: 3,
        head: caret_at(&editor, &[2, 0], 2),
    });
    let selection = editor.selection;
    assert!(editor.split_block().is_err());
    assert!(Arc::ptr_eq(&original, &editor.document.root));
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.revision, 0);
    editor.undo().unwrap();
    assert!(Arc::ptr_eq(&original, &editor.document.root));
}

#[test]
fn whole_document_rich_paste_retains_unknown_nodes_on_failure() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"known"}]},
        {"type":"future-widget","attrs":{"payload":42}}
    ]}));
    let original = editor.document.root.clone();
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    let selection = editor.selection;
    let (fragment, open) = super::html::parse("<p>replacement</p>").unwrap();
    assert!(editor.insert_slice(fragment, open).is_err());
    assert!(Arc::ptr_eq(&original, &editor.document.root));
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.revision, 0);
}

#[test]
fn table_tab_skips_rows_covered_by_vertical_spans() {
    let cell = |text, rowspan| json!({"type":"tableCell","attrs":{"rowspan":rowspan},"content":[{"type":"paragraph","content":[{"type":"text","text":text}]}]});
    let mut editor = fixture(json!({"type":"doc","content":[{"type":"table","content":[
        {"type":"tableRow","content":[cell("top",2)]},
        {"type":"tableRow","content":[]},
        {"type":"tableRow","content":[cell("bottom",1)]}
    ]}]}));
    let first = caret_at(&editor, &[0, 0, 0, 0], 0);
    let last = caret_at(&editor, &[0, 2, 0, 0], 0);
    editor.select(Selection::caret(first));
    editor.table_move(true).unwrap();
    assert_eq!(editor.selection.head, last);
    editor.table_move(false).unwrap();
    assert_eq!(editor.selection.head, first);
    editor.select(Selection::caret(last));
    let original = editor.document.root.clone();
    editor.table_move(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    editor.undo().unwrap();
    assert!(Arc::ptr_eq(&original, &editor.document.root));
}

#[test]
fn selected_split_and_nested_rich_paste_are_single_undo_steps() {
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"abcdef"}]}]}
        ]}]}),
    );
    let original = editor.document.root.value();
    let start = caret_at(&editor, &[0, 0, 0], 2);
    editor.select(Selection {
        anchor: start,
        head: start + 2,
    });
    editor.split_block().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    editor.select(Selection::caret(start));
    let (slice, open) =
        super::html::parse("<p><b>X</b></p><ul><li><p>nested</p></li></ul>").unwrap();
    editor.insert_slice(slice, open).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["content"][2]["type"],
        "bulletList"
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn nonterminal_list_exit_retains_trailing_items_and_task_split_allocates_identity() {
    let empty = json!({"type":"paragraph","content":[]});
    let list_item = |paragraph| json!({"type":"listItem","content":[paragraph]});
    let mut editor = fixture(
        json!({"type":"doc","content":[{"type":"bulletList","content":[
            list_item(empty.clone()), list_item(json!({"type":"paragraph","content":[{"type":"text","text":"later"}]}))
        ]}]}),
    );
    editor.split_block().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "paragraph"
    );
    assert_eq!(
        editor.document.root.value()["content"][1]["type"],
        "bulletList"
    );
    assert!(editor.document.resolve(editor.selection.head).is_ok());
    let mut task = fixture(
        json!({"type":"doc","content":[{"type":"taskList","content":[
            {"type":"taskItem","attrs":{"taskId":"task","taskItemId":"item","status":"done","checked":true},
             "content":[{"type":"paragraph","content":[{"type":"text","text":"task"}]}]}
        ]}]}),
    );
    task.select(Selection::caret(caret_at(&task, &[0, 0, 0], 2)));
    task.split_block().unwrap();
    let value = task.document.root.value();
    assert_eq!(value["content"][0]["content"][0]["attrs"]["taskId"], "task");
    let attrs = &value["content"][0]["content"][1]["attrs"];
    assert_ne!(attrs["taskId"], "task");
    assert_ne!(attrs["taskItemId"], "item");
    assert_eq!(attrs["checked"], false);
    assert_eq!(attrs["status"], "todo");
}

#[test]
fn html_clipboard_entities_nested_lists_grid_and_unsafe_schemes() {
    let (document, _) = super::html::parse(
        "<h2>A &amp; B</h2><ul><li><p><strong>one</strong></p><ol start='4'><li>two</li></ol></li></ul>\
         <table><tr><th colspan='2'>head</th></tr><tr><td>a<br>b</td><td><a href='https://example.com'>link</a></td></tr></table>"
    ).unwrap();
    let value = document.root.value();
    assert_eq!(value["content"][0]["content"][0]["text"], "A & B");
    assert_eq!(
        value["content"][1]["content"][0]["content"][1]["attrs"]["start"],
        4
    );
    let grid = ProjectedBlock::build(document.root.children.get(2).unwrap().clone())
        .grid
        .unwrap();
    assert_eq!(grid.columns, 2);
    assert_eq!(grid.cells.len(), 3);
    assert_eq!(grid.cells[0].colspan, 2);
    assert!(grid.cells[0].header);
    assert!(super::html::parse("<p><a href='javascript:alert(1)'>x</a></p>").is_err());
}

#[test]
fn grid_edit_preserves_structure_and_tab_adds_undoable_row() {
    let p = |text| json!({"type":"paragraph","content":[{"type":"text","text":text}]});
    let cell = |text| json!({"type":"tableCell","attrs":{"future":true},"content":[p(text)]});
    let mut editor = fixture(json!({"type":"doc","content":[{"type":"table","content":[
        {"type":"tableRow","content":[cell("abc"), cell("def")]}
    ]}]}));
    let original = editor.document.root.value();
    let start = caret_at(&editor, &[0, 0, 0, 0], 1);
    let end = caret_at(&editor, &[0, 0, 1, 0], 2);
    editor.replace(start..end, "X").unwrap();
    let value = editor.document.root.value();
    assert_eq!(
        value["content"][0]["content"][0]["content"][0]["content"][0],
        p("aX")
    );
    assert_eq!(
        value["content"][0]["content"][0]["content"][1]["content"][0],
        p("f")
    );
    assert_eq!(
        value["content"][0]["content"][0]["content"][1]["attrs"]["future"],
        true
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    editor.select(Selection::caret(caret_at(&editor, &[0, 0, 1, 0], 1)));
    editor.table_move(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(editor.document.resolve(editor.selection.head).is_ok());
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn multiline_composition_across_containers_can_cancel_and_commit() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"before"}]},
        {"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"after"}]}]}
    ]}));
    let original = editor.document.root.value();
    let range = 3..caret_at(&editor, &[1, 0], 2);
    editor.compose(Some(range.clone()), "日\n😀", 4..4).unwrap();
    editor.compose(None, "日本\n😀", 5..5).unwrap();
    editor.cancel_composition();
    assert_eq!(editor.document.root.value(), original);
    editor.compose(Some(range), "日\n😀", 4..4).unwrap();
    editor.commit_composition();
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn marks_apply_uniformly_across_containers_without_discarding_future_marks() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"marked","marks":[{"type":"bold"},{"type":"future","attrs":{"id":3}}]}]},
        {"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"plain"}]}]}
    ]}));
    let original = editor.document.root.value();
    editor.select(Selection {
        anchor: 1,
        head: caret_at(&editor, &[1, 0], 5),
    });
    editor.toggle_mark("bold").unwrap();
    for path in [&[0][..], &[1, 0][..]] {
        assert!(
            editor
                .document
                .node(path)
                .unwrap()
                .children
                .get(0)
                .unwrap()
                .marks()
                .iter()
                .any(|m| m["type"] == "bold")
        );
    }
    editor.set_link("https://example.com").unwrap();
    editor.undo().unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
    assert!(editor.toggle_mark("code").is_err());
    assert_eq!(editor.document.root.value(), original);
}

#[test]
fn arrows_cross_nested_container_boundaries_in_both_directions() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"one"}]},
        {"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}]},
        {"type":"paragraph","content":[{"type":"text","text":"three"}]}
    ]}));
    let first_end = caret_at(&editor, &[0], 3);
    let nested_start = caret_at(&editor, &[1, 0, 0], 0);
    let nested_end = caret_at(&editor, &[1, 0, 0], 3);
    let last_start = caret_at(&editor, &[2], 0);
    editor.select(Selection::caret(first_end));
    editor.move_grapheme(true, false).unwrap();
    assert_eq!(editor.selection.head, nested_start);
    editor.move_grapheme(false, false).unwrap();
    assert_eq!(editor.selection.head, first_end);
    editor.select(Selection::caret(nested_end));
    editor.move_word(true, false).unwrap();
    assert_eq!(editor.selection.head, last_start);
    editor.move_word(false, false).unwrap();
    assert_eq!(editor.selection.head, nested_end);
}

#[test]
fn composition_is_one_undo_and_cancel_restores_selection() {
    let mut editor = model("hello");
    editor.select(Selection::caret(6));
    editor.compose(None, "に", 1..1).unwrap();
    editor.compose(None, "日本", 0..2).unwrap();
    assert_eq!(editor.selection, Selection { anchor: 6, head: 8 });
    editor.commit_composition();
    editor.undo().unwrap();
    assert_eq!(
        editor.document.serialize().unwrap().as_ref(),
        model("hello").document.serialize().unwrap().as_ref()
    );
    editor.redo().unwrap();
    assert!(editor.document.serialize().unwrap().contains("hello日本"));
    editor.compose(None, "語", 1..1).unwrap();
    editor.cancel_composition();
    assert!(editor.document.serialize().unwrap().contains("hello日本"));
}

#[test]
fn malformed_document_never_becomes_an_editable_blank() {
    for body in [
        "oops",
        "null",
        "{}",
        r#"{"type":"doc","content":[]}"#,
        r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"heading"}]}]}"#,
        r#"{"type":"doc","content":[{"type":"paragraph","marks":false}]}"#,
    ] {
        assert!(Document::parse(body.into()).is_err(), "{body}");
    }
}

#[test]
fn utf16_boundaries_and_large_text_pieces() {
    assert_eq!(utf8("a😀文", 3).unwrap(), 5);
    assert!(utf8("a😀文", 2).is_err());
    let text = Text::new(&"😀é漢".repeat(20_000));
    let original = text.as_string();
    let (a, b) = text.split(40_002).unwrap();
    assert_eq!(a.concat(&b).as_string(), original);
    assert!(text.split(40_001).is_err());
}

#[test]
fn grapheme_navigation_handles_combining_emoji_rtl_and_cjk() {
    for cluster in ["e\u{301}", "👨‍👩‍👧‍👦", "🇯🇵", "😀", "ש\u{5b8}", "漢"]
    {
        let mut editor = model(&format!("a{cluster}b"));
        editor.select(Selection::caret(2));
        editor.move_grapheme(true, false).unwrap();
        assert_eq!(
            editor.selection.head,
            2 + cluster.encode_utf16().count(),
            "{cluster}"
        );
        editor.delete(false).unwrap();
        assert!(editor.document.serialize().unwrap().contains("\"ab\""));
        editor.undo().unwrap();
        assert!(editor.document.serialize().unwrap().contains(cluster));
    }
}

#[test]
fn reversed_multiblock_selection_and_undo_preserve_fields() {
    let doc = json!({"type":"doc","content":[{"type":"paragraph","attrs":{"x":1},"content":[{"type":"text","text":"abc"}]},{"type":"paragraph","attrs":{"x":2},"content":[{"type":"text","text":"def"}]}]});
    let mut editor = EditorModel::new(Document::parse(doc.to_string().into()).unwrap());
    editor.select(Selection { anchor: 8, head: 2 });
    assert_eq!(
        clipboard::copy(&editor.document, editor.selection, "note")
            .unwrap()
            .text,
        "bc\n\nde"
    );
    editor.replace(editor.selection.range(), "X").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "aXf"
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), doc);
    assert_eq!(editor.selection, Selection { anchor: 8, head: 2 });
}

#[test]
fn link_is_noninclusive_but_unknown_marks_survive_typing() {
    let doc = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"web","marks":[{"type":"link","attrs":{"href":"https://example.com","target":"_blank"}},{"type":"future"}]}]}]});
    let mut editor = EditorModel::new(Document::parse(doc.to_string().into()).unwrap());
    editor.replace(4..4, "!").unwrap();
    let value = editor.document.root.value();
    assert_eq!(
        value["content"][0]["content"][1]["marks"],
        json!([{"type":"future"}])
    );
    assert!(clipboard::openable_link("HTTPS://example.com"));
    for link in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://",
        "http://a\nb",
    ] {
        assert!(!clipboard::openable_link(link));
    }
}

#[test]
fn whole_document_cut_paste_preserves_structure_and_undo() {
    for content in [
        json!([{"type":"paragraph","content":[{"type":"text","text":"ABCBC"}]}]),
        json!([
            {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"日本語 😀"}]},
            {"type":"paragraph","content":[]},
            {"type":"paragraph","content":[{"type":"text","text":"bold","marks":[{"type":"bold"}]}]},
            {"type":"bulletList","content":[{"type":"listItem","content":[
                {"type":"paragraph","content":[{"type":"text","text":"nested"}]}
            ]}]},
            {"type":"taskList","content":[{"type":"taskItem","attrs":{"taskId":"task","taskItemId":"item"},
                "content":[{"type":"paragraph","content":[{"type":"text","text":"ship"}]}]}]}
        ]),
    ] {
        let mut editor = fixture(json!({"type":"doc","content":content}));
        let original = editor.document.root.value();
        for _ in 0..3 {
            editor.select(Selection {
                anchor: 0,
                head: editor.document.units(),
            });
            let payload = clipboard::copy(&editor.document, editor.selection, "note").unwrap();
            editor.replace(editor.selection.range(), "").unwrap();
            let empty = editor.document.root.value();
            let (fragment, open) = clipboard::parse_slice(&payload.metadata, "note").unwrap();
            editor.insert_slice(fragment, open).unwrap();
            assert_eq!(editor.document.root.value(), original);
            assert_eq!(
                editor.selection,
                Selection::caret(editor.document.edge_caret(true))
            );
            editor.undo().unwrap();
            assert_eq!(editor.document.root.value(), empty);
            editor.undo().unwrap();
            assert_eq!(editor.document.root.value(), original);
            editor.redo().unwrap();
            assert_eq!(editor.document.root.value(), empty);
            editor.redo().unwrap();
            assert_eq!(editor.document.root.value(), original);
        }
    }
}

#[test]
fn pasted_tasks_get_identities_of_their_own() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"intro"}]},
        {"type":"taskList","content":[{"type":"taskItem","attrs":{"taskId":"task","taskItemId":"item"},
            "content":[{"type":"paragraph","content":[{"type":"text","text":"ship"}]}]}]}
    ]}));
    let everything = Selection {
        anchor: 0,
        head: editor.document.units(),
    };
    let payload = clipboard::copy(&editor.document, everything, "note").unwrap();
    let (fragment, open) = clipboard::parse_slice(&payload.metadata, "note").unwrap();
    editor.select(Selection::caret(caret_at(&editor, &[0], 5)));
    editor.insert_slice(fragment, open).unwrap();
    let tasks = task_ids(&editor.document);
    assert_eq!(tasks.len(), 2);
    assert!(tasks[0] != tasks[1] && tasks.contains(&"task".to_owned()));
    let (elsewhere, _) = clipboard::parse_slice(&payload.metadata, "other").unwrap();
    let tasks = task_ids(&elsewhere);
    assert!(tasks.len() == 1 && tasks[0] != "task");
}

fn task_ids(document: &Document) -> Vec<String> {
    fn collect(node: &Value, ids: &mut Vec<String>) {
        if node["type"] == "taskItem" {
            ids.push(node["attrs"]["taskId"].as_str().unwrap().to_owned());
        }
        for child in node["content"].as_array().into_iter().flatten() {
            collect(child, ids);
        }
    }
    let mut ids = Vec::new();
    collect(&document.root.value(), &mut ids);
    ids
}

#[test]
fn rich_inline_paste_inherits_slice_marks_without_losing_surroundings() {
    let mut source = model("bold");
    source.select(Selection { anchor: 1, head: 5 });
    source.toggle_mark("bold").unwrap();
    let payload = clipboard::copy(&source.document, source.selection, "source").unwrap();
    let mut destination = model("ab");
    destination.select(Selection::caret(2));
    let (fragment, open) = clipboard::parse_slice(&payload.metadata, "destination").unwrap();
    destination.insert_slice(fragment, open).unwrap();
    let value = destination.document.root.value();
    assert_eq!(value["content"][0]["content"][1]["text"], "bold");
    assert_eq!(
        value["content"][0]["content"][1]["marks"][0]["type"],
        "bold"
    );
}

#[test]
fn list_split_indent_and_outdent_keep_identity_and_ordered_start() {
    let doc = json!({"type":"doc","content":[{"type":"orderedList","attrs":{"start":7,"future":true},"content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]},{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}]}]});
    let mut editor = EditorModel::new(Document::parse(doc.to_string().into()).unwrap());
    editor.select(Selection::caret(10));
    let id = editor.document.resolve(10).unwrap().node.id;
    editor.indent_list(false).unwrap();
    assert_eq!(
        editor
            .document
            .resolve(editor.selection.head)
            .unwrap()
            .node
            .id,
        id
    );
    editor.indent_list(true).unwrap();
    assert_eq!(editor.document.root.value(), doc);
    assert_eq!(editor.selection.head, 10);
    editor.split_block().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["attrs"]["start"],
        7
    );
    assert_eq!(
        editor.document.root.children.get(0).unwrap().children.len(),
        3
    );
}

#[test]
fn code_block_exit_and_readonly_protection() {
    let mut editor = model("code\n");
    editor.set_block("codeBlock", None).unwrap();
    editor.select(Selection::caret(6));
    editor.split_block().unwrap();
    assert_eq!(editor.document.root.children.len(), 2);
    assert_eq!(
        editor
            .document
            .resolve(editor.selection.head)
            .unwrap()
            .node
            .kind(),
        "paragraph"
    );
    editor.read_only = true;
    assert!(editor.replace(editor.selection.range(), "no").is_err());
    assert!(editor.undo().is_err());
    editor.select(Selection { anchor: 4, head: 1 });
    assert_eq!(editor.selection.range(), 1..4);
}

#[test]
fn native_text_range_uses_pm_structural_utf16_units() {
    let document = Document::parse(json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"😀"}]},{"type":"paragraph","content":[{"type":"text","text":"漢"}]}]}).to_string().into()).unwrap();
    assert_eq!(
        clipboard::text_for_range(&document, 0..document.units()).unwrap(),
        "\n😀\n\n漢\n"
    );
    assert!(clipboard::text_for_range(&document, 1..2).is_err());
}

#[test]
fn punctuation_respects_code_context_and_keeps_one_history_step() {
    let mut editor = model("a-");
    editor.select(Selection::caret(3));
    editor.type_text(3..3, "-").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "a—"
    );
    editor.undo().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "a-"
    );
    editor.set_block("codeBlock", None).unwrap();
    editor.type_text(3..3, "-").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "a--"
    );
    let mut editor = model("..");
    editor.type_text(3..3, ".").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "…"
    );
}

#[test]
fn failed_structural_transaction_restores_text_selection_and_history() {
    let mut editor = model("/quote");
    editor.select(Selection::caret(7));
    let before = editor.document.serialize().unwrap();
    let revision = editor.revision;
    let result = editor.transaction(|model| {
        model.replace(1..7, "")?;
        Err("Service cannot allocate task identity".into())
    });
    assert!(result.is_err());
    assert_eq!(editor.revision, revision);
    assert_eq!(editor.document.serialize().unwrap(), before);
    assert_eq!(editor.selection, Selection::caret(7));
    editor
        .transaction(|model| {
            model.replace(1..7, "")?;
            model.wrap_block("blockquote")
        })
        .unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.document.serialize().unwrap(), before);
}

#[test]
fn toolbar_marks_are_active_when_any_selected_text_has_them() {
    let mut model = fixture(
        json!({"type":"doc","content":[{"type":"paragraph","content":[
            {"type":"text","text":"plain "},
            {"type":"text","marks":[{"type":"bold"}],"text":"bold"}
        ]}]}),
    );
    model.select(Selection { anchor: 1, head: 4 });
    assert!(!model.mark_active("bold"));
    model.select(Selection {
        anchor: 1,
        head: 11,
    });
    assert!(model.mark_active("bold"));
    assert!(!model.mark_active("italic"));
}

#[test]
fn markdown_input_rules_cover_blocks_tasks_inline_marks_and_undo_input_rule() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"orderedList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"first"}]}]},
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"[x]"}]}]},
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"third"}]}]}
        ]}
    ]}));
    let pos = caret_at(&editor, &[0, 1, 0], 3);
    editor.type_text(pos..pos, " ").unwrap();
    let root = editor.document.root.value();
    assert_eq!(root["content"][0]["type"], "orderedList");
    assert_eq!(root["content"][1]["type"], "taskList");
    assert_eq!(root["content"][1]["content"][0]["attrs"]["checked"], true);
    assert_eq!(root["content"][2]["type"], "orderedList");
    assert_eq!(root["content"][2]["attrs"]["start"], 3);

    let mut editor = model(">");
    editor.type_text(2..2, " ").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "blockquote"
    );
    editor.backspace_smart(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "paragraph"
    );
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "> "
    );

    let mut editor = model("``");
    editor.type_text(3..3, "`").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "codeBlock"
    );

    let mut editor = model("---");
    editor.type_text(4..4, " ").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "horizontalRule"
    );

    let mut editor = model("**hi*");
    editor.type_text(6..6, "*").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "hi"
    );
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["marks"][0]["type"],
        "bold"
    );

    let mut editor = model("==note=");
    editor.type_text(8..8, "=").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["marks"][0]["type"],
        "highlight"
    );

    let mut editor = model("<u>line</u");
    editor.type_text(11..11, ">").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["marks"][0]["type"],
        "underline"
    );

    let mut editor = model("a -");
    editor.type_text(4..4, ">").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "a →"
    );

    let mut editor = model("1/2");
    editor.type_text(4..4, " ").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "½ "
    );
}

#[test]
fn select_all_navigation_and_partial_copy_normalize_structural_endpoints() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"alpha"}]},
        {"type":"paragraph","content":[{"type":"text","text":"beta"}]}
    ]}));
    let full = Selection {
        anchor: 0,
        head: editor.document.units(),
    };

    editor.select(full);
    editor.move_grapheme(false, true).unwrap();
    let payload = super::clipboard::copy(&editor.document, editor.selection, "doc").unwrap();
    assert_eq!(payload.text, "alpha\n\nbet");

    editor.select(full);
    editor.move_grapheme(false, false).unwrap();
    assert_eq!(
        editor.selection,
        Selection::caret(editor.document.edge_caret(false))
    );
    editor.select(full);
    editor.move_grapheme(true, false).unwrap();
    assert_eq!(
        editor.selection,
        Selection::caret(editor.document.edge_caret(true))
    );

    editor.select(full);
    editor.move_vertical_blocks(false, 1, true).unwrap();
    assert!(editor.selection.head < editor.document.edge_caret(true));
}

#[test]
fn move_list_item_reorders_siblings_and_lifts_nested_boundaries() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]},
            {"type":"listItem","content":[
                {"type":"paragraph","content":[{"type":"text","text":"two"}]},
                {"type":"bulletList","content":[
                    {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"nested"}]}]}
                ]}
            ]}
        ]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0, 1, 0], 1)));
    assert!(editor.move_list_item(true).unwrap());
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["content"][0]["content"][0]["text"],
        "two"
    );
    editor.select(Selection::caret(caret_at(&editor, &[0, 0, 1, 0, 0], 1)));
    assert!(editor.move_list_item(true).unwrap());
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["content"][0]["content"][0]["text"],
        "nested"
    );
}

#[test]
fn backspace_and_enter_parity_revert_heading_lift_quote_and_clear_marks() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"Title"}]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0], 0)));
    editor.backspace_smart(false).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "paragraph"
    );
    assert!(
        editor.document.root.value()["content"][0]
            .get("attrs")
            .is_none()
    );

    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"item"}]}]}
        ]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0, 0, 0], 0)));
    editor.split_block().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "paragraph"
    );
    assert_eq!(
        editor.document.root.value()["content"][1]["type"],
        "bulletList"
    );

    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[
            {"type":"text","text":"bold","marks":[{"type":"bold"}]}
        ]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0], 4)));
    editor.split_block().unwrap();
    editor.type_text(editor.selection.range(), "plain").unwrap();
    assert!(
        editor.document.root.value()["content"][1]["content"][0]
            .get("marks")
            .is_none()
    );
}

#[test]
fn compose_tracks_normalized_insertion_start_for_marked_range() {
    let mut editor = model("alpha");
    editor.compose(Some(0..3), "あ", 1..1).unwrap();
    assert_eq!(editor.marked_range(), Some(1..2));
    assert_eq!(editor.selection, Selection::caret(2));
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "あpha"
    );
    editor.compose(None, "い", 1..1).unwrap();
    assert_eq!(editor.marked_range(), Some(1..2));
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "いpha"
    );
}

#[test]
fn task_list_outdent_blocks_mixed_lists_and_empty_prev_task_does_not_panic() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[
                {"type":"paragraph","content":[{"type":"text","text":"bullet"}]},
                {"type":"taskList","content":[
                    {"type":"taskItem","attrs":{"status":"todo"},"content":[
                        {"type":"paragraph","content":[{"type":"text","text":"task"}]}
                    ]}
                ]}
            ]}
        ]}
    ]}));
    let at = caret_at(&editor, &[0, 0, 1, 0, 0], 0);
    editor.select(Selection::caret(at));
    assert!(editor.backspace_smart(false).is_err());
    Document::parse(editor.document.serialize().unwrap()).unwrap();

    let mut nested_tasks = fixture(json!({"type":"doc","content":[
        {"type":"taskList","content":[
            {"type":"taskItem","attrs":{"status":"todo"},"content":[
                {"type":"paragraph","content":[{"type":"text","text":"outer"}]},
                {"type":"taskList","content":[
                    {"type":"taskItem","attrs":{"status":"todo"},"content":[
                        {"type":"paragraph","content":[{"type":"text","text":"inner"}]}
                    ]}
                ]}
            ]}
        ]}
    ]}));
    let inner_start = caret_at(&nested_tasks, &[0, 0, 1, 0, 0], 0);
    nested_tasks.select(Selection::caret(inner_start));
    nested_tasks.indent_list(true).unwrap();
    Document::parse(nested_tasks.document.serialize().unwrap()).unwrap();
    assert_eq!(
        nested_tasks
            .document
            .root
            .children
            .get(0)
            .unwrap()
            .children
            .len(),
        2
    );

    let mut empty_prev = fixture(json!({"type":"doc","content":[
        {"type":"taskList","content":[
            {"type":"taskItem","attrs":{"status":"todo"},"content":[]},
            {"type":"taskItem","attrs":{"status":"todo"},"content":[
                {"type":"paragraph","content":[{"type":"text","text":"second"}]}
            ]}
        ]}
    ]}));
    let second_start = caret_at(&empty_prev, &[0, 1, 0], 0);
    empty_prev.select(Selection::caret(second_start));
    let _ = empty_prev.backspace_smart(false);
}

#[test]
fn caret_movement_invalidates_input_rule_undo_only_when_selection_moves() {
    let mut editor = model("hello..");
    let end = editor.document.edge_caret(true);
    editor.type_text(end..end, ".").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "hello…"
    );
    editor.move_grapheme(true, false).unwrap();
    editor.backspace_smart(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "hello..."
    );

    let mut editor = model("hello..");
    let end = editor.document.edge_caret(true);
    editor.type_text(end..end, ".").unwrap();
    editor.move_grapheme(false, false).unwrap();
    editor.backspace_smart(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "hell…"
    );

    let mut editor = model("hello world ..");
    let end = editor.document.edge_caret(true);
    editor.type_text(end..end, ".").unwrap();
    editor.move_word(false, false).unwrap();
    editor.backspace_smart(true).unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "helloworld …"
    );
}

#[test]
fn select_all_trim_preserves_image_wrap_block_and_list_item_selection_remap() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"image","attrs":{"src":"https://example.com/a.png","alt":"A"}},
        {"type":"paragraph","content":[{"type":"text","text":"abc"}]}
    ]}));
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    editor.move_grapheme(false, true).unwrap();
    assert_eq!(editor.selection.anchor, 0);
    let copied = super::clipboard::copy(&editor.document, editor.selection, "doc").unwrap();
    assert_eq!(copied.text, "![A](https://example.com/a.png)\n\nab");

    let mut editor = model("hello");
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    editor.toggle_list("bulletList").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "bulletList"
    );

    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]}]},
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}
        ]}
    ]}));
    let item1 = caret_at(&editor, &[0, 0, 0], 0);
    let item2 = caret_at(&editor, &[0, 1, 0], 1);
    editor.select(Selection {
        anchor: item2,
        head: item1,
    });
    assert!(editor.move_list_item(false).unwrap());
    assert!(editor.selection.anchor <= editor.document.units());
    assert!(editor.selection.head <= editor.document.units());
    assert_eq!(
        editor
            .document
            .resolve(editor.selection.anchor)
            .unwrap()
            .offset,
        1
    );
    assert_eq!(
        editor
            .document
            .resolve(editor.selection.head)
            .unwrap()
            .offset,
        0
    );
}

#[test]
fn toggle_list_converts_compatible_bullet_and_ordered_wrappers_in_place() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]},
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}
        ]}
    ]}));
    editor.select(Selection::caret(caret_at(&editor, &[0, 0, 0], 1)));
    editor.toggle_list("orderedList").unwrap();
    let value = editor.document.root.value();
    assert_eq!(value["content"].as_array().unwrap().len(), 1);
    assert_eq!(value["content"][0]["type"], "orderedList");
    assert_eq!(value["content"][0]["content"].as_array().unwrap().len(), 2);
    assert_eq!(value["content"][0]["content"][0]["type"], "listItem");
    assert_eq!(
        value["content"][0]["content"][0]["content"][0]["type"],
        "paragraph"
    );

    editor.undo().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "bulletList"
    );

    let mut ordered = fixture(json!({"type":"doc","content":[
        {"type":"orderedList","attrs":{"start":3},"content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]},
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}
        ]}
    ]}));
    ordered.select(Selection::caret(caret_at(&ordered, &[0, 0, 0], 0)));
    ordered.toggle_list("bulletList").unwrap();
    let value = ordered.document.root.value();
    assert_eq!(value["content"][0]["type"], "bulletList");
    assert!(value["content"][0].get("attrs").is_none());
    assert_eq!(value["content"][0]["content"].as_array().unwrap().len(), 2);

    ordered.toggle_list("bulletList").unwrap();
    let value = ordered.document.root.value();
    assert_eq!(value["content"][0]["type"], "paragraph");
    assert_eq!(value["content"][1]["type"], "bulletList");

    let mut bullet = fixture(json!({"type":"doc","content":[
        {"type":"bulletList","content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]}]}
        ]}
    ]}));
    bullet.select(Selection::caret(caret_at(&bullet, &[0, 0, 0], 0)));
    bullet.toggle_list("taskList").unwrap();
    let value = bullet.document.root.value();
    assert_eq!(value["content"][0]["type"], "taskList");
    let item = &value["content"][0]["content"][0];
    assert_eq!(item["type"], "taskItem");
    assert_eq!(item["content"][0]["content"][0]["text"], "one");
    bullet.toggle_list("orderedList").unwrap();
    let value = bullet.document.root.value();
    assert_eq!(value["content"][0]["type"], "orderedList");
    assert_eq!(value["content"][0]["content"][0]["type"], "listItem");
}

#[test]
fn schema_roundtrip_preserves_unknown_data_after_neighbor_edit() {
    let paragraph = json!({"type":"paragraph","attrs":{"future":9},"content":[
        {"type":"text","text":"edit","vendor":{"x":[1,2]},"marks":[
            {"type":"bold"},{"type":"italic"},{"type":"underline"},{"type":"strike"},
            {"type":"highlight"},{"type":"future-mark","attrs":{"opaque":true}}
        ]},
        {"type":"hardBreak"},{"type":"mention-@","attrs":{"id":"person","type":"human","label":"名字"}},
        {"type":"appLink","attrs":{"provider":"github","resourceId":"123","label":"issue"}}
    ]});
    let node_types = [
        "horizontalRule",
        "image",
        "fileAttachment",
        "session",
        "clip",
    ];
    let mut blocks = vec![paragraph.clone()];
    for kind in node_types {
        blocks
            .push(json!({"type":kind,"attrs":{"attachmentId":"portable","future": {"keep":true}}}));
    }
    for level in 1..=6 {
        blocks.push(json!({"type":"heading","attrs":{"level":level},"content":[{"type":"text","text":"Title"}]}));
    }
    blocks.push(json!({"type":"codeBlock","content":[{"type":"text","text":"code\n日本"}]}));
    blocks.push(json!({"type":"blockquote","content":[paragraph.clone()]}));
    blocks.push(json!({"type":"orderedList","attrs":{"start":7},"content":[{"type":"listItem","content":[paragraph.clone(),{"type":"bulletList","content":[{"type":"listItem","content":[paragraph.clone()]}]}]}]}));
    blocks.push(json!({"type":"taskList","content":[{"type":"taskItem","attrs":{"taskId":"task","taskItemId":"item","status":"pending","checked":false},"content":[paragraph.clone()]}]}));
    blocks.push(json!({"type":"table","content":[{"type":"tableRow","content":[{"type":"tableHeader","attrs":{"colspan":2,"rowspan":1,"colwidth":[100,140]},"content":[paragraph.clone()]},{"type":"tableCell","attrs":{"colspan":1,"rowspan":2,"colwidth":null},"content":[paragraph]}]}]}));
    blocks.push(json!({"type":"opaque-future","attrs":{"keep":"exact"},"content":[{"type":"text","text":"hidden extension"}]}));
    let original = json!({"type":"doc","futureRoot":[false,42],"content":blocks});
    let bytes: Arc<str> = format!(" \n{}\n", original).into();
    let document = Document::parse(bytes.clone()).unwrap();
    assert!(Arc::ptr_eq(&bytes, &document.serialize().unwrap()));
    let mut editor = EditorModel::new(document);
    editor.replace(2..2, "X").unwrap();
    let changed: Value = serde_json::from_str(&editor.document.serialize().unwrap()).unwrap();
    assert_eq!(changed["futureRoot"], original["futureRoot"]);
    assert_eq!(
        changed["content"][0]["attrs"],
        original["content"][0]["attrs"]
    );
    assert_eq!(
        changed["content"][0]["content"][0]["vendor"],
        original["content"][0]["content"][0]["vendor"]
    );
    assert_eq!(
        changed["content"][0]["content"][0]["marks"],
        original["content"][0]["content"][0]["marks"]
    );
    for index in 1..original["content"].as_array().unwrap().len() {
        assert_eq!(changed["content"][index], original["content"][index]);
    }
}

#[test]
fn inline_and_block_input_rules_handle_multibyte_arrows_mentions_and_u64_max() {
    for seed in ["abc界x", "hi😀a"] {
        let mut editor = model(seed);
        let end = editor.document.edge_caret(true);
        editor.type_text(end..end, ">").unwrap();
        assert_eq!(
            editor.document.root.value()["content"][0]["content"][0]["text"],
            format!("{seed}>")
        );
    }
    let mut editor = model("<u>text</u");
    let end = editor.document.edge_caret(true);
    editor.type_text(end..end, ">").unwrap();
    let run = &editor.document.root.value()["content"][0]["content"][0];
    assert_eq!(run["text"], "text");
    assert_eq!(run["marks"][0]["type"], "underline");

    let mut editor = model("");
    for ch in ["<", "-"] {
        let end = editor.document.edge_caret(true);
        editor.type_text(end..end, ch).unwrap();
    }
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "←"
    );
    let end = editor.document.edge_caret(true);
    editor.type_text(end..end, ">").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "↔"
    );

    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[
            {"type":"text","text":"``"},
            {"type":"mention-@","attrs":{"id":"u1","type":"human","label":"@Ada"}}
        ]}
    ]}));
    let at = caret_at(&editor, &[0], 2);
    editor.type_text(at..at, "`").unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["type"],
        "paragraph"
    );
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "```"
    );
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][1]["type"],
        "mention-@"
    );

    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"orderedList","attrs":{"start": u64::MAX},"content":[
            {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"max"}]}]}
        ]},
        {"type":"paragraph","content":[{"type":"text","text":"1."}]}
    ]}));
    let at = caret_at(&editor, &[1], 2);
    editor.type_text(at..at, " ").unwrap();
    assert_eq!(editor.document.root.children.len(), 2);
}

#[test]
fn replace_from_opening_paragraph_into_table_keeps_text_before_table() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"image","attrs":{"attachmentId":"att-0","src":"attachment://att-0"}},
        {"type":"paragraph","content":[{"type":"text","text":"Intro"}]},
        {"type":"table","content":[
            {"type":"tableRow","content":[
                {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"A"}]}]},
                {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"B"}]}]}
            ]}
        ]}
    ]}));
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    editor.move_grapheme(false, true).unwrap();
    editor.replace(editor.selection.range(), "X").unwrap();
    let value = editor.document.root.value();
    assert_eq!(value["content"][0]["type"], "paragraph");
    assert_eq!(value["content"][0]["content"][0]["text"], "X");
    assert_eq!(value["content"][1]["type"], "table");
    let row = &value["content"][1]["content"][0]["content"];
    assert_eq!(row.as_array().unwrap().len(), 2);
    assert_eq!(
        row[0]["content"],
        json!([{"type": "paragraph", "content": []}])
    );
    assert_eq!(row[1]["content"][0]["content"][0]["text"], "B");
}

#[test]
fn atomic_mention_and_attachment_insertions_are_portable_and_undoable() {
    let mut editor = model("@Jo");
    editor.select(Selection { anchor: 1, head: 4 });
    editor
        .insert_inline_atom(
            "mention-@",
            serde_json::Map::from_iter([
                ("id".into(), json!("person")),
                ("type".into(), json!("human")),
                ("label".into(), json!("John")),
            ]),
        )
        .unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["attrs"]["id"],
        "person"
    );
    editor
        .insert_block_atom(
            "image",
            serde_json::Map::from_iter([("attachmentId".into(), json!("attachment"))]),
        )
        .unwrap();
    assert_eq!(
        editor.document.root.value()["content"][1]["attrs"]["attachmentId"],
        "attachment"
    );
    assert_eq!(editor.document.root.children.len(), 3);
    editor.undo().unwrap();
    editor.undo().unwrap();
    assert_eq!(
        editor.document.root.value()["content"][0]["content"][0]["text"],
        "@Jo"
    );
    editor.select(Selection::caret(4));
    assert!(
        editor
            .insert_block_atom(
                "image",
                serde_json::Map::from_iter([("src".into(), json!("file:///private"))])
            )
            .is_err()
    );
}

#[test]
fn rich_clipboard_preserves_marks_and_portable_attachment_metadata() {
    let original = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"bold","marks":[{"type":"bold"}]}]},{"type":"image","attrs":{"attachmentId":"img-1","alt":"[a](b)","editorWidth":80}}]});
    let document = Document::parse(original.to_string().into()).unwrap();
    let payload = clipboard::copy(
        &document,
        Selection {
            anchor: 0,
            head: document.units(),
        },
        "note",
    )
    .unwrap();
    assert!(payload.text.contains("![\\[a\\]\\(b\\)]()"));
    let (fragment, open) = clipboard::parse_slice(&payload.metadata, "note").unwrap();
    assert!(!open);
    let mut editor = model("replace");
    editor.select(Selection {
        anchor: 0,
        head: editor.document.units(),
    });
    editor.insert_slice(fragment, open).unwrap();
    assert_eq!(editor.document.root.value(), original);
    assert!(!editor.document.serialize().unwrap().contains("file://"));
}

#[test]
fn virtual_projection_indexes_nested_lists_without_projecting_siblings() {
    let raw = json!({"type":"doc","content":[{"type":"orderedList","attrs":{"start":3},"content":
        (0..10_000).map(|index| json!({"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":format!("row {index} 😀")}]}]})).collect::<Vec<_>>()
    }]}).to_string();
    let mut model = EditorModel::new(Document::parse(raw.into()).unwrap());
    assert_eq!(model.document.root.children.render_blocks(), 10_000);
    let (first, _, _, _) = super::surface::block_target(&model.document, 0).unwrap();
    let (node, start, depth, marker) =
        super::surface::block_target(&model.document, 9_999).unwrap();
    assert_eq!(depth, 1);
    assert_eq!(marker, "10002.");
    let projected = ProjectedBlock::with_context(node.clone(), depth, marker);
    assert_eq!(projected.rows.len(), 1);
    assert_eq!(projected.rows[0].text.as_ref(), "row 9999 😀");
    assert_eq!(
        super::surface::block_index(&model.document, start + 1),
        Some(9_999)
    );
    model.select(Selection::caret(start + 1));
    model.replace(model.selection.range(), "Edited ").unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &super::surface::block_target(&model.document, 0).unwrap().0
    ));
    assert!(!Arc::ptr_eq(
        &node,
        &super::surface::block_target(&model.document, 9_999)
            .unwrap()
            .0
    ));
    assert_eq!(model.document.root.children.render_blocks(), 10_000);
    model.undo().unwrap();
    assert!(Arc::ptr_eq(
        &node,
        &super::surface::block_target(&model.document, 9_999)
            .unwrap()
            .0
    ));
}

#[test]
fn projection_utf16_mapping_and_unknown_node_visibility() {
    let editor = model("a😀漢");
    let projected = ProjectedBlock::build(editor.document.root.children.get(0).unwrap().clone());
    let row = &projected.rows[0];
    assert_eq!(row.position(5), 4);
    assert_eq!(row.byte(4), Some(5));
    let document = Document::parse(r#"{"type":"doc","content":[{"type":"future-node","content":[{"type":"text","text":"retained"}]}]}"#.into()).unwrap();
    let projected = ProjectedBlock::build(document.root.children.get(0).unwrap().clone());
    assert!(projected.rows[0].text.contains("retained"));
}

#[test]
fn unicode_edits_match_a_flat_text_oracle() {
    let mut editor = model("seed😀");
    let mut expected = String::from("seed😀");
    let mut seed = 27u64;
    for step in 0..500 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut boundaries: Vec<_> = expected.char_indices().map(|(index, _)| index).collect();
        boundaries.push(expected.len());
        let a = (seed as usize) % boundaries.len();
        let b = ((seed >> 32) as usize) % boundaries.len();
        let start = boundaries[a.min(b)];
        let end = boundaries[a.max(b)];
        let insert = ["é", "👩‍💻", "漢字", "שלום", "", "x"][step % 6];
        let from = 1 + expected[..start].encode_utf16().count();
        let to = 1 + expected[..end].encode_utf16().count();
        editor.replace(from..to, insert).unwrap();
        expected.replace_range(start..end, insert);
        assert_eq!(
            super::document::inline_text(&editor.document.root.children.get(0).unwrap().children),
            expected
        );
    }
}

#[test]
fn ime_marked_underline_splits_overlapping_formatted_runs() {
    let font = gpui::Font {
        family: "sans".into(),
        features: gpui::FontFeatures::default(),
        fallbacks: None,
        weight: gpui::FontWeight::NORMAL,
        style: gpui::FontStyle::Normal,
    };
    let make = |len, color| gpui::TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs = vec![make(4, gpui::red()), make(4, gpui::blue())];
    let marked = super::surface::apply_marked_underline(runs, 2..6, gpui::black());
    assert_eq!(
        marked
            .iter()
            .map(|r| (r.len, r.underline.is_some()))
            .collect::<Vec<_>>(),
        vec![(2, false), (2, true), (2, true), (2, false)]
    );
    assert_eq!(marked[1].color, gpui::red());
    assert_eq!(marked[2].color, gpui::blue());
}

#[test]
fn row_insertion_extends_vertical_spans_and_preserves_cell_attributes() {
    let mut editor = fixture(json!({"type":"doc","content":[{"type":"table","content":[
        {"type":"tableRow","content":[
            {"type":"tableCell","attrs":{"rowspan":2,"future":"retained"},"content":[{"type":"paragraph","content":[{"type":"text","text":"span"}]}]},
            {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"first"}]}]}
        ]},
        {"type":"tableRow","content":[{"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"second"}]}]}]}
    ]}]}));
    let original = editor.document.root.value();
    editor.select(Selection::caret(caret_at(&editor, &[0, 0, 1, 0], 1)));
    editor.table_add_row_after(None).unwrap();
    let value = editor.document.root.value();
    assert_eq!(
        value["content"][0]["content"][0]["content"][0]["attrs"]["rowspan"],
        3
    );
    assert_eq!(
        value["content"][0]["content"][0]["content"][0]["attrs"]["future"],
        "retained"
    );
    assert_eq!(
        value["content"][0]["content"][1]["content"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        value["content"][0]["content"][2],
        original["content"][0]["content"][1]
    );
    editor.undo().unwrap();
    assert_eq!(editor.document.root.value(), original);
}

/// A document with every node of `packages/editor/src/note/schema.ts`, written by
/// that schema.
const EVERY_NODE: &str = include_str!("every_node.json");

fn every_node() -> EditorModel {
    EditorModel::new(Document::parse(EVERY_NODE.into()).unwrap())
}

fn kinds(editor: &EditorModel) -> Vec<String> {
    let mut kinds = Vec::new();
    editor
        .document
        .root
        .children
        .visit(&mut |node| kinds.push(node.kind().to_owned()));
    kinds
}

#[test]
fn a_document_of_the_current_app_keeps_everything_when_one_word_changes() {
    let original: Value = serde_json::from_str(EVERY_NODE).unwrap();
    let mut editor = every_node();
    assert_eq!(&*editor.document.serialize().unwrap(), EVERY_NODE);
    let end = editor.document.edge_caret(true);
    editor.replace(end..end, "!").unwrap();
    let changed: Value = serde_json::from_str(&editor.document.serialize().unwrap()).unwrap();
    let mut expected = original;
    let last = expected["content"].as_array_mut().unwrap().last_mut();
    last.unwrap()["content"][0]["text"] = json!("end!");
    assert_eq!(changed, expected);
}

/// Every edit at every place leaves a document that the current app can open.
/// `LIBRELOG_EDITS=<file>` writes them, to be checked with its own schema.
#[test]
fn no_edit_leaves_a_section_without_its_title_or_its_text() {
    fn check(node: &Value) {
        let kinds: Vec<_> = node["content"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|child| child["type"].as_str().unwrap())
            .collect();
        match node["type"].as_str().unwrap() {
            "toggle" => {
                assert_eq!(kinds[0], "toggleSummary");
                assert!(kinds.len() > 1);
            }
            "callout" | "blockquote" | "tableCell" => assert!(!kinds.is_empty()),
            "listItem" | "taskItem" => assert_eq!(kinds[0], "paragraph", "{node}"),
            "session" => assert_eq!(kinds, ["paragraph"], "{node}"),
            "codeBlock" | "mathBlock" => {
                for child in node["content"].as_array().into_iter().flatten() {
                    assert!(child["type"] == "text" && child.get("marks").is_none());
                }
            }
            _ => {}
        }
        assert!(node["type"] == "toggle" || !kinds.contains(&"toggleSummary"));
        for child in node["content"].as_array().into_iter().flatten() {
            check(child);
        }
    }
    let base = every_node();
    let units = base.document.units();
    let carets: Vec<_> = (0..=units)
        .filter(|at| base.document.resolve(*at).is_ok())
        .collect();
    let mut results = std::collections::BTreeSet::new();
    let mut keep = |editor: &EditorModel| {
        let body = editor.document.serialize().unwrap();
        check(&serde_json::from_str(&body).unwrap());
        assert!(editor.document.resolve(editor.selection.head).is_ok());
        results.insert(body.to_string());
    };
    let edits: [fn(&mut EditorModel) -> super::document::EditResult<()>; 16] = [
        |it| it.type_text(it.selection.range(), "x"),
        |it| it.split_block(),
        |it| it.split_block().and_then(|()| it.split_block()),
        |it| it.backspace_smart(true),
        |it| it.delete(true),
        |it| it.delete_word(false),
        |it| it.wrap_block("callout"),
        |it| it.insert_toggle(),
        |it| it.insert_table_of_contents(),
        |it| it.set_block("mathBlock", None),
        |it| it.set_block("heading", Some(2)),
        |it| it.insert_block_atom("horizontalRule", Default::default()),
        |it| it.insert_table(),
        |it| it.toggle_list("taskList"),
        |it| it.toggle_list("bulletList"),
        |it| it.toggle_blockquote(),
    ];
    for at in &carets {
        for edit in edits {
            let mut editor = every_node();
            editor.select(Selection::caret(*at));
            if edit(&mut editor).is_ok() {
                keep(&editor);
                while editor.document.serialize().unwrap().as_ref() != EVERY_NODE {
                    let before = editor.revision;
                    editor.undo().unwrap();
                    assert_ne!(before, editor.revision, "an edit can't be undone");
                }
            }
        }
    }
    for (index, from) in carets.iter().enumerate().step_by(7) {
        for to in carets[index + 1..].iter().step_by(11) {
            let selection = Selection {
                anchor: *from,
                head: *to,
            };
            let mut editor = every_node();
            editor.select(selection);
            if editor.replace(selection.range(), "").is_ok() {
                keep(&editor);
            }
            let Ok(copied) = clipboard::copy(&every_node().document, selection, "") else {
                continue;
            };
            let (slice, open) = clipboard::parse_slice(&copied.metadata, "").unwrap();
            for place in carets.iter().step_by(23) {
                let mut editor = every_node();
                editor.select(Selection::caret(*place));
                if editor.insert_slice(slice.clone(), open).is_ok() {
                    keep(&editor);
                }
            }
        }
    }
    if let Some(file) = std::env::var_os("LIBRELOG_EDITS") {
        let results: Vec<_> = results.into_iter().collect();
        std::fs::write(file, results.join("\n")).unwrap();
    }
}

#[test]
fn a_section_opens_closes_and_is_left_with_enter() {
    let mut editor = fixture(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"Title"}]}
    ]}));
    editor.select(Selection::caret(3));
    editor.insert_toggle().unwrap();
    assert_eq!(editor.selection, Selection::caret(4));
    let toggle = editor.document.node(&[0]).unwrap();
    assert_eq!(toggle.children.render_blocks(), 2);
    // The body is reached with Enter and with the arrows while it is open.
    editor.select(Selection::caret(editor.document.edge_caret(true)));
    editor.type_text(editor.selection.range(), "body").unwrap();
    editor.toggle_section(0, toggle.id).unwrap();
    assert_eq!(
        editor.selection,
        Selection::caret(caret_at(&editor, &[0, 0], 5))
    );
    assert_eq!(super::surface::block_index(&editor.document, 10), Some(0));
    assert!(super::surface::block_layout(&editor.document, 1).is_none());
    let head = editor.selection.head;
    editor.move_grapheme(true, false).unwrap();
    assert_eq!(editor.selection.head, head);
    // Enter in the title opens it, with the rest of the title under it.
    editor.split_block().unwrap();
    assert!(!editor.document.node(&[0]).unwrap().is_closed());
    editor.select(Selection::caret(editor.document.edge_caret(true)));
    editor.split_block().unwrap();
    editor.split_block().unwrap();
    assert_eq!(kinds(&editor), ["toggle", "paragraph"]);
    assert_eq!(
        editor.document.resolve(editor.selection.head).unwrap().path,
        [1]
    );
    // And Backspace at its start takes it apart.
    editor.select(Selection::caret(caret_at(&editor, &[0, 0], 0)));
    editor.backspace_smart(false).unwrap();
    assert_eq!(kinds(&editor), ["paragraph"; 4]);
}

#[test]
fn a_callout_changes_kind_and_is_left_with_enter() {
    let mut editor = every_node();
    let callout = editor.document.node(&[3]).unwrap();
    editor.cycle_callout(callout.id).unwrap();
    let changed = editor.document.node(&[3]).unwrap();
    assert_eq!(changed.attr("kind"), Some(&json!("success")));
    assert_eq!(changed.attr("title"), Some(&json!("Remember")));
    editor.select(Selection::caret(caret_at(&editor, &[4, 0], 9)));
    editor.split_block().unwrap();
    editor.split_block().unwrap();
    let left = editor.document.node(&[5]).unwrap();
    assert_eq!((left.kind(), left.children.len()), ("paragraph", 0));
    let headings = editor.document.headings();
    assert_eq!(headings, [(1, 1, "Plan".to_owned())]);
}

#[test]
fn the_blocks_of_the_current_app_are_pasted_from_its_html() {
    let html = r#"<div data-type="callout" data-kind="tip" data-title="T"><div data-callout-body=""><p>a</p></div></div><div data-type="toggle" data-open="false"><div data-type="toggle-summary">S</div><p>b</p></div><nav data-type="table-of-contents"></nav><div data-type="math-block">x^2</div>"#;
    let (slice, _) = super::html::parse(html).unwrap();
    let value = slice.root.value();
    assert_eq!(
        value["content"][0]["attrs"],
        json!({"kind":"tip","title":"T"})
    );
    assert_eq!(value["content"][1]["attrs"], json!({"open":false}));
    assert_eq!(value["content"][1]["content"][0]["type"], "toggleSummary");
    assert_eq!(value["content"][2]["type"], "tableOfContents");
    assert_eq!(value["content"][3]["content"][0]["text"], "x^2");
}

#[gpui::test]
fn what_is_in_a_closed_section_is_found_and_shown(cx: &mut gpui::TestAppContext) {
    let text = |text: &str| json!({"type":"paragraph","content":[{"type":"text","text":text}]});
    let body = json!({"type":"doc","content":[
        text("plan"),
        {"type":"toggle","attrs":{"open":false},"content":[
            {"type":"toggleSummary","content":[{"type":"text","text":"More"}]},
            {"type":"toggle","attrs":{"open":false},"content":[
                {"type":"toggleSummary","content":[{"type":"text","text":"Deeper"}]},
                text("the plan b")
            ]}
        ]}
    ]});
    let (_folder, _store, _shell, cx) = crate::views::tests::open(cx);
    let text = body.to_string().into();
    let pane = cx.update(|window, cx| cx.new(|cx| super::EditorPane::new(text, window, cx)));
    let closed = |cx: &mut gpui::VisualTestContext| {
        pane.read_with(cx, |pane, _| {
            let document = &pane.model.as_ref().unwrap().document;
            [&[1][..], &[1, 1]].map(|path| document.node(path).unwrap().is_closed())
        })
    };
    let find = |at: usize, cx: &mut gpui::VisualTestContext| {
        pane.update(cx, |pane, cx| {
            pane.find(
                crate::views::find::Query {
                    text: "plan".into(),
                    ..Default::default()
                },
                at,
                cx,
            )
        })
    };
    assert_eq!(find(0, cx), 2);
    assert_eq!(closed(cx), [true, true]);
    assert_eq!(find(1, cx), 2);
    assert_eq!(closed(cx), [false, false]);
    assert_eq!(find(0, cx), 2);
    assert_eq!(closed(cx), [true, true]);
    find(1, cx);
    pane.update(cx, |pane, cx| {
        pane.find(Default::default(), 0, cx);
        let model = pane.model.as_ref().unwrap();
        assert_eq!(model.document.root.value(), body);
        assert_eq!(model.revision, 0);
    });
}
