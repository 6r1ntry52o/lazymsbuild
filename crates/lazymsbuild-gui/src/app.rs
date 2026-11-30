use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use anyhow::Result;
use lazymsbuild_core::diag::Diagnostic;
use lazymsbuild_core::engine::{self, BuildRequest, Event, Outcome, ProfileStatus, Switched};
use lazymsbuild_core::msbuild::Verb;
use lazymsbuild_core::solution::Profile;
use lazymsbuild_core::workspace::{OpenOptions, SolutionChoice, Workspace};
use tokio_util::sync::CancellationToken;

pub const LOG_LIMIT: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Build,
    Rebuild,
    Clean,
    Sync,
    Refresh,
    Switch,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Build => "Build",
            Self::Rebuild => "Rebuild",
            Self::Clean => "Clean",
            Self::Sync => "Sync",
            Self::Refresh => "Refresh",
            Self::Switch => "Switch",
        }
    }
}

pub enum UiEvent {
    Operation(Event),
    Finished { operation: Operation, workspace: Workspace, result: Box<Result<Outcome>> },
    Checked { workspace: Workspace, result: Result<Vec<ProfileStatus>> },
    Switched { workspace: Workspace, profile: Profile, result: Result<Switched> },
    Published { workspace: Workspace, result: Result<PathBuf> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingConfirm {
    Clean,
    Overwrite { operation: Option<Operation>, profile: Option<Profile> },
}

pub struct Model {
    pub options: OpenOptions,
    pub chooser: Option<SolutionChoice>,
    pub selected_solution: usize,
    pub workspace: Option<Workspace>,
    pub open_error: Option<String>,
    pub active_profile: Option<Profile>,
    pub profiles: Vec<Profile>,
    pub profile_statuses: Vec<ProfileStatus>,
    pub running: Option<Running>,
    pub logs: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub status: String,
    pub auto_follow: bool,
    pub follow_generation: u64,
    pub confirmation: Option<PendingConfirm>,
    pub rx: Option<Receiver<UiEvent>>,
    pub tx: Sender<UiEvent>,
    pub repaint: Option<eframe::egui::Context>,
}

pub struct Running {
    pub operation: Operation,
    pub started: Instant,
    pub cancelling: bool,
    pub cancel: CancellationToken,
}

impl Model {
    pub fn open(options: OpenOptions) -> Self {
        let (tx, rx) = mpsc::channel();
        let (chooser, workspace, open_error) = match Workspace::solution_choice(&options) {
            Ok(Some(choice)) => (Some(choice.clone()), None, None),
            Ok(None) => match Workspace::open(&options) {
                Ok(workspace) => (None, Some(workspace), None),
                Err(error) => (None, None, Some(format!("{error:#}"))),
            },
            Err(error) => (None, None, Some(format!("{error:#}"))),
        };
        let selected_solution = chooser.as_ref().map(|choice| choice.preselected).unwrap_or(0);
        let mut model = Self {
            options,
            chooser,
            selected_solution,
            workspace,
            open_error,
            active_profile: None,
            profiles: Vec::new(),
            profile_statuses: Vec::new(),
            running: None,
            logs: Vec::new(),
            diagnostics: Vec::new(),
            status: "Ready".into(),
            auto_follow: true,
            follow_generation: 0,
            confirmation: None,
            rx: Some(rx),
            tx,
            repaint: None,
        };
        model.workspace_opened();
        model
    }

    #[cfg(not(test))]
    pub fn start(mut self, context: eframe::egui::Context) -> Self {
        self.repaint = Some(context);
        self
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn can_switch(&self) -> bool {
        !self.is_running() && self.workspace.is_some()
    }

    pub fn can_operate(&self) -> bool {
        !self.is_running() && self.workspace.is_some()
    }

    pub fn open_selected_solution(&mut self) {
        let Some(choice) = &self.chooser else { return };
        let Some(solution) = choice.solutions.get(self.selected_solution) else { return };
        self.options.solution = Some(solution.clone());
        match Workspace::open(&self.options) {
            Ok(workspace) => {
                self.workspace = Some(workspace);
                self.chooser = None;
                self.open_error = None;
                self.workspace_opened();
            }
            Err(error) => self.open_error = Some(format!("{error:#}")),
        }
    }

    /// Takes the configurations from the workspace, then reads their status on another thread
    /// (checking every configuration reads every project file: too slow for the UI thread).
    fn workspace_opened(&mut self) {
        self.take_profiles();
        if !self.is_running() {
            self.refresh();
        }
    }

    fn take_profiles(&mut self) {
        let Some(workspace) = &self.workspace else { return };
        self.active_profile = workspace.active_profile().ok();
        self.profiles = workspace.solution.profiles.clone();
    }

    pub fn switch(&mut self, profile: Profile) {
        if !self.can_switch() {
            return;
        }
        self.begin_switch(profile, false);
    }

    fn begin_switch(&mut self, profile: Profile, force: bool) {
        let Some(mut workspace) = self.workspace.take() else { return };
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        let token = CancellationToken::new();
        self.running =
            Some(Running { operation: Operation::Switch, started: Instant::now(), cancelling: false, cancel: token });
        thread::spawn(move || {
            let result = engine::switch(&mut workspace, &profile, force);
            let _ = tx.send(UiEvent::Switched { workspace, profile, result });
            if let Some(context) = repaint {
                context.request_repaint();
            }
        });
    }

    pub fn start_operation(&mut self, operation: Operation) {
        if !self.can_operate() {
            return;
        }
        if operation == Operation::Refresh {
            self.refresh();
            return;
        }
        if operation == Operation::Clean {
            self.confirmation = Some(PendingConfirm::Clean);
            return;
        }
        self.begin_operation(operation, false);
    }

    fn begin_operation(&mut self, operation: Operation, force: bool) {
        let Some(mut workspace) = self.workspace.take() else { return };
        let (events_tx, mut events_rx) = tokio::sync::mpsc::unbounded_channel();
        let tx = self.tx.clone();
        let ui_tx = self.tx.clone();
        let repaint = self.repaint.clone();
        let repaint_events = repaint.clone();
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        self.logs.clear();
        self.diagnostics.clear();
        self.status = format!("{}…", operation.label());
        self.running = Some(Running { operation, started: Instant::now(), cancelling: false, cancel });
        thread::spawn(move || {
            while let Some(event) = events_rx.blocking_recv() {
                let _ = ui_tx.send(UiEvent::Operation(event));
                if let Some(context) = &repaint_events {
                    context.request_repaint();
                }
            }
        });
        thread::spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|runtime| {
                    runtime.block_on(async {
                        match operation {
                            Operation::Build | Operation::Rebuild | Operation::Clean => {
                                let verb = match operation {
                                    Operation::Build => Verb::Build,
                                    Operation::Rebuild => Verb::Rebuild,
                                    _ => Verb::Clean,
                                };
                                engine::build(
                                    &mut workspace,
                                    &BuildRequest { target: None, verb, parallel: None, force },
                                    &events_tx,
                                    task_cancel,
                                )
                                .await
                            }
                            Operation::Sync => engine::sync(&mut workspace, force, &events_tx, task_cancel).await,
                            Operation::Refresh | Operation::Switch => unreachable!(),
                        }
                    })
                });
            let _ = tx.send(UiEvent::Finished { operation, workspace, result: Box::new(result) });
            if let Some(context) = repaint {
                context.request_repaint();
            }
        });
    }

