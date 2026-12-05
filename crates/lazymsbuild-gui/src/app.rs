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

use crate::i18n::{self, Key, Lang, Settings};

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
    pub fn key(self) -> Key {
        match self {
            Self::Build => Key::Build,
            Self::Rebuild => Key::Rebuild,
            Self::Clean => Key::Clean,
            Self::Sync => Key::Sync,
            Self::Refresh => Key::Refresh,
            Self::Switch => Key::Switch,
        }
    }

    pub fn tooltip(self) -> Key {
        match self {
            Self::Build => Key::BuildTip,
            Self::Rebuild => Key::RebuildTip,
            Self::Clean => Key::CleanTip,
            Self::Sync => Key::SyncTip,
            Self::Refresh => Key::RefreshTip,
            Self::Switch => Key::SwitchTip,
        }
    }
}

#[derive(Clone, Debug)]
pub enum UiStatus {
    Guidance,
    Running(Operation),
    Refreshed,
    RefreshFailed(String),
    CannotSwitch {
        profile: String,
        error: String,
    },
    Published(PathBuf),
    SwitchPublished {
        path: PathBuf,
        clangd_error: Option<String>,
    },
    NoDatabase {
        profile: String,
        sync_available: bool,
        clangd_error: Option<String>,
    },
    SwitchCore {
        profile: String,
        message: String,
        clangd_error: Option<String>,
    },
    OperationFailed {
        operation: Operation,
        error: String,
    },
    OperationResult {
        operation: Operation,
        state: String,
        errors: usize,
        warnings: usize,
        publish_error: Option<String>,
    },
    Raw(String),
    CannotOpen {
        file: String,
        error: String,
    },
    SettingsSaveFailed(String),
}

impl UiStatus {
    pub fn render(&self, lang: Lang) -> String {
        match self {
            Self::Guidance => i18n::t(lang, Key::StatusGuidance).to_owned(),
            Self::Running(operation) => format!("{}…", i18n::t(lang, operation.key())),
            Self::Refreshed => i18n::t(lang, Key::StatusRefreshed).to_owned(),
            Self::RefreshFailed(error) => i18n::tf(lang, Key::RefreshFailed, &[("e", error)]),
            Self::CannotSwitch { profile, error } => i18n::tf(lang, Key::CannotSwitch, &[("p", profile), ("e", error)]),
            Self::Published(path) => i18n::tf(lang, Key::Published, &[("path", &path.display().to_string())]),
            Self::SwitchPublished { path, clangd_error } => render_switch(
                lang,
                i18n::tf(lang, Key::Published, &[("path", &path.display().to_string())]),
                clangd_error.as_deref(),
            ),
            Self::NoDatabase { profile, sync_available, clangd_error } => render_switch(
                lang,
                i18n::tf(
                    lang,
                    if *sync_available { Key::NoDatabaseSync } else { Key::NoDatabaseRebuild },
                    &[("p", profile)],
                ),
                clangd_error.as_deref(),
            ),
            Self::SwitchCore { profile, message, clangd_error } => {
                render_switch(lang, format!("{profile}: {message}"), clangd_error.as_deref())
            }
            Self::OperationFailed { operation, error } => {
                i18n::tf(lang, Key::OperationFailed, &[("op", i18n::t(lang, operation.key())), ("e", error)])
            }
            Self::OperationResult { operation, state, errors, warnings, publish_error } => {
                let mut text = i18n::tf(
                    lang,
                    Key::OperationResult,
                    &[
                        ("op", i18n::t(lang, operation.key())),
                        ("state", state),
                        ("n", &errors.to_string()),
                        ("m", &warnings.to_string()),
                    ],
                );
                if let Some(error) = publish_error {
                    text.push_str(" — ");
                    text.push_str(error);
                }
                text
            }
            Self::Raw(text) => text.clone(),
            Self::CannotOpen { file, error } => i18n::tf(lang, Key::CannotOpen, &[("file", file), ("e", error)]),
            Self::SettingsSaveFailed(error) => i18n::tf(lang, Key::SettingsSaveFailed, &[("e", error)]),
        }
    }
}

