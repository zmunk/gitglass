use std::{collections::HashMap, fs, io, num::NonZeroU16, path::PathBuf};

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::style::Color;
use serde::{Deserialize, Deserializer};

pub type Key = (KeyCode, KeyModifiers);

pub const BUILTINS: &[(&str, &str)] = &[
    ("q", "quit"),
    ("j", "move down"),
    ("k", "move up"),
    ("ctrl-d", "half page down"),
    ("ctrl-u", "half page up"),
    ("?", "toggle keybinding help"),
];

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBinding {
    key: String,
    command: String,
    description: Option<String>,
    success_message: Option<String>,
    #[serde(default)]
    exit_messages: HashMap<String, String>,
    #[serde(default = "default_true")]
    suspend: bool,
    #[serde(default)]
    leave_alternate_screen: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeybindingsSection {
    #[serde(default)]
    inline: bool,
    #[serde(default)]
    inline_max_height: Option<NonZeroU16>,
    #[serde(default, deserialize_with = "deserialize_optional_color")]
    hint_background: Option<Color>,
    #[serde(default)]
    keybindings: Vec<RawBinding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultCommand {
    Status,
    Log,
    Branch,
}

impl DefaultCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Log => "log",
            Self::Branch => "branch",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiffConfig {
    #[serde(deserialize_with = "deserialize_color")]
    pub removed_color: Color,
    #[serde(deserialize_with = "deserialize_optional_color")]
    pub line_number_color: Option<Color>,
}

impl Default for DiffConfig {
    fn default() -> Self {
        Self {
            removed_color: Color::Red,
            line_number_color: None,
        }
    }
}

fn deserialize_optional_color<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Color>, D::Error> {
    deserialize_color(deserializer).map(Some)
}

fn deserialize_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
    let value = String::deserialize(deserializer)?;
    value.parse().map_err(|_| {
        serde::de::Error::custom(format!(
            "Invalid color {value:?}; expected a named color or #RRGGBB"
        ))
    })
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    default_command: Option<DefaultCommand>,
    #[serde(default)]
    status: KeybindingsSection,
    #[serde(default)]
    log: KeybindingsSection,
    #[serde(default)]
    branch: KeybindingsSection,
    #[serde(default)]
    diff: DiffConfig,
}

#[derive(Debug)]
pub struct Binding {
    pub key: Key,
    pub command: String,
    pub label: String,
    pub help_text: String,
    pub requires_file: bool,
    pub exit_messages: HashMap<i32, String>,
    pub success_message: Option<String>,
    pub suspend: bool,
    pub leave_alternate_screen: bool,
}

pub fn normalize_key(code: KeyCode, mut modifiers: KeyModifiers) -> Key {
    let code = match code {
        KeyCode::BackTab => {
            modifiers.insert(KeyModifiers::SHIFT);
            KeyCode::Tab
        }
        KeyCode::Char(c) if c.is_ascii_alphabetic() => {
            let c = if modifiers.contains(KeyModifiers::SHIFT) {
                c.to_ascii_uppercase()
            } else {
                c
            };
            modifiers.remove(KeyModifiers::SHIFT);
            KeyCode::Char(c)
        }
        other => other,
    };
    (code, modifiers)
}

pub fn parse_key(value: &str) -> Result<Key, String> {
    let mut rest = value;
    let mut modifiers = KeyModifiers::NONE;
    loop {
        let Some((prefix, suffix)) = rest.split_once('-') else {
            break;
        };
        let modifier = match prefix.to_ascii_lowercase().as_str() {
            "ctrl" => KeyModifiers::CONTROL,
            "alt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => break,
        };
        if modifiers.contains(modifier) {
            return Err(format!("Repeated modifier in key {value:?}"));
        }
        modifiers.insert(modifier);
        rest = suffix;
    }
    let mut chars = rest.chars();
    let first = chars.next();
    let code = if let (Some(c), None) = (first, chars.next()) {
        if c.is_control() || c.is_whitespace() {
            return Err(format!("Use a named key for {value:?}"));
        }
        KeyCode::Char(c)
    } else {
        match rest.to_ascii_lowercase().as_str() {
            "space" => KeyCode::Char(' '),
            "enter" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "backtab" => KeyCode::BackTab,
            "backspace" => KeyCode::Backspace,
            "delete" => KeyCode::Delete,
            "insert" => KeyCode::Insert,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            name => match name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                Some(n @ 1..=24) => KeyCode::F(n),
                _ => return Err(format!("Unsupported key {value:?}")),
            },
        }
    };
    Ok(normalize_key(code, modifiers))
}

