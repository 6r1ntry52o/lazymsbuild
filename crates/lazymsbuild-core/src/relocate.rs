//! Where lazymsbuild keeps a repository's state when a tool moved it out of the state root
//! (`lazymsbuild relocate`).
//!
//! A tool that keeps everything made for a repository in one folder of its own (repoprobe) moves
//! lazymsbuild's state for the repository there. lazymsbuild remembers where in a redirect,
//! `<state root>\redirects\<repo>-<hash>.json`, so that every way in (the TUI, the command line,
//! the GUI, a tool that runs lazymsbuild) finds the same folder:
//!
//! ```json
//! {
//!   "format_version": 1,
//!   "root": "C:\\src\\repo",
//!   "state_dir": "D:\\repoprobe\\repos\\repo-3f9c2a\\compdb",
//!   "owner": "repoprobe",
//!   "output_mode": "external",
//!   "binlog": "configuration"
//! }
//! ```
//!
//! `output_mode` and `binlog` are what the folder's owner needs. They apply over the configuration
//! files; `init --mode` still decides for the repository. A redirect whose folder's parent does not
//! exist (a drive that is not connected) stops lazymsbuild instead of starting over elsewhere.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{self, BinlogPlace, Config, OutputMode};
use crate::lock::BuildLock;
use crate::workspace::{self, LOCAL_STATE_VERSION};
use crate::{clangd, fsutil, git, paths};

pub const REDIRECT_VERSION: u32 = 1;

/// `<state root>\redirects\<repo>-<hash>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redirect {
    pub format_version: u32,
    /// The repository root it is for.
    pub root: PathBuf,
    /// Where the repository's state is.
    pub state_dir: PathBuf,
    /// The tool that asked for the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The output mode the owner needs (over `output.mode` of the configuration files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_mode: Option<OutputMode>,
    /// Keep a binary log of each build, there (over `build.keep_binlog` and `build.binlog_place`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binlog: Option<BinlogPlace>,
}

impl Redirect {
    /// Applies what the owner needs to the settings.
    pub fn apply(&self, config: &mut Config) {
        if let Some(mode) = self.output_mode {
            config.output.mode = mode;
        }
        if let Some(place) = self.binlog {
            config.build.keep_binlog = true;
            config.build.binlog_place = place;
        }
    }
}

/// Where a repository's state is.
#[derive(Clone, Debug)]
pub struct Place {
    pub dir: PathBuf,
    /// The redirect that sent it there, and its file.
    pub redirect: Option<(PathBuf, Redirect)>,
}

pub fn redirect_path(state_root: &Path, root: &Path) -> PathBuf {
    state_root.join("redirects").join(format!("{}.json", workspace::state_name(root)))
}

/// The repository's redirect, if there is one. A redirect for another root (with the same name and
/// hash) is not this repository's.
pub fn read_redirect(state_root: &Path, root: &Path) -> Result<Option<(PathBuf, Redirect)>> {
    let file = redirect_path(state_root, root);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("cannot read {}", file.display())),
    };
    let redirect: Redirect =
        serde_json::from_str(&text).with_context(|| format!("invalid redirect {}", file.display()))?;
    if redirect.format_version != REDIRECT_VERSION {
        bail!(
            "{} has format_version {}; this lazymsbuild reads {REDIRECT_VERSION}",
            file.display(),
            redirect.format_version
        );
    }
    if !paths::same(&redirect.root, root) {
        return Ok(None);
    }
    Ok(Some((file, redirect)))
}

/// The state directory of the repository at `root`: the redirect's, otherwise
/// `<state root>\<repo>-<hash>`.
pub fn place(state_root: &Path, root: &Path) -> Result<Place> {
    let Some((file, redirect)) = read_redirect(state_root, root)? else {
        return Ok(Place { dir: workspace::state_dir_for(state_root, root), redirect: None });
    };
    let dir = redirect.state_dir.clone();
    if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.is_dir()
    {
        bail!(
            "{} keeps lazymsbuild's state for {} in {}, but {} does not exist (is its drive connected?); \
             connect it, or run `lazymsbuild relocate --default` in the repository",
            file.display(),
            root.display(),
            dir.display(),
            parent.display()
        );
    }
    Ok(Place { dir, redirect: Some((file, redirect)) })
}

/// The state directory to read from, for lookups that must not fail (the solution used last).
pub(crate) fn dir_for_reading(state_root: &Path, root: &Path) -> PathBuf {
    place(state_root, root).map(|p| p.dir).unwrap_or_else(|_| workspace::state_dir_for(state_root, root))
}

