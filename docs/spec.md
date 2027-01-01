# rustow — Design Spec

**Status:** Confirmed 2026-11-09 (grilling session). This is the shared understanding between othman and the implementing agent.

## Purpose

A Stow-compatible dotfiles linker in Rust. GNU Stow 2.4.1 does the core job; rustow replaces it for one user's workflow, dropping full Stow compatibility in favor of a focused subset plus a per-package status report. The tool links a package tree onto `$HOME` as symlinks.

The `status` command's design was informed by reading the status implementation of [tuckr](https://github.com/RaphGL/Tuckr); all link semantics come from GNU Stow.

- Source layout: one directory per package under `source` (e.g. `~/dotfiles/Configs/<pkg>/.config/<app>/...`). The package tree mirrors the target root (`$HOME`).
- `rustow` operates on `$HOME` only when the user explicitly invokes a command. There is no background behavior, no implicit scan-and-fix, and no "live home" guard beyond the normal conflict semantics — that _is_ the safety model.
- No scripts are modified as part of this work (cutover is the user's manual decision).

## Platform support

rustow targets Unix-like systems. On Windows it is supported only under Git Bash / WSL / Cygwin; Windows is not a first-class target. Windows binaries keep shipping because they work in those environments — there is no separate native-Windows support (see [ADR 0007](./adr/0007-distribution.md)).

## Commands

| Command                                     | Behavior                                                                                                                                                                                                                                                                                                                      |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `sync`                                      | Link all packages in `source`.                                                                                                                                                                                                                                                                                                |
| `link <pkg>...`                             | Link packages. Args required; no-args is failure.                                                                                                                                                                                                                                                                             |
| `unlink <pkg>...` (aliases: `remove`, `rm`) | Unlink packages. Args required; no-args is failure.                                                                                                                                                                                                                                                                           |
| `reset`                                     | Unlink all packages.                                                                                                                                                                                                                                                                                                          |
| `relink <pkg>...`                           | Unlink then link (restow). No-args is failure. Relink-all = `reset && sync`.                                                                                                                                                                                                                                                  |
| `status [pkg...]`                           | Per-package table; filters by name. `-s\|--short` prints only the summary line; `--json` machine-readable output; `--state <linked\|partial\|unlinked\|conflict>` is repeatable and filters the shown packages (it also applies to `--json`). `-v` prints per-issue text detail (20 issues per package max); `-vv` prints everything. Exit 0 iff all inspected packages are fully linked and conflict-free, else 1. `-s` and `-v` are mutually exclusive. When nothing is shown and `--json` is not set, one plain line replaces the table: `no packages found in <source>`, or `no packages match --state <names>` when a filter removed every package. |
| `clean`                                     | Delete broken rustow-owned symlinks (the `stow -c` equivalent). See "clean" below. Has no flags of its own; honors the global flags (`--dry-run`, `-v`, `--as-root`, `--dir`, `--target`, `--no-stowrc`). Exit 0. |
| `create <app>` (alias: `add`)               | See "create workflow" below.                                                                                                                                                                                                                                                                                                  |
| `config default`                            | Print the annotated default config to stdout.                                                                                                                                                                                                                                                                                 |
| `config init [--force] [--yes] [--path PATH]` | Write the config to `$XDG_CONFIG_HOME/rustow/config.toml` (default `~/.config/rustow/config.toml`), or to `--path PATH`. Refuses to overwrite an existing file unless `--force`. Pre-fills from `DOTFILES_DIR`/`DOTFILES_TARGET` when set (no prompt; env wins over stowrc for the same key) and, unless stowrc is disabled (`--no-stowrc` / `RUSTOW_NO_STOWRC=1`), offers the remaining `~/.stowrc` values inline (`[a]dopt / [k]eep defaults`; `--yes` adopts without asking). With `--force`, the plan is built against an empty destination so old config keys do not suppress values being written. Adopted/pre-filled values are merged into the annotated default. See "Config init and env pre-fill" and "Stowrc migration checks" below. |
| `config migrate [--yes] [--dry-run] [--stowrc PATH]` | Adopt `~/.stowrc` values into `config.toml` without deleting the stowrc (ADR 0004); existing config values win, only unset gaps are adopted. `--yes` skips the `[a]dopt / [s]kip` prompt, the global `--dry-run` previews and writes nothing. `--stowrc PATH` reads a custom stowrc instead of `~/.stowrc` and is shown in `--help`. See "Stowrc migration checks" below for validation. |

## CLI flags

Global options accepted by every subcommand:

- `-n`, `--dry-run`: plan only; print what would change; never prompt, elevate, or mutate.
- `-f`, `--force`: overwrite conflicting targets without asking. Not accepted by `config init`, which has its own long-only `--force`.
- `--adopt`: move conflicting target files into the package, then link.
- `-v`, `--verbose`: repeatable counter (`-v` per-item/issue detail, `-vv` uncapped detail).
- `--as-root`: explicit acknowledgement of a root run, and for normal users it also authorizes root-mapped elevated steps non-interactively (ADR 0001).
- `--no-stowrc`: never read `~/.stowrc` (same effect as `RUSTOW_NO_STOWRC=1`; also disables the automatic `config init` adoption offer).
- `--dir DIR`: source override (CLI layer, highest precedence).
- `--target DIR`: target override (CLI layer, highest precedence).

Command-specific options:

- `status [PACKAGE]...`: `-s|--short`, `--json`, `--state <linked|partial|unlinked|conflict>` (repeatable).
- `create <APP>`: `--path PATH`, `-i|--interactive`, `--empty`, `--source SRC`, `--yes`; uses the global `-f|--force` for colliding files.
- `config init`: `--force` (long form only; `-f` is rejected here), `--yes`, `--path PATH`.
- `config migrate`: `--yes`, `--stowrc PATH`; uses the global `--dry-run`.
- `sync`, `link`, `unlink`/`remove`/`rm`, `reset`, `relink`, `clean`, `config default`: no command-specific options beyond their positional arguments; `clean` has no flags of its own.
- Standard: `-h|--help`, `-V|--version`.

## clean

`clean` deletes only broken (dangling) symlinks that point into `source`:

- Walks `target` recursively through real directories (unreadable directories are skipped). A symlink is a candidate when its resolved target lies under `source` and the target path does not exist. Foreign symlinks, live links, and all real files/directories are left alone.
- Never descends into `source` itself, anything below it, or the ancestor directories leading to it when `source` is nested under `target`.
- Ignore rules apply to the package-relative path of the link (the path after `<source>/<pkg>/`): a broken link whose relative path is ignored is skipped. Only the global rules (built-in defaults + config `ignore`) are consulted; per-package `includes` lists are not applied by `clean`.
- Root-mapped links (`[package.<name>.root]`, ADR 0001) live outside `target`: each mapped absolute destination that is a dangling symlink into its package root is planned as a root action. Live root links are left alone. Root removals go through the same authorize -> probe -> preflight elevation gate as unlink, before any deletion; a non-TTY run without `--as-root` fails with the `--as-root` hint and changes nothing.
- Removal uses the unlink apply pass, so a target directory that becomes empty is removed, and a directory that ends up containing only links into one package subtree is refolded like `unlink`.
- Output: per-link lines `deleted <dst>` (or `would delete <dst>` with `--dry-run`) are printed when verbose is on (config `verbose = true`, the default, or `-v`); the summary is always `deleted N broken link(s)` (or `would delete N broken link(s)`), counting both ordinary and root links. Exit 0 even when nothing is deleted; errors (e.g. elevation/preflight failure) exit 1 and abort before any deletion.
- `--dry-run` prints the `would delete` output, performs no authorization/elevation, and changes nothing.

## Link semantics

GNU Stow-compatible subset, not a full clone:

- Package tree is mirrored onto `target` as symlinks.
- **Fold**: when the target path for a package directory does not exist, the whole directory becomes a single symlink into the package (stow behavior) — except when the subtree contains ignored paths (e.g. a nested `.git`), in which case the tool descends and links per-file so ignored data is never exposed through a symlink.
- **Unfold**: when a target directory (real dir, or symlink owned by rustow/stow from another package) collides with a folded dir from another package, the folded link is replaced by a real directory and both package subtrees are stowed individually into it.
- **Refold** (on `unlink`): a now-empty/link-only target directory whose links all point into one package subtree is collapsed back into a single symlink.
- Ownership: a symlink is "owned" if its resolved target lies inside the configured `source` dir (any package), or was created by rustow. GNU stow creates absolute links into the stow dir, so this is compatible with existing setups.
- Never modifies anything not owned by rustow/stow, except per an explicit user decision at a conflict prompt.
- **Idempotent**: re-running `link` on an already-linked package is a silent no-op. Dangling links pointing into the package are repaired.

## Conflict handling

- Resolution is **two-phase** (plan everything, then apply): any unresolved conflict aborts the whole run; nothing is changed; all conflicts are reported.
- Existing **real file** at a target path, on a TTY -> prompt `[m]erge / [o]verwrite / [s]kip`:
  - **Merge**: open both files in a diff tool (see "diff tools" below). The user reconciles the two files starting from the _package_ copy (they edit the package file until it is the desired merged state). On Enter, the package file is left as-is and the target becomes a symlink to it.
  - **Overwrite**: target is deleted; symlink to the package's file created.
  - **Skip**: target untouched; package file reported as not linked.
- `-f|--force`: skip prompting; package wins (target deleted, symlink created). (Stow `--override`.)
- `--adopt`: skip prompting; target's content is moved _into the package_ (package copy replaced by the target's content), target becomes a symlink. (Stow `--adopt`.)
- Non-TTY with neither flag, or unresolved after prompting: abort the whole run two-phase; report; change nothing.
- Existing **symlink** at target path:
  - Points at exactly the wanted package path -> silently skip (idempotent).
  - Dangling, points into this package -> replace (repair).
  - Points into another package: directory-vs-directory -> unfold both; otherwise treat as conflict (prompt `[o]verwrite / [s]kip`; no merge).
  - Points anywhere else (external/absolute) -> same prompt as files minus merge.

