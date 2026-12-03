use std::path::Path;
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn all_solutions_reports_root_and_nested_solutions() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\..\tests\fixtures\basic"), &repo);
    std::fs::remove_file(repo.join("Basic.slnx")).unwrap();
    std::fs::copy(repo.join("Basic.sln"), repo.join("Other.sln")).unwrap();
    std::fs::create_dir_all(repo.join("samples")).unwrap();
    std::fs::copy(repo.join("Basic.sln"), repo.join(r"samples\Demo.sln")).unwrap();
    let state = temp.path().join("state");
    let config = temp.path().join("config");
    std::fs::create_dir_all(&config).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_lazymsbuild"))
        .args(["-C"])
        .arg(&repo)
        .args(["status", "--all-solutions", "--json"])
        .env("LAZYMSBUILD_STATE_DIR", state)
        .env("LAZYMSBUILD_CONFIG_DIR", &config)
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let solutions = value["solutions"].as_array().unwrap();
    assert_eq!(solutions.len(), 3);
    let names: Vec<&str> = solutions.iter().map(|solution| solution["path"].as_str().unwrap()).collect();
    assert!(names.iter().any(|path| path.ends_with("Basic.sln")));
    assert!(names.iter().any(|path| path.ends_with("Other.sln")));
    assert!(names.iter().any(|path| path.ends_with(r"samples\Demo.sln")));
    assert!(solutions.iter().all(|solution| solution["profiles"].is_array()));
}
