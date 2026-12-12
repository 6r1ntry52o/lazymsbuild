//! The subcommands. Each returns the process exit code: 0 success, 1 failure (a failed build,
//! problems found by `check`/`doctor`); usage errors (2) come from clap.

use std::io::{IsTerminal, Write as _};

use anyhow::{Context, Result, bail};
use lazymsbuild_core::check::{self, IgnoreState, SyncState};
use lazymsbuild_core::config::{self, IgnoreMode, OutputMode};
use lazymsbuild_core::diag::{Diagnostic, Severity};
use lazymsbuild_core::doctor::{self, Level};
use lazymsbuild_core::engine::{self, BuildRequest, ClangdSync, Event, Outcome, Switched};
use lazymsbuild_core::msbuild::Verb;
use lazymsbuild_core::solution::Profile;
use lazymsbuild_core::status::State;
use lazymsbuild_core::workspace::{OpenOptions, SolutionChoice, Workspace};
use lazymsbuild_core::{init, time};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::cli::{
    BinlogArg, BuildArgs, CheckArgs, CompletionsArgs, DoctorArgs, Global, IgnoreArg, InitArgs, ModeArg, PathArgs,
    RelocateArgs, StatusArgs, SwitchArgs, SyncArgs,
};
use crate::style::{self, say};

fn start_dir(global: &Global) -> Result<std::path::PathBuf> {
    match &global.dir {
        Some(dir) => Ok(dir.clone()),
        None => std::env::current_dir().context("cannot read the current directory"),
    }
}

pub fn open_workspace(global: &Global) -> Result<Workspace> {
    open_solution(global, global.solution.clone())
}

/// What the TUI should ask before it starts (see [`Workspace::solution_choice`]).
pub fn solution_choice(global: &Global) -> Result<Option<SolutionChoice>> {
    let start = start_dir(global)?;
    Workspace::solution_choice(&OpenOptions { start, solution: global.solution.clone(), ..Default::default() })
}

/// Opens `solution`, or the one found from the start directory.
pub fn open_solution(global: &Global, solution: Option<std::path::PathBuf>) -> Result<Workspace> {
    let named = solution.is_some();
    let mut workspace = open_named_workspace(global, solution.unwrap_or_default())?;
    if named && let Err(err) = workspace.remember_solution() {
        eprintln!("{} {err:#}", style::yellow("warning:"));
    }
    Ok(workspace)
}

fn open_named_workspace(global: &Global, solution: std::path::PathBuf) -> Result<Workspace> {
    let start = start_dir(global)?;
    let solution = (!solution.as_os_str().is_empty()).then_some(solution);
    let workspace = Workspace::open(&OpenOptions { start, solution, ..Default::default() })?;
    for warning in &workspace.warnings {
        eprintln!("{} {warning}", style::yellow("warning:"));
    }
    Ok(workspace)
}

/// Finds a configuration given as `Configuration|Platform` (or `Configuration/Platform`, easier
/// to type in a shell).
pub fn resolve_profile(workspace: &Workspace, text: &str) -> Result<Profile> {
    let normalized = text.replacen('/', "|", 1);
    match workspace.solution.find_profile(&normalized) {
        Some(profile) => Ok(profile.clone()),
        None => {
            let known: Vec<String> = workspace.solution.profiles.iter().map(|p| p.to_string()).collect();
            bail!("{text} is not a configuration of {}; it has: {}", workspace.solution.file_name(), known.join(", "))
        }
    }
}

fn print_json(value: &serde_json::Value) {
    say!("{}", serde_json::to_string_pretty(value).unwrap_or_default());
}

fn symbol(level: Level) -> String {
    match level {
        Level::Ok => style::green("✔"),
        Level::Info => style::dim("·"),
        Level::Warn => style::yellow("⚠"),
        Level::Fail => style::red("✘"),
    }
}

// --- init -------------------------------------------------------------------------------------

