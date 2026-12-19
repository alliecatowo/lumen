//! Docs-as-tests: extract and validate code blocks from documentation.
//!
//! Parses fenced Lumen code blocks from Markdown documentation and runs
//! them through the compiler to verify correctness.

use std::time::Instant;

// ════════════════════════════════════════════════════════════════════
// Types
// ════════════════════════════════════════════════════════════════════

/// Executes a compiled doc module (runs `main`); `Err` carries the runtime diagnostic.
pub type DocExecutor = dyn Fn(&crate::compiler::lir::LirModule) -> Result<(), String>;

/// Directive controlling how a code block is tested.
#[derive(Debug, Clone, PartialEq)]
pub enum DocDirective {
    /// Must compile without errors (default for `lumen` blocks).
    CompileOk,
    /// Must produce a compile error whose message contains the given string.
    CompileError(String),
    /// Must compile and run successfully.
    RunOk,
    /// Skip this block entirely.
    Skip,
    /// This block is not a test (e.g., pseudo-code).
    NoTest,
    /// The block cannot be tested as written (unrecognized directive or
    /// missing closing fence). Always fails, with the contained diagnostic.
    Invalid(String),
}

/// A code block extracted from a documentation file.
#[derive(Debug, Clone)]
pub struct DocCodeBlock {
    /// The source code inside the fenced block.
    pub source: String,
    /// Language tag (e.g., "lumen", "lm").
    pub language: String,
    /// Line number in the original document where the code starts. For
    /// [`DocDirective::Invalid`] blocks, the line of the opening fence.
    pub line_number: usize,
    /// Source file path.
    pub file: String,
    /// Directive controlling how the block should be tested.
    pub directive: DocDirective,
}

/// Result of running a single doc test block.
#[derive(Debug, Clone)]
pub struct DocTestResult {
    pub block: DocCodeBlock,
    pub passed: bool,
    pub message: String,
    pub duration_ms: u64,
}

/// Summary of running all doc tests.
#[derive(Debug, Clone)]
pub struct DocTestSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub results: Vec<DocTestResult>,
}

// ════════════════════════════════════════════════════════════════════
// DocExtractor
// ════════════════════════════════════════════════════════════════════

/// Extracts testable code blocks from documentation content.
pub struct DocExtractor;

impl DocExtractor {
    /// Extract all testable code blocks from content (auto-detects markdown).
    pub fn extract_blocks(content: &str, file: &str) -> Vec<DocCodeBlock> {
        Self::extract_from_markdown(content, file)
    }

    /// Extract code blocks from Markdown content.
    ///
    /// Finds fenced code blocks with `lumen` or `lm` language tags and
    /// parses directives from the info string. Every fence, whatever its
    /// language, is consumed up to its matching closing fence, so fence
    /// syntax shown inside a longer outer fence is not extracted.
    ///
    /// A fence that is never closed, or a `lumen` block that runs into a new
    /// opening fence, yields a [`DocDirective::Invalid`] block.
    pub fn extract_from_markdown(content: &str, file: &str) -> Vec<DocCodeBlock> {
        let mut blocks = Vec::new();
        let lines: Vec<&str> = content.lines().collect();
        let mut i = 0;

        while i < lines.len() {
            let Some(open) = parse_fence(lines[i]) else {
                i += 1;
                continue;
            };
            let (language, mut directive) = Self::parse_info_string(open.info);
            let is_lumen = language == "lumen" || language == "lm";

            // The first line that either closes this fence or, inside a Lumen
            // block, opens another one (which Lumen source never contains).
            let end = (i + 1..lines.len()).find_map(|j| {
                let fence = parse_fence(lines[j])?;
                let ends = fence.marker == open.marker
                    && fence.len >= open.len
                    && fence.indent <= open.indent + 3
                    // A fence indented this far is only paired with a similarly
                    // indented one; on its own it is an indented code block.
                    && (open.indent < 4 || fence.indent + 3 >= open.indent)
                    && (fence.info.is_empty() || is_lumen);
                ends.then_some((j, fence.info.is_empty()))
            });

            let (source, line_number, next) = match end {
                Some((close, true)) => (lines[i + 1..close].join("\n"), i + 2, close + 1),
                Some((reopen, false)) => {
                    directive = DocDirective::Invalid(format!(
                        "missing closing fence: another fence opens at line {}",
                        reopen + 1
                    ));
                    (String::new(), i + 1, reopen)
                }
                // Probably an indented code block that shows fence syntax.
                None if !is_lumen && open.indent >= 4 => {
                    i += 1;
                    continue;
                }
                None => {
                    directive = DocDirective::Invalid(
                        "missing closing fence: reached the end of the document".to_string(),
                    );
                    (String::new(), i + 1, lines.len())
                }
            };

            let invalid = matches!(directive, DocDirective::Invalid(_));
            // Diagnostics point at the opening fence itself.
            let line_number = if invalid { i + 1 } else { line_number };

            if is_lumen || invalid {
                blocks.push(DocCodeBlock {
                    source,
                    language,
                    line_number,
                    file: file.to_string(),
                    directive,
                });
            }
            i = next;
        }

        blocks
    }

