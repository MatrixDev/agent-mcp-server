use crate::tools::fs::file_edit::{FileEdit, FileEditTool};

////////////////////////////////////////////////////////////////////////////////
fn edit(line: usize, old_text: &str, new_text: &str) -> FileEdit {
    serde_json::from_value(serde_json::json!({
        "line": line,
        "old_text": old_text,
        "new_text": new_text,
    }))
    .unwrap()
}

fn patch(contents: &str, edits: &[FileEdit]) -> Result<String, String> {
    FileEditTool::patch(contents, edits)
}

////////////////////////////////////////////////////////////////////////////////
#[test]
fn replaces_lines_at_exact_line() {
    let result = patch("a\nb\nc\n", &[edit(2, "b\n", "x\ny\n")]);
    assert_eq!(result.unwrap(), "a\nx\ny\nc\n");
}

#[test]
fn replaces_duplicate_at_given_line() {
    let contents = "}\nfn a\n}\nfn b\n}\n";
    assert_eq!(patch(contents, &[edit(3, "}", "};")]).unwrap(), "}\nfn a\n};\nfn b\n}\n");
    assert_eq!(patch(contents, &[edit(5, "}", "};")]).unwrap(), "}\nfn a\n}\nfn b\n};\n");
}

#[test]
fn rejects_wrong_line_even_if_text_exists_elsewhere() {
    let error = patch("a\nb\nc\n", &[edit(1, "b\n", "x\n")]).unwrap_err();
    assert!(error.contains("doesn't match, found:\na"), "{error}");
}

#[test]
fn ignores_trailing_whitespace() {
    assert_eq!(patch("a  \nb\n", &[edit(1, "a\nb", "x")]).unwrap(), "x\n");
    assert_eq!(patch("a\nb\n", &[edit(1, "a \t\nb  ", "x")]).unwrap(), "x\n");
}

#[test]
fn rejects_leading_whitespace_difference() {
    assert!(patch("    a\n", &[edit(1, "a", "x")]).is_err());
    assert!(patch("a\n", &[edit(1, "  a", "x")]).is_err());
}

#[test]
fn rejects_partial_line() {
    assert!(patch("fn foo() {\n", &[edit(1, "fn foo(", "fn bar(")]).is_err());
}

#[test]
fn rejects_old_text_past_end() {
    let error = patch("a\nb\n", &[edit(2, "b\nc\n", "x")]).unwrap_err();
    assert!(error.contains("(line 2) is out of bounds, file has 2 lines"), "{error}");
}

#[test]
fn rejects_line_past_end() {
    let error = patch("a\n", &[edit(5, "", "x")]).unwrap_err();
    assert!(error.contains("(line 5) is out of bounds"), "{error}");
}

#[test]
fn applies_multiple_edits_using_original_lines() {
    let edits = [edit(1, "a\n", "a1\na2\na3\n"), edit(3, "c\n", "C\n"), edit(5, "e\n", "")];
    assert_eq!(patch("a\nb\nc\nd\ne\n", &edits).unwrap(), "a1\na2\na3\nb\nC\nd\n");
}

#[test]
fn edit_order_does_not_matter() {
    let edits = [edit(3, "c\n", "C\n"), edit(1, "a\n", "A\n")];
    assert_eq!(patch("a\nb\nc\n", &edits).unwrap(), "A\nb\nC\n");
}

#[test]
fn rejects_overlapping_edits() {
    let edits = [edit(1, "a\nb\n", "x\n"), edit(2, "b\nc\n", "y\n")];
    let error = patch("a\nb\nc\n", &edits).unwrap_err();
    assert!(error.contains("edit #1 (line 1) overlaps or touches edit #2 (line 2)"), "{error}");
}

#[test]
fn rejects_edits_on_same_line() {
    let error = patch("a\nb\nc\n", &[edit(2, "", "x"), edit(2, "b", "B")]).unwrap_err();
    assert!(error.contains("overlaps"), "{error}");
    assert!(patch("a\nb\nc\n", &[edit(2, "", "x"), edit(2, "", "y")]).is_err());
}

#[test]
fn rejects_adjacent_edits() {
    assert!(patch("a\nb\nc\n", &[edit(3, "", "x"), edit(2, "b", "B")]).is_err());
    assert!(patch("a\nb\nc\n", &[edit(2, "b", "B"), edit(3, "c", "C")]).is_err());
}

#[test]
fn reports_every_failed_edit() {
    let edits = [edit(1, "nope", "x"), edit(3, "c", "C"), edit(5, "missing", "y")];
    let error = patch("a\nb\nc\nd\ne\n", &edits).unwrap_err();
    assert!(error.contains("edit #1") && error.contains("edit #3") && !error.contains("edit #2"), "{error}");
}

#[test]
fn mismatch_shows_found_lines() {
    let error = patch("a\nb\nc\nd\ne\n", &[edit(3, "c\nzzz", "x")]).unwrap_err();
    assert!(error.contains("(line 3) doesn't match, found:\nc\nd"), "{error}");
}

#[test]
fn inserts_before_line() {
    assert_eq!(patch("a\nb\n", &[edit(2, "", "x")]).unwrap(), "a\nx\nb\n");
}

#[test]
fn appends_to_end() {
    assert_eq!(patch("a\nb\n", &[edit(3, "", "c")]).unwrap(), "a\nb\nc\n");
}

#[test]
fn appends_after_last_line_without_newline() {
    assert_eq!(patch("a\nb", &[edit(3, "", "c")]).unwrap(), "a\nb\nc");
}

#[test]
fn replaces_last_line_without_newline() {
    assert_eq!(patch("a\nb", &[edit(2, "b", "x")]).unwrap(), "a\nx");
}

#[test]
fn deletes_lines() {
    assert_eq!(patch("a\nb\nc\n", &[edit(2, "b\n", "")]).unwrap(), "a\nc\n");
}

#[test]
fn deletes_all_lines() {
    assert_eq!(patch("a\nb\n", &[edit(1, "a\nb\n", "")]).unwrap(), "");
}

#[test]
fn inserts_into_empty_file() {
    assert_eq!(patch("", &[edit(1, "", "a")]).unwrap(), "a\n");
}

#[test]
fn keeps_crlf_line_endings() {
    let result = patch("a\r\nb\r\nc\r\n", &[edit(2, "b\nc\n", "x\ny")]);
    assert_eq!(result.unwrap(), "a\r\nx\r\ny\r\n");
}

#[test]
fn rejects_empty_edits() {
    assert!(patch("a\n", &[]).is_err());
}

#[test]
fn deletes_and_inserts_together() {
    let edits = [edit(2, "b", ""), edit(4, "", "x")];
    assert_eq!(patch("a\nb\nc\nd\n", &edits).unwrap(), "a\nc\nx\nd\n");
}
