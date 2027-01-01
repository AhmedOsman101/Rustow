//! clap definitions and dispatch.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};

use crate::config::{self, CliOverrides};
use crate::elevate::{self, Elevation};
use crate::error::{Error, Result};
use crate::ignore::Ignore;
use crate::link::{
  self, AbortResolver, ConflictResolution, ConflictResolver, FixedResolver, LinkInput,
  PromptOutcome, RootMappings,
};

#[derive(Debug, Parser)]
#[command(
  name = "rustow",
  version,
  about = "A Stow-compatible dotfiles linker written in Rust",
  long_about = "rustow links a package tree from a stow-style source directory onto a target root (usually $HOME) as symlinks."
)]
pub struct Cli {
  #[command(flatten)]
  pub global: GlobalArgs,

  #[command(subcommand)]
  pub command: Commands,
}

#[derive(Debug, Clone, Args)]
pub struct GlobalArgs {
  /// Dry run — show what would happen without changing anything.
  #[arg(short = 'n', long, global = true, help_heading = "Global Options")]
  pub dry_run: bool,

  /// Overwrite conflicting targets without asking.
  #[arg(
    short = 'f',
    long,
    global = true,
    conflicts_with = "adopt",
    help_heading = "Global Options"
  )]
  pub force: bool,

  /// Move conflicting target files into the package, then link (stow --adopt).
  #[arg(long, global = true, help_heading = "Global Options")]
  pub adopt: bool,

  /// Verbose output (-v per-package detail, -vv uncapped).
  #[arg(
    short,
    long,
    global = true,
    action = clap::ArgAction::Count,
    help_heading = "Global Options"
  )]
  pub verbose: u8,

  /// Confirm that running as root is intentional.
  ///
  /// Required when rustow itself runs as root (e.g. `sudo rustow link zsh --as-root`);
  /// without it the run aborts before changing anything. As a normal user this
  /// flag skips the confirmation prompt for root-mapped steps.
  #[arg(long, global = true, help_heading = "Global Options")]
  pub as_root: bool,

  /// Never read ~/.stowrc, even when no config file exists (overrides the fallback;
  /// can also be set with RUSTOW_NO_STOWRC=1).
  #[arg(long, global = true, help_heading = "Global Options")]
  pub no_stowrc: bool,

  /// Stow directory (source of packages); overrides config/env/stowrc.
  #[arg(
    long,
    global = true,
    value_name = "DIR",
    help_heading = "Global Options"
  )]
  pub dir: Option<PathBuf>,

  /// Link destination root; overrides config/env/stowrc.
  #[arg(
    long,
    global = true,
    value_name = "DIR",
    help_heading = "Global Options"
  )]
  pub target: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
  /// Inspect or write the rustow configuration.
  #[command(subcommand)]
  Config(ConfigCommands),

  /// Link all packages in the source directory.
  Sync,

  /// Link specific packages.
  Link {
    /// Packages to link.
    #[arg(required = true, value_name = "PACKAGE")]
    pkgs: Vec<String>,
  },

  /// Unlink specific packages (aliases: remove, rm).
  #[command(alias = "remove", alias = "rm")]
  Unlink {
    /// Packages to unlink.
    #[arg(required = true, value_name = "PACKAGE")]
    pkgs: Vec<String>,
  },

  /// Unlink all packages in the source directory.
  Reset,

  /// Delete broken rustow-owned symlinks whose target no longer exists.
  Clean,

  /// Create a new package (alias: add).
  #[command(alias = "add")]
  Create {
    /// Package name, e.g. "vim".
    #[arg(value_name = "APP")]
    app: String,
    /// Package/target-relative destination path (default: .config/<app>).
    #[arg(long, value_name = "PATH")]
    path: Option<String>,
    /// Prompt before linking the package.
    #[arg(short, long)]
    interactive: bool,
    /// Create an empty package only; populate it yourself.
    #[arg(long)]
    empty: bool,
    /// Take the source from a custom path instead of $TARGET/<path>.
    #[arg(long, value_name = "SRC")]
    source: Option<PathBuf>,
    /// Skip confirmations.
    #[arg(long)]
    yes: bool,
  },

  /// Unlink then re-link packages (restow).
  Relink {
    /// Packages to relink.
    #[arg(required = true, value_name = "PACKAGE")]
    pkgs: Vec<String>,
  },

  /// Show link health of packages.
  Status {
    /// Packages to inspect (default: all packages).
    #[arg(value_name = "PACKAGE")]
    pkgs: Vec<String>,
    /// Print only the summary line.
    #[arg(short, long, conflicts_with = "verbose")]
    short: bool,
    /// Print machine-readable JSON.
    #[arg(long)]
    json: bool,
    /// Only show packages in these states (repeatable).
    #[arg(long = "state", value_name = "STATE", value_enum)]
    states: Vec<StatusFilter>,
  },
}

