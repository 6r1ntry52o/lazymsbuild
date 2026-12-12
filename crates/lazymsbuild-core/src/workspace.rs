//! The workspace: one solution, the repository it lives in, the settings that apply, and where
//! lazymsbuild keeps its state for it.
//!
//! State lives outside the repository, in `%LOCALAPPDATA%\lazymsbuild\<repo>-<hash>\`, or in the
//! folder a redirect names (`lazymsbuild relocate`, [`crate::relocate`]):
//!
//! ```text
//! active\compile_commands.json        external mode only
//! profiles\<solution>-<hash>\         one folder per solution
//!   <Config>_<Platform>\
//!     compile_commands.json           the configuration's database (the master copy)
//!     meta.json                       entry -> project, source (A/B), times, last build
//!     build.binlog                    the newest build's binary log (`build.binlog_place`)
//!     .cache\clangd\index\            clangd's index of the database (clangd writes it)
//! status.json                          what the build is doing (docs/formats.md)
//! errors.txt                           errors and warnings of the last build, MSVC format
//! logs\<stamp>.log                     build logs (the newest `logs.keep`)
//! tmp\                                 logger output, extractor output
//! build.lock                           held while a build or sync runs
//! state.json                           active configuration, output mode, what was published
//! ```
//!
//! Everything there can be deleted; `sync` recreates the databases.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{self, Config, Keys, OutputMode};
use crate::solution::{self, Profile, Solution};
use crate::{fsutil, git, paths};

/// How to find the workspace.
#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    /// Where to start looking for a solution (the current directory, or `-C`).
    pub start: PathBuf,
    /// An explicit solution (`--solution`).
    pub solution: Option<PathBuf>,
    /// The state root, instead of `%LOCALAPPDATA%\lazymsbuild` (tests).
    pub state_root: Option<PathBuf>,
    /// The user configuration directory, instead of searching for it (tests).
    pub user_config_dir: Option<PathBuf>,
    /// clangd's user configuration file, instead of `%LOCALAPPDATA%\clangd\config.yaml` (tests).
    pub clangd_user_config: Option<PathBuf>,
}

/// The local state file (`state.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalState {
    pub format_version: u32,
    /// The output mode `init` chose for this repository.
    pub mode: Option<OutputMode>,
    /// The solution used last, so tools that only know the directory find the same one.
    pub last_solution: Option<PathBuf>,
    /// Per solution (by key): the active configuration.
    pub solutions: BTreeMap<String, SolutionState>,
    /// Per output file (by key): what lazymsbuild wrote there last.
    pub outputs: BTreeMap<String, OutputRecord>,
    /// The TUI offered `init` for this repository once (it does not ask again).
    pub init_offered: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SolutionState {
    pub path: PathBuf,
    pub active_profile: Option<String>,
}

/// What lazymsbuild last wrote to an output file. A file whose hash differs was changed by
/// something else.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputRecord {
    pub path: PathBuf,
    pub sha256: String,
    pub solution: PathBuf,
    pub profile: String,
    pub written_at: String,
}

pub const LOCAL_STATE_VERSION: u32 = 1;

/// See [`Workspace::solution_choice`].
#[derive(Clone, Debug)]
pub struct SolutionChoice {
    /// The solutions, sorted.
    pub solutions: Vec<PathBuf>,
    /// The index to start on: the one used last, otherwise the nearest to the start directory.
    pub preselected: usize,
    /// The index of the one used last.
    pub last_used: Option<usize>,
    /// What to show the paths relative to.
    pub root: PathBuf,
    /// The `[keys]` settings.
    pub keys: BTreeMap<String, Keys>,
}

