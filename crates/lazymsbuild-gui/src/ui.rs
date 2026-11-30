use std::path::Path;

use eframe::egui::{self, Context, RichText};
#[cfg(not(test))]
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use lazymsbuild_core::diag::Severity;

use crate::app::{Model, Operation, PendingConfirm};
use crate::i18n::{self, Key, Lang};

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
                ui.label(RichText::new(i18n::t(self.lang, Key::Root)).strong());
                ui.monospace(root);
                ui.separator();
                ui.label(RichText::new(i18n::t(self.lang, Key::Solution)).strong());
                ui.monospace(solution);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut selected = self.lang;
                    egui::ComboBox::from_id_salt("gui-language")
                        .selected_text(selected.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut selected, Lang::En, Lang::En.label());
                            ui.selectable_value(&mut selected, Lang::Ja, Lang::Ja.label());
                        })
                        .response
                        .on_hover_text(i18n::t(self.lang, Key::LanguageTip));
                    if selected != self.lang {
                        self.set_lang(selected);
                    }
                });
            });
        });
        help(self, ui);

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
        ui.heading(i18n::t(model.lang, Key::ChooseSolution));
        let choice = model.chooser.as_ref().unwrap();
        for (index, path) in choice.solutions.iter().enumerate() {
            let relative = path.strip_prefix(&choice.root).unwrap_or(path);
            let mut label = relative.display().to_string();
            if choice.last_used == Some(index) {
                label.push(' ');
                label.push_str(i18n::t(model.lang, Key::LastUsed));
            }
            if ui
                .selectable_label(model.selected_solution == index, label)
                .on_hover_text(i18n::t(model.lang, Key::SolutionChoiceTip))
                .clicked()
            {
                model.selected_solution = index;
            }
        }
        if let Some(error) = &model.open_error {
            ui.colored_label(egui::Color32::RED, error);
        }
        if ui.button(i18n::t(model.lang, Key::Open)).on_hover_text(i18n::t(model.lang, Key::OpenTip)).clicked() {
            model.open_selected_solution();
        }
    });
}