/// Status filter for `status --state`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum StatusFilter {
  Linked,
  Partial,
  Unlinked,
  Conflict,
}

impl StatusFilter {
  fn matches(self, kind: crate::status::StatusKind) -> bool {
    use crate::status::StatusKind as K;
    matches!(
      (self, kind),
      (StatusFilter::Linked, K::Linked)
        | (StatusFilter::Partial, K::Partial)
        | (StatusFilter::Unlinked, K::Unlinked)
        | (StatusFilter::Conflict, K::Conflict)
    )
  }

  fn name(self) -> &'static str {
    match self {
      StatusFilter::Linked => "linked",
      StatusFilter::Partial => "partial",
      StatusFilter::Unlinked => "unlinked",
      StatusFilter::Conflict => "conflict",
    }
  }
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommands {
  /// Print the annotated default configuration to stdout.
  Default,
  /// Write the default configuration to ~/.config/rustow/config.toml.
  Init {
    /// Overwrite an existing config file.
    #[arg(long)]
    force: bool,
    /// Adopt values from ~/.stowrc without prompting.
    #[arg(long)]
    yes: bool,
    /// Write to a custom path instead of the default location.
    #[arg(long, value_name = "PATH")]
    path: Option<PathBuf>,
  },
  /// Adopt values from ~/.stowrc into config.toml.
  Migrate {
    /// Adopt without prompting.
    #[arg(long)]
    yes: bool,
    /// Read stowrc from a custom path instead of ~/.stowrc.
    #[arg(long, value_name = "PATH")]
    stowrc: Option<PathBuf>,
  },
}

/// Direct subdirectories of the source dir, sorted by name.
pub fn list_packages(source: &Path) -> Result<Vec<String>> {
  let mut out = Vec::new();
  let rd = fs::read_dir(source).map_err(Error::io(source))?;
  for item in rd.flatten() {
    if item.file_type().map(|t| t.is_dir()).unwrap_or(false)
      && let Some(name) = item.file_name().to_str()
    {
      out.push(name.to_string());
    }
  }
  out.sort();
  Ok(out)
}

/// Collect `[package.<name>.root]` tables from the resolved config. Values are
/// already normalized to absolute paths by the config loader.
fn root_mappings(cfg: &config::Config) -> RootMappings {
  cfg
    .package
    .iter()
    .filter_map(|(pkg, pc)| pc.root.as_ref().map(|roots| (pkg.clone(), roots.clone())))
    .collect()
}

/// Authorize + probe + preflight, in that order, so a non-TTY run without
/// `--as-root` always fails with the `--as-root` hint even if elevation is
/// also unavailable. Nothing mutates the filesystem here.
fn prepare_elevation(
  descriptions: Vec<String>,
  dsts: HashSet<PathBuf>,
  configured: Option<&str>,
  as_root: bool,
) -> Result<Elevation> {
  elevate::authorize(&descriptions, as_root)?;
  let elevation = Elevation::probe(configured)?;
  elevation.preflight(&dsts)?;
  Ok(elevation)
}

/// Build the elevation context for a set of plans through the same
/// authorize -> probe -> preflight gate as `link`. Returns `None` on a dry run
/// or when no plan carries root destinations. Shared with `create` so a
/// root-mapped package linked during creation follows the identical path.
pub(crate) fn prepare_elevation_for_plans(
  plans: &[link::Plan],
  configured: Option<&str>,
  as_root: bool,
  dry_run: bool,
) -> Result<Option<Elevation>> {
  let root_dsts: HashSet<PathBuf> = plans
    .iter()
    .flat_map(|p| p.root_dsts.iter().cloned())
    .collect();
  if dry_run || root_dsts.is_empty() {
    return Ok(None);
  }
  let descriptions = root_action_descriptions(plans);
  Ok(Some(prepare_elevation(
    descriptions,
    root_dsts,
    configured,
    as_root,
  )?))
}

/// Human-readable lines for every elevated action and root conflict a set of
/// plans carries.
fn root_action_descriptions(plans: &[link::Plan]) -> Vec<String> {
  let mut descriptions = Vec::new();
  for plan in plans {
    for action in &plan.actions {
      if matches!(
        action,
        link::Action::RootLink { .. } | link::Action::RootFold { .. }
      ) {
        descriptions.push(render_action(action));
      }
    }
    for conflict in &plan.conflicts {
      if plan.root_dsts.contains(&conflict.dst) {
        descriptions.push(format!("resolve root conflict {}", conflict.dst.display()));
      }
    }
  }
  descriptions
}

struct App<'a> {
  globals: &'a GlobalArgs,
  resolved: config::ResolvedConfig,
}