pub fn requires_file(command: &str) -> bool {
    requires_variable(command, "FILE")
}

pub fn requires_variable(command: &str, variable: &str) -> bool {
    command.match_indices('$').any(|(index, _)| {
        let rest = &command[index + 1..];
        rest.starts_with(&format!("{{{variable}}}"))
            || rest.strip_prefix(variable).is_some_and(|suffix| {
                !suffix.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            })
    })
}

pub fn parse_config(contents: &str) -> io::Result<Vec<Binding>> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    parse_bindings(config.status.keybindings, BUILTINS)
}

pub const LOG_BUILTINS: &[(&str, &str)] = &[
    ("q", "quit"),
    ("esc", "quit"),
    ("ctrl-c", "quit"),
    ("j", "move down"),
    ("k", "move up"),
    ("down", "move down"),
    ("up", "move up"),
    ("ctrl-d", "half page down"),
    ("ctrl-u", "half page up"),
    ("b", "toggle branches"),
    ("i", "toggle commit info"),
    ("/", "search"),
    ("n", "next search result"),
    ("N", "previous search result"),
];

pub fn parse_log_config(contents: &str) -> io::Result<Vec<Binding>> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    parse_bindings(config.log.keybindings, LOG_BUILTINS)
}

pub const BRANCH_BUILTINS: &[(&str, &str)] = &[
    ("q", "quit"),
    ("esc", "quit"),
    ("ctrl-c", "quit"),
    ("j", "move down"),
    ("k", "move up"),
    ("down", "move down"),
    ("up", "move up"),
    ("ctrl-d", "half page down"),
    ("ctrl-u", "half page up"),
    ("?", "toggle keybinding help"),
    ("space", "switch branch"),
];

pub fn parse_branch_config(contents: &str) -> io::Result<Vec<Binding>> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    parse_bindings(config.branch.keybindings, BRANCH_BUILTINS)
}

pub fn load_branch_bindings() -> io::Result<Vec<Binding>> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(Vec::new());
    };
    parse_branch_config(&contents)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn parse_bindings(
    raw_bindings: Vec<RawBinding>,
    builtins: &[(&str, &str)],
) -> io::Result<Vec<Binding>> {
    let mut occupied = HashMap::new();
    for &(key, description) in builtins {
        occupied.insert(parse_key(key).unwrap(), format!("built-in {description}"));
    }
    let mut bindings = Vec::new();
    let mut errors = Vec::new();
    for raw in raw_bindings {
        let label = match raw.description.as_deref() {
            Some(description) => format!("{} ({description})", raw.key),
            None => raw.key.clone(),
        };
        let key = match parse_key(&raw.key) {
            Ok(key) => key,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        if let Some(previous) = occupied.get(&key) {
            errors.push(format!(
                "Key {:?}: {label} conflicts with {previous}",
                raw.key
            ));
        } else {
            occupied.insert(key, label.clone());
        }
        if raw.command.trim().is_empty() {
            errors.push(format!("{label}: command must not be empty"));
        }
        if raw
            .success_message
            .as_ref()
            .is_some_and(|message| message.trim().is_empty())
        {
            errors.push(format!("{label}: success message must not be empty"));
        }
        let mut exit_messages = HashMap::new();
        for (code, message) in raw.exit_messages {
            match code.parse::<i32>() {
                Ok(code) if (1..=255).contains(&code) => {
                    if message.trim().is_empty() {
                        errors.push(format!(
                            "{label}: exit message for {code} must not be empty"
                        ));
                    }
                    if exit_messages.insert(code, message).is_some() {
                        errors.push(format!("{label}: duplicate exit message for {code}"));
                    }
                }
                _ => errors.push(format!(
                    "{label}: invalid exit code {code:?}; expected 1–255"
                )),
            }
        }
        bindings.push(Binding {
            key,
            help_text: format!(
                "{}  {}",
                raw.key,
                raw.description.as_deref().unwrap_or(&raw.command)
            ),
            requires_file: requires_file(&raw.command),
            command: raw.command,
            exit_messages,
            success_message: raw.success_message,
            suspend: raw.suspend,
            leave_alternate_screen: raw.leave_alternate_screen,
            label,
        });
    }
    if errors.is_empty() {
        Ok(bindings)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            errors.join("\n"),
        ))
    }
}