#[derive(Clone)]
pub struct Workspace {
    pub solution: Solution,
    /// The repository root, or the solution's directory outside Git.
    pub root: PathBuf,
    pub in_git: bool,
    pub config: Config,
    pub config_files: Vec<PathBuf>,
    pub warnings: Vec<String>,
    /// `%LOCALAPPDATA%\lazymsbuild\<repo>-<hash>`, or the folder the redirect names.
    pub state_dir: PathBuf,
    /// The redirect file that named `state_dir`, if one did.
    pub redirect: Option<PathBuf>,
    pub local: LocalState,
    clangd_user_config: Option<PathBuf>,
}

impl Workspace {
    pub fn open(options: &OpenOptions) -> Result<Workspace> {
        let start = paths::normalize(&std::path::absolute(&options.start).unwrap_or_else(|_| options.start.clone()));
        let start_root = git::find_root(&start);

        // Settings first: .lazymsbuild.toml can name the solution.
        let user_dir = options.user_config_dir.as_deref();
        let early = config::load(user_dir, start_root.as_deref())?;
        let state_root = match &options.state_root {
            Some(root) => root.clone(),
            None => config::state_root()?,
        };
        let solution_path = match &options.solution {
            Some(path) => paths::absolutize(&start, path),
            None => match early.config.solution.as_deref().zip(start_root.as_deref()) {
                Some((configured, root)) => paths::absolutize(root, Path::new(configured)),
                None => {
                    let found = solution::find_solutions(&start, start_root.as_deref());
                    // A tool that only knows the directory (the editor) uses the one used last.
                    match start_root.as_deref().and_then(|root| remembered_solution(&state_root, root, &found)) {
                        Some(last) => last,
                        None => solution::pick_one(found, &start)?,
                    }
                }
            },
        };
        if !solution_path.is_file() {
            bail!("solution not found: {}", solution_path.display());
        }
        let solution = Solution::load(&solution_path)?;

        let repo_root = git::find_root(solution.dir());
        let in_git = repo_root.is_some();
        let root = repo_root.unwrap_or_else(|| solution.dir().to_path_buf());
        let loaded = if start_root.as_deref().is_some_and(|r| paths::same(r, &root)) {
            early
        } else {
            config::load(user_dir, Some(&root))?
        };

        let place = crate::relocate::place(&state_root, &root)?;
        let mut config = loaded.config;
        if let Some((_, redirect)) = &place.redirect {
            redirect.apply(&mut config);
        }
        let state_dir = place.dir;
        let local = read_local_state(&state_dir);
        Ok(Workspace {
            solution,
            root,
            in_git,
            config,
            config_files: loaded.files,
            warnings: loaded.warnings,
            state_dir,
            redirect: place.redirect.map(|(file, _)| file),
            local,
            clangd_user_config: options.clangd_user_config.clone().or_else(crate::clangd::user_config_path),
        })
    }

    /// What the TUI asks at startup: the repository's solutions, when it has several and neither
    /// `--solution` nor the `solution` setting names one. `None` when there is nothing to ask.
    pub fn solution_choice(options: &OpenOptions) -> Result<Option<SolutionChoice>> {
        if options.solution.is_some() {
            return Ok(None);
        }
        let start = paths::normalize(&std::path::absolute(&options.start).unwrap_or_else(|_| options.start.clone()));
        let start_root = git::find_root(&start);
        let loaded = config::load(options.user_config_dir.as_deref(), start_root.as_deref())?;
        if loaded.config.solution.is_some() && start_root.is_some() {
            return Ok(None);
        }
        let nearest = solution::find_solutions(&start, start_root.as_deref());
        let mut solutions = nearest.clone();
        if let Some(root) = &start_root {
            for path in solution::find_in_repository(root) {
                if !solutions.iter().any(|known| paths::same(known, &path)) {
                    solutions.push(path);
                }
            }
        }
        solutions.sort();
        if solutions.len() < 2 {
            return Ok(None);
        }
        let position = |path: &Path| solutions.iter().position(|known| paths::same(known, path));
        let last_used = match &start_root {
            Some(root) => {
                let state_root = match &options.state_root {
                    Some(state_root) => state_root.clone(),
                    None => config::state_root()?,
                };
                read_local_state(&crate::relocate::dir_for_reading(&state_root, root))
                    .last_solution
                    .and_then(|last| position(&last))
            }
            None => None,
        };
        let preselected = last_used.or_else(|| nearest.first().and_then(|near| position(near))).unwrap_or(0);
        let root = start_root.unwrap_or(start);
        Ok(Some(SolutionChoice { solutions, preselected, last_used, root, keys: loaded.config.keys }))
    }

