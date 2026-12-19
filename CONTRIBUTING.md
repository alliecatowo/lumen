# Contributing to Lumen

Thanks for your interest in contributing.

## Ground Rules

- Review and follow our [Code of Conduct](https://github.com/alliecatowo/lumen/blob/main/CODE_OF_CONDUCT.md).
- Use the issue templates for [bug reports](https://github.com/alliecatowo/lumen/blob/main/.github/ISSUE_TEMPLATE/bug_report.md) and [feature requests](https://github.com/alliecatowo/lumen/blob/main/.github/ISSUE_TEMPLATE/feature_request.md).
- Contributions are licensed under the [MIT License](https://github.com/alliecatowo/lumen/blob/main/LICENSE).

## Project Intent

Lumen is an **agentic coding experiment**. This repository was built 100% with coding agents (no hand-authored implementation passes), and the contribution model is intentionally aligned with that goal.

## Contribution Policy (Agentic-Only)

- Contributions should be produced through coding agents (e.g., Codex, Claude Code, or equivalent autonomous/semi-autonomous systems).
- Do **not** submit hand-crafted “human-only” code changes.
- Do **not** “clean up” agent output manually to preserve a human style baseline.
- Keep the experiment clean: this project tracks how far agentic workflows can go without hand-tuned code.

If you want to contribute, please operate as an orchestrator/reviewer of agents rather than a direct manual coder.

## Quality Bar

Agentic contributions are still expected to meet normal engineering standards:

- Changes should be scoped and coherent.
- Add or update tests when behavior changes.
- Run relevant local checks before submitting.
- Document user-facing or language-facing changes.

## Practical Workflow

1. Open an issue (or reference an existing one) describing the intended change.
   Use the relevant issue template for consistency.
2. Use your agent workflow to implement the change.
3. Run checks locally with the same tasks CI uses (see [Local checks](#local-checks)).
4. Submit a PR with:
   - concise summary,
   - motivation,
   - testing evidence,
   - any follow-up work.
   Use the PR template at `.github/pull_request_template.md`.

## Local checks

CI gets its toolchains and commands from [`mise.toml`](mise.toml). Install [mise](https://mise.jdx.dev/getting-started.html), then from the repository root:

```sh
mise trust
mise install
```

Run these before every PR; they cover the checks required to merge, plus `lumen-wasm`, which is outside the Cargo workspace:

```sh
mise run fmt
mise run clippy
mise run check      # workspace and lumen-wasm
mise run test       # workspace tests only
mise run wasm-test  # lumen-wasm tests
```

Run the others when your change touches what they cover:

| Command | Covers |
| --- | --- |
| `mise run examples` | `examples/*.lm.md` |
| `mise run lang-ref` | language reference generation |
| `mise run diag-latency` | LSP diagnostic latency |
| `mise run audit` | Rust advisories (needs `cargo-audit`) |
| `mise run vscode` | VS Code extension |
| `mise run worker-test registry` | registry worker |
| `mise run worker-test transparency-log` | transparency log worker |
| `mise run playground-build` | WASM assets and docs site (needs `wasm-pack` 0.13.1) |
| `mise run playground-browsers` | Playwright browsers for the playground tests |
| `mise run playground-e2e` | playground tests, after the two commands above |

## Automated pull request reviews

[ApprovaBot](https://github.com/alliecatowo/approvabot) runs as a hosted GitHub App (`approvabot[bot]`) and can review pull requests once it is installed on this repository. It sends the public diff and, when available, nearby unchanged lines from the merge base to Anthropic.

Look for actionable findings on the changed lines. If a finding cannot be attached, check the review body. An approval applies to the reviewed commit. An absent comment alone does not indicate approval.

GitHub still enforces the repository’s merge requirements.

## Where to Start

- [SPEC.md](https://github.com/alliecatowo/lumen/blob/main/SPEC.md) for current language behavior.
- [tasks.md](https://github.com/alliecatowo/lumen/blob/main/tasks.md) for concrete open work.
- [ROADMAP.md](https://github.com/alliecatowo/lumen/blob/main/ROADMAP.md) for long-horizon direction.
- [docs/](https://github.com/alliecatowo/lumen/tree/main/docs) for architecture and implementation notes.
