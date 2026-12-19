//! Tests for T179: Docs-as-tests — extraction and validation of code blocks from documentation.

use lumen_compiler::compiler::docs_as_tests::*;

// ════════════════════════════════════════════════════════════════════
// §1  DocDirective parsing
// ════════════════════════════════════════════════════════════════════

#[test]
fn docs_directive_empty_is_compile_ok() {
    assert_eq!(DocExtractor::parse_directive(""), DocDirective::CompileOk);
}

#[test]
fn docs_directive_compile_ok_explicit() {
    assert_eq!(
        DocExtractor::parse_directive("compile-ok"),
        DocDirective::CompileOk
    );
}

#[test]
fn docs_directive_compile_error_with_msg() {
    assert_eq!(
        DocExtractor::parse_directive("compile-error(TypeMismatch)"),
        DocDirective::CompileError("TypeMismatch".to_string())
    );
}

#[test]
fn docs_directive_compile_error_no_parens() {
    assert_eq!(
        DocExtractor::parse_directive("compile-error"),
        DocDirective::CompileError(String::new())
    );
}

#[test]
fn docs_directive_run_ok() {
    assert_eq!(DocExtractor::parse_directive("run-ok"), DocDirective::RunOk);
}

#[test]
fn docs_directive_skip() {
    assert_eq!(DocExtractor::parse_directive("skip"), DocDirective::Skip);
}

#[test]
fn docs_directive_no_test() {
    assert_eq!(
        DocExtractor::parse_directive("no-test"),
        DocDirective::NoTest
    );
}

#[test]
fn docs_directive_misspellings_are_invalid() {
    for typo in [
        "unknown-thing",
        "run_ok",
        "skp",
        "notest",
        "compile-error(TypeMismatch",
        "compile-error TypeMismatch",
        "compile-errors(TypeMismatch)",
        "run-ok skip",
    ] {
        let directive = DocExtractor::parse_directive(typo);
        assert!(
            matches!(&directive, DocDirective::Invalid(m) if m.contains(typo)),
            "{typo}: {directive:?}"
        );
    }
}

#[test]
fn docs_misspelled_directive_fails_at_the_fence() {
    let md = "intro\n\n```lumen skp\npseudo code\n```\n\n```lumen\ncell main() -> Int\n  return 1\nend\n```\n";
    let summary = DocTestRunner::run_all(&DocExtractor::extract_blocks(md, "doc.md"));
    assert_eq!((summary.passed, summary.failed, summary.skipped), (1, 1, 0));
    let report = DocTestRunner::format_failures(&summary);
    assert!(
        report.starts_with("FAIL doc.md:3 - unrecognized doc-test directive 'skp'"),
        "{report}"
    );
}

// ════════════════════════════════════════════════════════════════════
// §2  DocExtractor — block extraction
// ════════════════════════════════════════════════════════════════════

#[test]
fn docs_extract_single_lumen_block() {
    let md = r#"# Test

```lumen
cell main() -> Int
  return 42
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].language, "lumen");
    assert_eq!(blocks[0].directive, DocDirective::CompileOk);
    assert!(blocks[0].source.contains("cell main"));
    assert_eq!(blocks[0].file, "test.md");
}

#[test]
fn docs_extract_lm_language_tag() {
    let md = r#"```lm
cell test() -> Int
  return 1
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].language, "lm");
}

#[test]
fn docs_extract_multiple_blocks() {
    let md = r#"# Docs

```lumen
cell a() -> Int
  return 1
end
```

Some prose.

```lumen
cell b() -> Int
  return 2
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].source.contains("cell a"));
    assert!(blocks[1].source.contains("cell b"));
}

#[test]
fn docs_extract_ignores_non_lumen_blocks() {
    let md = r#"```python
print("hello")
```

```lumen
cell test() -> Int
  return 42
end
```

```rust
fn main() {}
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].source.contains("cell test"));
}

#[test]
fn docs_extract_directive_in_info_string() {
    let md = r#"```lumen compile-error(TypeMismatch)
cell bad() -> Int
  return "not an int"
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(
        blocks[0].directive,
        DocDirective::CompileError("TypeMismatch".to_string())
    );
}

#[test]
fn docs_extract_skip_directive() {
    let md = r#"```lumen skip
cell incomplete()
  # work in progress
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].directive, DocDirective::Skip);
}

#[test]
fn docs_extract_no_test_directive() {
    let md = r#"```lumen no-test
# This is pseudo-code
do_something_magical()
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].directive, DocDirective::NoTest);
}

#[test]
fn docs_extract_run_ok_directive() {
    let md = r#"```lumen run-ok
cell main() -> Int
  return 42
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].directive, DocDirective::RunOk);
}

