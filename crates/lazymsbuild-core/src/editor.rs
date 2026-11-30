//! Builds commands for opening a source location in an editor.

use std::path::Path;
use std::process::Command;

use crate::{cmdline, fsutil};

pub fn command(template: Option<&str>, file: &Path, line: u32, column: u32) -> Option<Command> {
    let file = file.display().to_string();
    let fill = |arg: &str| {
        arg.replace("{file}", &file).replace("{line}", &line.to_string()).replace("{column}", &column.to_string())
    };
    let (program, args) = match template.map(str::trim).filter(|t| !t.is_empty()) {
        Some(template) => {
            let parts: Vec<String> = cmdline::split_args(template).iter().map(|a| fill(a)).collect();
            let (program, rest) = parts.split_first()?;
            (program.clone(), rest.to_vec())
        }
        None => {
            let editor =
                ["EDITOR", "VISUAL"].iter().find_map(|v| std::env::var(v).ok().filter(|e| !e.trim().is_empty()))?;
            let parts = cmdline::split_args(&editor);
            let (program, base) = parts.split_first()?;
            let mut args = base.to_vec();
            args.extend(at_line_args(program, &file, line, column));
            (program.clone(), args)
        }
    };
    let resolved = if Path::new(&program).components().count() > 1 {
        program.into()
    } else {
        fsutil::which(&program).unwrap_or(program.into())
    };
    let mut command = Command::new(resolved);
    command.args(args);
    Some(command)
}

/// How common editors take "open at a line".
fn at_line_args(program: &str, file: &str, line: u32, column: u32) -> Vec<String> {
    let name = Path::new(program).file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match name.as_str() {
        "nvim" | "vim" | "vi" | "gvim" | "nvim-qt" | "nano" | "micro" | "emacs" | "emacsclient" | "kak" => {
            vec![format!("+{line}"), file.to_string()]
        }
        "code" | "code-insiders" | "codium" | "cursor" => vec!["-g".into(), format!("{file}:{line}:{column}")],
        "subl" | "sublime_text" | "hx" | "helix" | "zed" => vec![format!("{file}:{line}:{column}")],
        "notepad++" => vec![format!("-n{line}"), format!("-c{column}"), file.to_string()],
        _ => vec![file.to_string()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editors_open_at_the_line() {
        assert_eq!(at_line_args(r"C:\Program Files\Neovim\bin\nvim.exe", "a.cpp", 3, 5), ["+3", "a.cpp"]);
        assert_eq!(at_line_args("code", "a.cpp", 3, 5), ["-g", "a.cpp:3:5"]);
        assert_eq!(at_line_args("notepad", "a.cpp", 3, 5), ["a.cpp"]);
    }

    #[test]
    fn templates_fill_placeholders() {
        let command = command(
            Some(r#"myedit --goto "{file}:{line}:{column}""#),
            Path::new(r"C:\src\dir with space\a.cpp"),
            7,
            13,
        )
        .unwrap();
        let args: Vec<String> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["--goto", r"C:\src\dir with space\a.cpp:7:13"]);
    }
}
