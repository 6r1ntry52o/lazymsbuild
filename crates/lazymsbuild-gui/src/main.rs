#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod i18n;
mod ui;

use std::path::PathBuf;

use clap::Parser;

#[cfg(not(test))]
use {app::Model, lazymsbuild_core::workspace::OpenOptions};

#[derive(Clone, Debug, Parser, PartialEq, Eq)]
#[command(name = "lazymsbuild-gui", about = "A GUI for lazymsbuild")]
struct Cli {
    /// Directory from which to find the solution.
    #[arg(short = 'C', default_value = ".")]
    directory: PathBuf,
    /// Solution (.sln or .slnx) to open.
    #[arg(long)]
    solution: Option<PathBuf>,
}

impl Cli {
    #[cfg(not(test))]
    fn options(&self) -> OpenOptions {
        OpenOptions { start: self.directory.clone(), solution: self.solution.clone(), ..OpenOptions::default() }
    }
}

#[cfg(not(test))]
fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let model = Model::open(cli.options());
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1100.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "lazymsbuild",
        options,
        Box::new(|cc| {
            ui::install_fonts(&cc.egui_ctx);
            Ok(Box::new(model.start(cc.egui_ctx.clone())))
        }),
    )
    .map_err(|error| anyhow::anyhow!("cannot start the window: {error}"))?;
    Ok(())
}

#[cfg(test)]
fn main() {}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::Cli;

    #[test]
    fn defaults_to_current_directory() {
        let cli = Cli::try_parse_from(["lazymsbuild-gui"]).unwrap();
        assert_eq!(cli.directory.to_string_lossy(), ".");
        assert_eq!(cli.solution, None);
    }

    #[test]
    fn parses_directory_and_solution() {
        let cli =
            Cli::try_parse_from(["lazymsbuild-gui", "-C", r"C:\src\repo", "--solution", r"nested\Demo.sln"]).unwrap();
        assert_eq!(cli.directory.to_string_lossy(), r"C:\src\repo");
        assert_eq!(cli.solution.as_deref().unwrap().to_string_lossy(), "nested\\Demo.sln");
    }
}
