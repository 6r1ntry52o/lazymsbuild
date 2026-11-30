use std::path::Path;
#[cfg(not(test))]
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

impl Lang {
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Root,
    Solution,
    Configurations,
    Diagnostics,
    Log,
    AutoFollow,
    Configuration,
    Platform,
    Current,
    Database,
    Entries,
    Coverage,
    Stale,
    Updated,
    Build,
    Rebuild,
    Clean,
    Sync,
    Refresh,
    Cancel,
    Cancelling,
    Switch,
    Open,
    Overwrite,
    ChooseSolution,
    LastUsed,
    CleanConfirmation,
    CleanQuestion,
    OverwriteConfirmation,
    ChangedElsewhere,
    OverwriteQuestion,
    #[allow(dead_code)]
    Ready,
    StatusRefreshed,
    RefreshFailed,
    CannotSwitch,
    Published,
    NoDatabaseSync,
    NoDatabaseRebuild,
    RestartClangd,
    ClangdUpdateFailed,
    OperationFailed,
    OperationResult,
    CannotOpen,
    LogPath,
    StatusGuidance,
    Yes,
    NoDatabase,
    Help,
    HelpOne,
    HelpTwo,
    HelpThree,
    HelpFour,
    BuildTip,
    RebuildTip,
    CleanTip,
    SyncTip,
    RefreshTip,
    SwitchTip,
    EntriesTip,
    CoverageTip,
    StaleTip,
    UpdatedTip,
    ConfigurationTip,
    PlatformTip,
    CurrentTip,
    DatabaseTip,
    CancelTip,
    OpenTip,
    OverwriteTip,
    SettingsSaveFailed,
    LanguageTip,
    SolutionChoiceTip,
    HelpTip,
}

#[cfg(test)]
pub const ALL_KEYS: &[Key] = &[
    Key::Root,
    Key::Solution,
    Key::Configurations,
    Key::Diagnostics,
    Key::Log,
    Key::AutoFollow,
    Key::Configuration,
    Key::Platform,
    Key::Current,
    Key::Database,
    Key::Entries,
    Key::Coverage,
    Key::Stale,
    Key::Updated,
    Key::Build,
    Key::Rebuild,
    Key::Clean,
    Key::Sync,
    Key::Refresh,
    Key::Cancel,
    Key::Cancelling,
    Key::Switch,
    Key::Open,
    Key::Overwrite,
    Key::ChooseSolution,
    Key::LastUsed,
    Key::CleanConfirmation,
    Key::CleanQuestion,
    Key::OverwriteConfirmation,
    Key::ChangedElsewhere,
    Key::OverwriteQuestion,
    Key::Ready,
    Key::StatusRefreshed,
    Key::RefreshFailed,
    Key::CannotSwitch,
    Key::Published,
    Key::NoDatabaseSync,
    Key::NoDatabaseRebuild,
    Key::RestartClangd,
    Key::ClangdUpdateFailed,
    Key::OperationFailed,
    Key::OperationResult,
    Key::CannotOpen,
    Key::LogPath,
    Key::StatusGuidance,
    Key::Yes,
    Key::NoDatabase,
    Key::Help,
    Key::HelpOne,
    Key::HelpTwo,
    Key::HelpThree,
    Key::HelpFour,
    Key::BuildTip,
    Key::RebuildTip,
    Key::CleanTip,
    Key::SyncTip,
    Key::RefreshTip,
    Key::SwitchTip,
    Key::EntriesTip,
    Key::CoverageTip,
    Key::StaleTip,
    Key::UpdatedTip,
    Key::ConfigurationTip,
    Key::PlatformTip,
    Key::CurrentTip,
    Key::DatabaseTip,
    Key::CancelTip,
    Key::OpenTip,
    Key::OverwriteTip,
    Key::SettingsSaveFailed,
    Key::LanguageTip,
    Key::SolutionChoiceTip,
    Key::HelpTip,
];

