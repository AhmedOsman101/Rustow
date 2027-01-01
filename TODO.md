# rustow roadmap (TODO)

Built from `docs/reports/2026-11-11-v1-report.md` (§8 "What is next"), the
spec/source comparison, ADRs, and the GitHub issue list (no open issues; only
dependabot pull requests are open).

## Done

- [x] **1. Fix the relink prompt-abort gap.** `relink` now resolves interactive
  conflicts (deduplicated per destination) and authorizes elevated steps
  before it unlinks anything, then re-plans after the unlink and replays the
  chosen outcomes (`ReplayResolver`). Skipping a conflict now suppresses only
  the skipped package's action, so the other package's relink link stays.
  - Tests: unignored
    `pty_relink_prompt_abort_keeps_links_and_reports_conflict`, added
    `pty_relink_prompt_overwrite_relinks_with_winner` and
    `pty_relink_prompt_skip_keeps_first_package` in `tests/tty_harness.rs`.
  - CLI check: `relink alpha beta` under `on_conflict = "abort"` exits 1 and
    both alpha links stay intact.
- [x] **2. Refuse a `target` nested inside `source`.** `config::resolve` now
  rejects `target` under `source` with a message naming both paths. A `source`
  inside `target` (e.g. `~/dotfiles` under `~`) stays allowed.
  - Tests: `target_inside_source_is_refused` and
    `source_inside_target_is_allowed` in `tests/edge_cases.rs`.
  - CLI check: nested target exits 1 with the refusal; source under target
    links normally.
- [x] **3. Sync `docs/spec.md` and `README.md` with the code.** Documented the
  `clean` command and its behavior, `config init` flags (`--force`, `--yes`,
  `--path`) and inline stowrc adoption, real `--as-root` warning behavior,
  config keys (`fold_ignore`, `includes`, `$schema`), `status --state` and its
  empty-output messages, the full global-flag list, `create -f/--force`, path
  containment, stowrc migration validation, and provenance silence for CLI
  overrides. Fixed the README command table (split `create` and `status`, added
  `clean` and the missing config flags/keys).
  - CLI check: `config init --path ... --yes` adopts stowrc values and leaves
    the stowrc untouched; a second init without `--force` exits 1; `status
    --state linked` prints the plain no-match message.

## Verification

- `mask check` (fmt check + clippy + full test suite): exit 0.
- `mask schema check`: exit 0.
- `cargo test --test tty_harness --test cli --test edge_cases`: all pass, no
  ignored tests left in `tests/tty_harness.rs`.

## Deferred (not scheduled; recorded decisions)

- Profiles, host-conditional deployment and templating — ADR 0008 says these
  need their own RFC first because templating breaks the link-never-copy
  invariant.
- GNU Stow `--defer`, `--override`, `--compat`, `--dotfiles`,
  `.stow-local-ignore` / `.stow-global-ignore`, hooks, secrets — deliberately
  out of scope (report §7).
- Dependabot pull requests (walkdir 3.1.0 is a rewrite; serde_json, owo-colors
  bumps) are open on GitHub but are dependency maintenance, not app roadmap.
- `cargo` now warns that `husky-rs` is an unused dependency. ADR 0006 says to
  leave it alone (it installs git hooks via its own build script).