pub fn init(global: &Global, args: &InitArgs) -> Result<i32> {
    let mut workspace = open_workspace(global)?;
    let options = init::Options {
        mode: args.mode.map(|m| match m {
            ModeArg::RepoRoot => OutputMode::RepoRoot,
            ModeArg::External => OutputMode::External,
        }),
        ignore: args.ignore.map(|i| match i {
            IgnoreArg::Exclude => IgnoreMode::Exclude,
            IgnoreArg::Gitignore => IgnoreMode::Gitignore,
            IgnoreArg::None => IgnoreMode::None,
        }),
    };
    let yes = args.yes;
    let json = global.json;
    let mut confirm = |question: &str| -> bool {
        if yes {
            return true;
        }
        if json || !std::io::stdin().is_terminal() {
            return false;
        }
        let _ = write!(std::io::stdout(), "{question} [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).is_ok() && matches!(answer.trim(), "y" | "Y" | "yes")
    };
    let report = init::run(&mut workspace, &options, &mut confirm)?;
    if global.json {
        print_json(&json!({
            "mode": report.mode.map(init::mode_name),
            "done": report.done,
            "suggestions": report.suggestions,
            "warnings": report.warnings,
        }));
        return Ok(0);
    }
    for line in &report.done {
        say!("{} {line}", style::green("✔"));
    }
    for line in &report.warnings {
        say!("{} {line}", style::yellow("⚠"));
    }
    for line in &report.suggestions {
        say!("{} {line}", style::dim("→"));
    }
    if global.quiet == 0 {
        say!("{}", style::dim("next: `lazymsbuild sync` (or rebuild the solution) fills the database"));
    }
    Ok(0)
}

// --- sync and build ---------------------------------------------------------------------------

struct Printer {
    quiet: u8,
    json: bool,
}

impl Printer {
    fn event(&self, event: Event) {
        if self.json {
            return;
        }
        // With -q, the errors and warnings are printed once at the end, from the final list (the
        // logger's when it ran), instead of the full output.
        match event {
            Event::Line(line) if self.quiet == 0 => say!("{line}"),
            Event::Note(note) if self.quiet < 2 => say!("{}", style::dim(&format!("lazymsbuild: {note}"))),
            _ => {}
        }
    }
}

fn diagnostic_line(d: &Diagnostic) -> String {
    let text = d.to_msvc();
    match d.severity {
        Severity::Error => style::red(&text),
        Severity::Warning => style::yellow(&text),
    }
}

/// Runs an engine operation with Ctrl+C cancelling it and the events printed.
async fn run_operation<F, Fut>(global: &Global, operation: F) -> Result<Outcome>
where
    F: FnOnce(mpsc::UnboundedSender<Event>, CancellationToken) -> Fut,
    Fut: std::future::Future<Output = Result<Outcome>>,
{
    let (tx, mut rx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    let json = global.json;
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            if !json {
                eprintln!("{}", style::yellow("cancelling (the build's process tree is ended)..."));
            }
            on_ctrl_c.cancel();
        }
    });
    let printer = Printer { quiet: global.quiet, json: global.json };
    let printing = tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            printer.event(event);
        }
    });
    let result = operation(tx, cancel).await;
    let _ = printing.await;
    result
}

fn outcome_json(workspace: &Workspace, profile: &Profile, outcome: &Outcome, started: &str) -> serde_json::Value {
    json!({
        "state": outcome.state,
        "exit_code": outcome.exit_code,
        "solution": workspace.solution.path,
        "profile": profile.to_string(),
        "active": workspace.active_profile().ok().map(|p| p.to_string()),
        "started_at": started,
        "finished_at": time::now(),
        "errors": outcome.errors(),
        "warnings": outcome.warnings(),
        "diagnostics": outcome.diagnostics,
        "db": outcome.db,
        "published": outcome.published,
        "publish_error": outcome.publish_error,
        "notes": outcome.notes,
        "log": outcome.log,
        "binlog": outcome.binlog,
    })
}