    pub fn refresh(&mut self) {
        let Some(workspace) = self.workspace.take() else { return };
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.running = Some(Running {
            operation: Operation::Refresh,
            started: Instant::now(),
            cancelling: false,
            cancel: CancellationToken::new(),
        });
        thread::spawn(move || {
            let result = engine::profile_statuses(&workspace);
            let _ = tx.send(UiEvent::Checked { workspace, result });
            if let Some(context) = repaint {
                context.request_repaint();
            }
        });
    }

    pub fn cancel(&mut self) {
        if let Some(running) = &mut self.running {
            running.cancel.cancel();
            running.cancelling = true;
        }
    }

    pub fn confirm(&mut self) {
        let confirmation = self.confirmation.take();
        match confirmation {
            Some(PendingConfirm::Clean) => self.begin_operation(Operation::Clean, false),
            Some(PendingConfirm::Overwrite { operation, profile }) => {
                if let Some(profile) = profile {
                    self.begin_switch(profile, true);
                } else if let Some(operation) = operation {
                    self.begin_operation(operation, true);
                } else {
                    self.publish_forced();
                }
            }
            None => {}
        }
    }

    pub fn dismiss_confirmation(&mut self) {
        self.confirmation = None;
    }

    fn publish_forced(&mut self) {
        let Some(mut workspace) = self.workspace.take() else { return };
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        thread::spawn(move || {
            let result = engine::publish_active(&mut workspace, true);
            let _ = tx.send(UiEvent::Published { workspace, result });
            if let Some(context) = repaint {
                context.request_repaint();
            }
        });
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let messages: Vec<_> = rx.try_iter().collect();
        for message in messages {
            self.handle(message);
        }
    }

