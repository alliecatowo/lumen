//! Markdown → code block extraction with source location tracking

use std::collections::HashSet;

use crate::compiler::tokens::Span;

/// A code block extracted from a Markdown file
#[derive(Debug, Clone)]
pub struct CodeBlock {
    /// The raw source code inside the fenced block
    pub code: String,
    /// Language tag (should be "lumen" or "lm")
    pub language: String,
    /// Span covering the entire fenced block in the original file
    pub span: Span,
    /// Byte offset where the code content starts (after the opening fence)
    pub code_offset: usize,
    /// Line number where the code content starts (1-based)
    pub code_start_line: usize,
}

/// A top-level directive line (starts with @)
#[derive(Debug, Clone)]
pub struct DirectiveLine {
    /// Directive name (without the leading `@`)
    pub name: String,
    /// Optional directive value
    pub value: Option<String>,
    /// Source span of the directive line
    pub span: Span,
}

/// Result of extracting blocks from Markdown
#[derive(Debug, Clone)]
pub struct ExtractResult {
    /// Extracted Lumen code blocks in document order
    pub code_blocks: Vec<CodeBlock>,
    /// Extracted top-level directives found outside fenced code blocks
    pub directives: Vec<DirectiveLine>,
    /// True when at least one fenced lumen/lm block was found.
    pub has_fenced_blocks: bool,
}

/// Fence delimiter character supported by CommonMark fenced code blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FenceChar {
    Backtick,
    Tilde,
}

impl FenceChar {
    fn as_byte(self) -> u8 {
        match self {
            Self::Backtick => b'`',
            Self::Tilde => b'~',
        }
    }
}

/// Parsed CommonMark opening code fence.
struct OpeningFence {
    ch: FenceChar,
    len: usize,
    lang: String,
}

/// State tracked for an open `lumen`/`lm` fenced code block.
struct LumenFence {
    ch: FenceChar,
    len: usize,
    lang: String,
    opening_line: String,
    code: String,
    has_lines: bool,
    start_offset: usize,
    start_line: usize,
    code_start_line: usize,
    code_start_offset: usize,
}

/// Active fenced code block state while scanning Markdown lines.
enum FenceState {
    /// Outside any fenced code block.
    None,
    /// Inside a `lumen` or `lm` fenced code block whose lines are collected.
    Lumen(Box<LumenFence>),
    /// Inside a non-lumen fenced code block whose lines are ignored.
    Ignored { ch: FenceChar, len: usize },
}