#[test]
fn docs_extract_empty_code_block() {
    let md = "```lumen\n```\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source, "");
}

#[test]
fn docs_extract_line_numbers() {
    let md = r#"Line 1
Line 2
Line 3

```lumen
cell test() -> Int
  return 42
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].line_number, 6); // code starts on line 6
}

#[test]
fn docs_extract_no_blocks() {
    let md = "# Just a heading\n\nSome text.\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert!(blocks.is_empty());
}

#[test]
fn docs_extract_quad_backtick_fence() {
    let md = "````lumen\ncell test() -> Int\n  return 42\nend\n````\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].source.contains("cell test"));
}

#[test]
fn docs_extract_respects_outer_fences() {
    for (outer, close) in [("````markdown", "````"), ("~~~", "~~~")] {
        let md = format!(
            "{outer}\n```lumen\nnot extracted\n```\n```lumen\n{close}\n\n```lumen\nreal\n```\n"
        );
        let blocks = DocExtractor::extract_blocks(&md, "test.md");
        assert_eq!(blocks.len(), 1, "{outer}: {blocks:?}");
        assert_eq!(blocks[0].source, "real");
        assert_eq!(blocks[0].line_number, 9);
    }
}

#[test]
fn docs_extract_keeps_shorter_and_other_marker_fences_as_content() {
    let md = "````lumen\n```\n~~~\n````\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source, "```\n~~~");
}

#[test]
fn docs_extract_reports_unterminated_fence_after_real_example() {
    for unfinished in ["```lumen", "```lumen skip", "````markdown"] {
        let md = format!("```lumen\nreal\n```\n\n{unfinished}\ncell oops()\n");
        let blocks = DocExtractor::extract_blocks(&md, "test.md");
        assert_eq!(blocks.len(), 2, "{unfinished}: {blocks:?}");
        assert_eq!(blocks[0].source, "real");
        assert_eq!(blocks[1].line_number, 5);
        assert!(
            matches!(&blocks[1].directive, DocDirective::Invalid(m) if m.contains("end of the document"))
        );
    }
}

#[test]
fn docs_extract_unterminated_block_does_not_swallow_the_next_one() {
    let md = "```lumen\ncell oops()\n\n```lumen\nreal\n```\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert_eq!(blocks[0].line_number, 1);
    assert!(
        matches!(&blocks[0].directive, DocDirective::Invalid(m) if m.contains("line 4")),
        "{:?}",
        blocks[0].directive
    );
    assert_eq!(blocks[1].source, "real");
    assert_eq!(blocks[1].directive, DocDirective::CompileOk);
}

#[test]
fn docs_extract_ignores_inline_backticks_and_indented_fence_samples() {
    let md = "```lumen``` blocks are tested.\n\n    ```\n\n```lumen\nreal\n```\n";
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!(blocks[0].source, "real");
}

// ════════════════════════════════════════════════════════════════════
// §3  DocTestRunner — run_block
// ════════════════════════════════════════════════════════════════════

#[test]
fn docs_run_block_compile_ok_success() {
    let block = DocCodeBlock {
        source: "cell main() -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileOk,
    };
    let result = DocTestRunner::run_block(&block);
    assert!(result.passed, "Should pass: {}", result.message);
}

#[test]
fn docs_run_block_compile_ok_failure() {
    let block = DocCodeBlock {
        source: "cell main( -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileOk,
    };
    let result = DocTestRunner::run_block(&block);
    assert!(!result.passed, "Should fail on parse error");
}

#[test]
fn docs_run_block_compile_error_expected_match() {
    let block = DocCodeBlock {
        source: "cell main( -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileError("parse".to_string()),
    };
    let result = DocTestRunner::run_block(&block);
    assert!(
        result.passed,
        "Should pass when expected error found: {}",
        result.message
    );
}

#[test]
fn docs_run_block_compile_error_unexpected_success() {
    let block = DocCodeBlock {
        source: "cell main() -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileError("TypeMismatch".to_string()),
    };
    let result = DocTestRunner::run_block(&block);
    assert!(
        !result.passed,
        "Should fail when compile succeeds but error was expected"
    );
}

#[test]
fn docs_run_block_compile_error_wrong_message() {
    let block = DocCodeBlock {
        source: "cell main( -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileError("ZZZ_NONEXISTENT_ERROR_ZZZ".to_string()),
    };
    let result = DocTestRunner::run_block(&block);
    assert!(
        !result.passed,
        "Should fail when error message doesn't match"
    );
}

#[test]
fn docs_run_block_compile_error_any() {
    let block = DocCodeBlock {
        source: "cell main( -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileError(String::new()),
    };
    let result = DocTestRunner::run_block(&block);
    assert!(
        result.passed,
        "Empty error match should accept any error: {}",
        result.message
    );
}