    fn handle(&mut self, event: UiEvent) {
        match event {
            UiEvent::Operation(event) => match event {
                Event::Line(line) => self.push_log(line),
                Event::Note(note) => self.push_log(format!("lazymsbuild: {note}")),
                Event::Diagnostic(diagnostic) => {
                    self.diagnostics.push(diagnostic);
                }
                Event::Status(status) => {
                    self.status =
                        format!("{:?}: {} error(s), {} warning(s)", status.state, status.errors, status.warnings);
                }
            },
            UiEvent::Finished { operation, workspace, result } => {
                self.workspace = Some(workspace);
                self.running = None;
                match *result {
                    Ok(outcome) => self.finish_operation(operation, outcome),
                    Err(error) => self.status = format!("{} failed: {error:#}", operation.label()),
                }
                self.workspace_opened();
            }
            UiEvent::Checked { workspace, result } => {
                self.workspace = Some(workspace);
                self.running = None;
                match result {
                    Ok(statuses) => {
                        self.profile_statuses = statuses;
                        self.status = "Status refreshed".into();
                    }
                    Err(error) => self.status = format!("Refresh failed: {error:#}"),
                }
                self.take_profiles();
            }
            UiEvent::Switched { workspace, profile, result } => {
                self.workspace = Some(workspace);
                self.running = None;
                match result {
                    Ok(Switched::Published { path, clangd }) => {
                        self.status = Self::format_switch_status(
                            &profile,
                            format!("published {}", path.display()),
                            clangd.error.as_deref(),
                        );
                        self.active_profile = Some(profile.clone());
                    }
                    Ok(Switched::NoDatabase { sync_available, clangd }) => {
                        let message = if sync_available {
                            format!("{profile} has no database; run Sync")
                        } else {
                            format!("{profile} has no database; Rebuild to create it")
                        };
                        self.status = Self::format_switch_status(&profile, message, clangd.error.as_deref());
                        self.active_profile = Some(profile);
                    }
                    Ok(Switched::NotPublished { error, needs_force, clangd }) => {
                        self.status = Self::format_switch_status(&profile, error, clangd.error.as_deref());
                        self.active_profile = Some(profile.clone());
                        if needs_force {
                            self.confirmation =
                                Some(PendingConfirm::Overwrite { operation: None, profile: Some(profile) });
                        }
                    }
                    Err(error) => self.status = format!("Cannot switch to {profile}: {error:#}"),
                }
                self.workspace_opened();
            }
            UiEvent::Published { workspace, result } => {
                self.workspace = Some(workspace);
                match result {
                    Ok(path) => self.status = format!("Published {}", path.display()),
                    Err(error) => self.status = format!("{error:#}"),
                }
                self.confirmation = None;
                self.workspace_opened();
            }
        }
    }