impl<'a> App<'a> {
  fn new(globals: &'a GlobalArgs) -> Result<Self> {
    let resolved = config::resolve(&CliOverrides {
      dir: globals.dir.clone(),
      target: globals.target.clone(),
      no_stowrc: globals.no_stowrc,
    })?;
    config::notice(&resolved)?;
    Ok(Self { globals, resolved })
  }

  fn ignore(&self) -> Result<Ignore> {
    Ignore::with_packages(&self.resolved.cfg.ignore, &self.resolved.cfg.package)
  }

  fn source(&self) -> &Path {
    &self.resolved.source
  }

  fn target(&self) -> &Path {
    &self.resolved.target
  }

  fn make_resolver(&self) -> Box<dyn ConflictResolver> {
    use crate::config::ConflictPolicy;
    use std::io::IsTerminal;

    if self.globals.force {
      return Box::new(FixedResolver(ConflictResolution::Overwrite));
    }
    if self.globals.adopt {
      return Box::new(FixedResolver(ConflictResolution::Adopt));
    }
    match self.resolved.cfg.on_conflict {
      ConflictPolicy::Abort => Box::new(AbortResolver),
      ConflictPolicy::Skip => Box::new(FixedResolver(ConflictResolution::Skip)),
      ConflictPolicy::Overwrite => Box::new(FixedResolver(ConflictResolution::Overwrite)),
      ConflictPolicy::Adopt => Box::new(FixedResolver(ConflictResolution::Adopt)),
      ConflictPolicy::Prompt => {
        if std::io::stdin().is_terminal() {
          Box::new(PromptResolver {
            diff_tool: self.resolved.cfg.diff_tool.clone(),
          })
        } else {
          Box::new(AbortResolver)
        }
      }
    }
  }

  /// True when conflict resolution will ask the user interactively; those
  /// decisions must be taken before anything is unlinked.
  fn uses_interactive_prompt(&self) -> bool {
    use crate::config::ConflictPolicy;
    use std::io::IsTerminal;
    !self.globals.force
      && !self.globals.adopt
      && matches!(self.resolved.cfg.on_conflict, ConflictPolicy::Prompt)
      && std::io::stdin().is_terminal()
  }

  fn plan_link(&self, pkgs: &[String]) -> Result<Vec<link::Plan>> {
    let ignore = self.ignore()?;
    let roots = root_mappings(&self.resolved.cfg);
    link::plan_link_all_with_roots(
      &LinkInput {
        source: self.source(),
        target: self.target(),
        pkgs,
        fold: self.resolved.cfg.fold,
        fold_ignore: &self.resolved.cfg.fold_ignore,
        ignore: &ignore,
      },
      &roots,
    )
  }

  fn link_pkgs(&self, pkgs: &[String]) -> Result<i32> {
    let plans = self.plan_link(pkgs)?;

    // Root-mapped actions are authorized + preflighted before anything is
    // applied. Dry run never prompts and never elevates (dry-run wins, even
    // with --as-root).
    let elevation = prepare_elevation_for_plans(
      &plans,
      self.resolved.cfg.elevate_cmd.as_deref(),
      self.globals.as_root,
      self.globals.dry_run,
    )?;

    let mut resolver = self.make_resolver();
    self.apply_link_plans(&plans, resolver.as_mut(), elevation.as_ref())
  }

  fn apply_link_plans(
    &self,
    plans: &[link::Plan],
    resolver: &mut dyn ConflictResolver,
    elevation: Option<&Elevation>,
  ) -> Result<i32> {
    match link::apply_plans_with_elevation(
      plans,
      self.source(),
      resolver,
      self.globals.dry_run,
      elevation,
    ) {
      Ok(out) => {
        if self.resolved.cfg.verbose || self.globals.verbose > 0 {
          for plan in plans {
            for action in &plan.actions {
              println!("{}", render_action(action));
            }
          }
        }
        for warning in &out.warnings {
          eprintln!("warning: {warning}");
        }
        let verb = if out.dry_run { "would link" } else { "linked" };
        println!(
          "{verb} {} path(s){}, skipped {}",
          out.linked + out.repaired,
          if out.repaired > 0 {
            format!(" ({} repaired)", out.repaired)
          } else {
            String::new()
          },
          out.skipped
        );
        Ok(0)
      }
      Err(e) => Err(e),
    }
  }

  /// Absolute root destinations that currently hold one of our links, for the
  /// packages being unlinked. If a mapped source has vanished, the source type
  /// can no longer be derived, so both the exact value and the directory-style
  /// `<value>/<basename(key)>` are checked against what is on disk (ADR 0001).
  fn root_unlink_dests(&self, pkgs: &[String]) -> Result<Vec<PathBuf>> {
    let roots = root_mappings(&self.resolved.cfg);
    let mut out = Vec::new();
    for pkg in pkgs {
      let pkg_root = self.source().join(pkg);
      let Some(mappings) = roots.get(pkg) else {
        continue;
      };
      for (key, value) in mappings {
        for dst in link::root_dest_candidates(pkg, &pkg_root, key, value) {
          let Ok(raw) = fs::read_link(&dst) else {
            continue;
          };
          let abs = if raw.is_absolute() {
            raw
          } else {
            dst.parent().unwrap_or_else(|| Path::new(".")).join(raw)
          };
          if link::lexical_normalize(&abs).starts_with(&pkg_root) && !out.contains(&dst) {
            out.push(dst);
          }
        }
      }
    }
    Ok(out)
  }