fn print_summary(verb: &str, profile: &Profile, outcome: &Outcome, elapsed: std::time::Duration) {
    let state = match outcome.state {
        State::Succeeded => style::green(&format!("{verb} succeeded")),
        State::Cancelled => style::yellow(&format!("{verb} cancelled")),
        _ => style::red(&format!("{verb} failed")),
    };
    say!(
        "{state} in {:.1}s ({profile}): {} error(s), {} warning(s)",
        elapsed.as_secs_f64(),
        outcome.errors(),
        outcome.warnings()
    );
    if let Some(db) = &outcome.db {
        let stale = if db.stale_projects.is_empty() { "none".to_string() } else { db.stale_projects.join(", ") };
        say!(
            "database: {} entries ({:+}), coverage {}/{}, stale: {stale}",
            db.entries,
            db.delta,
            db.coverage[0],
            db.coverage[1]
        );
    }
    if let Some(error) = &outcome.publish_error {
        say!("{} {error}", style::yellow("⚠"));
    }
}

fn exit_code(outcome: &Outcome) -> i32 {
    if outcome.state == State::Succeeded && outcome.publish_error.is_none() { 0 } else { 1 }
}

fn operation_publishes(workspace: &Workspace, profile: &Profile, keep_active: bool) -> bool {
    !keep_active
        || (workspace.active_profile().ok().as_ref() == Some(profile)
            && workspace
                .local
                .last_solution
                .as_deref()
                .is_some_and(|last| lazymsbuild_core::paths::same(last, &workspace.solution.path)))
}

pub async fn sync(global: &Global, args: &SyncArgs) -> Result<i32> {
    let mut workspace = if args.keep_active {
        open_named_workspace(global, global.solution.clone().unwrap_or_default())?
    } else {
        open_workspace(global)?
    };
    let requested = args.profile.as_deref().map(|text| resolve_profile(&workspace, text)).transpose()?;
    let profile = requested.clone().unwrap_or(workspace.active_profile()?);
    let publish = operation_publishes(&workspace, &profile, args.keep_active);
    if publish && let Some(profile) = &requested {
        workspace.set_active_profile(profile)?;
    }
    let started = time::now();
    let clock = std::time::Instant::now();
    let force = args.force;
    let outcome = run_operation(global, |tx, cancel| {
        let workspace = &mut workspace;
        let profile = &profile;
        async move { engine::sync(workspace, profile, publish, force, &tx, cancel).await }
    })
    .await?;
    if global.json {
        print_json(&outcome_json(&workspace, &profile, &outcome, &started));
    } else {
        print_summary("Sync", &profile, &outcome, clock.elapsed());
    }
    Ok(exit_code(&outcome))
}

pub async fn build(global: &Global, args: &BuildArgs) -> Result<i32> {
    let mut workspace = if args.keep_active {
        open_named_workspace(global, global.solution.clone().unwrap_or_default())?
    } else {
        open_workspace(global)?
    };
    let requested = args.profile.as_deref().map(|text| resolve_profile(&workspace, text)).transpose()?;
    let profile = requested.clone().unwrap_or(workspace.active_profile()?);
    // Check the target before switching the active configuration: a refused command changes nothing.
    if let Some(name) = &args.target {
        let project = workspace.solution.find_project(name).with_context(|| {
            let names: Vec<&str> = workspace.solution.cpp_projects().map(|p| p.name.as_str()).collect();
            format!("no project {name} in {}; it has: {}", workspace.solution.file_name(), names.join(", "))
        })?;
        if !project.builds_in(&profile) {
            bail!("{} is not built in {profile} (the solution configuration does not include it)", project.name);
        }
    }
    let publish = operation_publishes(&workspace, &profile, args.keep_active);
    if publish && let Some(profile) = &requested {
        workspace.set_active_profile(profile)?;
    }
    let request = BuildRequest {
        target: args.target.clone(),
        verb: if args.rebuild {
            Verb::Rebuild
        } else if args.clean {
            Verb::Clean
        } else {
            Verb::Build
        },
        parallel: args.no_parallel.then_some(false),
        force: args.force,
    };
    let started = time::now();
    let clock = std::time::Instant::now();
    let outcome = run_operation(global, |tx, cancel| {
        let workspace = &mut workspace;
        let request = &request;
        let profile = &profile;
        async move { engine::build(workspace, profile, publish, request, &tx, cancel).await }
    })
    .await?;
    if global.json {
        print_json(&outcome_json(&workspace, &profile, &outcome, &started));
    } else {
        if global.quiet == 1 {
            for d in &outcome.diagnostics {
                say!("{}", diagnostic_line(d));
            }
        }
        print_summary(&request.verb.to_string(), &profile, &outcome, clock.elapsed());
    }

    Ok(exit_code(&outcome))
}