    /// Parse the info string after the opening fence.
    ///
    /// Formats:
    /// - `lumen` → (lumen, CompileOk)
    /// - `lumen compile-ok` → (lumen, CompileOk)
    /// - `lumen compile-error(TypeMismatch)` → (lumen, CompileError("TypeMismatch"))
    /// - `lumen run-ok` → (lumen, RunOk)
    /// - `lumen skip` → (lumen, Skip)
    /// - `lumen no-test` → (lumen, NoTest)
    /// - `lm` → (lm, CompileOk)
    fn parse_info_string(info: &str) -> (String, DocDirective) {
        let parts: Vec<&str> = info.splitn(2, char::is_whitespace).collect();
        let lang = parts[0].to_lowercase();

        if lang != "lumen" && lang != "lm" {
            return (lang, DocDirective::NoTest);
        }

        let directive = if parts.len() > 1 {
            Self::parse_directive(parts[1].trim())
        } else {
            DocDirective::CompileOk
        };

        (lang, directive)
    }

    /// Parse a directive string from the code block info line.
    ///
    /// An empty string means [`DocDirective::CompileOk`]; unrecognized text
    /// yields [`DocDirective::Invalid`].
    pub fn parse_directive(info_string: &str) -> DocDirective {
        match info_string.trim() {
            "" | "compile-ok" => DocDirective::CompileOk,
            // Without parens: expect any compile error.
            "compile-error" => DocDirective::CompileError(String::new()),
            "run-ok" => DocDirective::RunOk,
            "skip" => DocDirective::Skip,
            "no-test" => DocDirective::NoTest,
            other => other
                .strip_prefix("compile-error")
                .and_then(|rest| rest.trim_start().strip_prefix('('))
                .and_then(|rest| rest.strip_suffix(')'))
                .map(|expected| DocDirective::CompileError(expected.to_string()))
                .unwrap_or_else(|| {
                    DocDirective::Invalid(format!(
                        "unrecognized doc-test directive '{other}' (expected compile-ok, \
                         compile-error, compile-error(TEXT), run-ok, skip or no-test)"
                    ))
                }),
        }
    }
}

/// A line that can open or close a fenced code block.
struct Fence<'a> {
    indent: usize,
    marker: char,
    len: usize,
    info: &'a str,
}

/// Parse a line as a code fence: three or more backticks or tildes.
fn parse_fence(line: &str) -> Option<Fence<'_>> {
    let rest = line.trim_start();
    let indent = line.len() - rest.len();
    let marker = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = rest.trim_start_matches(marker);
    let len = rest.len() - info.len();
    // A backtick info string cannot contain backticks (that is inline code).
    if len < 3 || (marker == '`' && info.contains('`')) {
        return None;
    }
    Some(Fence {
        indent,
        marker,
        len,
        info: info.trim(),
    })
}

// ════════════════════════════════════════════════════════════════════
// DocTestRunner
// ════════════════════════════════════════════════════════════════════

/// Runs extracted doc code blocks through the compiler.
pub struct DocTestRunner;

impl DocTestRunner {
    /// Run a single doc code block and return the result.
    ///
    /// No executor is available here, so `run-ok` blocks fail closed; use
    /// [`DocTestRunner::run_block_with`] to execute them.
    pub fn run_block(block: &DocCodeBlock) -> DocTestResult {
        Self::run_block_with(block, None)
    }

