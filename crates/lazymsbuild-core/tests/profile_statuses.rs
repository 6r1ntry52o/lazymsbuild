mod common;

use common::sandbox;
use lazymsbuild_core::engine;

#[test]
fn reports_every_profile_and_marks_the_active_one() {
    let sandbox = sandbox("basic", false);
    let mut workspace = sandbox.workspace("Basic.sln");
    let active = workspace.solution.profiles.last().unwrap().clone();
    workspace.set_active_profile(&active).unwrap();

    let statuses = engine::profile_statuses(&workspace).unwrap();

    assert_eq!(statuses.len(), workspace.solution.profiles.len());
    let active_statuses: Vec<_> = statuses.iter().filter(|status| status.active).collect();
    assert_eq!(active_statuses.len(), 1);
    assert_eq!(active_statuses[0].profile, active);
}