/// Extract Lumen code blocks and directives from a Markdown file.
///
/// Code blocks are CommonMark fenced blocks (3+ backticks or tildes, indented
/// by 0–3 spaces) tagged `lumen` or `lm` (case-insensitive). Non-lumen fenced
/// blocks (such as `python`, `yaml`, `markdown`, tilde fences, or bare fences
/// with no language tag) are completely isolated so directives and nested
/// fences inside them are ignored. Directives are lines starting with `@`
/// outside any fenced code block.
pub fn extract_blocks(source: &str) -> ExtractResult {
    let mut code_blocks = Vec::new();
    let mut directives = Vec::new();
    let mut has_fenced_blocks = false;
    let mut has_outside_fence_lumen_code = false;
    let mut directive_line_indices = HashSet::new();

    let mut state = FenceState::None;
    let mut byte_offset: usize = 0;

    // Normalize line endings (handle CRLF)
    let normalized = source.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    for (line_idx, &line) in lines.iter().enumerate() {
        let line_num = line_idx + 1; // 1-based
        let line_start = byte_offset;
        byte_offset += line.len() + 1; // +1 for newline

        state = match state {
            FenceState::None => {
                if let Some(open) = parse_opening_fence(line) {
                    if open.lang == "lumen" || open.lang == "lm" {
                        FenceState::Lumen(Box::new(LumenFence {
                            ch: open.ch,
                            len: open.len,
                            lang: open.lang,
                            opening_line: line.to_string(),
                            code: String::new(),
                            has_lines: false,
                            start_offset: line_start,
                            start_line: line_num,
                            code_start_line: line_num + 1,
                            code_start_offset: (line_start + line.len() + 1).min(normalized.len()),
                        }))
                    } else {
                        FenceState::Ignored {
                            ch: open.ch,
                            len: open.len,
                        }
                    }
                } else {
                    let trimmed = line.trim();
                    if let Some(directive) =
                        parse_directive_line(trimmed, line_start, line.len(), line_num)
                    {
                        directives.push(directive);
                        directive_line_indices.insert(line_idx);
                        has_outside_fence_lumen_code = true;
                    } else if looks_like_lumen_line(trimmed) {
                        has_outside_fence_lumen_code = true;
                    }
                    FenceState::None
                }
            }
            FenceState::Ignored { ch, len } => {
                if is_closing_fence(line, ch, len) {
                    FenceState::None
                } else {
                    FenceState::Ignored { ch, len }
                }
            }
            FenceState::Lumen(mut fence) => {
                if is_closing_fence(line, fence.ch, fence.len) {
                    code_blocks.push(CodeBlock {
                        code: fence.code,
                        language: fence.lang,
                        span: Span::new(
                            fence.start_offset,
                            line_start + line.len(),
                            fence.start_line,
                            1,
                        ),
                        code_offset: fence.code_start_offset,
                        code_start_line: fence.code_start_line,
                    });
                    has_fenced_blocks = true;
                    FenceState::None
                } else {
                    if fence.has_lines {
                        fence.code.push('\n');
                    }
                    fence.code.push_str(line);
                    fence.has_lines = true;
                    FenceState::Lumen(fence)
                }
            }
        };
    }

    // Preserve an unclosed lumen/lm fence starting at its opening fence line so
    // downstream lexing reports an unterminated block at the exact location.
    // Per CommonMark §4.5, an unclosed non-lumen fence simply runs to EOF and is ignored.
    if let FenceState::Lumen(fence) = state {
        let mut unclosed_code = fence.opening_line;
        if fence.has_lines {
            unclosed_code.push('\n');
            unclosed_code.push_str(&fence.code);
        }
        code_blocks.push(CodeBlock {
            code: unclosed_code,
            language: fence.lang,
            span: Span::new(fence.start_offset, normalized.len(), fence.start_line, 1),
            code_offset: fence.start_offset,
            code_start_line: fence.start_line,
        });
    }

    if code_blocks.is_empty() && has_outside_fence_lumen_code {
        // Treat unfenced code as markdown-native source while preserving directive handling.
        let fallback_code: String = lines
            .iter()
            .enumerate()
            .map(|(line_idx, &line)| {
                if directive_line_indices.contains(&line_idx) {
                    ""
                } else {
                    line
                }
            })
            .collect::<Vec<&str>>()
            .join("\n");
        code_blocks.push(CodeBlock {
            code: fallback_code,
            language: "lumen".to_string(),
            span: Span::new(0, normalized.len(), 1, 1),
            code_offset: 0,
            code_start_line: 1,
        });
    }

    ExtractResult {
        code_blocks,
        directives,
        has_fenced_blocks,
    }
}

/// Parse a CommonMark opening code fence (3+ backticks or tildes, 0–3 leading spaces).
///
/// Per CommonMark §4.5, a backtick fence info string cannot contain any backtick
/// characters (preventing inline code spans from opening a fence).
/// Tilde fence info strings may contain any characters.
fn parse_opening_fence(line: &str) -> Option<OpeningFence> {
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let after_indent = &line[leading_spaces..];
    let ch = match after_indent.as_bytes().first().copied()? {
        b'`' => FenceChar::Backtick,
        b'~' => FenceChar::Tilde,
        _ => return None,
    };
    let fence_byte = ch.as_byte();
    let len = after_indent
        .bytes()
        .take_while(|&b| b == fence_byte)
        .count();
    if len < 3 {
        return None;
    }
    let rest = &after_indent[len..];
    if ch == FenceChar::Backtick && rest.contains('`') {
        return None;
    }
    let lang = rest.trim().to_lowercase();
    Some(OpeningFence { ch, len, lang })
}