pub const fn t(lang: Lang, key: Key) -> &'static str {
    let (en, ja) = match key {
        Key::Root => ("Root", "リポジトリ"),
        Key::Solution => ("Solution", "ソリューション"),
        Key::Configurations => ("Configurations", "構成"),
        Key::Diagnostics => ("Diagnostics", "エラーと警告"),
        Key::Log => ("Log", "ログ"),
        Key::AutoFollow => ("Auto-follow", "末尾を追う"),
        Key::Configuration => ("Configuration", "構成"),
        Key::Platform => ("Platform", "プラットフォーム"),
        Key::Current => ("Current", "今"),
        Key::Database => ("DB", "DB"),
        Key::Entries => ("Entries", "項目数"),
        Key::Coverage => ("Coverage", "カバー率"),
        Key::Stale => ("Stale", "古いプロジェクト"),
        Key::Updated => ("Updated", "更新"),
        Key::Build => ("Build", "ビルド"),
        Key::Rebuild => ("Rebuild", "リビルド"),
        Key::Clean => ("Clean", "クリーン"),
        Key::Sync => ("Sync", "同期"),
        Key::Refresh => ("Refresh", "再読み込み"),
        Key::Cancel => ("Cancel", "中止"),
        Key::Cancelling => ("Cancelling…", "中止しています…"),
        Key::Switch => ("Switch", "この構成にする"),
        Key::Open => ("Open", "開く"),
        Key::Overwrite => ("Overwrite", "上書き"),
        Key::ChooseSolution => ("Choose a solution", "ソリューションを選んでください"),
        Key::LastUsed => ("(last used)", "（前回）"),
        Key::CleanConfirmation => ("Clean confirmation", "クリーンの確認"),
        Key::CleanQuestion => ("Clean the solution?", "ソリューションをクリーンしますか？（ビルドの出力を消します）"),
        Key::OverwriteConfirmation => ("Overwrite confirmation", "上書きの確認"),
        Key::ChangedElsewhere => {
            ("The output was changed by another program.", "compile_commands.json は別の道具が書いたものです。")
        }
        Key::OverwriteQuestion => ("Overwrite it with lazymsbuild's database?", "lazymsbuild の DB で上書きしますか？"),
        Key::Ready => ("Ready", "準備できました"),
        Key::StatusRefreshed => ("Status refreshed", "状態を読み直しました"),
        Key::RefreshFailed => ("Refresh failed: {e}", "読み直せませんでした: {e}"),
        Key::CannotSwitch => ("Cannot switch to {p}: {e}", "{p} に切り替えられませんでした: {e}"),
        Key::Published => ("Published {path}", "{path} に書きました"),
        Key::NoDatabaseSync => {
            ("{p} has no database; run Sync", "{p} の DB はまだありません。「同期」で作ってください")
        }
        Key::NoDatabaseRebuild => {
            ("{p} has no database; Rebuild to create it", "{p} の DB はまだありません。「リビルド」で作ってください")
        }
        Key::RestartClangd => (
            "Restart clangd to use this configuration's index",
            "エディタの clangd を再起動すると、この構成で解析します",
        ),
        Key::ClangdUpdateFailed => {
            ("cannot update clangd configuration: {e}", "clangd の設定を書き換えられませんでした: {e}")
        }
        Key::OperationFailed => ("{op} failed: {e}", "{op} に失敗しました: {e}"),
        Key::OperationResult => {
            ("{op} {state}: {n} error(s), {m} warning(s)", "{op}: {state}・エラー {n} 件・警告 {m} 件")
        }
        Key::CannotOpen => ("cannot open {file}: {e}", "{file} を開けませんでした: {e}"),
        Key::LogPath => ("Log: {path}", "ログ: {path}"),
        Key::StatusGuidance => (
            "Choose a configuration and build, or run Sync to create a database.",
            "構成を選んでビルドするか、同期で DB を作ってください",
        ),
        Key::Yes => ("yes", "あり"),
        Key::NoDatabase => ("none (run Sync)", "無し（同期で作る）"),
        Key::Help => ("How to use", "使い方"),
        Key::HelpOne => (
            "In the configuration table, press Switch for the configuration you want to analyze or build (▶ marks the current configuration).",
            "構成の表で、解析・ビルドしたい構成の「この構成にする」を押す（▶ が今の構成）",
        ),
        Key::HelpTwo => (
            "If DB is “none”, press Sync to create it without building. Building also updates the database.",
            "DB が「無し」なら「同期」を押す（ビルドせずに DB を作る）。ビルドしても DB は更新される",
        ),
        Key::HelpThree => (
            "Press Build to list errors and warnings below. Select one to open that line in the editor.",
            "「ビルド」を押すと、エラーと警告が下に並ぶ。押すとエディタでその行を開く",
        ),
        Key::HelpFour => (
            "After changing configuration, restart clangd in the editor (VS Code command: “clangd: Restart language server”).",
            "構成を替えたら、エディタの clangd を再起動する（VS Code はコマンド「clangd: Restart language server」）",
        ),
        Key::BuildTip => (
            "Build the solution with the current configuration and update its database.",
            "今の構成でソリューションをビルドし、DB を更新します",
        ),
        Key::RebuildTip => ("Rebuild everything and recreate the database.", "全部をビルドし直し、DB を作り直します"),
        Key::CleanTip => ("Remove build output.", "ビルドの出力を消します"),
        Key::SyncTip => (
            "Create the database from every project without building.",
            "ビルドせずに、全プロジェクトから DB を作ります",
        ),
        Key::RefreshTip => ("Reload the database status for each configuration.", "構成ごとの DB の状態を読み直します"),
        Key::SwitchTip => ("Make clangd read this configuration's database.", "この構成の DB を clangd に読ませます"),
        Key::EntriesTip => ("The number of compilation commands in the database.", "DB にあるコンパイルのコマンドの数"),
        Key::CoverageTip => (
            "How many sources compiled by this configuration are present in the database.",
            "この構成でコンパイルするソースのうち、DB にあるもの",
        ),
        Key::StaleTip => (
            "Projects whose files changed after the database was created. Sync or build to update them.",
            "DB を作った後にプロジェクトのファイルが変わったもの。同期かビルドで直ります",
        ),
        Key::UpdatedTip => ("The time the database was last written.", "DB を最後に書いた時刻"),
        Key::ConfigurationTip => ("The solution's build configuration.", "ソリューションのビルド構成です"),
        Key::PlatformTip => ("The build platform for this configuration.", "この構成でビルドするプラットフォームです"),
        Key::CurrentTip => ("The configuration currently used by clangd.", "clangd が現在使っている構成です"),
        Key::DatabaseTip => ("Whether this configuration has a database.", "この構成に DB があるかを表します"),
        Key::CancelTip => ("Stop the running operation.", "実行中の操作を中止します"),
        Key::OpenTip => ("Open the selected solution.", "選んだソリューションを開きます"),
        Key::OverwriteTip => (
            "Replace the externally changed file with lazymsbuild's database.",
            "別の道具が変更したファイルを lazymsbuild の DB で上書きします",
        ),
        Key::SettingsSaveFailed => ("cannot save GUI settings: {e}", "GUI の設定を保存できませんでした: {e}"),
        Key::LanguageTip => ("Choose the display language.", "表示の言語を選びます"),
        Key::SolutionChoiceTip => ("Select this solution to open it.", "このソリューションを選びます"),
        Key::HelpTip => {
            ("Show the basic workflow for building and indexing.", "ビルドと索引作成の基本的な流れを表示します")
        }
    };
    match lang {
        Lang::En => en,
        Lang::Ja => ja,
    }
}