/// Where to move the state.
#[derive(Clone, Debug)]
pub enum Target {
    Dir(PathBuf),
    /// `<state root>\<repo>-<hash>`, without a redirect.
    Default,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// A folder in the repository (the current directory, or `-C`).
    pub start: PathBuf,
    pub target: Target,
    pub owner: Option<String>,
    pub output_mode: Option<OutputMode>,
    pub binlog: Option<BinlogPlace>,
    /// Point at the target as it is; leave the current folder alone.
    pub no_move: bool,
    /// The state root, instead of `%LOCALAPPDATA%\lazymsbuild` (tests).
    pub state_root: Option<PathBuf>,
    /// The user configuration directory, instead of searching for it (tests).
    pub user_config_dir: Option<PathBuf>,
    /// clangd's user configuration file, instead of `%LOCALAPPDATA%\clangd\config.yaml` (tests).
    pub clangd_user_config: Option<PathBuf>,
}

impl Options {
    pub fn new(start: PathBuf, target: Target) -> Options {
        Options {
            start,
            target,
            owner: None,
            output_mode: None,
            binlog: None,
            no_move: false,
            state_root: None,
            user_config_dir: None,
            clangd_user_config: None,
        }
    }
}

/// A published file relocate left in the repository.
#[derive(Clone, Debug, Serialize)]
pub struct KeptOutput {
    pub path: PathBuf,
    pub reason: String,
}

/// What relocate did.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub root: PathBuf,
    pub from: PathBuf,
    pub to: PathBuf,
    /// How the state moved: `rename` or `copy`; `None` when nothing moved.
    pub moved: Option<&'static str>,
    /// The redirect file, when the state is not in the default place.
    pub redirect: Option<PathBuf>,
    /// The output mode now.
    pub mode: OutputMode,
    /// Databases lazymsbuild had published into the repository, removed (external mode).
    pub removed_outputs: Vec<PathBuf>,
    pub kept_outputs: Vec<KeptOutput>,
    /// clangd's user configuration, when its block for the repository changed.
    pub clangd_config: Option<PathBuf>,
    pub warnings: Vec<String>,
}

