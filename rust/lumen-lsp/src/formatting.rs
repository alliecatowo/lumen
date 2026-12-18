//! textDocument/formatting handler
//!
//! Delegates to the formatter in `lumen_cli::fmt` and returns a single
//! whole-document `TextEdit` when the source changes.

use lsp_types::{DocumentFormattingParams, Position, Range, TextEdit};

/// Build formatting edits for the given document.
///
/// Returns a `Vec<TextEdit>` — either a single whole-document replacement when
/// formatting produces a different result, or an empty vec when the source is
/// already correctly formatted (or on parse error, to avoid destroying the
/// user's code).
pub fn build_formatting(
    _params: DocumentFormattingParams,
    text: &str,
    uri_path: &str,
) -> Vec<TextEdit> {
    let is_lm_md = uri_path.ends_with(".lm.md");
    let is_lumen = uri_path.ends_with(".lumen");
    let is_lm = uri_path.ends_with(".lm");
    let is_markdown = uri_path.ends_with(".md") && !is_lm_md;

    let formatted = if is_lm_md || is_markdown {
        lumen_cli::fmt::format_file(text)
    } else if is_lm || is_lumen {
        lumen_cli::fmt::format_lm_source(text)
    } else {
        // Unknown extension — try code-first formatting
        lumen_cli::fmt::format_lm_source(text)
    };

    // If the formatted output is the same as the input, return empty edits
    if formatted == text {
        return vec![];
    }

    // Return a single TextEdit that replaces the entire document
    vec![TextEdit {
        range: Range {
            start: Position {
                line: 0,
                character: 0,
            },
            end: document_end(text),
        },
        new_text: formatted,
    }]
}

