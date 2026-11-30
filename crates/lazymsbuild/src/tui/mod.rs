//! The terminal UI (`lazymsbuild` without a command).

mod app;
mod keys;
mod picker;
mod tree;
#[cfg(test)]
mod ui_tests;
mod view;

use std::io::IsTerminal;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures::StreamExt;
use lazymsbuild_core::{editor, fsutil};
use ratatui::DefaultTerminal;
use tokio::sync::mpsc;

use self::app::{App, EditorRequest};
use crate::cli::Global;

pub async fn run(global: &Global) -> Result<i32> {
    // Without a terminal to ask on, opening reports the solutions and how to name one.
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let choice = if interactive { crate::commands::solution_choice(global)? } else { None };
    let solution = match choice {
        Some(choice) => match picker::run(&choice)? {
            Some(path) => Some(path),
            None => return Ok(0),
        },
        None => global.solution.clone(),
    };
    let workspace = crate::commands::open_solution(global, solution)?;
    let (events_tx, mut events_rx) = mpsc::unbounded_channel();
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let mut app = App::new(workspace, events_tx, done_tx)?;
    // Restores the terminal on panic, too.
    let mut terminal = ratatui::try_init()?;
    let result = event_loop(&mut terminal, &mut app, &mut events_rx, &mut done_rx).await;
    ratatui::restore();
    result.map(|()| 0)
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    events: &mut mpsc::UnboundedReceiver<lazymsbuild_core::engine::Event>,
    done: &mut mpsc::UnboundedReceiver<app::Done>,
) -> Result<()> {
    let mut input = EventStream::new();
    loop {
        terminal.draw(|frame| view::draw(frame, app))?;
        // Redraw often only while something moves (the spinner, the elapsed time).
        let tick = if app.running.is_some() { Duration::from_millis(100) } else { Duration::from_secs(1) };
        tokio::select! {
            event = input.next() => match event {
                // Windows reports key releases too.
                Some(Ok(TermEvent::Key(key))) if key.kind != KeyEventKind::Release => app.on_key(key),
                Some(Ok(_)) => {}
                Some(Err(err)) => return Err(err.into()),
                None => break,
            },
            Some(event) = events.recv() => {
                app.on_event(event);
                // A build can print thousands of lines a second: take what is queued before drawing.
                while let Ok(event) = events.try_recv() {
                    app.on_event(event);
                }
            }
            Some(finished) = done.recv() => app.on_done(finished),
            _ = tokio::time::sleep(tick) => app.on_tick(),
        }
        if let Some(request) = app.editor_request.take() {
            open_editor(terminal, app, &request)?;
        }
        if app.quit {
            break;
        }
    }
    Ok(())
}

/// Opens a location: `%LAZYMSBUILD_EDITOR%` (an editor integration sets it for the terminal it
/// starts lazymsbuild in), else `ui.edit_at_line`, else `$EDITOR`, else `$VISUAL` (the terminal is
/// handed over while it runs), else the default application.
fn open_editor(terminal: &mut DefaultTerminal, app: &mut App, request: &EditorRequest) -> Result<()> {
    let from_env = std::env::var("LAZYMSBUILD_EDITOR").ok().filter(|t| !t.trim().is_empty());
    let template = from_env.as_deref().or(app.ws.config.ui.edit_at_line.as_deref());
    match editor::command(template, &request.file, request.line, request.column) {
        Some(mut command) => {
            ratatui::restore();
            let status = command.status();
            *terminal = ratatui::try_init()?;
            terminal.clear()?;
            match status {
                Ok(status) if status.success() => {}
                Ok(status) => app.notify(format!("the editor exited with {status}"), true),
                Err(err) => app.notify(format!("cannot start the editor: {err}"), true),
            }
        }
        None => match fsutil::open_with_default_app(&request.file) {
            Ok(()) => app.notify(format!("opened {}", request.file.display()), false),
            Err(err) => app.notify(format!("cannot open {}: {err}", request.file.display()), true),
        },
    }
    Ok(())
}