/// Return `true` if `line` closes an open fence of character `ch` and length `opening_len`.
///
/// Per CommonMark §4.5, a closing fence may be indented 0–3 spaces, must use the same
/// fence character with length `>= opening_len`, and may only have trailing whitespace.
fn is_closing_fence(line: &str, ch: FenceChar, opening_len: usize) -> bool {
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let after_indent = &line[leading_spaces..];
    let fence_byte = ch.as_byte();
    let count = after_indent
        .bytes()
        .take_while(|&b| b == fence_byte)
        .count();
    if count < opening_len {
        return false;
    }
    after_indent[count..].trim().is_empty()
}

/// Parse a top-level `@directive` line outside fenced code blocks.
fn parse_directive_line(
    trimmed: &str,
    line_start: usize,
    line_len: usize,
    line_num: usize,
) -> Option<DirectiveLine> {
    let stripped = trimmed.strip_prefix('@')?;
    let directive_text = stripped.trim();
    let (name, value) = if let Some(space_idx) = directive_text.find(char::is_whitespace) {
        let n = directive_text[..space_idx].to_string();
        let v = directive_text[space_idx..]
            .trim()
            .trim_matches('"')
            .to_string();
        (n, Some(v))
    } else {
        (directive_text.to_string(), None)
    };
    Some(DirectiveLine {
        name,
        value,
        span: Span::new(line_start, line_start + line_len, line_num, 1),
    })
}

fn looks_like_lumen_line(trimmed: &str) -> bool {
    trimmed
        .split_whitespace()
        .next()
        .is_some_and(is_lumen_code_starter)
}