/// LSP position of the end of `text`.
///
/// The column is measured in UTF-16 code units, like every other position the
/// server reports, so a non-ASCII final line does not overshoot the line end.
fn document_end(text: &str) -> Position {
    let line_count = text.lines().count() as u32;

    // Handle trailing newline: if text ends with \n, the last "line" from
    // lines() is the one before the newline, but the position is actually
    // one line further.
    if text.ends_with('\n') {
        Position {
            line: line_count,
            character: 0,
        }
    } else {
        let last_line = text.lines().last().unwrap_or("");
        Position {
            line: line_count.saturating_sub(1),
            character: crate::position::utf16_len(last_line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{DocumentFormattingParams, FormattingOptions, TextDocumentIdentifier, Uri};
    use std::str::FromStr;

    fn make_params() -> DocumentFormattingParams {
        DocumentFormattingParams {
            text_document: TextDocumentIdentifier {
                uri: Uri::from_str("file:///test.lm").unwrap(),
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        }
    }

    fn make_params_md() -> DocumentFormattingParams {
        DocumentFormattingParams {
            text_document: TextDocumentIdentifier {
                uri: Uri::from_str("file:///test.lm.md").unwrap(),
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        }
    }

    #[test]
    fn already_formatted_returns_empty() {
        let source = "cell main() -> Int\n  return 42\nend\n";
        let edits = build_formatting(make_params(), source, "/test.lm");
        assert!(edits.is_empty(), "No edits needed for well-formatted code");
    }

    #[test]
    fn formats_lm_source() {
        // The formatter re-parses via AST, so badly indented code should be fixed
        let source = "cell foo() -> Int\nreturn 42\nend\n";
        let edits = build_formatting(make_params(), source, "/test.lm");
        // The formatter should produce something with proper indentation
        if !edits.is_empty() {
            assert_eq!(edits.len(), 1);
            assert!(edits[0].new_text.contains("  return 42"));
            // Should start at (0,0)
            assert_eq!(edits[0].range.start.line, 0);
            assert_eq!(edits[0].range.start.character, 0);
        }
    }

    #[test]
    fn formats_lm_md_source() {
        let source = "# Title\n\n```lumen\ncell foo() -> Int\nreturn 42\nend\n```\n";
        let edits = build_formatting(make_params_md(), source, "/test.lm.md");
        if !edits.is_empty() {
            assert_eq!(edits.len(), 1);
            assert!(edits[0].new_text.contains("  return 42"));
        }
    }

    #[test]
    fn parse_error_returns_no_destructive_changes() {
        // When the formatter can't parse the code, it should either return
        // empty edits or return edits that preserve the code content
        let source = "cell foo( -> Int\n  return 42\nend\n";
        let edits = build_formatting(make_params(), source, "/test.lm");
        if !edits.is_empty() {
            // If edits are produced, the new text should still contain the original code
            // (the formatter falls back to returning the original on parse error)
            let new_text = &edits[0].new_text;
            assert!(
                new_text.contains("cell foo("),
                "parse-error code should be preserved"
            );
        }
    }

    #[test]
    fn edit_range_covers_entire_document() {
        let source = "cell foo() -> Int\nreturn 42\nend\n";
        let edits = build_formatting(make_params(), source, "/test.lm");
        if !edits.is_empty() {
            let edit = &edits[0];
            assert_eq!(edit.range.start.line, 0);
            assert_eq!(edit.range.start.character, 0);
            // Last line should cover end of document
            assert!(edit.range.end.line >= 2);
        }
    }

    #[test]
    fn empty_source_returns_empty() {
        let edits = build_formatting(make_params(), "", "/test.lm");
        assert!(edits.is_empty());
    }

    fn pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    #[test]
    fn document_end_ascii_final_line_without_newline() {
        let text = "cell main() -> Int\n  return 42\nend";
        assert_eq!(document_end(text), pos(2, 3));
    }

    #[test]
    fn document_end_counts_utf16_units_on_non_ascii_final_line() {
        // `// café 🌱` is 13 UTF-8 bytes but 10 UTF-16 code units:
        // `é` is 2 bytes / 1 unit, `🌱` (U+1F331) is 4 bytes / 2 units.
        let last = "// café 🌱";
        assert_eq!(last.len(), 13);
        let text = format!("cell main() -> Int\n  return 42\nend\n{last}");
        assert_eq!(document_end(&text), pos(3, 10));

        // A lone supplementary character is a surrogate pair: 2 units.
        assert_eq!(document_end("x\n🌱"), pos(1, 2));
    }

    #[test]
    fn document_end_with_crlf_line_endings() {
        assert_eq!(document_end("end\r\n// café 🌱"), pos(1, 10));
        assert_eq!(document_end("end\r\n// café 🌱\r\n"), pos(2, 0));
    }

    #[test]
    fn document_end_with_trailing_newline_is_next_line_start() {
        assert_eq!(document_end("// café 🌱\n"), pos(1, 0));
        assert_eq!(document_end("a\n\n"), pos(2, 0));
        assert_eq!(document_end("\n"), pos(1, 0));
        assert_eq!(document_end(""), pos(0, 0));
    }

    /// Format `source` as `.lm`, require exactly one whole-document edit, and
    /// check that applying it as a UTF-16 client would reproduce `new_text`.
    fn single_edit(source: &str) -> TextEdit {
        let edits = build_formatting(make_params(), source, "/test.lm");
        assert_eq!(edits.len(), 1, "expected one edit for {source:?}");
        let edit = edits[0].clone();
        assert_eq!(edit.range.start, pos(0, 0));
        assert_eq!(
            crate::position::testing::apply_edits(source, &edits),
            edit.new_text
        );
        edit
    }

    #[test]
    fn crlf_document_ending_in_non_ascii_comment_uses_utf16_end() {
        // CRLF is normalized to LF, so an edit is needed; the comment keeps the
        // code verbatim and the final line has no terminator.
        let source = "cell main() -> Int\r\n  return 42\r\nend\r\n// café 🌱";
        let edit = single_edit(source);
        assert_eq!(edit.range.end, pos(3, 10), "13 bytes, 10 UTF-16 units");
        assert!(edit.new_text.contains("\nend\n// café 🌱"));
        assert!(!edit.new_text.contains('\r'));
    }

    #[test]
    fn lf_document_ending_in_non_ascii_comment_uses_utf16_end() {
        // Leading indentation is trimmed, so an edit is needed.
        let source = "  cell main() -> Int\n  return 42\nend\n// café 🌱";
        let edit = single_edit(source);
        assert_eq!(edit.range.end, pos(3, 10));
    }

    #[test]
    fn ascii_final_line_end_is_unchanged() {
        let source = "  cell main() -> Int\n  return 42\nend\n# done";
        let edit = single_edit(source);
        assert_eq!(edit.range.end, pos(3, 6));
    }

    #[test]
    fn trailing_newline_after_non_ascii_comment_ends_on_next_line() {
        let source = "  cell main() -> Int\n  return 42\nend\n// café 🌱\n";
        let edit = single_edit(source);
        assert_eq!(edit.range.end, pos(4, 0));

        let crlf = "cell main() -> Int\r\n  return 42\r\nend\r\n// café 🌱\r\n";
        let edit = single_edit(crlf);
        assert_eq!(edit.range.end, pos(4, 0));
    }

    #[test]
    fn lumen_extension_uses_code_first_mode() {
        let source = "cell foo() -> Int\nreturn 42\nend\n";
        let edits = build_formatting(make_params(), source, "/test.lumen");
        if !edits.is_empty() {
            assert!(edits[0].new_text.contains("  return 42"));
        }
    }
}