  fn plan_unlink_step(&self, pkgs: &[String]) -> Result<(Ignore, link::UnlinkPlan, Vec<PathBuf>)> {
    let ignore = self.ignore()?;
    let roots = root_mappings(&self.resolved.cfg);
    let plan =
      link::plan_unlink_with_roots(self.source(), self.target(), pkgs, &ignore, false, &roots)?;
    let root_links = self.root_unlink_dests(pkgs)?;
    Ok((ignore, plan, root_links))
  }

  fn apply_unlink_plan(
    &self,
    ignore: &Ignore,
    plan: &link::UnlinkPlan,
    root_links: &[PathBuf],
    elevation: Option<&Elevation>,
  ) -> Result<i32> {
    let n = link::apply_unlink(
      plan,
      self.target(),
      self.source(),
      ignore,
      self.globals.dry_run,
    )?;
    // A dry run reports the root links it would remove but never elevates.
    let root_removed = if self.globals.dry_run {
      root_links.len()
    } else {
      let mut count = 0usize;
      if let Some(elev) = elevation {
        for dst in root_links {
          elev.remove(dst)?;
          count += 1;
        }
      }
      count
    };
    let verb = if self.globals.dry_run {
      "would unlink"
    } else {
      "unlinked"
    };
    if self.resolved.cfg.verbose || self.globals.verbose > 0 {
      for action in &plan.actions {
        let link::UnlinkAction::Unlink { dst } = action;
        println!("unlink {}", dst.display());
      }
      for dst in root_links {
        println!("{verb} {}", dst.display());
      }
    }
    println!(
      "{verb} {} link(s){}",
      n + root_removed,
      if plan.foreign_skipped.is_empty() {
        String::new()
      } else {
        format!(
          ", {} foreign entr(ies) left alone",
          plan.foreign_skipped.len()
        )
      }
    );
    Ok(0)
  }

  fn unlink_pkgs(&self, pkgs: &[String]) -> Result<i32> {
    let (ignore, plan, root_links) = self.plan_unlink_step(pkgs)?;

    // Same authorization/preflight as linking, before any mutation.
    let elevation = if self.globals.dry_run || root_links.is_empty() {
      None
    } else {
      let descriptions: Vec<String> = root_links
        .iter()
        .map(|dst| format!("unlink {}", dst.display()))
        .collect();
      let dsts: HashSet<PathBuf> = root_links.iter().cloned().collect();
      Some(prepare_elevation(
        descriptions,
        dsts,
        self.resolved.cfg.elevate_cmd.as_deref(),
        self.globals.as_root,
      )?)
    };

    self.apply_unlink_plan(&ignore, &plan, &root_links, elevation.as_ref())
  }

  /// Ask the interactive conflict prompt BEFORE `relink` unlinks anything.
  /// Returns the chosen outcome per conflict destination; any "abort" leaves
  /// the tree untouched.
  fn resolve_conflicts_before_unlink(
    &self,
    plans: &[link::Plan],
  ) -> Result<HashMap<PathBuf, PromptOutcome>> {
    let mut resolver = self.make_resolver();
    let mut outcomes = Vec::new();
    // Several conflict reasons can name the same destination in one run
    // (wrong package + cross-package claim); ask once per destination.
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for plan in plans {
      for conflict in &plan.conflicts {
        if !seen.insert(conflict.dst.clone()) {
          continue;
        }
        outcomes.push((conflict.clone(), resolver.resolve(conflict)?));
      }
    }
    if outcomes
      .iter()
      .any(|(_, outcome)| *outcome == PromptOutcome::Abort)
    {
      return Err(Error::Conflicts(link::render_conflict_report(&outcomes)));
    }
    Ok(outcomes.into_iter().map(|(c, o)| (c.dst, o)).collect())
  }

  /// Authorize elevated steps for both the pre-unlink link plans and the
  /// root-mapped links that the unlink will remove, before anything mutates.
  fn prepare_relink_elevation(
    &self,
    plans: &[link::Plan],
    root_links: &[PathBuf],
  ) -> Result<Option<Elevation>> {
    let mut dsts: HashSet<PathBuf> = plans
      .iter()
      .flat_map(|p| p.root_dsts.iter().cloned())
      .collect();
    if dsts.is_empty() && root_links.is_empty() {
      return Ok(None);
    }
    dsts.extend(root_links.iter().cloned());
    let mut descriptions = root_action_descriptions(plans);
    for dst in root_links {
      descriptions.push(format!("unlink {}", dst.display()));
    }
    Ok(Some(prepare_elevation(
      descriptions,
      dsts,
      self.resolved.cfg.elevate_cmd.as_deref(),
      self.globals.as_root,
    )?))
  }