/// Load keybindings from the global configuration, or none if it is absent.
pub fn load() -> io::Result<Vec<Binding>> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(Vec::new());
    };
    parse_config(&contents)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Load log keybindings from the same global configuration as status.
pub fn load_log_bindings() -> io::Result<Vec<Binding>> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(Vec::new());
    };
    parse_log_config(&contents)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

pub fn parse_diff_config(contents: &str) -> io::Result<DiffConfig> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(config.diff)
}

/// Load diff colors, using defaults when the configuration is absent.
pub fn load_diff_config() -> io::Result<DiffConfig> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(DiffConfig::default());
    };
    parse_diff_config(&contents)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Parse the status hint background, retaining the default when absent.
pub fn parse_status_hint_background(contents: &str) -> io::Result<Color> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(config
        .status
        .hint_background
        .unwrap_or(Color::Rgb(56, 56, 56)))
}

/// Load the status hint background from the global configuration.
pub fn load_status_hint_background() -> io::Result<Color> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(Color::Rgb(56, 56, 56));
    };
    parse_status_hint_background(&contents)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Parse the default presentation mode for a viewer.
pub fn parse_inline_default(contents: &str, command: DefaultCommand) -> io::Result<bool> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(match command {
        DefaultCommand::Status => config.status.inline,
        DefaultCommand::Log => config.log.inline,
        DefaultCommand::Branch => config.branch.inline,
    })
}

/// Load a viewer's inline default; absent settings retain fullscreen mode.
pub fn load_inline_default(command: DefaultCommand) -> io::Result<bool> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(false);
    };
    parse_inline_default(&contents, command)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Parse a viewer's optional maximum inline height, in terminal rows.
pub fn parse_inline_max_height(contents: &str, command: DefaultCommand) -> io::Result<Option<u16>> {
    let config: Config = toml::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(match command {
        DefaultCommand::Status => config.status.inline_max_height,
        DefaultCommand::Log => config.log.inline_max_height,
        DefaultCommand::Branch => config.branch.inline_max_height,
    }
    .map(NonZeroU16::get))
}

/// Load the inline height cap; absent settings use the terminal's full height.
pub fn load_inline_max_height(command: DefaultCommand) -> io::Result<Option<u16>> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(None);
    };
    parse_inline_max_height(&contents, command)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Load the command to run when invoked without arguments.
pub fn load_default_command() -> io::Result<Option<DefaultCommand>> {
    let Some((path, contents)) = load_contents()? else {
        return Ok(None);
    };
    let config: Config = toml::from_str(&contents).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {error}", path.display()),
        )
    })?;
    Ok(config.default_command)
}