    /// The output mode: what `init` chose for this repository, otherwise the setting.
    pub fn output_mode(&self) -> OutputMode {
        self.local.mode.unwrap_or(self.config.output.mode)
    }

    /// Where the active configuration's database is published.
    pub fn output_path(&self) -> PathBuf {
        match self.output_mode() {
            OutputMode::RepoRoot => paths::absolutize(&self.root, &self.config.output.path),
            OutputMode::External => self.state_dir.join("active").join("compile_commands.json"),
        }
    }

    /// The directory clangd needs for `--compile-commands-dir`.
    pub fn output_dir(&self) -> PathBuf {
        self.output_path().parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone())
    }

    pub fn profiles_dir(&self) -> PathBuf {
        let stem = self.solution.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.state_dir.join("profiles").join(format!(
            "{}-{}",
            paths::file_name_safe(&stem),
            paths::hash8(&self.solution_key())
        ))
    }

    pub fn profile_dir(&self, profile: &Profile) -> PathBuf {
        self.profiles_dir().join(profile.file_stem())
    }

    pub fn profile_db_path(&self, profile: &Profile) -> PathBuf {
        self.profile_dir(profile).join("compile_commands.json")
    }

    pub fn profile_meta_path(&self, profile: &Profile) -> PathBuf {
        self.profile_dir(profile).join("meta.json")
    }

    /// Moves databases written by older versions into the per-configuration directories.
    pub fn migrate_profile_files(&self, profile: &Profile) -> Result<()> {
        let old_dir = self.profiles_dir();
        let new_dir = self.profile_dir(profile);
        for (old, new) in [
            (old_dir.join(format!("{}.json", profile.file_stem())), self.profile_db_path(profile)),
            (old_dir.join(format!("{}.meta.json", profile.file_stem())), self.profile_meta_path(profile)),
        ] {
            if old.is_file() && !new.exists() {
                std::fs::create_dir_all(&new_dir).with_context(|| format!("cannot create {}", new_dir.display()))?;
                std::fs::rename(&old, &new)
                    .with_context(|| format!("cannot move {} to {}", old.display(), new.display()))?;
            }
        }
        Ok(())
    }

    pub fn clangd_user_config(&self) -> Option<PathBuf> {
        self.clangd_user_config.clone()
    }

    pub fn status_path(&self) -> PathBuf {
        self.state_dir.join("status.json")
    }

    pub fn errors_path(&self) -> PathBuf {
        self.state_dir.join("errors.txt")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.state_dir.join("logs")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.state_dir.join("tmp")
    }

    pub fn lock_path(&self) -> PathBuf {
        self.state_dir.join("build.lock")
    }

    fn solution_key(&self) -> String {
        paths::key(&self.solution.path)
    }

    /// The configuration currently in use: the one chosen last, otherwise the default.
    pub fn active_profile(&self) -> Result<Profile> {
        let chosen = self
            .local
            .solutions
            .get(&self.solution_key())
            .and_then(|s| s.active_profile.as_deref())
            .and_then(|text| self.solution.find_profile(text))
            .cloned();
        match chosen.or_else(|| self.default_profile()) {
            Some(profile) => Ok(profile),
            None => bail!("{} has no configurations", self.solution.path.display()),
        }
    }

    /// The configuration to start with: the `profile` setting, then the one
    /// `msbuild-extractor.json` declares, then Debug for this machine's platform (solutions often
    /// list `Debug|ARM64` or `Debug|Win32` first), then the first the solution lists.
    pub fn default_profile(&self) -> Option<Profile> {
        if let Some(profile) = self.config.profile.as_deref().and_then(|p| self.solution.find_profile(p)) {
            return Some(profile.clone());
        }
        if let Some(declared) = crate::extract::design_time::ConfigFile::find(self.solution.dir(), &self.root)
            .and_then(|file| file.declared_profile())
            .and_then(|p| self.solution.find_profile(&p.to_string()).cloned())
        {
            return Some(declared);
        }
        preferred_profile(&self.solution.profiles, std::env::consts::ARCH).cloned()
    }

    /// Makes `profile` the active configuration and remembers it.
    pub fn set_active_profile(&mut self, profile: &Profile) -> Result<()> {
        let key = self.solution_key();
        let entry = self.local.solutions.entry(key).or_default();
        entry.path = self.solution.path.clone();
        entry.active_profile = Some(profile.to_string());
        self.local.last_solution = Some(self.solution.path.clone());
        self.save_local_state()
    }

    /// Remembers this solution as the one used last.
    pub fn remember_solution(&mut self) -> Result<()> {
        if self.local.last_solution.as_deref().is_some_and(|p| paths::same(p, &self.solution.path)) {
            return Ok(());
        }
        self.local.last_solution = Some(self.solution.path.clone());
        self.save_local_state()
    }

    pub fn set_mode(&mut self, mode: OutputMode) -> Result<()> {
        self.local.mode = Some(mode);
        self.save_local_state()
    }

    /// The record of what lazymsbuild last wrote to `path`.
    pub fn output_record(&self, path: &Path) -> Option<&OutputRecord> {
        self.local.outputs.get(&paths::key(path))
    }

    pub fn record_output(&mut self, record: OutputRecord) -> Result<()> {
        self.local.outputs.insert(paths::key(&record.path), record);
        self.save_local_state()
    }

    /// Reads `state.json` again, after another process (or a build task) changed it.
    pub fn reload_local_state(&mut self) {
        self.local = read_local_state(&self.state_dir);
    }

    pub fn save_local_state(&mut self) -> Result<()> {
        self.local.format_version = LOCAL_STATE_VERSION;
        let json = serde_json::to_string_pretty(&self.local)?;
        fsutil::write_atomic(&self.state_dir.join("state.json"), json.as_bytes())
            .with_context(|| format!("cannot write {}", self.state_dir.join("state.json").display()))
    }

    /// `path` relative to the repository root when it is inside it.
    pub fn display_path(&self, path: &Path) -> String {
        paths::display_relative(path, &self.root)
    }
}