## status output

Table with columns `Package | Status | Notes`:

- `Status`: `linked` | `partial` | `unlinked` | `conflict` (folded links count all subtree leaves as linked).
- `Notes`: e.g. `3 not linked`, `2 conflicts`, `empty package`, or a short reason. A package with root mappings carries a `root` note; its mapped links are counted at their absolute destinations rather than in `target` (see "Root targeting").
- No positional args -> all packages; package names -> filter.
- `-s|--short`: print only the summary line.
- `--json`: `{ "version": 1, "packages": [...], "summary": {...} }`. `version` is a top-level schema marker for machine consumers (ADR 0005); it is frozen for the v0.1 line and bumps only when the output shape changes in a breaking way. The field is additive — consumers that ignore unknown keys are unaffected.
- Exit 0 iff every inspected package is `linked` and conflict-free; else 1.

## Config file

`~/.config/rustow/config.toml` (i.e. `$XDG_CONFIG_HOME/rustow/config.toml`). Keys (all optional except `source`):

| Key           | Type                      | Default                                                | Notes                                                                                                                                                                       |
| ------------- | ------------------------- | ------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `source`      | string                    | **none — error out until set** (Q1 answer: no default) | The stow dir; packages are its direct subdirectories.                                                                                                                       |
| `target`      | string                    | `$HOME`                                                | Link destination root.                                                                                                                                                      |
| `verbose`     | bool                      | `true`                                                 |                                                                                                                                                                             |
| `fold`        | bool                      | `true`                                                 | Clearer name for stow's `--no-folding` toggle.                                                                                                                              |
| `ignore`      | list of glob              | GNU Stow 2.4.1's default ignore list                   | Added on top of the built-in list; matched against package-relative paths. The complete built-in default is present as the default value in the printed/initialized config. |
| `diff_tool`   | string (command template) | unset                                                  | `{left}` / `{right}` placeholders, shlex-parsed. **Wins** over the registry and `$EDITOR`.                                                                                  |
| `on_conflict` | string                    | `prompt`                                               | `prompt` (TTY) / `abort` / `skip` / `overwrite` / `adopt`. `prompt` escalates to `abort` when not a TTY.                                                                    |
| `fold_ignore` | list of string            | empty                                                  | Package names that never fold (per-package `fold = false`).                                                                                                                 |
| `elevate_cmd` | string (command)          | unset (probe `sudo`, then `doas`)                      | Helper used for root-mapped actions only; an explicit bad value is an error, never a silent fallback (ADR 0001).                                                             |
| `[package.<name>] includes` | list of glob | unset                                     | Biome-style per-package list layered over the global ignores (ADR 0002); see "Ignore handling".                                                                            |
| `[package.<name>.root]` | table of string → string | unset                                        | Package-relative source path → absolute destination; see "Root targeting".                                                                                                    |
| `$schema`     | string                    | schema URL in the generated config                   | Editor hint only; ignored at runtime.                                                                                                                                       |