pub fn tf(lang: Lang, key: Key, values: &[(&str, &str)]) -> String {
    values.iter().fold(t(lang, key).to_owned(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub lang: Lang,
    pub seen_help: bool,
}

#[cfg(not(test))]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("lazymsbuild").join("gui.json"))
}

pub fn default_lang_from_ui_lang(lang_id: u16) -> Lang {
    if lang_id & 0x03ff == 0x11 { Lang::Ja } else { Lang::En }
}

#[cfg(not(test))]
pub fn system_lang() -> Lang {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    default_lang_from_ui_lang(unsafe { GetUserDefaultUILanguage() })
}

pub fn resolve_lang(saved: Option<Lang>, ui_lang: Lang) -> Lang {
    saved.unwrap_or(ui_lang)
}

pub fn load_settings(path: &Path, ui_lang: Lang) -> Settings {
    let saved = std::fs::read_to_string(path).ok().and_then(|text| parse_settings(&text));
    match saved {
        Some(settings) => Settings { lang: resolve_lang(Some(settings.lang), ui_lang), ..settings },
        None => Settings { lang: resolve_lang(None, ui_lang), seen_help: false },
    }
}

pub fn save_settings(path: &Path, settings: Settings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seen_help = if settings.seen_help { ",\"seen_help\":true" } else { "" };
    std::fs::write(path, format!("{{\"lang\":\"{}\"{seen_help}}}", settings.lang.code()))
}

fn parse_settings(text: &str) -> Option<Settings> {
    let fields = text.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut lang = None;
    let mut seen_help = false;
    let mut seen_help_found = false;
    for field in fields.split(',') {
        let (key, value) = field.trim().split_once(':')?;
        match key.trim() {
            "\"lang\"" if lang.is_none() => {
                lang = Some(match value.trim() {
                    "\"en\"" => Lang::En,
                    "\"ja\"" => Lang::Ja,
                    _ => return None,
                });
            }
            "\"seen_help\"" if !seen_help_found => {
                seen_help_found = true;
                seen_help = match value.trim() {
                    "true" => true,
                    "false" => false,
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    let lang = lang?;
    Some(Settings { lang, seen_help })
}

#[cfg(test)]
mod tests {
    use super::{ALL_KEYS, Key, Lang, default_lang_from_ui_lang, load_settings, resolve_lang, save_settings, t};

    #[test]
    fn every_key_has_nonempty_english_and_japanese_text() {
        for key in ALL_KEYS {
            assert_ne!(t(Lang::En, *key), "");
            assert_ne!(t(Lang::Ja, *key), "");
        }
    }

    #[test]
    fn settings_round_trip_in_a_temporary_directory() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("gui.json");
        save_settings(&path, super::Settings { lang: Lang::Ja, seen_help: true }).unwrap();
        assert_eq!(load_settings(&path, Lang::En), super::Settings { lang: Lang::Ja, seen_help: true });
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{\"lang\":\"ja\",\"seen_help\":true}");
    }

    #[test]
    fn broken_settings_use_the_default() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gui.json");
        std::fs::write(&path, "{ definitely not json").unwrap();
        assert_eq!(load_settings(&path, Lang::Ja), super::Settings { lang: Lang::Ja, seen_help: false });
        std::fs::write(&path, "{\"lang\":\"ja\",broken}").unwrap();
        assert_eq!(load_settings(&path, Lang::Ja), super::Settings { lang: Lang::Ja, seen_help: false });
    }

    #[test]
    fn saved_language_takes_priority_over_the_ui_language() {
        assert_eq!(resolve_lang(Some(Lang::En), Lang::Ja), Lang::En);
        assert_eq!(resolve_lang(None, Lang::Ja), Lang::Ja);
        assert_eq!(default_lang_from_ui_lang(0x0411), Lang::Ja);
        assert_eq!(default_lang_from_ui_lang(0x0409), Lang::En);
        assert_ne!(t(Lang::En, Key::Help), t(Lang::Ja, Key::Help));
    }
}