// --- switch and status -----------------------------------------------------------------------

fn clangd_index(workspace: &Workspace) -> &'static str {
    use lazymsbuild_core::config::ClangdIndex;
    match workspace.config.clangd.index {
        ClangdIndex::PerConfiguration => "per-configuration",
        ClangdIndex::Shared => "shared",
    }
}

pub fn switch(global: &Global, args: &SwitchArgs) -> Result<i32> {
    let mut workspace = open_workspace(global)?;
    let profile = resolve_profile(&workspace, &args.profile)?;
    let result = engine::switch(&mut workspace, &profile, args.force)?;
    let (published, clangd, refused) = match &result {
        Switched::Published { path, clangd } => (Some(path.clone()), clangd, false),
        Switched::NoDatabase { clangd, .. } => (None, clangd, false),
        Switched::NotPublished { clangd, .. } => (None, clangd, true),
    };
    if global.json {
        print_json(&json!({
            "solution": workspace.solution.path,
            "profile": profile.to_string(),
            "database": workspace.profile_db_path(&profile),
            "database_exists": workspace.profile_db_path(&profile).is_file(),
            "published": published,
            "clangd_config": clangd.path,
            "clangd_config_error": clangd.error,
            "index": clangd_index(&workspace),
            "restart_clangd": true,
        }));
    } else {
        say!("{} switched to {profile}", style::green("✔"));
        match &result {
            Switched::Published { path, .. } => say!("  published {}", workspace.display_path(path)),
            Switched::NoDatabase { sync_available, .. } => {
                let next = if *sync_available {
                    "`lazymsbuild sync` (or rebuild) fills it"
                } else {
                    "rebuild the solution to fill it"
                };
                say!("  {} database is not present yet: {next}", style::yellow("⚠"));
            }
            Switched::NotPublished { error, needs_force, .. } => {
                say!("  {} {error}", style::red("✘"));
                if *needs_force {
                    say!("  {}", style::dim("pass --force to overwrite the foreign file"));
                }
            }
        }
        print_clangd_switch_result(clangd);
        say!("  restart clangd to use the {profile} index");
    }
    Ok(if refused { 1 } else { 0 })
}

fn print_clangd_switch_result(clangd: &ClangdSync) {
    match (&clangd.path, &clangd.error) {
        (_, Some(error)) => say!("  {} cannot update clangd configuration: {error}", style::yellow("⚠")),
        (Some(path), None) => say!("  wrote {}", path.display()),
        (None, None) => say!("  removed lazymsbuild's clangd managed block (shared index)"),
    }
}

pub fn status(global: &Global, args: &StatusArgs) -> Result<i32> {
    let mut solutions = if args.all_solutions {
        let start = start_dir(global)?;
        let root = lazymsbuild_core::git::find_root(&start).unwrap_or(start);
        lazymsbuild_core::solution::find_in_repository(&root)
    } else {
        let workspace = open_workspace(global)?;
        vec![workspace.solution.path.clone()]
    };
    if solutions.is_empty() {
        bail!("no .sln or .slnx found in the repository");
    }
    solutions.sort();
    let mut values = Vec::new();
    for solution in solutions {
        let current = open_named_workspace(global, solution)?;
        let active = current.active_profile().ok();
        let active_text = active.as_ref().map(ToString::to_string);
        let statuses = engine::profile_statuses(&current)?;
        let mut profiles = Vec::new();
        for status in &statuses {
            profiles.push(json!({
                "profile": status.profile.to_string(),
                "active": status.active,
                "database_exists": status.database_exists,
                "entries": status.entries,
                "coverage": {"covered": status.covered, "total": status.total},
                "stale": status.stale,
                "updated_at": status.updated_at,
                "folder": status.folder,
            }));
        }
        if !global.json {
            say!("{} (active: {})", current.solution.path.display(), active_text.as_deref().unwrap_or("-"));
            say!("PROFILE  ACTIVE  DB  ENTRIES  COVERAGE  STALE  UPDATED  FOLDER");
            for profile in &profiles {
                say!(
                    "{}  {}  {}  {}  {}/{}  {}  {}  {}",
                    profile["profile"].as_str().unwrap_or_default(),
                    if profile["active"] == true { "*" } else { " " },
                    if profile["database_exists"] == true { "yes" } else { "no" },
                    profile["entries"],
                    profile["coverage"]["covered"],
                    profile["coverage"]["total"],
                    profile["stale"],
                    profile["updated_at"].as_str().unwrap_or("-"),
                    profile["folder"].as_str().unwrap_or_default(),
                );
            }
        }
        values.push(json!({
            "path": current.solution.path,
            "active_profile": active_text,
            "profiles": profiles,
        }));
    }
    if global.json {
        print_json(&json!({"solutions": values}));
    }
    Ok(0)
}