**Precedence**: CLI flags -> env vars (`DOTFILES_DIR`, `DOTFILES_TARGET`) -> `config.toml` -> `~/.stowrc` (fallback **only** when no config.toml exists; supports `$VAR`/`${VAR}` expansion and `--dir`/`--target`/`--verbose`; `--ignore` not supported from stowrc). The stowrc fallback can be disabled entirely with `--no-stowrc` or `RUSTOW_NO_STOWRC=1` (then running with no config and no env vars fails with the source-not-set guidance, as if no stowrc existed).

**Provenance prompt** (when no `config.toml`):

- TTY: warning naming what's used instead (`~/.stowrc` fallback, or env vars) + prompt: `[c]reate config.toml now (pre-filled from current values) / [k]eep fallback for this run / [s]ilence permanently / [a]bort?`
- Non-TTY: stderr warning; proceed.
- Config exists -> completely silent.
- Any CLI override (`--dir` or `--target`) sets provenance to CLI and suppresses the notice, even when no config file exists.
- `[s]ilence permanently` writes a stamp file under `$XDG_CACHE_HOME/rustow/` (or `~/.cache/rustow/`); suppresses the prompt until a `config.toml` exists.

**Default config & schema**: `config default` prints the annotated default (including the complete stow default ignore list as its `ignore` value). `schema.json` is auto-generated at the repo root from the config struct (schemars); regenerated via mask task, checked in.

