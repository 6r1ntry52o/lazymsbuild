use std::path::Path;

use eframe::egui::{self, Context, RichText};
#[cfg(not(test))]
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use lazymsbuild_core::diag::Severity;

use crate::app::{Model, Operation, PendingConfirm};

#[cfg(not(test))]
pub fn install_fonts(context: &Context) {
    let mut fonts = FontDefinitions::default();
    let font_dir = Path::new(r"C:\Windows\Fonts");
    let japanese = ["YuGothM", "meiryo", "msgothic"].into_iter().find_map(|family| {
        let file = font_dir.join(format!("{family}.ttc"));
        std::fs::read(file).ok().map(|bytes| (family, bytes))
    });
    if let Some((family, bytes)) = japanese {
        fonts.font_data.insert(family.to_owned(), std::sync::Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().push(family.to_owned());
        fonts.families.entry(FontFamily::Monospace).or_default().push(family.to_owned());
    }
    context.set_fonts(fonts);
}

impl eframe::App for Model {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        if self.repaint.is_none() {
            self.repaint = Some(context.clone());
        }
        self.poll();
        ui.group(|ui| {
            let root = self.workspace.as_ref().map(|ws| ws.root.display().to_string()).unwrap_or_default();
            let solution = self.workspace.as_ref().map(|ws| ws.solution.path.display().to_string()).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Root").strong());
                ui.monospace(root);
                ui.separator();
                ui.label(RichText::new("Solution").strong());
                ui.monospace(solution);
            });
        });

        if self.chooser.is_some() {
            chooser(self, ui, &context);
        } else {
            main_view(self, ui, &context);
        }
        if self.is_running() {
            context.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

fn chooser(model: &mut Model, parent: &mut egui::Ui, _context: &Context) {
    egui::CentralPanel::default().show(parent, |ui| {
        ui.heading("Choose a solution");
        let choice = model.chooser.as_ref().unwrap();
        for (index, path) in choice.solutions.iter().enumerate() {
            let relative = path.strip_prefix(&choice.root).unwrap_or(path);
            let mut label = relative.display().to_string();
            if choice.last_used == Some(index) {
                label.push_str("  (last used)");
            }
            if ui.selectable_label(model.selected_solution == index, label).clicked() {
                model.selected_solution = index;
            }
        }
        if let Some(error) = &model.open_error {
            ui.colored_label(egui::Color32::RED, error);
        }
        if ui.button("Open").clicked() {
            model.open_selected_solution();
        }
    });
}

fn main_view(model: &mut Model, parent: &mut egui::Ui, context: &Context) {
    confirmation(model, context);
    parent.group(|ui| {
        ui.label(&model.status);
    });
    egui::CentralPanel::default().show(parent, |ui| {
        if let Some(error) = &model.open_error {
            ui.colored_label(egui::Color32::RED, error);
            return;
        }
        ui.horizontal(|ui| {
            operation_button(ui, model, Operation::Build);
            operation_button(ui, model, Operation::Rebuild);
            operation_button(ui, model, Operation::Clean);
            operation_button(ui, model, Operation::Sync);
            operation_button(ui, model, Operation::Refresh);
            if let Some(running) = &model.running {
                let label = if running.cancelling { "Cancelling…" } else { "Cancel" };
                ui.label(format!("{} ({:.0}s)", running.operation.label(), running.started.elapsed().as_secs_f64()));
                if ui.button(label).clicked() {
                    model.cancel();
                }
                ui.spinner();
            }
        });
        ui.separator();
        profiles(model, ui);
        ui.separator();
        diagnostics(model, ui);
        ui.separator();
        logs(model, ui);
    });
}

fn operation_button(ui: &mut egui::Ui, model: &mut Model, operation: Operation) {
    let response = ui.add_enabled(model.can_operate(), egui::Button::new(operation.label()));
    if response.clicked() {
        model.start_operation(operation);
    }
}

fn profiles(model: &mut Model, ui: &mut egui::Ui) {
    ui.heading("Configurations");
    let mut wanted = None;
    egui::Grid::new("profile-statuses").striped(true).show(ui, |ui| {
        ui.strong("Configuration");
        ui.strong("Platform");
        ui.strong("Current");
        ui.strong("DB");
        ui.strong("Entries");
        ui.strong("Coverage");
        ui.strong("Stale");
        ui.strong("Updated");
        ui.strong("");
        ui.end_row();
        for profile in model.profiles.clone() {
            let status = model.profile_statuses.iter().find(|status| status.profile == profile);
            let active = model.active_profile.as_ref() == Some(&profile);
            ui.label(&profile.configuration);
            ui.label(&profile.platform);
            ui.label(if active { "*" } else { "" });
            ui.label(status.map(|status| if status.database_exists { "yes" } else { "no" }).unwrap_or("-"));
            ui.label(status.map(|status| status.entries.to_string()).unwrap_or_else(|| "-".into()));
            ui.label(status.map(|status| format!("{}/{}", status.covered, status.total)).unwrap_or_else(|| "-".into()));
            ui.label(status.map(|status| status.stale.to_string()).unwrap_or_else(|| "-".into()));
            ui.label(status.and_then(|status| status.updated_at.as_deref()).unwrap_or("-"));
            let response = ui.add_enabled(model.can_switch() && !active, egui::Button::new("Switch"));
            if response.clicked() {
                wanted = Some(profile);
            }
            ui.end_row();
        }
    });
    if let Some(profile) = wanted {
        model.switch(profile);
    }
}

fn diagnostics(model: &mut Model, ui: &mut egui::Ui) {
    ui.heading("Diagnostics");
    let diagnostics = model.diagnostics.clone();
    egui::ScrollArea::vertical().id_salt("diagnostics").max_height(160.0).show(ui, |ui| {
        for diagnostic in diagnostics {
            let label = format!("{:?}: {}", diagnostic.severity, diagnostic.to_msvc());
            let color = if diagnostic.severity == Severity::Error { egui::Color32::RED } else { egui::Color32::YELLOW };
            if let Some((file, line, column)) = diagnostic.location() {
                if ui.link(RichText::new(label).color(color)).clicked() {
                    open_diagnostic(model, &file, line, column);
                }
            } else {
                ui.colored_label(color, label);
            }
        }
    });
}

fn logs(model: &mut Model, ui: &mut egui::Ui) {
    ui.heading("Log");
    ui.checkbox(&mut model.auto_follow, "Auto-follow");
    egui::ScrollArea::vertical().id_salt("operation-log").stick_to_bottom(model.auto_follow).show(ui, |ui| {
        for line in &model.logs {
            ui.monospace(line);
        }
    });
}

fn open_diagnostic(model: &mut Model, file: &Path, line: u32, column: u32) {
    let from_env = std::env::var("LAZYMSBUILD_EDITOR").ok().filter(|value| !value.trim().is_empty());
    let template = from_env.as_deref().or_else(|| model.workspace.as_ref()?.config.ui.edit_at_line.as_deref());
    let command = lazymsbuild_core::editor::command(template, file, line, column);
    let result = match command {
        Some(mut command) => command.spawn().map(|_| ()).map_err(anyhow::Error::from),
        None => lazymsbuild_core::fsutil::open_with_default_app(file).map_err(anyhow::Error::from),
    };
    if let Err(error) = result {
        model.status = format!("cannot open {}: {error:#}", file.display());
    }
}

fn confirmation(model: &mut Model, context: &Context) {
    let Some(pending) = model.confirmation.clone() else {
        return;
    };
    let mut confirm = false;
    let mut cancel = false;
    let title = if matches!(pending, PendingConfirm::Clean) { "Clean confirmation" } else { "Overwrite confirmation" };
    egui::Window::new(title).collapsible(false).show(context, |ui| {
        if matches!(pending, PendingConfirm::Clean) {
            ui.label("Clean the solution?");
        } else {
            ui.label("The output was changed by another program.");
            ui.label("Overwrite it with lazymsbuild's database?");
        }
        ui.horizontal(|ui| {
            confirm = ui.button(if matches!(pending, PendingConfirm::Clean) { "Clean" } else { "Overwrite" }).clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    if confirm {
        model.confirm();
    } else if cancel {
        model.dismiss_confirmation();
    }
}