fn is_lumen_code_starter(first: &str) -> bool {
    matches!(
        first,
        "record"
            | "enum"
            | "cell"
            | "agent"
            | "effect"
            | "handler"
            | "import"
            | "use"
            | "grant"
            | "type"
            | "const"
            | "pub"
            | "async"
            | "trait"
            | "impl"
            | "let"
            | "if"
            | "for"
            | "while"
            | "loop"
            | "match"
            | "return"
            | "halt"
            | "break"
            | "continue"
            | "emit"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_simple() {
        let src = r#"@lumen 1
@package "test"

# Hello

```lumen
record Foo
  x: Int
end
```

Some prose here.

```lumen
cell main() -> Int
  return 42
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.directives.len(), 2);
        assert_eq!(result.directives[0].name, "lumen");
        assert_eq!(result.directives[0].value, Some("1".to_string()));
        assert_eq!(result.directives[1].name, "package");
        assert_eq!(result.directives[1].value, Some("test".to_string()));

        assert_eq!(result.code_blocks.len(), 2);
        assert!(result.code_blocks[0].code.contains("record Foo"));
        assert!(result.code_blocks[1].code.contains("cell main"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_extract_non_lumen_blocks_ignored() {
        let src = r#"
```python
print("hello")
```

```lumen
cell greet() -> String
  return "hello"
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell greet"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_nested_code_fences() {
        let src = r#"
````lumen
record Example
  code: String
end

cell demo() -> String
  let x = "```lumen\ncell foo()\nend\n```"
  return x
end
````
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("```lumen"));
        assert!(result.code_blocks[0].code.contains("cell foo"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_language_alias_lm() {
        let src = r#"
```lm
cell test() -> Int
  42
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].language, "lm");
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_case_insensitive_language() {
        let src = r#"
```Lumen
cell test() -> Int
  42
end
```

```LUMEN
cell test2() -> Int
  84
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 2);
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(result.code_blocks[1].code.contains("cell test2"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_empty_code_block() {
        let src = r#"
```lumen
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].code, "");
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_trailing_whitespace_on_fence() {
        let src = r#"
```lumen
cell test() -> Int
  42
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_windows_line_endings() {
        let src = "```lumen\r\ncell test() -> Int\r\n  42\r\nend\r\n```\r\n";
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(result.code_blocks[0].code.contains("42"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_no_final_newline() {
        let src = "```lumen\ncell test() -> Int\n  42\nend\n```";
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_multiple_blocks_line_tracking() {
        let src = r#"First line

```lumen
cell first() -> Int
  1
end
```

Middle prose here.

```lumen
cell second() -> Int
  2
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 2);
        // First block starts on line 3 (after blank line and "First line")
        assert_eq!(result.code_blocks[0].code_start_line, 4);
        // Second block starts after first block + prose
        assert!(result.code_blocks[1].code_start_line > result.code_blocks[0].code_start_line);
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_indented_code_blocks_ignored() {
        let src = r#"
Regular text.

    This is an indented code block
    It should be ignored

```lumen
cell test() -> Int
  42
end
```
"#;
        let result = extract_blocks(src);
        // Only the fenced block should be extracted
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell test"));
        assert!(!result.code_blocks[0].code.contains("indented code block"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_backticks_inside_code() {
        let src = r#"
```lumen
cell demo() -> String
  let msg = "Use ``` for code fences"
  return msg
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0]
            .code
            .contains("Use ``` for code fences"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_unfenced_source_fallback_extracts_code() {
        let src = r#"
@doc_mode true

cell main() -> Int
  return 42
end
"#;
        let result = extract_blocks(src);
        assert_eq!(result.directives.len(), 1);
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell main"));
        assert!(!result.has_fenced_blocks);
    }

    #[test]
    fn test_prose_only_markdown_does_not_fallback_to_code() {
        let src = r#"# Heading

This is documentation only.
"#;
        let result = extract_blocks(src);
        assert!(result.code_blocks.is_empty());
        assert!(!result.has_fenced_blocks);
    }

    #[test]
    fn test_directives_inside_non_lumen_fences_do_not_leak() {
        let src = r#"# Doc

```python
@deterministic true
def f():
    pass
```

```yaml
@strict true
key: value
```

```lumen
cell main() -> String
  return uuid()
end
```
"#;
        let result = extract_blocks(src);
        assert!(
            result.directives.is_empty(),
            "directives inside python/yaml fences must not leak: {:?}",
            result.directives
        );
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell main"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_nested_lumen_inside_four_backtick_markdown_not_extracted() {
        let src = r#"# Documentation Example

````markdown
@deterministic true

```lumen
cell nested_example() -> Int
  return 99
end
```
````
"#;
        let result = extract_blocks(src);
        assert!(result.directives.is_empty());
        assert!(
            result.code_blocks.is_empty(),
            "nested lumen block inside ````markdown must not be extracted"
        );
        assert!(!result.has_fenced_blocks);
    }

    #[test]
    fn test_tilde_fences_isolate_directives_and_nested_blocks() {
        let src = r#"# Tilde Examples

~~~python
@deterministic true
@strict true
def f():
    pass
~~~

~~~~markdown
@doc_mode true
```lumen
cell fake() -> Int
  return 1
end
```
~~~
still inside 4-tilde fence
~~~~

```lumen
cell real() -> Int
  return 42
end
```
"#;
        let result = extract_blocks(src);
        assert!(result.directives.is_empty());
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell real"));
        assert!(!result.code_blocks[0].code.contains("cell fake"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_lumen_immediately_after_closed_non_lumen_fence_line_numbers() {
        // Line 1: ```python
        // Line 2: @deterministic true
        // Line 3: print("hi")
        // Line 4: ```
        // Line 5: ```lumen
        // Line 6: cell main() -> Int
        // Line 7:   return 42
        // Line 8: end
        // Line 9: ```
        let src = "```python\n@deterministic true\nprint(\"hi\")\n```\n```lumen\ncell main() -> Int\n  return 42\nend\n```\n";
        let result = extract_blocks(src);
        assert!(result.directives.is_empty());
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].code_start_line, 6);
        assert_eq!(
            result.code_blocks[0].code,
            "cell main() -> Int\n  return 42\nend"
        );
        assert!(src[result.code_blocks[0].code_offset..].starts_with("cell main() -> Int"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_four_backtick_lumen_fence_with_inner_triple_backticks() {
        let src = r#"````lumen
cell demo() -> String
  let snippet = """
```
not a closing fence
```
"""
  return snippet
end
````
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].code_start_line, 2);
        assert!(result.code_blocks[0].code.contains("not a closing fence"));
        assert!(result.code_blocks[0].code.contains("return snippet"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_inline_triple_backticks_do_not_open_fence() {
        let src = r#"```inline code``` is not a fenced block.

@strict true

```lumen
cell main() -> Int
  return 7
end
```
"#;
        let result = extract_blocks(src);
        assert_eq!(result.directives.len(), 1);
        assert_eq!(result.directives[0].name, "strict");
        assert_eq!(result.directives[0].value, Some("true".to_string()));
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("cell main"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_bare_fence_and_unfenced_docstring_compatibility() {
        // In markdown with a lumen block, a bare ``` fence isolates directives.
        let md_src = r#"```
@deterministic true
plain output
```

```lumen
cell main() -> Int
  return 1
end
```
"#;
        let md_result = extract_blocks(md_src);
        assert!(md_result.directives.is_empty());
        assert_eq!(md_result.code_blocks.len(), 1);
        assert!(md_result.has_fenced_blocks);

        // In unfenced .lm source with a triple-backtick docstring, fallback preserves
        // the docstring and code without leaking `@` lines from inside the docstring.
        let raw_src = r#"```
@param n Input number
Doubles an integer value.
```
cell double(n: Int) -> Int
  return n * 2
end
"#;
        let raw_result = extract_blocks(raw_src);
        assert!(raw_result.directives.is_empty());
        assert_eq!(raw_result.code_blocks.len(), 1);
        assert!(!raw_result.has_fenced_blocks);
        assert!(raw_result.code_blocks[0].code.contains("@param n"));
        assert!(raw_result.code_blocks[0].code.contains("cell double"));
    }

    #[test]
    fn test_unclosed_non_lumen_vs_unclosed_lumen_fence() {
        // CommonMark: unclosed non-lumen fence runs to EOF and is ignored completely.
        let unclosed_py = r#"# Notes

```python
@deterministic true
cell not_lumen() -> Int
  return 1
end
"#;
        let py_result = extract_blocks(unclosed_py);
        assert!(py_result.directives.is_empty());
        assert!(py_result.code_blocks.is_empty());
        assert!(!py_result.has_fenced_blocks);

        // Unclosed lumen fence preserves the opening fence at its exact 1-based line
        // so downstream lexing reports `UnterminatedMarkdownBlock`.
        let unclosed_lumen = "# Unclosed\n\n```lumen\ncell main() -> Int\n  return 1\nend\n";
        let lumen_result = extract_blocks(unclosed_lumen);
        assert_eq!(lumen_result.code_blocks.len(), 1);
        assert_eq!(lumen_result.code_blocks[0].code_start_line, 3);
        assert!(lumen_result.code_blocks[0].code.starts_with("```lumen\n"));
        assert!(!lumen_result.has_fenced_blocks);
    }

    #[test]
    fn test_tilde_lumen_fence_and_closing_fence_rules() {
        let src = r#"~~~lumen
cell demo() -> String
  let s = """
```
inner backticks do not close tilde fence
```
"""
  return s
end
~~~not-a-closing-fence
still inside tilde lumen fence
~~~~
"#;
        let result = extract_blocks(src);
        assert_eq!(result.code_blocks.len(), 1);
        assert_eq!(result.code_blocks[0].language, "lumen");
        assert!(result.code_blocks[0].code.contains("inner backticks"));
        assert!(result.code_blocks[0]
            .code
            .contains("~~~not-a-closing-fence"));
        assert!(result.has_fenced_blocks);
    }

    #[test]
    fn test_indented_fence_commonmark_spaces() {
        let src = r#"   ```python
   @deterministic true
   ```

    ```lumen
    cell indented_four_spaces() -> Int
      return 0
    end
    ```

  ```lumen
  cell indented_two_spaces() -> Int
    return 42
  end
  ```
"#;
        let result = extract_blocks(src);
        assert!(result.directives.is_empty());
        assert_eq!(result.code_blocks.len(), 1);
        assert!(result.code_blocks[0].code.contains("indented_two_spaces"));
        assert!(!result.code_blocks[0].code.contains("indented_four_spaces"));
        assert!(result.has_fenced_blocks);
    }
}