    /// Run a single block, executing `run-ok` blocks with `executor`.
    ///
    /// The executor receives the compiled module and must run `main`,
    /// returning `Err(diagnostic)` on any runtime error.
    pub fn run_block_with(block: &DocCodeBlock, executor: Option<&DocExecutor>) -> DocTestResult {
        let start = Instant::now();

        match &block.directive {
            DocDirective::Invalid(message) => DocTestResult {
                block: block.clone(),
                passed: false,
                message: message.clone(),
                duration_ms: 0,
            },
            DocDirective::Skip | DocDirective::NoTest => DocTestResult {
                block: block.clone(),
                passed: true,
                message: "Skipped".to_string(),
                duration_ms: 0,
            },
            DocDirective::RunOk => {
                let fail = |message: String| DocTestResult {
                    block: block.clone(),
                    passed: false,
                    message,
                    duration_ms: start.elapsed().as_millis() as u64,
                };
                let module = match crate::compile_raw(&block.source) {
                    Ok(m) => m,
                    Err(e) => return fail(format!("Expected successful compilation, got: {e}")),
                };
                let Some(executor) = executor else {
                    return fail("run-ok block was not executed: no executor provided".to_string());
                };
                match executor(&module) {
                    Ok(()) => DocTestResult {
                        block: block.clone(),
                        passed: true,
                        message: "Compiled and ran successfully".to_string(),
                        duration_ms: start.elapsed().as_millis() as u64,
                    },
                    Err(e) => fail(format!("Runtime error: {e}")),
                }
            }
            DocDirective::CompileOk => {
                let result = crate::compile_raw(&block.source);
                let elapsed = start.elapsed().as_millis() as u64;
                match result {
                    Ok(_) => DocTestResult {
                        block: block.clone(),
                        passed: true,
                        message: "Compiled successfully".to_string(),
                        duration_ms: elapsed,
                    },
                    Err(e) => DocTestResult {
                        block: block.clone(),
                        passed: false,
                        message: format!("Expected successful compilation, got: {e}"),
                        duration_ms: elapsed,
                    },
                }
            }
            DocDirective::CompileError(expected) => {
                let result = crate::compile_raw(&block.source);
                let elapsed = start.elapsed().as_millis() as u64;
                match result {
                    Ok(_) => DocTestResult {
                        block: block.clone(),
                        passed: false,
                        message: format!(
                            "Expected compile error{}, but compilation succeeded",
                            if expected.is_empty() {
                                String::new()
                            } else {
                                format!(" containing '{expected}'")
                            }
                        ),
                        duration_ms: elapsed,
                    },
                    Err(e) => {
                        let msg = format!("{e}");
                        if expected.is_empty() || msg.contains(expected.as_str()) {
                            DocTestResult {
                                block: block.clone(),
                                passed: true,
                                message: format!("Correctly produced compile error: {msg}"),
                                duration_ms: elapsed,
                            }
                        } else {
                            DocTestResult {
                                block: block.clone(),
                                passed: false,
                                message: format!(
                                    "Expected error containing '{expected}', got: {msg}"
                                ),
                                duration_ms: elapsed,
                            }
                        }
                    }
                }
            }
        }
    }

    /// Run all blocks and produce a summary.
    pub fn run_all(blocks: &[DocCodeBlock]) -> DocTestSummary {
        Self::run_all_with(blocks, None)
    }

    /// Run all blocks, executing `run-ok` blocks with `executor`.
    pub fn run_all_with(blocks: &[DocCodeBlock], executor: Option<&DocExecutor>) -> DocTestSummary {
        let mut results = Vec::new();
        let mut passed = 0;
        let mut failed = 0;
        let mut skipped = 0;

        for block in blocks {
            let result = Self::run_block_with(block, executor);
            match &block.directive {
                DocDirective::Skip | DocDirective::NoTest => skipped += 1,
                _ => {
                    if result.passed {
                        passed += 1;
                    } else {
                        failed += 1;
                    }
                }
            }
            results.push(result);
        }

        DocTestSummary {
            total: blocks.len(),
            passed,
            failed,
            skipped,
            results,
        }
    }

    /// Format a human-readable summary.
    pub fn format_summary(summary: &DocTestSummary) -> String {
        format!(
            "Doc tests: {} total, {} passed, {} failed, {} skipped",
            summary.total, summary.passed, summary.failed, summary.skipped
        )
    }

    /// Format details of failing tests.
    pub fn format_failures(summary: &DocTestSummary) -> String {
        let mut out = String::new();
        for result in &summary.results {
            if !result.passed
                && !matches!(
                    result.block.directive,
                    DocDirective::Skip | DocDirective::NoTest
                )
            {
                out.push_str(&format!(
                    "FAIL {}:{} - {}\n",
                    result.block.file, result.block.line_number, result.message
                ));
                out.push_str("  Source:\n");
                for (i, line) in result.block.source.lines().enumerate() {
                    out.push_str(&format!("    {}: {line}\n", i + 1));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_simple_block() {
        let md = r#"# Docs

```lumen
cell main() -> Int
  return 42
end
```
"#;
        let blocks = DocExtractor::extract_blocks(md, "test.md");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].directive, DocDirective::CompileOk);
        assert!(blocks[0].source.contains("cell main"));
    }

    #[test]
    fn parse_directive_variants() {
        assert_eq!(DocExtractor::parse_directive(""), DocDirective::CompileOk);
        assert_eq!(
            DocExtractor::parse_directive("compile-ok"),
            DocDirective::CompileOk
        );
        assert_eq!(
            DocExtractor::parse_directive("compile-error(TypeMismatch)"),
            DocDirective::CompileError("TypeMismatch".to_string())
        );
        assert_eq!(DocExtractor::parse_directive("run-ok"), DocDirective::RunOk);
        assert_eq!(DocExtractor::parse_directive("skip"), DocDirective::Skip);
        assert_eq!(
            DocExtractor::parse_directive("no-test"),
            DocDirective::NoTest
        );
    }
}