**Env vars**: `DOTFILES_DIR` (source), `DOTFILES_TARGET` (target).

**Path containment**: `source == target` is refused, and a `target` nested inside `source` is refused (the message says "inside source"). A `source` inside `target` (e.g. `~/dotfiles` under `~`) is the normal layout and stays allowed.

### Config init and env pre-fill

`config init` pre-fills the generated config from the environment when `DOTFILES_DIR` and/or `DOTFILES_TARGET` are set (empty values count as unset; `~` and `$VAR`/`${VAR}` are expanded like the runtime resolver):

- Env values are applied to the annotated default without prompting, and replace the commented `source`/`target` placeholders in place. The env pre-fill is printed as `env -> config.toml (only values config leaves unset):` with `+ key = value` lines.
- Env validation matches migration: an env `source` must be an existing directory (error otherwise); an env `target` that exists but is not a directory is an error; a missing env `target` is accepted with a warning. Any error writes nothing.
- When a stowrc is also present and not disabled, env wins for the same key; the stowrc only contributes remaining gaps and is offered inline with `stowrc -> config.toml (only values config leaves unset):` and the prompt `[a]dopt / [k]eep defaults`. `--yes` adopts those stowrc values without asking. If the user keeps defaults, the env pre-fill is still written and `skipped — keeping defaults` is printed. With `--no-stowrc` or `RUSTOW_NO_STOWRC=1` the stowrc offer is skipped entirely (env pre-fill still applies).
- If nothing is pre-filled or adopted, the plain annotated default is written (`wrote <path>`).
- The provenance prompt's `[c]reate` choice (on commands other than `config init`) also writes a config pre-filled from the resolved values in use (`write_resolved`), including env values.