// --- check ------------------------------------------------------------------------------------

pub fn check(global: &Global, args: &CheckArgs) -> Result<i32> {
    let workspace = open_workspace(global)?;
    if args.all_profiles {
        let reports = check::run_all(&workspace)?;
        if global.json {
            let values = reports.iter().map(check_json).collect::<Result<Vec<_>>>()?;
            print_json(&json!(values));
        } else {
            for report in &reports {
                print_check_report(global, report);
            }
        }
        return Ok(if reports.iter().all(check::Report::ok) { 0 } else { 1 });
    }

    let profile = match &args.profile {
        Some(text) => resolve_profile(&workspace, text)?,
        None => workspace.active_profile()?,
    };
    let report = check::run(&workspace, &profile)?;
    if global.json {
        print_json(&check_json(&report)?);
    } else {
        print_check_report(global, &report);
    }
    Ok(if report.ok() { 0 } else { 1 })
}

fn check_json(report: &check::Report) -> Result<serde_json::Value> {
    let problems = report.problems();
    let mut value = serde_json::to_value(report)?;
    value["problems"] = json!(problems);
    value["ok"] = json!(problems.is_empty());
    Ok(value)
}

fn print_check_report(global: &Global, report: &check::Report) {
    let ok = |good: bool| if good { style::green("✔") } else { style::red("✘") };
    let warn = |good: bool| if good { style::green("✔") } else { style::yellow("⚠") };
    let limit = if global.verbose > 0 { usize::MAX } else { 10 };
    let list = |items: &[String]| {
        for item in items.iter().take(limit) {
            say!("      {}", style::dim(item));
        }
        if items.len() > limit {
            say!("      {}", style::dim(&format!("... and {} more (-v shows all)", items.len() - limit)));
        }
    };

    say!("{} {}", style::bold(&report.profile), style::dim(&format!("-> {}", report.output)));
    if !report.database_exists {
        say!("  {} database      none yet: run `lazymsbuild sync` (or rebuild the solution)", style::red("✘"));
        return;
    }
    let methods: Vec<String> = report.methods.iter().map(|(m, n)| format!("{m} {n}")).collect();
    let updated = report.updated_at.as_deref().map(time::clock).unwrap_or_else(|| "?".into());
    say!(
        "  {} database      {} entries ({}), updated {updated}",
        style::green("✔"),
        report.entries,
        methods.join(", ")
    );

    let c = &report.coverage;
    say!("  {} coverage      {}/{}", ok(c.covered == c.total), c.covered, c.total);
    if c.covered < c.total {
        say!("      {}", style::dim("sources without an entry (`lazymsbuild sync` adds them):"));
        list(&c.missing);
    }
    if report.stale.is_empty() {
        say!("  {} freshness     no stale project", style::green("✔"));
    } else {
        say!("  {} freshness     {} stale project(s) (sync, or build them):", style::red("✘"), report.stale.len());
        list(&report.stale.iter().map(|s| format!("{}: {}", s.name, s.reason)).collect::<Vec<_>>());
    }
    say!(
        "  {} orphans       {}",
        warn(report.orphans.is_empty()),
        if report.orphans.is_empty() {
            "none".into()
        } else {
            format!("{} (dropped by the next build of their project)", report.orphans.len())
        }
    );
    if global.verbose > 0 {
        list(&report.orphans);
    }
    say!(
        "  {} duplicates    {}",
        warn(report.duplicates.is_empty()),
        if report.duplicates.is_empty() {
            "none".into()
        } else {
            format!("{} source(s) in several projects (the last build wins)", report.duplicates.len())
        }
    );
    if !report.duplicates.is_empty() {
        list(&report.duplicates.iter().map(|d| format!("{}: {}", d.file, d.projects.join(", "))).collect::<Vec<_>>());
    }
    let sync_text = match report.sync {
        SyncState::InSync => "published copy matches".to_string(),
        SyncState::OutOfSync => format!("{} differs from the database (another tool wrote it?)", report.output),
        SyncState::NoOutput => format!("{} does not exist", report.output),
        SyncState::NoDatabase => "no database".to_string(),
    };
    say!("  {} sync          {sync_text}", ok(report.sync == SyncState::InSync));
    if report.other_databases.is_empty() {
        say!("  {} other DBs     none", style::green("✔"));
    } else {
        say!("  {} other DBs     clangd may read these too:", style::red("✘"));
        list(
            &report
                .other_databases
                .iter()
                .map(|d| format!("{}{}", d.path, if d.shadows { " (read instead of ours)" } else { "" }))
                .collect::<Vec<_>>(),
        );
    }
    let (good, text) = match &report.ignored {
        IgnoreState::Ignored => (true, "generated files are ignored".to_string()),
        IgnoreState::NotIgnored(list) => {
            (false, format!("git status shows {} (run `lazymsbuild init`)", list.join(", ")))
        }
        IgnoreState::NotGit => (true, "not a Git repository".to_string()),
        IgnoreState::GitUnavailable => (true, "git not available, not checked".to_string()),
        IgnoreState::NotApplicable => (true, "external mode".to_string()),
    };
    say!("  {} ignored       {text}", ok(good));
    if !report.unresolved.is_empty() {
        say!(
            "  {} unresolved    {} project(s) have source paths lazymsbuild cannot resolve (not counted):",
            style::dim("·"),
            report.unresolved.len()
        );
        list(&report.unresolved.iter().map(|(p, items)| format!("{p}: {}", items.join(", "))).collect::<Vec<_>>());
    }
    for (project, error) in &report.unreadable {
        say!("  {} {project}: {error}", style::red("✘"));
    }
}