  /// Restow: resolve decisions and authorize elevation first, then unlink,
  /// then link. An interactive abort therefore happens while the tree is
  /// still intact.
  fn relink_pkgs(&self, pkgs: &[String]) -> Result<i32> {
    if self.globals.dry_run {
      let _ = self.unlink_pkgs(pkgs)?;
      return self.link_pkgs(pkgs);
    }
    let interactive = self.uses_interactive_prompt();
    if !interactive {
      self.check_link_conflicts(pkgs)?;
    }
    let pre_plans = self.plan_link(pkgs)?;
    let decisions = if interactive {
      Some(self.resolve_conflicts_before_unlink(&pre_plans)?)
    } else {
      None
    };
    let (ignore, plan, root_links) = self.plan_unlink_step(pkgs)?;
    let elevation = self.prepare_relink_elevation(&pre_plans, &root_links)?;
    self.apply_unlink_plan(&ignore, &plan, &root_links, elevation.as_ref())?;
    // Re-plan against the post-unlink tree so actions match what is really
    // on disk; replay the decisions made before the unlink.
    let plans = self.plan_link(pkgs)?;
    if let Some(decisions) = decisions {
      let mut resolver = ReplayResolver { decisions };
      self.apply_link_plans(&plans, &mut resolver, elevation.as_ref())
    } else {
      let mut resolver = self.make_resolver();
      self.apply_link_plans(&plans, resolver.as_mut(), elevation.as_ref())
    }
  }

  /// Detect an unresolvable link-phase conflict before `relink` unlinks
  /// anything. Detection must be side-effect free: the single real
  /// resolution happens in `link_pkgs` after the unlink.
  fn check_link_conflicts(&self, pkgs: &[String]) -> Result<()> {
    use crate::config::ConflictPolicy;
    use std::io::IsTerminal;

    // Only policies that actually *resolve* a conflict get their one real
    // resolution in `link_pkgs`: `-f`/`--adopt` and Skip/Overwrite/Adopt.
    // Deciding here too would discard the first decision. `Abort` never
    // resolves — it must abort before the unlink, even on a TTY.
    if self.globals.force
      || self.globals.adopt
      || matches!(
        self.resolved.cfg.on_conflict,
        ConflictPolicy::Skip | ConflictPolicy::Overwrite | ConflictPolicy::Adopt
      )
    {
      return Ok(());
    }
    // Only the interactive Prompt policy can ask questions or run a merge
    // tool; never invoke it here. Leave its one real resolution to `link_pkgs`.
    if matches!(self.resolved.cfg.on_conflict, ConflictPolicy::Prompt)
      && std::io::stdin().is_terminal()
    {
      return Ok(());
    }

    let ignore = self.ignore()?;
    let roots = root_mappings(&self.resolved.cfg);
    let plans = link::plan_link_all_with_roots(
      &LinkInput {
        source: self.source(),
        target: self.target(),
        pkgs,
        fold: self.resolved.cfg.fold,
        fold_ignore: &self.resolved.cfg.fold_ignore,
        ignore: &ignore,
      },
      &roots,
    )?;

    // Pure abort-style detection: `AbortResolver` only returns Abort — no
    // prompt, no filesystem change — so a conflict aborts while the tree is
    // intact. Covers the Abort policy on any TTY and Prompt on a non-TTY.
    let mut detector = AbortResolver;
    let mut outcomes = Vec::new();
    for plan in &plans {
      for conflict in &plan.conflicts {
        outcomes.push((conflict.clone(), detector.resolve(conflict)?));
      }
    }
    if outcomes
      .iter()
      .all(|(_, outcome)| *outcome != PromptOutcome::Abort)
    {
      return Ok(());
    }
    Err(Error::Conflicts(link::render_conflict_report(&outcomes)))
  }
}

fn render_action(action: &link::Action) -> String {
  match action {
    link::Action::Mkdir { dst } => format!("mkdir  {}", dst.display()),
    link::Action::Fold { src_dir, dst } => {
      format!("fold  {} -> {}", dst.display(), src_dir.display())
    }
    link::Action::Link { src, dst } => format!("link  {} -> {}", dst.display(), src.display()),
    link::Action::Unfold { dst } => format!("unfold {}", dst.display()),
    link::Action::Repair { src, dst } => format!("repair {} -> {}", dst.display(), src.display()),
    link::Action::SkipIdempotent { .. } => "skip  (already linked)".to_string(),
    link::Action::RootLink { src, dst } => {
      format!("root link {} -> {}", dst.display(), src.display())
    }
    link::Action::RootFold { src_dir, dst } => {
      format!("root fold {} -> {}", dst.display(), src_dir.display())
    }
  }
}

