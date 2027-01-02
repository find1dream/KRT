# KRT — working rules

KRT (Kinescope Retro Terminal) is a lightweight retro CRT terminal in pure Rust.
Read this file, `docs/PLAN.md` and `docs/DECISIONS.md` first in every new session and after
every context compaction.

All code, comments, documentation and commit messages are in English. The only
exceptions are the translations of the README in `docs/` and of the manual in `docs/manual/`;
update them with the English text.

## Environment

Everything runs in podman; nothing is installed on the host.

- `scripts/dev <command>` runs a command in the development container.
- `scripts/dev scripts/check` runs all mandatory checks.
- `flake.nix` exists only to package the finished program.
- `git config core.hooksPath .githooks` enables the pre-commit hook.

## Workflow

- Work through `docs/PLAN.md` in small vertical slices:
  write tests → implement → refactor → all checks green → review → fix → commit →
  update `docs/PLAN.md`.
- When something is ambiguous, pick the simplest reversible option, record it in
  `docs/DECISIONS.md` and continue.
- Stop and ask the user only when: requirements contradict each other, an action is
  irreversible, a secret or payment is needed, the same problem survived 3 attempts,
  or serious problems remain after 2 review rounds.
- After context compaction or in a new session, re-read `CLAUDE.md`, `docs/PLAN.md` and
  `docs/DECISIONS.md` first.

## Checks (all must pass; `--no-verify` is forbidden)

- `cargo fmt --all --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-features`

## TDD

- Core logic: write a failing test first, confirm it fails for the right reason, write
  the least code that passes, then refactor.
- Bug fixes: first write a test that reproduces the bug.
- Test behaviour, not implementation details; cover boundaries and error paths.
- Parsing, serialization, state machines and numeric code also get proptest invariants.
- Hardware, network and UI exploration may start as a spike; throw the spike away once
  it is understood and rewrite it through the normal flow.
- Never modify, delete, ignore or weaken a test to make it pass. If a test itself is
  wrong, write the evidence in `docs/DECISIONS.md` before changing it. Acceptance examples
  (`tests/acceptance.rs`, listed in `docs/PLAN.md`) may never be changed.

## Code review

When:

- Before each slice is committed: review that diff.
- Every 5 slices, at each milestone and before completion: review the whole codebase.

How:

- A subagent with a fresh context reviews. It gets only the requirements,
  `docs/DECISIONS.md` and the code or diff, never the implementation reasoning. Reviewers
  report; they do not change code.
- Every finding has: file and line, trigger, consequence, severity.
- Confirm a finding first (preferably with a failing test), then fix it. Record why a
  false positive is one.
- Serious findings block the commit; minor style findings do not.
- After fixing, re-review only the related changes, at most 2 rounds.

Slice reviews look at: requirements, boundary conditions, error handling, concurrency
and cancellation safety, resource release, security, and whether tests would really
catch bugs.

Codebase reviews look at: duplication, needless abstraction, module boundaries, dead
code, unused dependencies and drift from `docs/PLAN.md`; they also run `cargo audit` and
`cargo machete`, and `cargo mutants` on the core modules.

## Rust

- No `unwrap`, `panic!` or `todo!` outside tests; `expect` must state the invariant.
- Library code uses `thiserror`; the binary entry point uses `anyhow`.
- Express constraints in types: newtypes, enum state machines, unrepresentable illegal
  states.
- Do not use `clone()` or `Arc<Mutex<_>>` to get around the borrow checker; explain the
  reason when one is truly needed.
- `unsafe` is forbidden by default; when unavoidable, write a `SAFETY` comment and
  record it in `docs/DECISIONS.md`.
- No blocking work in async code; never hold a sync lock across an await.
- Channels and queues are bounded by default; external IO must have a timeout.
- Do not silence warnings with `#[allow(...)]`; a real false positive needs a reason.

## Design

- Keep core logic separate from IO so the core can be unit tested alone.
- No trait for a single implementation, test doubles excepted.
- No features beyond the requirements and no hooks for imagined future needs.
- Before adding a dependency, write the reason in `docs/DECISIONS.md` and check its current
  version and API instead of relying on memory.
- Log critical paths with `tracing`; never log sensitive data (terminal contents,
  keystrokes, clipboard, environment).

## Licensing

KRT is GPL-3.0-or-later. cool-retro-term may be studied for ideas and appearance only:
never copy or translate its code, shaders, QML or assets.

## Completion report

Report: what was finished, acceptance results, important decisions, main review
findings, remaining risks, how to run. State clearly what was not verified.