#[test]
fn docs_run_block_skip() {
    let block = DocCodeBlock {
        source: "this is not valid code at all!!!".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::Skip,
    };
    let result = DocTestRunner::run_block(&block);
    assert!(result.passed, "Skip blocks should always pass");
    assert_eq!(result.message, "Skipped");
}

#[test]
fn docs_run_block_no_test() {
    let block = DocCodeBlock {
        source: "pseudo code here".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::NoTest,
    };
    let result = DocTestRunner::run_block(&block);
    assert!(result.passed, "NoTest blocks should always pass");
}

#[test]
fn docs_run_block_run_ok_success() {
    let block = DocCodeBlock {
        source: "cell main() -> Int\n  return 42\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::RunOk,
    };
    let result = DocTestRunner::run_block_with(&block, Some(&vm_executor));
    assert!(
        result.passed,
        "RunOk with valid code should pass: {}",
        result.message
    );
}

fn vm_executor(module: &lumen_compiler::compiler::lir::LirModule) -> Result<(), String> {
    let mut vm = lumen_runtime::vm::vm::VM::new();
    vm.load(module.clone());
    vm.execute("main", vec![])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Compiles cleanly (divisor is a runtime argument) but fails when executed.
const RUNTIME_ONLY_FAILURE: &str = "cell fdiv(a: Int, b: Int) -> Int\n  return a // b\nend\ncell main() -> Int\n  return fdiv(1, 0)\nend";

fn run_ok_block(source: &str) -> DocCodeBlock {
    DocCodeBlock {
        source: source.to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::RunOk,
    }
}

#[test]
fn docs_run_block_run_ok_runtime_error_fails() {
    let block = run_ok_block(RUNTIME_ONLY_FAILURE);
    let result = DocTestRunner::run_block_with(&block, Some(&vm_executor));
    assert!(
        !result.passed,
        "runtime failure must fail: {}",
        result.message
    );
    assert!(
        result.message.contains("Runtime error"),
        "{}",
        result.message
    );
}

#[test]
fn docs_run_block_run_ok_without_executor_fails_closed() {
    let block = run_ok_block("cell main() -> Int\n  return 42\nend");
    let result = DocTestRunner::run_block(&block);
    assert!(!result.passed);
    assert!(result.message.contains("no executor"), "{}", result.message);
}

#[test]
fn docs_run_block_compile_ok_does_not_execute() {
    let mut block = run_ok_block(RUNTIME_ONLY_FAILURE);
    block.directive = DocDirective::CompileOk;
    let result = DocTestRunner::run_block_with(&block, Some(&vm_executor));
    assert!(result.passed, "{}", result.message);
}

// ════════════════════════════════════════════════════════════════════
// §4  DocTestRunner — run_all and summaries
// ════════════════════════════════════════════════════════════════════

#[test]
fn docs_run_all_run_ok_without_executor_fails_closed() {
    let blocks = vec![run_ok_block("cell main() -> Int\n  return 42\nend")];
    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.passed, 0);
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.results.len(), 1);
    let res = &summary.results[0];
    assert!(!res.passed);
    assert!(res.message.contains("no executor"), "{}", res.message);
}

#[test]
fn docs_run_all_with_run_ok_success() {
    let blocks = vec![run_ok_block("cell main() -> Int\n  return 42\nend")];
    let summary = DocTestRunner::run_all_with(&blocks, Some(&vm_executor));
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.results.len(), 1);
    let res = &summary.results[0];
    assert!(res.passed, "{}", res.message);
}

#[test]
fn docs_run_all_mixed_results() {
    let blocks = vec![
        DocCodeBlock {
            source: "cell a() -> Int\n  return 1\nend".to_string(),
            language: "lumen".to_string(),
            line_number: 1,
            file: "test.md".to_string(),
            directive: DocDirective::CompileOk,
        },
        DocCodeBlock {
            source: "cell b( -> Int\n  return 2\nend".to_string(),
            language: "lumen".to_string(),
            line_number: 5,
            file: "test.md".to_string(),
            directive: DocDirective::CompileOk,
        },
        DocCodeBlock {
            source: "skipped code".to_string(),
            language: "lumen".to_string(),
            line_number: 10,
            file: "test.md".to_string(),
            directive: DocDirective::Skip,
        },
    ];

    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.total, 3);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.skipped, 1);
    assert_eq!(summary.results.len(), 3);
}

#[test]
fn docs_run_all_empty() {
    let summary = DocTestRunner::run_all(&[]);
    assert_eq!(summary.total, 0);
    assert_eq!(summary.passed, 0);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.skipped, 0);
}