fn main_view(model: &mut Model, parent: &mut egui::Ui, context: &Context) {
    confirmation(model, context);
    parent.group(|ui| {
        ui.label(model.status.render(model.lang));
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
                let label = if running.cancelling { Key::Cancelling } else { Key::Cancel };
                ui.label(format!(
                    "{} ({:.0}s)",
                    i18n::t(model.lang, running.operation.key()),
                    running.started.elapsed().as_secs_f64()
                ));
                if ui.button(i18n::t(model.lang, label)).on_hover_text(i18n::t(model.lang, Key::CancelTip)).clicked() {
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
    let response = ui
        .add_enabled(model.can_operate(), egui::Button::new(i18n::t(model.lang, operation.key())))
        .on_hover_text(i18n::t(model.lang, operation.tooltip()));
    if response.clicked() {
        model.start_operation(operation);
    }
}

fn profiles(model: &mut Model, ui: &mut egui::Ui) {
    ui.heading(i18n::t(model.lang, Key::Configurations));
    let mut wanted = None;
    egui::Grid::new("profile-statuses").striped(true).show(ui, |ui| {
        table_heading(ui, model.lang, Key::Configuration, Key::ConfigurationTip);
        table_heading(ui, model.lang, Key::Platform, Key::PlatformTip);
        table_heading(ui, model.lang, Key::Current, Key::CurrentTip);
        table_heading(ui, model.lang, Key::Database, Key::DatabaseTip);
        table_heading(ui, model.lang, Key::Entries, Key::EntriesTip);
        table_heading(ui, model.lang, Key::Coverage, Key::CoverageTip);
        table_heading(ui, model.lang, Key::Stale, Key::StaleTip);
        table_heading(ui, model.lang, Key::Updated, Key::UpdatedTip);
        ui.strong("");
        ui.end_row();
        for profile in model.profiles.clone() {
            let status = model.profile_statuses.iter().find(|status| status.profile == profile);
            let active = model.active_profile.as_ref() == Some(&profile);
            let configuration = if active {
                RichText::new(format!("▶ {}", profile.configuration)).strong().color(egui::Color32::LIGHT_BLUE)
            } else {
                RichText::new(&profile.configuration)
            };
            ui.label(configuration);
            ui.label(if active {
                RichText::new(&profile.platform).strong().color(egui::Color32::LIGHT_BLUE)
            } else {
                RichText::new(&profile.platform)
            });
            ui.label(if active {
                RichText::new("▶").strong().color(egui::Color32::LIGHT_BLUE)
            } else {
                RichText::new("")
            });
            ui.label(status.map_or("-", |status| {
                if status.database_exists {
                    i18n::t(model.lang, Key::Yes)
                } else {
                    i18n::t(model.lang, Key::NoDatabase)
                }
            }));
            ui.label(status.map(|status| status.entries.to_string()).unwrap_or_else(|| "-".into()));
            ui.label(status.map(|status| format!("{}/{}", status.covered, status.total)).unwrap_or_else(|| "-".into()));
            ui.label(status.map(|status| status.stale.to_string()).unwrap_or_else(|| "-".into()));
            ui.label(status.and_then(|status| status.updated_at.as_deref()).unwrap_or("-"));
            let response = ui
                .add_enabled(model.can_switch() && !active, egui::Button::new(i18n::t(model.lang, Key::Switch)))
                .on_hover_text(i18n::t(model.lang, Key::SwitchTip));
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
    ui.heading(i18n::t(model.lang, Key::Diagnostics));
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
    ui.heading(i18n::t(model.lang, Key::Log));
    ui.checkbox(&mut model.auto_follow, i18n::t(model.lang, Key::AutoFollow));
    egui::ScrollArea::vertical().id_salt("operation-log").stick_to_bottom(model.auto_follow).show(ui, |ui| {
        for line in &model.logs {
            ui.monospace(line.render(model.lang));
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
        model.status =
            crate::app::UiStatus::CannotOpen { file: file.display().to_string(), error: format!("{error:#}") };
    }
}

fn confirmation(model: &mut Model, context: &Context) {
    let Some(pending) = model.confirmation.clone() else {
        return;
    };
    let mut confirm = false;
    let mut cancel = false;
    let title = if matches!(pending, PendingConfirm::Clean) {
        i18n::t(model.lang, Key::CleanConfirmation)
    } else {
        i18n::t(model.lang, Key::OverwriteConfirmation)
    };
    egui::Window::new(title).collapsible(false).show(context, |ui| {
        if matches!(pending, PendingConfirm::Clean) {
            ui.label(i18n::t(model.lang, Key::CleanQuestion));
        } else {
            ui.label(i18n::t(model.lang, Key::ChangedElsewhere));
            ui.label(i18n::t(model.lang, Key::OverwriteQuestion));
        }
        ui.horizontal(|ui| {
            let clean = matches!(pending, PendingConfirm::Clean);
            let confirm_response = ui
                .button(i18n::t(model.lang, if clean { Key::Clean } else { Key::Overwrite }))
                .on_hover_text(i18n::t(model.lang, if clean { Key::CleanTip } else { Key::OverwriteTip }));
            confirm = confirm_response.clicked();
            cancel = ui
                .button(i18n::t(model.lang, Key::Cancel))
                .on_hover_text(i18n::t(model.lang, Key::CancelTip))
                .clicked();
        });
    });
    if confirm {
        model.confirm();
    } else if cancel {
        model.dismiss_confirmation();
    }
}

fn help(model: &mut Model, ui: &mut egui::Ui) {
    let response = egui::CollapsingHeader::new(i18n::t(model.lang, Key::Help))
        .id_salt("how-to-use")
        .default_open(!model.seen_help)
        .show(ui, |ui| {
            for key in [Key::HelpOne, Key::HelpTwo, Key::HelpThree, Key::HelpFour] {
                ui.label(i18n::t(model.lang, key));
            }
        });
    response.header_response.clone().on_hover_text(i18n::t(model.lang, Key::HelpTip));
    if response.header_response.clicked() && !model.seen_help {
        model.mark_help_seen();
    }
}

fn table_heading(ui: &mut egui::Ui, lang: Lang, heading: Key, tooltip: Key) {
    ui.strong(i18n::t(lang, heading)).on_hover_text(i18n::t(lang, tooltip));
}