/// Moves the repository's state to the target (or only points there), remembers where, and puts
/// what named the old place right: clangd's block, and, in external mode, the databases published
/// into the repository.
pub fn run(options: &Options) -> Result<Report> {
    let start = paths::normalize(&std::path::absolute(&options.start).unwrap_or_else(|_| options.start.clone()));
    let Some(root) = git::find_root(&start) else {
        bail!(
            "{} is not in a Git repository; lazymsbuild keeps state per repository root, so relocate needs one",
            start.display()
        );
    };
    let state_root = match &options.state_root {
        Some(root) => root.clone(),
        None => config::state_root()?,
    };
    let default = workspace::state_dir_for(&state_root, &root);
    let redirect_file = redirect_path(&state_root, &root);
    let from = match read_redirect(&state_root, &root)? {
        Some((_, redirect)) => redirect.state_dir,
        None => default.clone(),
    };
    let to = match &options.target {
        Target::Default => default.clone(),
        Target::Dir(dir) => paths::normalize(
            &std::path::absolute(dir).with_context(|| format!("cannot make {} absolute", dir.display()))?,
        ),
    };
    let to_default = paths::same(&to, &default);
    let mut warnings = Vec::new();

    let mut moved = None;
    if !options.no_move && !paths::same(&from, &to) && has_entries(&from) {
        // Not while a build or sync runs. The lock is let go before the move: Windows does not
        // move a folder with an open file in it.
        match BuildLock::try_acquire(&from.join("build.lock"))? {
            Some(lock) => drop(lock),
            None => bail!("a build or sync is running for {}; relocate when it has ended", root.display()),
        }
        if has_entries(&to) {
            bail!(
                "{} is not empty: lazymsbuild moves its state only into a new or empty folder \
                 (--no-move points at a folder as it is)",
                to.display()
            );
        }
        moved = Some(transfer(&from, &to, false)?);
    }

    let redirect = if to_default {
        match std::fs::remove_file(&redirect_file) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).with_context(|| format!("cannot remove {}", redirect_file.display())),
        }
        None
    } else {
        std::fs::create_dir_all(&to).with_context(|| format!("cannot create {}", to.display()))?;
        let redirect = Redirect {
            format_version: REDIRECT_VERSION,
            root: root.clone(),
            state_dir: to.clone(),
            owner: options.owner.clone(),
            output_mode: options.output_mode,
            binlog: options.binlog,
        };
        let json = serde_json::to_string_pretty(&redirect)? + "\n";
        fsutil::write_atomic(&redirect_file, json.as_bytes())
            .with_context(|| format!("cannot write {}", redirect_file.display()))?;
        Some(redirect)
    };
    if moved == Some(How::Copied)
        && let Err(err) = std::fs::remove_dir_all(&from)
    {
        warnings.push(format!("copied to {}, but cannot remove {}: {err}", to.display(), from.display()));
    }

    let mut settings = config::load(options.user_config_dir.as_deref(), Some(&root))?.config;
    if let Some(redirect) = &redirect {
        redirect.apply(&mut settings);
    }
    let mut local = workspace::read_local_state(&to);
    let mut changed = false;
    // The mode asked for is the repository's from now on, over the one `init` chose.
    if let Some(asked) = options.output_mode
        && local.mode.is_some_and(|mode| mode != asked)
    {
        local.mode = Some(asked);
        changed = true;
    }
    let mode = local.mode.unwrap_or(settings.output.mode);

    // What was recorded under the old folder (external mode's published copy) is in the new one.
    if moved.is_some() {
        let records = std::mem::take(&mut local.outputs);
        for (_, mut record) in records {
            if let Some(rest) = paths::relative_to(&record.path, &from) {
                record.path = to.join(rest);
                changed = true;
            }
            local.outputs.insert(paths::key(&record.path), record);
        }
    }

    // In external mode nothing of lazymsbuild's belongs in the repository: what it published
    // there goes, unless something else changed it or Git tracks it.
    let mut removed_outputs = Vec::new();
    let mut kept_outputs = Vec::new();
    if mode == OutputMode::External {
        let in_git = git::available();
        let keys: Vec<String> = local.outputs.keys().cloned().collect();
        for key in keys {
            let record = local.outputs[&key].clone();
            if paths::relative_to(&record.path, &root).is_none() {
                continue;
            }
            let Some(hash) =
                fsutil::sha256_file(&record.path).with_context(|| format!("cannot read {}", record.path.display()))?
            else {
                local.outputs.remove(&key);
                changed = true;
                continue;
            };
            if hash != record.sha256 {
                kept_outputs.push(KeptOutput {
                    path: record.path.clone(),
                    reason: "changed since lazymsbuild wrote it".into(),
                });
            } else if in_git && git::is_tracked(&root, &record.path).unwrap_or(false) {
                kept_outputs.push(KeptOutput { path: record.path.clone(), reason: "tracked by Git".into() });
            } else {
                std::fs::remove_file(&record.path)
                    .with_context(|| format!("cannot remove {}", record.path.display()))?;
                removed_outputs.push(record.path.clone());
                local.outputs.remove(&key);
                changed = true;
            }
        }
    }
    if changed {
        local.format_version = LOCAL_STATE_VERSION;
        let json = serde_json::to_string_pretty(&local)?;
        let file = to.join("state.json");
        fsutil::write_atomic(&file, json.as_bytes()).with_context(|| format!("cannot write {}", file.display()))?;
    }

    // clangd's block for the repository names a configuration folder under the old place. In
    // external mode the block is how clangd finds the database at all: without one, the active
    // configuration's is written (as `switch` writes it).
    let mut clangd_config = None;
    if let Some(file) = options.clangd_user_config.clone().or_else(clangd::user_config_path) {
        match clangd::managed_block_dir(&file, &root) {
            Some(dir) => {
                let dir = paths::normalize(&dir);
                let dir = paths::relative_to(&dir, &from).map(|rest| to.join(rest)).unwrap_or(dir);
                if clangd::set_managed_block(&file, &root, &dir, mode == OutputMode::External)? {
                    clangd_config = Some(file);
                }
            }
            None if mode == OutputMode::External => {
                let written = workspace::Workspace::open(&workspace::OpenOptions {
                    start: start.clone(),
                    solution: None,
                    state_root: Some(state_root.clone()),
                    user_config_dir: options.user_config_dir.clone(),
                    clangd_user_config: Some(file.clone()),
                })
                .and_then(|opened| {
                    let profile = opened.active_profile()?;
                    crate::engine::sync_clangd_config(&opened, &profile)
                });
                match written {
                    Ok(written) => clangd_config = written,
                    Err(err) => warnings.push(format!(
                        "clangd has no configuration block for {} ({err:#}); `lazymsbuild switch` writes it",
                        root.display()
                    )),
                }
            }
            None => {}
        }
    }

    Ok(Report {
        root,
        from,
        to,
        moved: moved.map(How::name),
        redirect: (!to_default).then_some(redirect_file),
        mode,
        removed_outputs,
        kept_outputs,
        clangd_config,
        warnings,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Renamed,
    Copied,
}

impl How {
    fn name(self) -> &'static str {
        match self {
            How::Renamed => "rename",
            How::Copied => "copy",
        }
    }
}