#[derive(Clone, Debug)]
pub enum UiLog {
    Raw(String),
    Path(PathBuf),
}

impl UiLog {
    pub fn render(&self, lang: Lang) -> String {
        match self {
            Self::Raw(text) => text.clone(),
            Self::Path(path) => i18n::tf(lang, Key::LogPath, &[("path", &path.display().to_string())]),
        }
    }
}

fn render_switch(lang: Lang, message: String, clangd_error: Option<&str>) -> String {
    let mut status = message;
    if let Some(error) = clangd_error {
        status.push_str("; ");
        status.push_str(&i18n::tf(lang, Key::ClangdUpdateFailed, &[("e", error)]));
    }
    status.push_str("; ");
    status.push_str(i18n::t(lang, Key::RestartClangd));
    status
}

pub enum UiEvent {
    Operation(Event),
    Finished { operation: Operation, workspace: Workspace, result: Box<Result<Outcome>> },
    Checked { workspace: Workspace, result: Result<Vec<ProfileStatus>>, report_status: bool },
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
    pub logs: Vec<UiLog>,
    pub diagnostics: Vec<Diagnostic>,
    pub status: UiStatus,
    pub lang: Lang,
    pub seen_help: bool,
    pub settings_path: Option<PathBuf>,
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
        #[cfg(not(test))]
        let (settings, settings_path, settings_error) = {
            let system_lang = i18n::system_lang();
            let path = i18n::settings_path();
            let settings = path
                .as_deref()
                .map(|path| i18n::load_settings(path, system_lang))
                .unwrap_or(Settings { lang: system_lang, seen_help: false });
            let error = path
                .as_deref()
                .filter(|path| !path.exists())
                .and_then(|path| i18n::save_settings(path, settings).err().map(|error| format!("{error:#}")));
            (settings, path, error)
        };
        #[cfg(test)]
        let (settings, settings_path, settings_error) = (Settings::default(), None, None);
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
            status: settings_error.map_or(UiStatus::Guidance, UiStatus::SettingsSaveFailed),
            lang: settings.lang,
            seen_help: settings.seen_help,
            settings_path,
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

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.save_settings();
    }

    pub fn mark_help_seen(&mut self) {
        if !self.seen_help {
            self.seen_help = true;
            self.save_settings();
        }
    }

    fn save_settings(&mut self) {
        if let Some(path) = &self.settings_path
            && let Err(error) = i18n::save_settings(path, Settings { lang: self.lang, seen_help: self.seen_help })
        {
            self.status = UiStatus::SettingsSaveFailed(format!("{error:#}"));
        }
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
            self.refresh(false);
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
        self.status = UiStatus::Running(Operation::Switch);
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
            self.refresh(true);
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
        self.status = UiStatus::Running(operation);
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
                        let profile = workspace.active_profile()?;
                        match operation {
                            Operation::Build | Operation::Rebuild | Operation::Clean => {
                                let verb = match operation {
                                    Operation::Build => Verb::Build,
                                    Operation::Rebuild => Verb::Rebuild,
                                    _ => Verb::Clean,
                                };
                                engine::build(
                                    &mut workspace,
                                    &profile,
                                    true,
                                    &BuildRequest { target: None, verb, parallel: None, force },
                                    &events_tx,
                                    task_cancel,
                                )
                                .await
                            }
                            Operation::Sync => {
                                engine::sync(&mut workspace, &profile, true, force, &events_tx, task_cancel).await
                            }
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

    fn refresh(&mut self, report_status: bool) {
        let Some(workspace) = self.workspace.take() else { return };
        let tx = self.tx.clone();
        let repaint = self.repaint.clone();
        self.running = Some(Running {
            operation: Operation::Refresh,
            started: Instant::now(),
            cancelling: false,
            cancel: CancellationToken::new(),
        });
        if report_status {
            self.status = UiStatus::Running(Operation::Refresh);
        }
        thread::spawn(move || {
            let result = engine::profile_statuses(&workspace);
            let _ = tx.send(UiEvent::Checked { workspace, result, report_status });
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
                    if let Some(operation) = self.running.as_ref().map(|running| running.operation) {
                        self.status = UiStatus::OperationResult {
                            operation,
                            state: format!("{:?}", status.state),
                            errors: status.errors as usize,
                            warnings: status.warnings as usize,
                            publish_error: None,
                        };
                    }
                }
            },
            UiEvent::Finished { operation, workspace, result } => {
                self.workspace = Some(workspace);
                self.running = None;
                match *result {
                    Ok(outcome) => self.finish_operation(operation, outcome),
                    Err(error) => {
                        self.status = UiStatus::OperationFailed { operation, error: format!("{error:#}") };
                    }
                }
                self.workspace_opened();
            }
            UiEvent::Checked { workspace, result, report_status } => {
                self.workspace = Some(workspace);
                self.running = None;
                match result {
                    Ok(statuses) => {
                        self.profile_statuses = statuses;
                        if report_status {
                            self.status = UiStatus::Refreshed;
                        }
                    }
                    Err(error) => {
                        if report_status {
                            self.status = UiStatus::RefreshFailed(format!("{error:#}"));
                        }
                    }
                }
                self.take_profiles();
            }
            UiEvent::Switched { workspace, profile, result } => {
                self.workspace = Some(workspace);
                self.running = None;
                match result {
                    Ok(Switched::Published { path, clangd }) => {
                        self.status = UiStatus::SwitchPublished { path, clangd_error: clangd.error };
                        self.active_profile = Some(profile.clone());
                    }
                    Ok(Switched::NoDatabase { sync_available, clangd }) => {
                        self.status = UiStatus::NoDatabase {
                            profile: profile.to_string(),
                            sync_available,
                            clangd_error: clangd.error,
                        };
                        self.active_profile = Some(profile);
                    }
                    Ok(Switched::NotPublished { error, needs_force, clangd }) => {
                        self.status = UiStatus::SwitchCore {
                            profile: profile.to_string(),
                            message: error,
                            clangd_error: clangd.error,
                        };
                        self.active_profile = Some(profile.clone());
                        if needs_force {
                            self.confirmation =
                                Some(PendingConfirm::Overwrite { operation: None, profile: Some(profile) });
                        }
                    }
                    Err(error) => {
                        self.status =
                            UiStatus::CannotSwitch { profile: profile.to_string(), error: format!("{error:#}") }
                    }
                }
                self.workspace_opened();
            }
            UiEvent::Published { workspace, result } => {
                self.workspace = Some(workspace);
                match result {
                    Ok(path) => self.status = UiStatus::Published(path),
                    Err(error) => self.status = UiStatus::Raw(format!("{error:#}")),
                }
                self.confirmation = None;
                self.workspace_opened();
            }
        }
    }

    fn finish_operation(&mut self, operation: Operation, outcome: Outcome) {
        self.diagnostics = outcome.diagnostics.clone();
        let publish_error = outcome.publish_error.clone();
        self.status = UiStatus::OperationResult {
            operation,
            state: format!("{:?}", outcome.state),
            errors: outcome.errors(),
            warnings: outcome.warnings(),
            publish_error,
        };
        if outcome.publish_error.is_some() && outcome.publish_needs_force {
            self.confirmation = Some(PendingConfirm::Overwrite { operation: Some(operation), profile: None });
        }
        if let Some(log) = outcome.log {
            self.push_log_path(log);
        }
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        self.push_ui_log(UiLog::Raw(line.into()));
    }

    fn push_log_path(&mut self, path: PathBuf) {
        self.push_ui_log(UiLog::Path(path));
    }

    fn push_ui_log(&mut self, line: UiLog) {
        self.logs.push(line);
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
        assert_eq!(model.logs.first().unwrap().render(super::Lang::En), "2");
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