#[test]
fn docs_format_summary() {
    let summary = DocTestSummary {
        total: 10,
        passed: 7,
        failed: 2,
        skipped: 1,
        results: vec![],
    };
    let text = DocTestRunner::format_summary(&summary);
    assert!(text.contains("10 total"));
    assert!(text.contains("7 passed"));
    assert!(text.contains("2 failed"));
    assert!(text.contains("1 skipped"));
}

#[test]
fn docs_format_failures_includes_failing() {
    let blocks = vec![DocCodeBlock {
        source: "cell bad( -> Int\n  return 1\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 5,
        file: "docs.md".to_string(),
        directive: DocDirective::CompileOk,
    }];
    let summary = DocTestRunner::run_all(&blocks);
    let text = DocTestRunner::format_failures(&summary);
    assert!(text.contains("FAIL"), "Should contain FAIL marker");
    assert!(text.contains("docs.md:5"), "Should show file and line");
}

#[test]
fn docs_format_failures_empty_when_all_pass() {
    let blocks = vec![DocCodeBlock {
        source: "cell ok() -> Int\n  return 1\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileOk,
    }];
    let summary = DocTestRunner::run_all(&blocks);
    let text = DocTestRunner::format_failures(&summary);
    assert!(text.is_empty(), "No failures should produce empty output");
}

// ════════════════════════════════════════════════════════════════════
// §5  Integration: extract then run
// ════════════════════════════════════════════════════════════════════

#[test]
fn docs_end_to_end_compile_ok() {
    let md = r#"# API Guide

```lumen
cell greet(name: String) -> String
  return "Hello, " + name
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "guide.md");
    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.failed, 0);
}

#[test]
fn docs_end_to_end_compile_error() {
    let md = r#"# Error Example

```lumen compile-error(parse)
cell bad( -> Int
  return 1
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "errors.md");
    assert_eq!(blocks.len(), 1);
    assert_eq!(
        blocks[0].directive,
        DocDirective::CompileError("parse".to_string())
    );
    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.passed, 1);
    assert_eq!(summary.failed, 0);
}

#[test]
fn docs_end_to_end_mixed() {
    let md = r#"# Mixed Doc

Valid code:

```lumen
cell add(a: Int, b: Int) -> Int
  return a + b
end
```

Skip this:

```lumen skip
incomplete_stuff()
```

Error expected:

```lumen compile-error(parse)
cell broken( -> Int
end
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "mixed.md");
    assert_eq!(blocks.len(), 3);
    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.passed, 2, "Two compilable blocks should pass");
    assert_eq!(summary.skipped, 1, "One skip block");
    assert_eq!(summary.failed, 0, "No failures");
}

#[test]
fn docs_end_to_end_all_skipped() {
    let md = r#"```lumen skip
code1
```

```lumen no-test
code2
```
"#;
    let blocks = DocExtractor::extract_blocks(md, "test.md");
    let summary = DocTestRunner::run_all(&blocks);
    assert_eq!(summary.total, 2);
    assert_eq!(summary.skipped, 2);
    assert_eq!(summary.passed, 0);
    assert_eq!(summary.failed, 0);
}

#[test]
fn docs_duration_is_recorded() {
    let block = DocCodeBlock {
        source: "cell test() -> Int\n  return 1\nend".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileOk,
    };
    let result = DocTestRunner::run_block(&block);
    // Duration should be non-negative (may be 0 for fast compiles)
    assert!(result.duration_ms < 30000, "Should not take 30+ seconds");
}

#[test]
fn docs_block_clone_and_debug() {
    let block = DocCodeBlock {
        source: "test".to_string(),
        language: "lumen".to_string(),
        line_number: 1,
        file: "test.md".to_string(),
        directive: DocDirective::CompileOk,
    };
    let cloned = block.clone();
    assert_eq!(cloned.source, block.source);
    let debug = format!("{:?}", block);
    assert!(debug.contains("DocCodeBlock"));
}

#[test]
fn docs_result_clone_and_debug() {
    let result = DocTestResult {
        block: DocCodeBlock {
            source: "test".to_string(),
            language: "lumen".to_string(),
            line_number: 1,
            file: "test.md".to_string(),
            directive: DocDirective::CompileOk,
        },
        passed: true,
        message: "ok".to_string(),
        duration_ms: 5,
    };
    let cloned = result.clone();
    assert_eq!(cloned.passed, result.passed);
    let debug = format!("{:?}", result);
    assert!(debug.contains("DocTestResult"));
}

#[test]
fn docs_summary_clone_and_debug() {
    let summary = DocTestSummary {
        total: 1,
        passed: 1,
        failed: 0,
        skipped: 0,
        results: vec![],
    };
    let cloned = summary.clone();
    assert_eq!(cloned.total, 1);
    let debug = format!("{:?}", summary);
    assert!(debug.contains("DocTestSummary"));
}