/// Interactive per-conflict prompt (TTY). File conflicts offer merge via the
/// configured/detected diff tool; everything else offers overwrite/skip/abort.
struct PromptResolver {
  diff_tool: Option<String>,
}

impl ConflictResolver for PromptResolver {
  fn resolve(&mut self, conflict: &link::Conflict) -> Result<PromptOutcome> {
    use dialoguer::Select;
    use std::io::IsTerminal;

    if !std::io::stdin().is_terminal() {
      return Ok(PromptOutcome::Abort);
    }
    eprintln!("conflict: {conflict}");
    let is_regular_file = std::fs::symlink_metadata(&conflict.dst)
      .map(|m| m.file_type().is_file())
      .unwrap_or(false);
    let items: Vec<&str> = if is_regular_file {
      vec![
        "merge (open the diff tool; reconcile into the package file)",
        "overwrite (replace it with the package's version)",
        "skip (leave it as it is)",
        "abort everything",
      ]
    } else {
      vec![
        "overwrite (replace it with the package's version)",
        "skip (leave it as it is)",
        "abort everything",
      ]
    };
    // a cancelled prompt (Esc) means "skip this file" per the spec, not a hard error
    let choice = Select::new()
      .with_prompt("what would you like to do?")
      .items(&items)
      .default(0)
      .interact()
      .unwrap_or_else(|e| {
        eprintln!("prompt cancelled: {e} — treating as skip");
        if is_regular_file { 2 } else { 1 } // skip index in both layouts
      });
    if is_regular_file {
      match choice {
        0 => {
          let cfg_tool = self.diff_tool.as_deref();
          let chosen = crate::diff::choose_tool(cfg_tool, true)?;
          let package_file = conflict
            .src
            .clone()
            .ok_or_else(|| Error::Message("merge: conflict has no package source".to_string()))?;
          crate::diff::run_merge(&chosen, &conflict.dst, &package_file)?;
          Ok(PromptOutcome::Merge)
        }
        1 => Ok(PromptOutcome::Overwrite),
        2 => Ok(PromptOutcome::Skip),
        _ => Ok(PromptOutcome::Abort),
      }
    } else {
      Ok(match choice {
        0 => PromptOutcome::Overwrite,
        1 => PromptOutcome::Skip,
        _ => PromptOutcome::Abort,
      })
    }
  }
}

/// Replays conflict decisions made before an unlink. A conflict that was not
/// seen then (the tree changed) aborts instead of prompting late.
struct ReplayResolver {
  decisions: HashMap<PathBuf, PromptOutcome>,
}

impl ConflictResolver for ReplayResolver {
  fn resolve(&mut self, conflict: &link::Conflict) -> Result<PromptOutcome> {
    Ok(
      self
        .decisions
        .get(&conflict.dst)
        .copied()
        .unwrap_or(PromptOutcome::Abort),
    )
  }
}

/// Read a one-letter answer on stdin. A simple line reader (not dialoguer)
/// keeps the prompt drivable through the real binary with piped stdin; EOF
/// takes the conservative choice (skip / keep defaults).
fn prompt_choice(prompt: &str) -> Result<bool> {
  use std::io::{BufRead, Write};

  print!("{prompt}");
  std::io::stdout()
    .flush()
    .map_err(|e| Error::Message(format!("failed to flush prompt: {e}")))?;
  let mut line = String::new();
  let n = std::io::stdin()
    .lock()
    .read_line(&mut line)
    .map_err(|e| Error::Message(format!("failed to read prompt answer: {e}")))?;
  if n == 0 {
    return Ok(false);
  }
  Ok(matches!(
    line.trim().to_ascii_lowercase().as_str(),
    "a" | "adopt"
  ))
}

/// Shared opening of both adoption prompts (ADR 0004); the final choice token
/// stays specific to each entry point.
const ADOPT_PROMPT_PREFIX: &str = "adopt these values into config.toml? [a]dopt / ";

/// Ask `[a]dopt / [s]kip` (`config migrate`).
fn prompt_adopt() -> Result<bool> {
  prompt_choice(&format!("{ADOPT_PROMPT_PREFIX}[s]kip: "))
}

/// Ask `[a]dopt / [k]eep defaults` (`config init`), reusing the same reader.
fn prompt_init_adopt() -> Result<bool> {
  prompt_choice(&format!("{ADOPT_PROMPT_PREFIX}[k]eep defaults: "))
}