// --- doctor -----------------------------------------------------------------------------------

pub fn doctor(global: &Global, args: &DoctorArgs) -> Result<i32> {
    let options = doctor::Options { report: args.report, ..Default::default() };
    // Without a solution, the tools are still worth checking.
    let report = match open_workspace(global) {
        Ok(workspace) => doctor::run(&workspace, &options),
        Err(err) => {
            let start = std::path::absolute(start_dir(global)?)?;
            doctor::run_without_solution(&start, &err, None, &options)
        }
    };
    let code = if report.worst() == Level::Fail { 1 } else { 0 };
    if global.json {
        print_json(&serde_json::to_value(&report)?);
        return Ok(code);
    }
    if args.report {
        say!("lazymsbuild {} doctor --report (paths masked)", report.lazymsbuild);
        say!("os: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    } else {
        say!("lazymsbuild {}", report.lazymsbuild);
    }
    let width = report.items.iter().map(|i| i.name.chars().count()).max().unwrap_or(10);
    for item in &report.items {
        let mut detail = item.detail.lines();
        say!("  {} {:width$}  {}", symbol(item.level), item.name, detail.next().unwrap_or_default());
        for line in detail {
            say!("    {:width$}  {line}", "");
        }
        if let Some(hint) = &item.hint {
            for line in hint.lines() {
                say!("    {:width$}  {}", "", style::dim(line));
            }
        }
    }
    Ok(code)
}

// --- path -------------------------------------------------------------------------------------

pub fn path(global: &Global, args: &PathArgs) -> Result<i32> {
    if args.config {
        let dir = config::user_config_dir().context("cannot find a configuration directory")?;
        print_path_value(global, "config", &dir);
        return Ok(0);
    }
    let workspace = open_workspace(global)?;
    if args.db {
        print_path_value(global, "db", &workspace.output_dir());
    } else if args.state {
        print_path_value(global, "state", &workspace.state_dir);
    } else if global.json {
        print_json(&json!({
            "format_version": 1,
            "solution": workspace.solution.path,
            "root": workspace.root,
            "mode": init::mode_name(workspace.output_mode()),
            "profile": workspace.active_profile().ok().map(|p| p.to_string()),
            "db": workspace.output_dir(),
            "db_file": workspace.output_path(),
            "state": workspace.state_dir,
            "redirect": workspace.redirect,
            "status": workspace.status_path(),
            "errors": workspace.errors_path(),
            "config": config::user_config_dir(),
        }));
    } else {
        say!("solution  {}", workspace.solution.path.display());
        say!("profile   {}", workspace.active_profile().map(|p| p.to_string()).unwrap_or_default());
        say!("mode      {}", init::mode_name(workspace.output_mode()));
        say!("db        {}", workspace.output_path().display());
        say!("state     {}", workspace.state_dir.display());
        if let Some(redirect) = &workspace.redirect {
            say!("redirect  {}", redirect.display());
        }
        if let Some(dir) = config::user_config_dir() {
            say!("config    {}", dir.join(config::USER_FILE).display());
        }
    }
    Ok(0)
}

fn print_path_value(global: &Global, key: &str, path: &std::path::Path) {
    if global.json {
        print_json(&json!({ key: path }));
    } else {
        say!("{}", path.display());
    }
}

// --- relocate ---------------------------------------------------------------------------------

pub fn relocate(global: &Global, args: &RelocateArgs) -> Result<i32> {
    use lazymsbuild_core::config::BinlogPlace;
    use lazymsbuild_core::relocate::{self, Target};
    let target = match &args.state_dir {
        Some(dir) => Target::Dir(dir.clone()),
        None => Target::Default,
    };
    let options = relocate::Options {
        owner: args.owner.clone(),
        output_mode: args.mode.map(|m| match m {
            ModeArg::RepoRoot => OutputMode::RepoRoot,
            ModeArg::External => OutputMode::External,
        }),
        binlog: args.binlog.map(|b| match b {
            BinlogArg::Logs => BinlogPlace::Logs,
            BinlogArg::Configuration => BinlogPlace::Configuration,
        }),
        no_move: args.no_move,
        ..relocate::Options::new(start_dir(global)?, target)
    };
    let report = relocate::run(&options)?;
    if global.json {
        print_json(&json!({
            "format_version": 1,
            "root": report.root,
            "from": report.from,
            "to": report.to,
            "moved": report.moved,
            "redirect": report.redirect,
            "mode": init::mode_name(report.mode),
            "removed_outputs": report.removed_outputs,
            "kept_outputs": report.kept_outputs,
            "clangd_config": report.clangd_config,
            "warnings": report.warnings,
        }));
        return Ok(0);
    }
    match report.moved {
        Some(how) => say!("{} moved {} -> {} ({how})", style::green("✔"), report.from.display(), report.to.display()),
        None => say!("{} state in {}", style::green("✔"), report.to.display()),
    }
    if let Some(redirect) = &report.redirect {
        say!("  redirect {}", redirect.display());
    }
    say!("  mode     {}", init::mode_name(report.mode));
    for path in &report.removed_outputs {
        say!("{} removed {} (published into the repository)", style::green("✔"), path.display());
    }
    for kept in &report.kept_outputs {
        say!("{} left {}: {}", style::yellow("!"), kept.path.display(), kept.reason);
    }
    if let Some(file) = &report.clangd_config {
        say!("{} updated {}", style::green("✔"), file.display());
    }
    for warning in &report.warnings {
        eprintln!("{} {warning}", style::yellow("warning:"));
    }
    Ok(0)
}

// --- completions ------------------------------------------------------------------------------

pub fn completions(args: &CompletionsArgs) -> Result<i32> {
    use clap::CommandFactory;
    let mut command = crate::cli::Cli::command();
    clap_complete::generate(args.shell, &mut command, "lazymsbuild", &mut std::io::stdout());
    Ok(0)
}