### Stowrc migration checks

Both `config migrate` and the inline `config init` offer share the same validation and plan (nothing is written if any check fails):

- Recognized stowrc options: `--dir`/`-d`, `--target`/`-t`, `--verbose`/`-v`, in both `--key value` and `--key=value` forms. `--verbose=0`, `false`, or `no` means false. Values expand `~`, `$VAR`, `${VAR}` and backslash escapes by code point.
- Comments (`#`) and blank lines are ignored.
- An unreadable stowrc is an error naming the file. Unmatched quotes are an error naming the line. A `--dir`/`--target` missing its value is fatal in migration/init with an error naming the stowrc path and line number.
- Unsupported options (including `--ignore`) are warnings, never fatal, and are not adopted; `--ignore` also swallows its value when present.
- Existing `config.toml` text must parse as TOML or migration fails; existing top-level keys always win and only unset `source`/`target`/`verbose` gaps are adopted. `config init --force` plans against an empty destination so old keys do not suppress adoption.
- An adopted `source` must be an existing directory. An adopted `target` that exists but is not a directory is an error; a `target` that does not exist yet is adopted with a warning (`rustow will create it on link`).
- `config migrate` prints `nothing to adopt — config already sets every value stowrc can supply` and exits 0 when there are no gaps. Otherwise it prints the diff; `--dry-run` prints the diff plus `dry run: no files changed` and stops; `--yes` or `a` adopts; anything else (including EOF) prints `skipped — config unchanged` and leaves the file alone.
- The stowrc is never modified, renamed, or backed up. On write, it prints `wrote <path>` and a note that the stowrc was left untouched and is inert once `config.toml` exists.

## Root targeting (ADR 0001)

Some paths belong at absolute locations outside `target`. A package opts in via config only — there is no CLI flag to designate a path:

```toml
[package.snapper.root]
"configs" = "/etc/snapper"              # directory source -> symlink at /etc/snapper/configs
"configs/root" = "/etc/snapper/root"    # file source -> the exact destination
```

- Keys are package-relative and may not escape the package (`..` is rejected); values must be absolute after `~` expansion.
- The source path's **filesystem type** decides the mapping kind at plan time: a directory becomes ONE symlink at `<value>/<basename(source-dir)>`; a file becomes one symlink at `value` exactly. A trailing `/` on a key or value is cosmetic and never decides the kind. A mapped source that does not exist is a clean plan-time error.
- Root-mapped paths are withheld from the ordinary walk: they never fold, never refold, and are excluded from the package's fold/link/unlink decisions. Their absolute destinations still go through the normal two-phase conflict detection.
- `status` counts these links in the package's row with a `root` note. `unlink` removes exactly the mapped links at their absolute destinations, leaving user-home links at the same relative paths alone; `clean` treats them like any other owned link. Dry run lists root actions as `root link <dst> -> <src>` / `root fold <dst> -> <src>` and changes nothing.
- Applying root-mapped actions needs write access the invoking user usually lacks. rustow probes `elevate_cmd` first, then `sudo`, then `doas`, and runs **only** those actions through the helper — never the whole run. The nearest existing parent directory must be writable at plan time; a failure aborts before any filesystem change.
- Interactively, rustow lists the elevated actions and asks `proceed with elevated steps? [y/n]`; `n` aborts the whole run. On a non-TTY it fails with a hint naming `--as-root`. `--as-root` (global flag, all subcommands) authorizes elevated steps non-interactively, and `--dry-run` wins over it: no prompt, no elevation, no changes. Running as EUID 0 requires the explicit `--as-root` flag; without it the run aborts before dispatch (all subcommands, TTY or no TTY) with a warning message naming `--as-root`. There is no interactive prompt for the root-run check — only the explicit flag acknowledges it. When elevated steps are actually authorized while running as root, rustow prints a loud warning that root's config and home apply.