pub fn run(cli: Cli) -> Result<i32> {
  if let Err(e) = elevate::require_root_acknowledgement(elevate::euid_is_zero(), cli.global.as_root)
  {
    // Root runs abort with a warning and never ask interactively: only the
    // explicit --as-root flag acknowledges them.
    eprintln!("rustow: warning: {e}");
    return Ok(1);
  }
  match cli.command {
    Commands::Config(cmd) => match cmd {
      ConfigCommands::Default => {
        print!("{}", config::print_default());
        Ok(0)
      }
      ConfigCommands::Init { force, yes, path } => {
        let path = path.unwrap_or_else(config::config_path);
        let stowrc_path = config::stowrc_path();
        // The automatic offer must honor both shipped kill-switches; an
        // explicit `config migrate` still reads a stowrc when asked.
        let stowrc_off = cli.global.no_stowrc || config::env_no_stowrc();
        let stowrc = (!stowrc_off && stowrc_path.exists()).then_some(stowrc_path.as_path());
        // Env values (DOTFILES_DIR/DOTFILES_TARGET) are pre-filled into the
        // new config; a stowrc supplies remaining gaps and is offered inline.
        // With --force the config is replaced, so plan against an empty
        // destination: old keys must not suppress the values being written.
        let plan = config::init_prefill_plan(&path, stowrc, force)?;
        for w in &plan.warnings {
          eprintln!("rustow: warning: {w}");
        }
        let env_plan = plan.env_part();
        let stowrc_plan = plan.stowrc_part();
        if !env_plan.is_empty() {
          print!("{}", env_plan.render_diff());
        }
        if !stowrc_plan.is_empty() {
          print!("{}", stowrc_plan.render_diff());
          if yes || prompt_init_adopt()? {
            let written = config::write_default_with_adopted(&path, force, &plan)?;
            println!("wrote {}", written.display());
            if let Some(sp) = stowrc {
              println!(
                "note: stowrc left untouched — you can remove it now ({} is inert once config.toml exists)",
                sp.display()
              );
            }
            return Ok(0);
          }
          println!("skipped — keeping defaults");
        }
        if !env_plan.is_empty() {
          let written = config::write_default_with_adopted(&path, force, &env_plan)?;
          println!("wrote {}", written.display());
          return Ok(0);
        }
        let written = config::write_default(&path, force)?;
        println!("wrote {}", written.display());
        Ok(0)
      }
      ConfigCommands::Migrate { yes, stowrc } => {
        // Reuse the global --dry-run flag; Migrate has no flag of its own.
        let dry_run = cli.global.dry_run;
        let stowrc_path = stowrc.unwrap_or_else(config::stowrc_path);
        let config_path = config::config_path();
        let plan = config::migrate_stowrc(&config_path, &stowrc_path)?;
        for w in &plan.warnings {
          eprintln!("rustow: warning: {w}");
        }
        if plan.is_empty() {
          println!("nothing to adopt — config already sets every value stowrc can supply");
          return Ok(0);
        }
        print!("{}", plan.render_diff());
        if dry_run {
          println!("dry run: no files changed");
          return Ok(0);
        }
        if yes || prompt_adopt()? {
          let written = plan.apply()?;
          println!("wrote {}", written.display());
          println!(
            "note: stowrc left untouched — you can remove it now ({} is inert once config.toml exists)",
            stowrc_path.display()
          );
        } else {
          println!("skipped — config unchanged");
        }
        Ok(0)
      }
    },
    Commands::Sync => {
      let app = App::new(&cli.global)?;
      let pkgs = list_packages(app.source())?;
      if pkgs.is_empty() {
        println!("no packages found in {}", app.source().display());
        return Ok(0);
      }
      app.link_pkgs(&pkgs)
    }
    Commands::Link { pkgs } => {
      let app = App::new(&cli.global)?;
      app.link_pkgs(&pkgs)
    }
    Commands::Unlink { pkgs } => {
      let app = App::new(&cli.global)?;
      app.unlink_pkgs(&pkgs)
    }
    Commands::Reset => {
      let app = App::new(&cli.global)?;
      let pkgs = list_packages(app.source())?;
      if pkgs.is_empty() {
        println!("no packages found in {}", app.source().display());
        return Ok(0);
      }
      app.unlink_pkgs(&pkgs)
    }
    Commands::Clean => {
      let app = App::new(&cli.global)?;
      let ignore = app.ignore()?;
      let roots = root_mappings(&app.resolved.cfg);
      let plan = link::plan_clean_with_roots(app.source(), app.target(), &ignore, &roots)?;
      let root_dsts: Vec<PathBuf> = plan
        .root_actions
        .iter()
        .map(|action| match action {
          link::UnlinkAction::Unlink { dst } => dst.clone(),
        })
        .collect();

      // Same gate as unlink: authorize → probe → preflight runs before ANY
      // filesystem mutation, including the ordinary unprivileged sweep.
      let elevation = if cli.global.dry_run || root_dsts.is_empty() {
        None
      } else {
        let descriptions: Vec<String> = root_dsts
          .iter()
          .map(|dst| format!("clean {}", dst.display()))
          .collect();
        let dsts: HashSet<PathBuf> = root_dsts.iter().cloned().collect();
        Some(prepare_elevation(
          descriptions,
          dsts,
          app.resolved.cfg.elevate_cmd.as_deref(),
          cli.global.as_root,
        )?)
      };

      let n = link::apply_unlink(
        &plan,
        app.target(),
        app.source(),
        &ignore,
        cli.global.dry_run,
      )?;
      let root_removed = if cli.global.dry_run {
        root_dsts.len()
      } else {
        let mut count = 0usize;
        if let Some(elev) = &elevation {
          for dst in &root_dsts {
            elev.remove(dst)?;
            count += 1;
          }
        }
        count
      };
      let verb = if cli.global.dry_run {
        "would delete"
      } else {
        "deleted"
      };
      if app.resolved.cfg.verbose || cli.global.verbose > 0 {
        for action in &plan.actions {
          let link::UnlinkAction::Unlink { dst } = action;
          println!("{verb} {}", dst.display());
        }
        for dst in &root_dsts {
          println!("{verb} {}", dst.display());
        }
      }
      println!("{verb} {} broken link(s)", n + root_removed);
      Ok(0)
    }
    Commands::Relink { pkgs } => {
      let app = App::new(&cli.global)?;
      app.relink_pkgs(&pkgs)
    }
    Commands::Create {
      app,
      path,
      interactive,
      empty,
      source,
      yes,
    } => {
      let app_state = App::new(&cli.global)?;
      let mut ctx = crate::create::CreateContext {
        source_dir: app_state.source().to_path_buf(),
        target: app_state.target().to_path_buf(),
        dry_run: cli.global.dry_run,
        fold: app_state.resolved.cfg.fold,
        fold_ignore: app_state.resolved.cfg.fold_ignore.clone(),
        ignore_globs: app_state.resolved.cfg.ignore.clone(),
        package: app_state.resolved.cfg.package.clone(),
        conflict_resolver: app_state.make_resolver(),
        elevate_cmd: app_state.resolved.cfg.elevate_cmd.clone(),
        as_root: cli.global.as_root,
      };
      let opts = crate::create::CreateOptions {
        app,
        path,
        verbose: app_state.resolved.cfg.verbose || cli.global.verbose > 0,
        interactive,
        empty,
        source,
        yes,
        force: cli.global.force,
      };
      crate::create::plan_create(&mut ctx, &opts)?;
      Ok(0)
    }
    Commands::Status {
      pkgs,
      short,
      json,
      states,
    } => {
      let app = App::new(&cli.global)?;
      let ignore = app.ignore()?;
      let pkgs = if pkgs.is_empty() {
        list_packages(app.source())?
      } else {
        pkgs
      };
      let mut packages = crate::status::compute_many(
        app.source(),
        app.target(),
        &pkgs,
        &ignore,
        &root_mappings(&app.resolved.cfg),
      )?;
      let had_packages = !packages.is_empty();
      if !states.is_empty() {
        packages.retain(|p| states.iter().any(|s| s.matches(p.status)));
      }
      let code = crate::status::exit_code(&packages);
      if packages.is_empty() && !json {
        // nothing to show: print one plain line instead of an empty table
        if had_packages && !states.is_empty() {
          let names = states
            .iter()
            .map(|s| s.name())
            .collect::<Vec<_>>()
            .join("|");
          println!("no packages match --state {names}");
        } else {
          println!("no packages found in {}", app.source().display());
        }
        return Ok(code);
      }
      if short {
        println!(
          "{}",
          crate::status::render_short(&crate::status::summarize(&packages))
        );
      } else if json {
        println!("{}", crate::status::render_json(&packages)?);
      } else if cli.global.verbose > 0 {
        use std::io::IsTerminal;
        let no_color = !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some();
        println!(
          "{}",
          crate::status::render_verbose(&packages, no_color, cli.global.verbose > 1)
        );
      } else {
        use std::io::IsTerminal;
        let no_color = !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some();
        println!("{}", crate::status::render_table(&packages, no_color));
      }
      Ok(code)
    }
  }
}

pub fn main_entry() -> i32 {
  let cli = Cli::parse();
  match run(cli) {
    Ok(code) => code,
    Err(Error::Conflicts(report)) => {
      eprintln!("{report}");
      1
    }
    // ADR 0003: every failure that is not a clap usage error is code 1.
    // `Error::Aborted` (the user declining an interactive prompt) is no
    // exception — it falls through here so stderr still names the reason.
    Err(e) => {
      eprintln!("error: {e}");
      1
    }
  }
}