/// Read `$XDG_CONFIG_HOME/gitglass/config.toml`, falling back to
/// `~/.config/gitglass/config.toml`.
fn load_contents() -> io::Result<Option<(PathBuf, String)>> {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })
        .ok_or_else(|| {
            io::Error::other("Cannot locate global config: set HOME or XDG_CONFIG_HOME")
        })?;
    let path = root.join("gitglass/config.toml");
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("{}: {error}", path.display()),
            ))
        }
    };
    Ok(Some((path, contents)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_hint_background_accepts_colors_and_defaults() {
        assert_eq!(
            parse_status_hint_background("").unwrap(),
            Color::Rgb(56, 56, 56)
        );
        for (value, expected) in [
            ("#282828", Color::Rgb(40, 40, 40)),
            ("blue", Color::Blue),
            ("reset", Color::Reset),
        ] {
            let contents = format!("[status]\nhint_background = {value:?}");
            assert_eq!(parse_status_hint_background(&contents).unwrap(), expected);
        }
        assert!(parse_status_hint_background("[status]\nhint_background = 'invalid'").is_err());
    }

    #[test]
    fn diff_colors_default_to_red_and_accept_named_and_hex_colors() {
        for contents in ["", "[diff]"] {
            assert_eq!(
                parse_diff_config(contents).unwrap().removed_color,
                Color::Red
            );
        }
        for (value, expected) in [
            ("lightred", Color::LightRed),
            ("#e06c75", Color::Rgb(224, 108, 117)),
        ] {
            let contents = format!("[diff]\nremoved_color = '{value}'");
            assert_eq!(
                parse_diff_config(&contents).unwrap().removed_color,
                expected
            );
            assert!(parse_config(&contents).unwrap().is_empty());
            assert!(parse_log_config(&contents).unwrap().is_empty());
            assert!(parse_branch_config(&contents).unwrap().is_empty());
        }
    }

    #[test]
    fn line_number_colors_are_optional_and_accept_named_and_hex_colors() {
        for contents in ["", "[diff]", "[diff]\nremoved_color = 'magenta'"] {
            assert_eq!(parse_diff_config(contents).unwrap().line_number_color, None);
        }
        for (value, expected) in [
            ("darkgray", Color::DarkGray),
            ("#808090", Color::Rgb(128, 128, 144)),
        ] {
            let contents = format!("[diff]\nline_number_color = '{value}'");
            let config = parse_diff_config(&contents).unwrap();
            assert_eq!(config.line_number_color, Some(expected));
            assert_eq!(config.removed_color, Color::Red);
            assert!(parse_config(&contents).unwrap().is_empty());
            assert!(parse_log_config(&contents).unwrap().is_empty());
            assert!(parse_branch_config(&contents).unwrap().is_empty());
        }
    }

    #[test]
    fn diff_colors_reject_invalid_values_and_unknown_settings() {
        for contents in [
            "[diff]\nremoved_color = 'not-a-color'",
            "[diff]\nremoved_color = '#xyzxyz'",
            "[diff]\nremoved_color = 42",
            "[diff]\nunknown_color = 'red'",
            "[diff]\nline_number_color = 'not-a-color'",
            "[diff]\nline_number_color = '#xyzxyz'",
            "[diff]\nline_number_color = 42",
        ] {
            assert_eq!(
                parse_diff_config(contents).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn branch_bindings_are_independent_and_reserve_builtins() {
        let contents = "[[branch.keybindings]]\nkey = 'y'\ncommand = 'copy \"$BRANCH\"'";
        assert!(parse_config(contents).unwrap().is_empty());
        assert!(parse_log_config(contents).unwrap().is_empty());
        assert_eq!(
            parse_branch_config(contents).unwrap()[0].command,
            "copy \"$BRANCH\""
        );
        for &(key, _) in BRANCH_BUILTINS {
            assert!(parse_branch_config(&format!(
                "[[branch.keybindings]]\nkey = '{key}'\ncommand = 'true'"
            ))
            .is_err());
        }
    }

    #[test]
    fn log_bindings_share_configuration_without_affecting_status() {
        let contents = r#"
[[status.keybindings]]
key = "y"
command = 'copy "$FILE"'
[[log.keybindings]]
key = "y"
command = 'copy "$HASH"'
description = "Copy commit hash"
success_message = "Commit hash copied"
"#;
        assert_eq!(parse_config(contents).unwrap()[0].command, "copy \"$FILE\"");
        let bindings = parse_log_config(contents).unwrap();
        assert_eq!(bindings[0].key, parse_key("y").unwrap());
        assert_eq!(bindings[0].command, "copy \"$HASH\"");
        assert_eq!(
            bindings[0].success_message.as_deref(),
            Some("Commit hash copied")
        );
        assert!(toml::from_str::<Config>(contents).is_ok());
    }

    #[test]
    fn log_bindings_reject_conflicts_and_invalid_commands() {
        for key in [
            "q", "b", "i", "j", "up", "esc", "ctrl-c", "/", "n", "N", "shift-n",
        ] {
            let contents = format!("[[log.keybindings]]\nkey = {key:?}\ncommand = 'true'");
            assert!(parse_log_config(&contents).is_err());
        }
        assert!(parse_log_config("[[log.keybindings]]\nkey = 'y'\ncommand = ''").is_err());
        assert!(parse_log_config("[[log.keybindings]]\nkey = 'y'\ncommand = 'true'\n[[log.keybindings]]\nkey = 'y'\ncommand = 'true'").is_err());
        assert!(requires_variable("copy \"${HASH}\"", "HASH"));
        assert!(!requires_variable("copy \"$HASH_SUFFIX\"", "HASH"));
    }

    #[test]
    fn inline_defaults_and_height_caps_are_per_viewer() {
        let viewers = [
            DefaultCommand::Status,
            DefaultCommand::Log,
            DefaultCommand::Branch,
        ];
        for viewer in viewers {
            assert!(!parse_inline_default("", viewer).unwrap());
            assert_eq!(parse_inline_max_height("", viewer).unwrap(), None);
            let contents = format!(
                "[{}]\ninline = true\ninline_max_height = 12",
                viewer.as_str()
            );
            for other in viewers {
                assert_eq!(
                    parse_inline_default(&contents, other).unwrap(),
                    viewer == other
                );
                assert_eq!(
                    parse_inline_max_height(&contents, other).unwrap(),
                    (viewer == other).then_some(12)
                );
            }
            let contents = format!("[{}]\ninline = false", viewer.as_str());
            assert!(!parse_inline_default(&contents, viewer).unwrap());
            for invalid in ["0", "-1", "65536", "1.5", "'12'", "true"] {
                let contents = format!("[{}]\ninline_max_height = {invalid}", viewer.as_str());
                assert!(parse_inline_max_height(&contents, viewer).is_err());
            }
            let contents = format!("[{}]\ninline = 'true'", viewer.as_str());
            assert!(parse_inline_default(&contents, viewer).is_err());
        }
    }

    #[test]
    fn parses_optional_default_command() {
        assert_eq!(toml::from_str::<Config>("").unwrap().default_command, None);
        for (name, expected) in [
            ("status", DefaultCommand::Status),
            ("log", DefaultCommand::Log),
            ("branch", DefaultCommand::Branch),
        ] {
            let contents = format!("default_command = '{name}'\n[status]\n");
            let config: Config = toml::from_str(&contents).unwrap();
            assert_eq!(config.default_command, Some(expected));
            assert_eq!(expected.as_str(), name);
            assert!(parse_config(&contents).unwrap().is_empty());
        }
        for value in ["'diff'", "'unknown'", "''", "'status --help'", "123"] {
            assert!(parse_config(&format!("default_command = {value}")).is_err());
        }
    }

    #[test]
    fn file_reference_is_lexical_and_has_a_boundary() {
        for command in [
            "echo $FILE",
            "echo ${FILE}",
            "'$FILE'",
            r"\$FILE",
            "$FILE/path",
        ] {
            assert!(requires_file(command), "{command}");
        }
        for command in [
            "git fetch",
            "$FILENAME",
            "$FILE_SUFFIX",
            "${FILE:-fallback}",
            "${FILENAME}",
        ] {
            assert!(!requires_file(command), "{command}");
        }
    }

    #[test]
    fn parses_commands_and_descriptions() {
        let bindings = parse_config(
            "[status]\n[[status.keybindings]]\nkey='e'\ncommand='nvim \"$FILE\"'\ndescription='Edit'",
        )
        .unwrap();
        assert_eq!(bindings[0].command, "nvim \"$FILE\"");
        assert!(bindings[0].requires_file);
        assert_eq!(bindings[0].label, "e (Edit)");
        assert!(parse_config("").unwrap().is_empty());
    }

    #[test]
    fn parses_per_binding_exit_messages() {
        let bindings = parse_config(
            "[status]\n[[status.keybindings]]\nkey='s'\ncommand='exit 10'\nexit_messages = { '10' = 'Partially staged', '11' = 'Fully staged' }\n[[status.keybindings]]\nkey='e'\ncommand='true'",
        ).unwrap();
        assert_eq!(bindings[0].exit_messages[&10], "Partially staged");
        assert_eq!(bindings[0].exit_messages[&11], "Fully staged");
        assert!(bindings[1].exit_messages.is_empty());
    }

    #[test]
    fn parses_optional_success_message() {
        let bindings = parse_config(
            "[status]\n[[status.keybindings]]\nkey='s'\ncommand='true'\nsuccess_message='Staged'\n[[status.keybindings]]\nkey='e'\ncommand='true'",
        )
        .unwrap();
        assert_eq!(bindings[0].success_message.as_deref(), Some("Staged"));
        assert!(bindings[1].success_message.is_none());
        for message in ["", "   "] {
            let config =
                format!("[status]\n[[status.keybindings]]\nkey='s'\ncommand='true'\nsuccess_message='{message}'");
            assert!(parse_config(&config).is_err());
        }
    }

    #[test]
    fn rejects_invalid_exit_messages() {
        for mapping in [
            "{ '0' = 'Success' }",
            "{ '-1' = 'Invalid' }",
            "{ '256' = 'Invalid' }",
            "{ 'oops' = 'Invalid' }",
            "{ '10' = '   ' }",
            "{ '10' = 'One', '010' = 'Two' }",
        ] {
            let config =
                format!("[status]\n[[status.keybindings]]\nkey='s'\ncommand='true'\nexit_messages = {mapping}");
            assert!(parse_config(&config).is_err(), "{mapping}");
        }
    }

    #[test]
    fn rejects_invalid_config_and_conflicts() {
        for contents in [
            "not toml",
            "[[status.keybindings]]\nkey='e'",
            "[[status.keybindings]]\nkey='e'\ncommand=' '",
            "[[status.keybindings]]\nkey='ctrl-nope'\ncommand='true'",
            "[[status.keybindings]]\nkey='q'\ncommand='true'",
            "[[status.keybindings]]\nkey='e'\ncommand='true'\n[[status.keybindings]]\nkey='e'\ncommand='false'",
            "[[status.keybindings]]\nkey='E'\ncommand='true'\n[[status.keybindings]]\nkey='shift-e'\ncommand='false'",
        ] {
            assert!(parse_config(contents).is_err(), "{contents}");
        }
        let error = parse_config(
            "[[status.keybindings]]\nkey='q'\ncommand='true'\ndescription='Custom quit'",
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("Custom quit") && error.contains("built-in quit"));
    }

    #[test]
    fn all_help_and_navigation_keys_are_reserved() {
        for &(key, description) in BUILTINS {
            let error = parse_config(&format!(
                "[[status.keybindings]]\nkey='{key}'\ncommand='true'"
            ))
            .unwrap_err()
            .to_string();
            assert!(
                error.contains(&format!("built-in {description}")),
                "{error}"
            );
        }
    }

    #[test]
    fn page_keys_are_available_for_custom_commands() {
        let bindings = parse_config(
            "[[status.keybindings]]\nkey='pageup'\ncommand='true'\n[[status.keybindings]]\nkey='pagedown'\ncommand='true'",
        )
        .unwrap();
        assert_eq!(bindings.len(), 2);
    }

    #[test]
    fn keys_normalize_consistently() {
        assert_eq!(parse_key("shift-e"), parse_key("E"));
        assert_eq!(parse_key("backtab"), parse_key("shift-tab"));
        assert_ne!(parse_key("ctrl-j"), parse_key("j"));
        assert_eq!(
            parse_key("ctrl--").unwrap(),
            (KeyCode::Char('-'), KeyModifiers::CONTROL)
        );
        assert!(parse_key("f24").is_ok());
        assert!(parse_key("f25").is_err());
    }
}