## create workflow

`create <app> [options]` — replaces `mkconf`.

- `<relpath>`: path relative to `target`; the package mirrors it 1:1 (`<source>/<app>/<relpath>`). Default: `.config/<app>`. Set with `--path`.
- **New package, no source found** (nothing at `target/<relpath>`): prompt — `[e]mpty package` (create only `<source>/<app>`, completely empty, and stop) / supply a source path to move in / abort.
- **Source exists** at `target/<relpath>`: show the source -> destination mapping (with `--verbose`: full file list + sizes), confirm, move it into the package, then link. Uses Rust prompts (dialoguer-style), no gum.
- **Package dir already exists**: never clobber; report what's there; offer to link it or abort.
- `-f|--force`: overwrite colliding package destination files during the move, and remove a symlink source that would otherwise block the move. Without it those cases refuse with a message naming `--force`.
- `--empty` and `--source` are mutually exclusive (error if both are given).
- After moving, link the package by default; `-i|--interactive` asks before linking.
- Non-interactive: requires `--empty` or `--source <path>` (for the move path), plus `--yes` to skip confirmations; `--path` for custom layouts; `--verbose` for the file list.
- Layout example: `create vim` -> `<source>/vim/.config/vim/...`; `create zsh --path .zshrc` -> `<source>/zsh/.zshrc`.

## Ignore handling

- Built-in **GNU Stow 2.4.1 default ignore list** (from `references/stow/default-ignore-list`), segment-match for slashless regexps, path-match for slashed ones — exact strings copied into the implementation.
- Plus user `ignore` globs in `config.toml` (globset; matched against package-relative paths).
- Per-package `[package.<name>] includes` layers on top for that package only (ADR 0002): positive globs re-include paths the global list hid, `!`-prefixed globs hide them again; entries apply in order and the last match wins. Hidden paths are not linked and block folding of the containing subtree, exactly like global ignores. Malformed globs are a config error.
- `fold_ignore` names packages that never fold; it is separate from `includes`.
- Nothing else is ignored. Runtime junk (e.g. `pi` sessions, `vscode` globalStorage) is the user's responsibility — either don't stow those packages or use `ignore`.

## Diff tools (merge flow)

Resolution order (first wins):

1. `diff_tool` in `config.toml` — full command template over `{left}`/`{right}`, shlex-parsed.
2. Built-in registry, filtered by PATH availability, interactive pick on TTY, cached in `$XDG_CACHE_HOME/rustow/diff-tool` (override with `XDG_CACHE_HOME`). Persisted selection reused while it still exists on PATH.
3. `$EDITOR file{left} file{right}` — opens both as buffers; user resolves manually (for editors without diff). No parsing of $EDITOR flags beyond shlex splitting... (note: `$EDITOR` may contain args; shlex-split `$EDITOR; append both files`).
4. None of the above -> error telling the user to set `diff_tool` or `$EDITOR`.

Registry (name, command template, blocks-until-done):

- VS Code family (`--wait`): `code --diff --wait {left} {right}`, `codium`, `cursor`, `vscode`
- `zed --diff --wait {left} {right}`
- `meld {left} {right}`
- `kdiff3 {left} {right}`
- `diffuse {left} {right}`
- `kompare {left} {right}`
- `diffmerge {left} {right}`
- `tkdiff {left} {right}`
- `xxdiff {left} {right}`
- `guiffy {left} {right}` (GUI)
- `bcompare {left} {right}` (Beyond Compare)
- `nvim -d {left} {right}`, `vimdiff {left} {right}`, `gvimdiff {left} {right}` (gvim blocking when `-f`), fallback `vi -d`
- `emacs --eval '(ediff-files "{left}" "{right}")'` (terminal; GUI emacs does not block — treated as non-blocking)
- Pager-like, non-blocking-into-less semantics: `colordiff -u {left} {right}`, `delta {left} {right}`, `diff -u --color=always {left} {right}`
- Helix deliberately absent (no two-file diff mode) — use `diff_tool = "hx --new {left} {right}"` if wanted.