fn has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut entries| entries.next().is_some()).unwrap_or(false)
}

/// Moves `from` to `to` (which does not exist, or is empty): a rename on the same volume, a copy
/// across volumes (another drive). A copy leaves `from` for the caller to remove once the new place
/// is recorded; a copy that fails removes what it copied.
fn transfer(from: &Path, to: &Path, force_copy: bool) -> Result<How> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    }
    if to.is_dir() {
        std::fs::remove_dir(to).with_context(|| format!("cannot replace the empty folder {}", to.display()))?;
    }
    if !force_copy && std::fs::rename(from, to).is_ok() {
        return Ok(How::Renamed);
    }
    if let Err(err) = copy_tree(from, to) {
        let _ = std::fs::remove_dir_all(to);
        return Err(err).with_context(|| format!("cannot copy {} to {}", from.display(), to.display()));
    }
    Ok(How::Copied)
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("cannot create {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("cannot read {}", from.display()))? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(&source, &target)
                .with_context(|| format!("cannot copy {} to {}", source.display(), target.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{LocalState, OutputRecord};

    struct Fixture {
        _dir: tempfile::TempDir,
        base: PathBuf,
        root: PathBuf,
        state_root: PathBuf,
        config: PathBuf,
        clangd: PathBuf,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let base = paths::normalize(&std::path::absolute(dir.path()).unwrap());
            let root = base.join("repo");
            std::fs::create_dir_all(root.join(".git")).unwrap();
            std::fs::create_dir_all(base.join("config")).unwrap();
            Fixture {
                root,
                state_root: base.join("state"),
                config: base.join("config"),
                clangd: base.join("clangd").join("config.yaml"),
                base,
                _dir: dir,
            }
        }

        fn options(&self, target: Target) -> Options {
            Options {
                state_root: Some(self.state_root.clone()),
                user_config_dir: Some(self.config.clone()),
                clangd_user_config: Some(self.clangd.clone()),
                ..Options::new(self.root.clone(), target)
            }
        }

        fn owned(&self, dir: &Path) -> Options {
            Options {
                owner: Some("repoprobe".into()),
                output_mode: Some(OutputMode::External),
                binlog: Some(BinlogPlace::Configuration),
                ..self.options(Target::Dir(dir.to_path_buf()))
            }
        }

        fn default_dir(&self) -> PathBuf {
            workspace::state_dir_for(&self.state_root, &self.root)
        }

        /// State as a build in repo-root mode leaves it: a configuration's database and index, and
        /// the database published into the repository.
        fn old_state(&self) -> PathBuf {
            let state = self.old_state_without_clangd();
            let profile = state.join("profiles").join("App-12345678").join("Debug_x64");
            clangd::set_managed_block(&self.clangd, &self.root, &profile, false).unwrap();
            state
        }

        /// The same, as `sync` leaves it before any `switch`: clangd has no block for the
        /// repository (it finds the published database in the repository).
        fn old_state_without_clangd(&self) -> PathBuf {
            let state = self.default_dir();
            let profile = state.join("profiles").join("App-12345678").join("Debug_x64");
            std::fs::create_dir_all(profile.join(".cache").join("clangd").join("index")).unwrap();
            std::fs::write(profile.join("compile_commands.json"), "[]").unwrap();
            std::fs::write(profile.join(".cache").join("clangd").join("index").join("a.idx"), "x").unwrap();
            let published = self.root.join("compile_commands.json");
            std::fs::write(&published, "[]\n").unwrap();
            let mut local = LocalState::default();
            local.outputs.insert(
                paths::key(&published),
                OutputRecord {
                    path: published.clone(),
                    sha256: fsutil::sha256(b"[]\n"),
                    solution: self.root.join("App.sln"),
                    profile: "Debug|x64".into(),
                    written_at: "2026-12-12T00:00:00.000+09:00".into(),
                },
            );
            std::fs::write(state.join("state.json"), serde_json::to_string_pretty(&local).unwrap()).unwrap();
            state
        }
    }

    #[test]
    fn without_a_clangd_block_external_mode_writes_the_active_configurations() {
        let f = Fixture::new();
        std::fs::write(
            f.root.join("App.sln"),
            "Microsoft Visual Studio Solution File, Format Version 12.00\nGlobal\n\tGlobalSection(SolutionConfigurationPlatforms) = preSolution\n\t\tDebug|x64 = Debug|x64\n\tEndGlobalSection\nEndGlobal\n",
        )
        .unwrap();
        f.old_state_without_clangd();
        let new = f.base.join("tool");
        let report = run(&f.owned(&new)).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(report.clangd_config.is_some());
        let dir = clangd::managed_block_dir(&f.clangd, &f.root).unwrap();
        assert!(paths::relative_to(&dir, &new).is_some(), "{}", dir.display());
        assert!(dir.ends_with("Debug_x64"), "{}", dir.display());
        assert!(std::fs::read_to_string(&f.clangd).unwrap().contains("Remove:"));
    }

    #[test]
    fn the_mode_asked_for_wins_over_the_one_init_chose() {
        let f = Fixture::new();
        let old = f.old_state();
        let mut local = workspace::read_local_state(&old);
        local.mode = Some(OutputMode::RepoRoot);
        std::fs::write(old.join("state.json"), serde_json::to_string_pretty(&local).unwrap()).unwrap();
        let new = f.base.join("tool");
        let report = run(&f.owned(&new)).unwrap();
        assert_eq!(report.mode, OutputMode::External);
        assert_eq!(workspace::read_local_state(&new).mode, Some(OutputMode::External));
        assert!(!f.root.join("compile_commands.json").exists());
    }

    #[test]
    fn moves_the_state_and_everything_finds_it_there() {
        let f = Fixture::new();
        let old = f.old_state();
        let new = f.base.join("tool").join("repos").join("repo-abc").join("compdb");
        let report = run(&f.owned(&new)).unwrap();

        assert_eq!(report.moved, Some("rename"));
        assert!(!old.exists());
        let profile = new.join("profiles").join("App-12345678").join("Debug_x64");
        assert!(profile.join("compile_commands.json").is_file());
        assert!(profile.join(".cache").join("clangd").join("index").join("a.idx").is_file());

        let place = place(&f.state_root, &f.root).unwrap();
        assert!(paths::same(&place.dir, &new));
        let (file, redirect) = place.redirect.unwrap();
        assert!(paths::same(&file, &redirect_path(&f.state_root, &f.root)));
        assert_eq!(redirect.owner.as_deref(), Some("repoprobe"));

        // External mode: the published copy in the repository went, and its record with it.
        assert_eq!(report.mode, OutputMode::External);
        assert_eq!(report.removed_outputs, [f.root.join("compile_commands.json")]);
        assert!(!f.root.join("compile_commands.json").exists());
        assert!(workspace::read_local_state(&new).outputs.is_empty());

        // clangd reads the configuration's database in the new place, without repo-root flags.
        let dir = clangd::managed_block_dir(&f.clangd, &f.root).unwrap();
        assert!(paths::same(&dir, &profile), "{}", dir.display());
        assert!(std::fs::read_to_string(&f.clangd).unwrap().contains("Remove:"));
        assert!(report.clangd_config.is_some());

        // Again: nothing to do.
        let again = run(&f.owned(&new)).unwrap();
        assert_eq!(again.moved, None);
        assert!(again.removed_outputs.is_empty());
        assert!(again.clangd_config.is_none());
    }

    #[test]
    fn a_published_file_that_changed_stays() {
        let f = Fixture::new();
        f.old_state();
        std::fs::write(f.root.join("compile_commands.json"), "[{}]\n").unwrap();
        let report = run(&f.owned(&f.base.join("tool"))).unwrap();
        assert!(report.removed_outputs.is_empty());
        assert_eq!(report.kept_outputs.len(), 1);
        assert!(f.root.join("compile_commands.json").is_file());
    }

    #[test]
    fn back_to_the_default_place() {
        let f = Fixture::new();
        f.old_state();
        let new = f.base.join("tool");
        run(&f.owned(&new)).unwrap();
        let report = run(&f.options(Target::Default)).unwrap();
        assert_eq!(report.moved, Some("rename"));
        assert!(report.redirect.is_none());
        assert!(!redirect_path(&f.state_root, &f.root).exists());
        assert!(f.default_dir().join("profiles").is_dir());
        let place = place(&f.state_root, &f.root).unwrap();
        assert!(place.redirect.is_none());
        let dir = clangd::managed_block_dir(&f.clangd, &f.root).unwrap();
        assert!(paths::relative_to(&dir, &f.default_dir()).is_some(), "{}", dir.display());
    }

    #[test]
    fn refuses_a_folder_with_something_in_it_unless_told_to_point_at_it() {
        let f = Fixture::new();
        let old = f.old_state();
        let new = f.base.join("tool");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("state.json"), "{}").unwrap();
        let err = run(&f.owned(&new)).unwrap_err();
        assert!(format!("{err:#}").contains("not empty"), "{err:#}");
        assert!(old.join("state.json").is_file());

        let report = run(&Options { no_move: true, ..f.owned(&new) }).unwrap();
        assert_eq!(report.moved, None);
        assert!(old.join("state.json").is_file());
        assert!(paths::same(&place(&f.state_root, &f.root).unwrap().dir, &new));
    }

    #[test]
    fn refuses_while_a_build_runs() {
        let f = Fixture::new();
        let old = f.old_state();
        let _lock = BuildLock::try_acquire(&old.join("build.lock")).unwrap().unwrap();
        let err = run(&f.owned(&f.base.join("tool"))).unwrap_err();
        assert!(format!("{err:#}").contains("build or sync is running"), "{err:#}");
        assert!(!redirect_path(&f.state_root, &f.root).exists());
    }

    #[test]
    fn refuses_outside_git() {
        let f = Fixture::new();
        let outside = f.base.join("plain");
        std::fs::create_dir_all(&outside).unwrap();
        let err = run(&Options { start: outside, ..f.owned(&f.base.join("tool")) }).unwrap_err();
        assert!(format!("{err:#}").contains("not in a Git repository"), "{err:#}");
    }

    #[test]
    fn a_redirect_to_a_missing_drive_stops_instead_of_starting_over() {
        let f = Fixture::new();
        let new = f.base.join("tool").join("compdb");
        run(&f.owned(&new)).unwrap();
        std::fs::remove_dir_all(f.base.join("tool")).unwrap();
        let err = place(&f.state_root, &f.root).unwrap_err();
        assert!(format!("{err:#}").contains("is its drive connected"), "{err:#}");
        // relocate --default still works, and forgets the folder.
        run(&f.options(Target::Default)).unwrap();
        assert!(place(&f.state_root, &f.root).unwrap().redirect.is_none());
    }

    #[test]
    fn a_redirect_for_another_root_is_not_this_ones() {
        let f = Fixture::new();
        let file = redirect_path(&f.state_root, &f.root);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let other = Redirect {
            format_version: REDIRECT_VERSION,
            root: f.base.join("elsewhere").join("repo"),
            state_dir: f.base.join("tool"),
            owner: None,
            output_mode: None,
            binlog: None,
        };
        std::fs::write(&file, serde_json::to_string(&other).unwrap()).unwrap();
        assert!(read_redirect(&f.state_root, &f.root).unwrap().is_none());
    }

    #[test]
    fn copies_across_volumes() {
        let f = Fixture::new();
        let old = f.old_state();
        let new = f.base.join("copied");
        assert_eq!(transfer(&old, &new, true).unwrap(), How::Copied);
        assert!(old.join("state.json").is_file(), "a copy leaves the source for the caller");
        assert!(new.join("profiles").join("App-12345678").join("Debug_x64").join("compile_commands.json").is_file());
    }

    #[test]
    fn the_owners_needs_apply_over_the_settings() {
        let mut config = Config::default();
        let redirect = Redirect {
            format_version: REDIRECT_VERSION,
            root: PathBuf::from(r"C:\r"),
            state_dir: PathBuf::from(r"D:\s"),
            owner: None,
            output_mode: Some(OutputMode::External),
            binlog: Some(BinlogPlace::Configuration),
        };
        redirect.apply(&mut config);
        assert_eq!(config.output.mode, OutputMode::External);
        assert!(config.build.keep_binlog);
        assert_eq!(config.build.binlog_place, BinlogPlace::Configuration);
    }
}