/// Debug on the platform of `arch` (a Rust `target_arch`), then any configuration on it, then
/// the first.
fn preferred_profile<'a>(profiles: &'a [Profile], arch: &str) -> Option<&'a Profile> {
    let platforms: &[&str] = match arch {
        "aarch64" => &["ARM64"],
        "x86" => &["Win32", "x86"],
        _ => &["x64"],
    };
    let native = |p: &&Profile| platforms.iter().any(|n| p.platform.eq_ignore_ascii_case(n));
    profiles
        .iter()
        .filter(native)
        .find(|p| p.configuration.eq_ignore_ascii_case("Debug"))
        .or_else(|| profiles.iter().find(native))
        .or_else(|| profiles.first())
}

/// The default state directory of the repository at `root`: `<state root>\<repo name>-<hash of the
/// root path>` (a redirect may name another, [`crate::relocate::place`]).
pub fn state_dir_for(state_root: &Path, root: &Path) -> PathBuf {
    state_root.join(state_name(root))
}

/// `<repo name>-<hash of the root path>`.
pub fn state_name(root: &Path) -> String {
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "root".into());
    format!("{}-{}", paths::file_name_safe(&name), paths::hash8(&paths::key(root)))
}

/// `state.json` of a state directory; the defaults when there is none or it cannot be read.
pub fn read_local_state(state_dir: &Path) -> LocalState {
    let path = state_dir.join("state.json");
    std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The solution used last, if it is still a candidate: one of `found`, or, when nothing nearer
/// than the repository root was found, any solution of the repository. A solution in the directory
/// being worked in goes before one remembered elsewhere.
fn remembered_solution(state_root: &Path, root: &Path, found: &[PathBuf]) -> Option<PathBuf> {
    let last = read_local_state(&crate::relocate::dir_for_reading(state_root, root)).last_solution?;
    let has = |list: &[PathBuf]| list.iter().any(|f| paths::same(f, &last));
    let at_root = found.iter().all(|f| f.parent().is_some_and(|dir| paths::same(dir, root)));
    (has(found) || (at_root && has(&solution::find_in_repository(root)))).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_on_this_machines_platform_comes_first() {
        let profiles: Vec<Profile> = ["Debug|ARM64", "Debug|Win32", "Debug|x64", "Release|x64"]
            .iter()
            .map(|p| {
                let (configuration, platform) = p.split_once('|').unwrap();
                Profile { configuration: configuration.into(), platform: platform.into() }
            })
            .collect();
        let pick = |arch| preferred_profile(&profiles, arch).unwrap().to_string();
        assert_eq!(pick("x86_64"), "Debug|x64");
        assert_eq!(pick("aarch64"), "Debug|ARM64");
        assert_eq!(pick("x86"), "Debug|Win32");
        assert_eq!(preferred_profile(&profiles[3..], "aarch64").unwrap().to_string(), "Release|x64");
        assert_eq!(preferred_profile(&profiles[2..], "x86_64").unwrap().to_string(), "Debug|x64");
    }

    const SLN: &str = "Microsoft Visual Studio Solution File, Format Version 12.00\r\n";

    struct Repo {
        _dir: tempfile::TempDir,
        root: PathBuf,
        state: PathBuf,
        config: PathBuf,
    }

    impl Repo {
        fn new(solutions: &[&str]) -> Repo {
            let dir = tempfile::tempdir().unwrap();
            let base = paths::normalize(&std::path::absolute(dir.path()).unwrap());
            let root = base.join("repo");
            std::fs::create_dir_all(root.join(".git")).unwrap();
            for solution in solutions {
                let path = root.join(solution);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, SLN).unwrap();
            }
            std::fs::create_dir_all(base.join("config")).unwrap();
            Repo { _dir: dir, root, state: base.join("state"), config: base.join("config") }
        }

        fn options(&self, start: &str, solution: Option<&str>) -> OpenOptions {
            OpenOptions {
                start: self.root.join(start),
                solution: solution.map(|s| self.root.join(s)),
                state_root: Some(self.state.clone()),
                user_config_dir: Some(self.config.clone()),
                clangd_user_config: Some(self.config.join("clangd").join("config.yaml")),
            }
        }

        fn choice(&self, start: &str) -> Option<SolutionChoice> {
            Workspace::solution_choice(&self.options(start, None)).unwrap()
        }

        /// The solution a command that was not told which one uses.
        fn opened(&self, start: &str) -> String {
            let workspace = Workspace::open(&self.options(start, None)).unwrap();
            workspace.display_path(&workspace.solution.path).replace('\\', "/")
        }

        fn remember(&self, solution: &str) {
            Workspace::open(&self.options("", Some(solution))).unwrap().remember_solution().unwrap();
        }

        fn names(choice: &SolutionChoice) -> Vec<String> {
            choice.solutions.iter().map(|p| paths::display_relative(p, &choice.root).replace('\\', "/")).collect()
        }
    }

    #[test]
    fn one_solution_is_nothing_to_choose() {
        let repo = Repo::new(&["A.sln"]);
        assert!(repo.choice("").is_none());
    }

    #[test]
    fn the_whole_repository_is_offered_with_the_nearest_first() {
        let repo = Repo::new(&["A.sln", "sub/B.sln", "tools/deep/C.slnx", "x64/Generated.sln"]);
        let choice = repo.choice("").unwrap();
        assert_eq!(Repo::names(&choice), ["A.sln", "sub/B.sln", "tools/deep/C.slnx"]);
        assert_eq!(choice.preselected, 0);
        assert_eq!(choice.last_used, None);

        let choice = repo.choice("sub").unwrap();
        assert_eq!(Repo::names(&choice)[choice.preselected], "sub/B.sln");
    }

    #[test]
    fn naming_a_solution_skips_the_question() {
        let repo = Repo::new(&["A.sln", "B.sln"]);
        assert!(Workspace::solution_choice(&repo.options("", Some("A.sln"))).unwrap().is_none());

        std::fs::write(repo.root.join(".lazymsbuild.toml"), "solution = \"B.sln\"\n").unwrap();
        assert!(repo.choice("").is_none());
    }

    #[test]
    fn the_one_used_last_is_preselected_and_later_commands_follow_it() {
        let repo = Repo::new(&["A.sln", "sub/B.sln", "other/C.sln"]);
        assert_eq!(repo.opened(""), "A.sln");

        repo.remember("sub/B.sln");
        let choice = repo.choice("").unwrap();
        assert_eq!(Repo::names(&choice)[choice.preselected], "sub/B.sln");
        assert_eq!(choice.last_used, Some(choice.preselected));
        // The editor starts at the root, where A.sln also is.
        assert_eq!(repo.opened(""), "sub/B.sln");
        // A solution in the directory being worked in goes first.
        assert_eq!(repo.opened("other"), "other/C.sln");
    }

    #[test]
    fn old_profile_files_are_renamed_into_the_profile_directory() {
        let repo = Repo::new(&["A.sln"]);
        let workspace = Workspace::open(&repo.options("", Some("A.sln"))).unwrap();
        let profile = Profile::new("Debug", "x64");
        let profiles = workspace.profiles_dir();
        std::fs::create_dir_all(&profiles).unwrap();
        let old_db = profiles.join("Debug_x64.json");
        let old_meta = profiles.join("Debug_x64.meta.json");
        std::fs::write(&old_db, b"database").unwrap();
        std::fs::write(&old_meta, b"metadata").unwrap();

        workspace.migrate_profile_files(&profile).unwrap();

        assert!(!old_db.exists());
        assert!(!old_meta.exists());
        assert_eq!(std::fs::read(workspace.profile_db_path(&profile)).unwrap(), b"database");
        assert_eq!(std::fs::read(workspace.profile_meta_path(&profile)).unwrap(), b"metadata");
    }

    #[test]
    fn a_redirect_moves_the_state_and_brings_what_its_owner_needs() {
        use crate::relocate::{Options, Target};
        let repo = Repo::new(&["A.sln"]);
        let target = repo.root.parent().unwrap().join("tool").join("repos").join("A-123456").join("compdb");
        let options = Options {
            state_root: Some(repo.state.clone()),
            user_config_dir: Some(repo.config.clone()),
            clangd_user_config: Some(repo.config.join("clangd").join("config.yaml")),
            output_mode: Some(OutputMode::External),
            binlog: Some(config::BinlogPlace::Configuration),
            owner: Some("repoprobe".into()),
            ..Options::new(repo.root.clone(), Target::Dir(target.clone()))
        };
        crate::relocate::run(&options).unwrap();

        let workspace = Workspace::open(&repo.options("", Some("A.sln"))).unwrap();
        assert!(paths::same(&workspace.state_dir, &target));
        assert!(workspace.redirect.is_some());
        assert_eq!(workspace.output_mode(), OutputMode::External);
        assert!(paths::relative_to(&workspace.output_path(), &target).is_some());
        let profile = Profile::new("Debug", "x64");
        assert!(paths::relative_to(&workspace.profile_dir(&profile), &target).is_some());
        assert_eq!(
            crate::engine::binlog_path(&workspace, &profile, "stamp"),
            Some(workspace.profile_dir(&profile).join("build.binlog"))
        );
    }
}