Merge UX (real-file conflict, user picks `m`): message explaining they should edit the **package** copy to the merged state; open diff tool on (target, package file); on tool exit or Enter, symlink target -> package file. If the user cancels/backs out of the prompt without choosing, that file is skipped (conflict remains).

## Config key -> flag mapping (useful defaults promoted)

Config keys are the complete list in the "Config file" table above (`source`, `target`, `verbose`, `fold`, `fold_ignore`, `ignore`, `diff_tool`, `on_conflict`, `elevate_cmd`, per-package `includes` and `root`, plus the runtime-ignored `$schema` hint). They are configured in `config.toml`; the only CLI overrides are the global `--dir`, `--target`, `--force`, `--adopt` and `--dry-run` flags. No config key has a dedicated flag.

## Exit codes

Per [ADR 0003](./adr/0003-exit-codes.md) (binding contract):

| Code | Meaning                                                                                  |
| ---- | ---------------------------------------------------------------------------------------- |
| `0`  | Success (`status`: every inspected package fully linked and conflict-free)             |
| `1`  | General failure: unresolved conflicts, runtime errors, and the user declining an interactive prompt |
| `2`  | Usage error: unknown/malformed CLI arguments (clap's built-in behavior)                 |

No separate meanings are invented. In particular, an interactive "abort" is not distinct from any other runtime failure; anyone who wants to distinguish them watches stderr, which always names the reason.

## Implementation layout

Single crate, lib + thin bin:

- `src/lib.rs` — module wiring for integration tests
- `src/main.rs` — arg parsing -> dispatch -> exit codes
- `src/cli.rs` — clap types
- `src/config.rs` — config model, precedence, stowrc fallback, provenance prompt
- `src/ignore.rs` — built-in stow list + glob user ignores
- `src/link.rs` — plan/apply for link (fold/unfold/conflicts), unlink (+refold), clean, relink
- `src/status.rs` — status computation/render (table, short, json, verbose, `--state` filter)
- `src/platform.rs` — cross-platform symlink helper (Windows file/dir distinction); Unix-like systems are the target
- `src/elevate.rs` — helper probe, plan-time preflight and elevated apply/removal for root-mapped actions (ADR 0001)
- `src/create.rs` — create workflow
- `src/diff.rs` — registry, selection, $EDITOR fallback, merge flow
- `src/prompt.rs` — dialoguer wrappers (confirm, select, provenance)
- `src/error.rs` — thiserror errors

`tests/` — integration tests (tempfile fake `$HOME`s, assert_cmd). `tests/e2e.sh` — container scenario run by `mask e2e`.

## Non-goals (V1)

- Full Stow CLI compatibility (`--no-folding` flag exists as `fold=false`; other stow flags out of scope)
- `.stow-local-ignore` / `.stow-global-ignore` (deliberately unsupported — use `ignore` in config)
- Packages with `.git` handling beyond the default ignore list (e.g. no `.git`-specific logic; nested repos are fine, they're just not stowed)
- No script/cutover changes; installation is `cargo install --path .` (user-run)
- No JSON schema for anything except `config.toml`

## Constraints

- Rust 1.99.0, edition 2024
- Binary name `rustow`, crate name `rustow`
- GNU Stow 2.4.1 is the behavior reference (`references/stow/`); the status UX alone was informed by tuckr (`references/tuckr/`)
- `mask` is the task runner (`maskfile.md` at repo root; `$MASK` for chaining)
- Do not run any destructive operation against the real `$HOME`; all test rigs use tempdirs or the Void podman container
- Conventional commits