    fn finish_operation(&mut self, operation: Operation, outcome: Outcome) {
        self.diagnostics = outcome.diagnostics.clone();
        self.status = format!(
            "{} {:?}: {} error(s), {} warning(s)",
            operation.label(),
            outcome.state,
            outcome.errors(),
            outcome.warnings()
        );
        if let Some(error) = outcome.publish_error {
            self.status.push_str(&format!(" — {error}"));
            if outcome.publish_needs_force {
                self.confirmation = Some(PendingConfirm::Overwrite { operation: Some(operation), profile: None });
            }
        }
        if let Some(log) = outcome.log {
            self.push_log(format!("Log: {}", log.display()));
        }
    }

    fn format_switch_status(profile: &Profile, message: String, clangd_error: Option<&str>) -> String {
        let mut status = format!("{profile}: {message}");
        if let Some(error) = clangd_error {
            status.push_str(&format!("; cannot update clangd configuration: {error}"));
        }
        status.push_str("; Restart clangd to use this configuration's index");
        status
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
        if self.logs.len() > LOG_LIMIT {
            let excess = self.logs.len() - LOG_LIMIT;
            self.logs.drain(..excess);
        }
        if self.auto_follow {
            self.follow_generation = self.follow_generation.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LOG_LIMIT, Model};

    /// What a caller like a tkinter app passes: a folder somewhere in the repository (`-C`).
    #[test]
    fn a_folder_inside_the_repository_finds_its_root_and_offers_the_solutions() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/basic");
        let dir = tempfile::Builder::new().prefix("lazymsbuild gui テスト ").tempdir().unwrap();
        let repo = std::path::absolute(dir.path()).unwrap().join("repo");
        copy_dir(&fixture, &repo);
        let git = |args: &[&str]| std::process::Command::new("git").current_dir(&repo).args(args).output();
        if !git(&["init", "-q"]).is_ok_and(|o| o.status.success()) {
            eprintln!("no git: skipped");
            return;
        }
        let options = lazymsbuild_core::workspace::OpenOptions {
            start: repo.join("src"),
            state_root: Some(dir.path().join("state")),
            user_config_dir: Some(dir.path().join("config")),
            clangd_user_config: Some(dir.path().join("config").join("clangd").join("config.yaml")),
            ..Default::default()
        };
        let mut model = Model::open(options);
        let choice = model.chooser.as_ref().expect("two solutions: a choice");
        assert_eq!(choice.solutions.len(), 2);
        assert!(lazymsbuild_core::paths::same(&choice.root, &repo), "{}", choice.root.display());

        model.selected_solution = 0;
        model.open_selected_solution();
        assert!(model.chooser.is_none(), "{:?}", model.open_error);
        assert!(!model.profiles.is_empty());
        // The status of every configuration comes from another thread.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while model.profile_statuses.is_empty() && std::time::Instant::now() < deadline {
            model.poll();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(model.profile_statuses.len(), model.profiles.len());
        assert!(!model.is_running());
    }

    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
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

    #[test]
    fn log_is_capped_at_five_thousand_lines() {
        let mut model = Model::open(Default::default());
        for index in 0..LOG_LIMIT + 2 {
            model.push_log(index.to_string());
        }
        assert_eq!(model.logs.len(), LOG_LIMIT);
        assert_eq!(model.logs.first().unwrap(), "2");
    }

    #[test]
    fn switch_is_disabled_while_running() {
        let mut model = Model::open(Default::default());
        model.running = Some(super::Running {
            operation: super::Operation::Build,
            started: std::time::Instant::now(),
            cancelling: false,
            cancel: tokio_util::sync::CancellationToken::new(),
        });
        assert!(!model.can_switch());
        assert!(model.active_profile.is_none());
    }

    #[test]
    fn operation_buttons_are_disabled_while_running() {
        let mut model = Model::open(Default::default());
        model.workspace = None;
        assert!(!model.can_operate());
        model.running = Some(super::Running {
            operation: super::Operation::Sync,
            started: std::time::Instant::now(),
            cancelling: false,
            cancel: tokio_util::sync::CancellationToken::new(),
        });
        assert!(!model.can_operate());
    }
}
