use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use lazymsbuild_core::extract::design_time;
use lazymsbuild_core::msbuild::locate;
use lazymsbuild_core::workspace::{OpenOptions, Workspace};

struct Sandbox {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    state: PathBuf,
    config: PathBuf,
    local_appdata: PathBuf,
    clangd_config: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::Builder::new().prefix("lazymsbuild cli テスト ").tempdir().unwrap();
        let base = std::path::absolute(dir.path()).unwrap();
        let repo = base.join("repo");
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\tests\fixtures\basic"), &repo);
        let state = base.join("state");
        let config = base.join("config");
        let local_appdata = base.join("local appdata");
        let clangd_config = config.join("clangd").join("config.yaml");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&local_appdata).unwrap();
        Self { _dir: dir, repo, state, config, local_appdata, clangd_config }
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_lazymsbuild"))
            .arg("-C")
            .arg(&self.repo)
            .arg("--solution")
            .arg(self.repo.join("Basic.sln"))
            .args(args)
            .env("LAZYMSBUILD_STATE_DIR", &self.state)
            .env("LAZYMSBUILD_CONFIG_DIR", &self.config)
            .env("LAZYMSBUILD_CLANGD_CONFIG", &self.clangd_config)
            .env("LOCALAPPDATA", &self.local_appdata)
            .output()
            .unwrap()
    }

    fn workspace(&self) -> Workspace {
        Workspace::open(&OpenOptions {
            start: self.repo.clone(),
            solution: Some(self.repo.join("Basic.sln")),
            state_root: Some(self.state.clone()),
            user_config_dir: Some(self.config.clone()),
            clangd_user_config: Some(self.clangd_config.clone()),
        })
        .unwrap()
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "status {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_all_profiles_returns_one_report_per_configuration() {
    let sb = Sandbox::new();
    let output = sb.cli(&["check", "--all-profiles", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let reports: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let reports = reports.as_array().unwrap();
    let expected: Vec<String> = sb.workspace().solution.profiles.iter().map(ToString::to_string).collect();
    assert_eq!(reports.len(), expected.len());
    assert_eq!(reports.iter().map(|report| report["profile"].as_str().unwrap()).collect::<Vec<_>>(), expected);
    assert!(reports.iter().all(|report| report["projects"].is_array()));

    let conflict = sb.cli(&["check", "--all-profiles", "--profile", "Debug|x64"]);
    assert_eq!(conflict.status.code(), Some(2));
}

fn bytes(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(value) => Some(value),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => panic!("cannot read {}: {err}", path.display()),
    }
}

fn prepare_active_build(sb: &Sandbox) {
    assert_success(&sb.cli(&["switch", "Debug|x64"]));
    assert_success(&sb.cli(&["build", "--rebuild", "--profile", "Debug|x64"]));
}

fn require_msbuild() -> bool {
    if locate::locate(None, None).is_ok() {
        true
    } else {
        if std::env::var("LAZYMSBUILD_REQUIRE_MSBUILD").as_deref() == Ok("1") {
            panic!("MSBuild with the C++ build tools is required");
        }
        eprintln!("skipped: MSBuild with the C++ build tools is not installed");
        false
    }
}

#[test]
fn keep_active_build_preserves_active_state_published_database_and_clangd_config() {
    if !require_msbuild() {
        return;
    }
    let sb = Sandbox::new();
    prepare_active_build(&sb);
    let workspace = sb.workspace();
    let target = workspace.solution.find_profile("Release|x64").unwrap();
    let target_db = workspace.profile_db_path(target);
    let state_file = workspace.status_path().parent().unwrap().join("state.json");
    let before = (
        std::fs::read(&state_file).unwrap(),
        std::fs::read(workspace.output_path()).unwrap(),
        std::fs::read(&sb.clangd_config).unwrap(),
    );

    let output = sb.cli(&["build", "--rebuild", "--profile", "Release|x64", "--keep-active", "--json"]);
    assert_success(&output);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["profile"], "Release|x64");
    assert_eq!(value["active"], "Debug|x64");
    assert_eq!(value["published"], false);
    assert!(value["publish_error"].is_null());
    assert!(target_db.is_file(), "{}", target_db.display());
    assert_eq!(std::fs::read(&state_file).unwrap(), before.0);
    assert_eq!(std::fs::read(workspace.output_path()).unwrap(), before.1);
    assert_eq!(std::fs::read(&sb.clangd_config).unwrap(), before.2);
}

#[test]
fn keep_active_sync_preserves_editor_state_and_updates_the_profile_database() {
    if !require_msbuild() {
        return;
    }
    let sb = Sandbox::new();
    assert_success(&sb.cli(&["switch", "Debug|x64"]));
    let workspace = sb.workspace();
    if matches!(design_time::find(None, &workspace.root), design_time::Lookup::Missing(_)) {
        eprintln!("skipped: msbuild-extractor-sample not installed");
        return;
    }
    let target = workspace.solution.find_profile("Release|x64").unwrap();
    let target_db = workspace.profile_db_path(target);
    let state_file = workspace.status_path().parent().unwrap().join("state.json");
    let before = (
        std::fs::read(&state_file).unwrap(),
        bytes(&workspace.output_path()),
        std::fs::read(&sb.clangd_config).unwrap(),
    );

    let output = sb.cli(&["sync", "--profile", "Release|x64", "--keep-active", "--json"]);
    assert_success(&output);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["profile"], "Release|x64");
    assert_eq!(value["active"], "Debug|x64");
    assert_eq!(value["published"], false);
    assert!(value["publish_error"].is_null());
    assert!(target_db.is_file(), "{}", target_db.display());
    assert_eq!(std::fs::read(&state_file).unwrap(), before.0);
    assert_eq!(bytes(&workspace.output_path()), before.1);
    assert_eq!(std::fs::read(&sb.clangd_config).unwrap(), before.2);
}

#[test]
fn keep_active_on_active_configuration_publishes_normally() {
    if !require_msbuild() {
        return;
    }
    let sb = Sandbox::new();
    prepare_active_build(&sb);

    let output = sb.cli(&["build", "--rebuild", "--profile", "Debug|x64", "--keep-active", "--json"]);
    assert_success(&output);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["profile"], "Debug|x64");
    assert_eq!(value["active"], "Debug|x64");
    assert_eq!(value["published"], true);
    assert!(value["publish_error"].is_null());
}

#[test]
fn keep_active_requires_profile() {
    let sb = Sandbox::new();
    for command in ["sync", "build"] {
        let output = sb.cli(&[command, "--keep-active"]);
        assert_eq!(output.status.code(), Some(2), "{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn keep_active_target_validation_uses_the_requested_profile() {
    let sb = Sandbox::new();
    assert_success(&sb.cli(&["switch", "Debug|x64"]));
    let output = sb.cli(&["build", "--target", "Util (Legacy)", "--profile", "Release|x64", "--keep-active"]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("is not built in Release|x64"), "{error}");
}

#[test]
fn clangd_config_environment_redirects_switch_and_leaves_default_path_alone() {
    let sb = Sandbox::new();
    let default_config = sb.local_appdata.join("clangd").join("config.yaml");
    std::fs::create_dir_all(default_config.parent().unwrap()).unwrap();
    std::fs::write(&default_config, "leave me alone\n").unwrap();
    let before = std::fs::read(&default_config).unwrap();

    assert_success(&sb.cli(&["switch", "Debug|x64"]));
    let redirected = std::fs::read_to_string(&sb.clangd_config).unwrap();
    assert!(redirected.contains("CompilationDatabase:"), "{redirected}");
    assert_eq!(std::fs::read(&default_config).unwrap(), before);
}
