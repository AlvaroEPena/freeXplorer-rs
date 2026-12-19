//! What the window remembers between runs: light or dark, and the mount options.
//!
//! "Allow writing" is on purpose not among them. It starts off every time, so a drive is never
//! written to just because it was last time.

use std::path::PathBuf;

use crate::model::MountChoices;

fn file() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.map(|b| b.join("freeXplorer-rs").join("settings.json"))
}

/// Everything that is kept. A missing entry means nothing was ever saved for it, which is not the
/// same as saved empty: an empty owner is something the person chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    pub dark: Option<bool>,
    pub try_out: Option<bool>,
    pub changes_file: Option<String>,
    pub cut_names: Option<bool>,
    pub mount_point: Option<String>,
    pub owner: Option<String>,
    pub group: Option<String>,
    pub mask: Option<String>,
}

pub fn load() -> Saved {
    file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| parse(&text))
        .unwrap_or_default()
}

/// It just won't be remembered if this can't be written.
fn store(saved: &Saved) {
    if let Some(path) = file() {
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        // written beside it and then moved, so a crash never leaves half a file behind
        let temporary = path.with_extension("json.tmp");
        if std::fs::write(&temporary, render(saved)).is_ok() && std::fs::rename(&temporary, &path).is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
    }
}

pub fn saved_dark() -> Option<bool> {
    load().dark
}

pub fn save_dark(dark: bool) {
    let mut saved = load();
    saved.dark = Some(dark);
    store(&saved);
}

/// Keeps the mount options for the next run.
pub fn save_mount(choices: &MountChoices) {
    let mut saved = load();
    saved.try_out = Some(choices.try_out);
    saved.changes_file = Some(choices.changes_file.clone());
    saved.cut_names = Some(choices.cut_names);
    saved.mount_point = Some(choices.mount_point.clone());
    saved.owner = Some(choices.owner.clone());
    saved.group = Some(choices.group.clone());
    saved.mask = Some(choices.mask.clone());
    store(&saved);
}

/// Puts what was kept into the choices, which start as the usual ones.
pub fn restore_mount(choices: &mut MountChoices) {
    apply(&load(), choices);
}

fn apply(saved: &Saved, choices: &mut MountChoices) {
    if let Some(value) = saved.try_out {
        choices.try_out = value;
    }
    if let Some(value) = &saved.changes_file {
        choices.changes_file = value.clone();
    }
    if let Some(value) = saved.cut_names {
        choices.cut_names = value;
    }
    if let Some(value) = &saved.mount_point {
        choices.mount_point = value.clone();
    }
    if let Some(value) = &saved.owner {
        choices.owner = value.clone();
    }
    if let Some(value) = &saved.group {
        choices.group = value.clone();
    }
    if let Some(value) = &saved.mask {
        choices.mask = value.clone();
    }
}

// ---- the file: one flat JSON object, read without a library ----

pub(crate) fn render(saved: &Saved) -> String {
    let mut lines = Vec::new();
    let mut flag = |name: &str, value: Option<bool>| {
        if let Some(value) = value {
            lines.push(format!("  \"{name}\": {value}"));
        }
    };
    flag("dark", saved.dark);
    flag("try_out", saved.try_out);
    flag("cut_names", saved.cut_names);
    let mut text = |name: &str, value: &Option<String>| {
        if let Some(value) = value {
            lines.push(format!("  \"{name}\": \"{}\"", escape(value)));
        }
    };
    text("changes_file", &saved.changes_file);
    text("mount_point", &saved.mount_point);
    text("owner", &saved.owner);
    text("group", &saved.group);
    text("mask", &saved.mask);
    if lines.is_empty() {
        "{}\n".into()
    } else {
        format!("{{\n{}\n}}\n", lines.join(",\n"))
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[derive(Debug, PartialEq)]
enum Value {
    Bool(bool),
    Text(String),
    /// numbers, null: not used for anything here
    Other,
}

/// Anything it can't make sense of gives the usual choices, which is also what a first run gets.
pub(crate) fn parse(text: &str) -> Saved {
    let Some(entries) = parse_object(text) else {
        return Saved::default();
    };
    let mut saved = Saved::default();
    for (key, value) in entries {
        match (key.as_str(), value) {
            ("dark", Value::Bool(v)) => saved.dark = Some(v),
            ("try_out", Value::Bool(v)) => saved.try_out = Some(v),
            ("cut_names", Value::Bool(v)) => saved.cut_names = Some(v),
            ("changes_file", Value::Text(v)) => saved.changes_file = Some(v),
            ("mount_point", Value::Text(v)) => saved.mount_point = Some(v),
            ("owner", Value::Text(v)) => saved.owner = Some(v),
            ("group", Value::Text(v)) => saved.group = Some(v),
            ("mask", Value::Text(v)) => saved.mask = Some(v),
            _ => {}
        }
    }
    saved
}

fn parse_object(text: &str) -> Option<Vec<(String, Value)>> {
    let mut chars = text.chars().peekable();
    skip_space(&mut chars);
    if chars.next()? != '{' {
        return None;
    }
    let mut entries = Vec::new();
    loop {
        skip_space(&mut chars);
        match chars.peek()? {
            '}' => return Some(entries),
            ',' if !entries.is_empty() => {
                chars.next();
                skip_space(&mut chars);
            }
            _ => {}
        }
        let key = parse_string(&mut chars)?;
        skip_space(&mut chars);
        if chars.next()? != ':' {
            return None;
        }
        skip_space(&mut chars);
        let value = match chars.peek()? {
            '"' => Value::Text(parse_string(&mut chars)?),
            _ => {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c == ',' || c == '}' || c.is_whitespace() {
                        break;
                    }
                    word.push(c);
                    chars.next();
                }
                match word.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Other,
                    w if w.parse::<f64>().is_ok() => Value::Other,
                    _ => return None,
                }
            }
        };
        entries.push((key, value));
    }
}

fn skip_space(chars: &mut std::iter::Peekable<std::str::Chars>) {
    while chars.peek().is_some_and(|c| c.is_whitespace()) {
        chars.next();
    }
}

fn parse_string(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<String> {
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let mut unit = hex4(chars)?;
                    // a character outside the first plane comes as two halves
                    if (0xD800..0xDC00).contains(&unit) {
                        if chars.next()? != '\\' || chars.next()? != 'u' {
                            return None;
                        }
                        let low = hex4(chars)?;
                        if !(0xDC00..0xE000).contains(&low) {
                            return None;
                        }
                        unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                    }
                    out.push(char::from_u32(unit)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

fn hex4(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<u32> {
    let mut value = 0u32;
    for _ in 0..4 {
        value = value * 16 + chars.next()?.to_digit(16)?;
    }
    Some(value)
}

/// What the system is set to, for the first start.
pub fn system_prefers_dark() -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ])
            .creation_flags_hidden()
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("0x0"))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
trait HiddenWindow {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl HiddenWindow for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_file_the_old_version_wrote() {
        assert_eq!(parse("{ \"dark\": true }").dark, Some(true));
        assert_eq!(parse("{\"dark\":false}").dark, Some(false));
        assert_eq!(parse("{ \"dark\": 3 }").dark, None);
        assert_eq!(parse("nothing"), Saved::default());
        assert_eq!(parse(""), Saved::default());
    }

    #[test]
    fn what_was_saved_comes_back_exactly() {
        let saved = Saved {
            dark: Some(true),
            try_out: Some(true),
            changes_file: Some("C:\\Users\\Pat\\try \"out\".fxdiff".into()),
            cut_names: Some(true),
            mount_point: Some("/mnt/xbox é ✓".into()),
            owner: Some(String::new()),
            group: Some("1000".into()),
            mask: Some("022".into()),
        };
        assert_eq!(parse(&render(&saved)), saved);
        // line breaks and other control characters survive as well
        let odd = Saved {
            mount_point: Some("a\nb\tc\u{1}d".into()),
            ..Saved::default()
        };
        assert_eq!(parse(&render(&odd)), odd);
        assert_eq!(parse(&render(&Saved::default())), Saved::default());
    }

    #[test]
    fn an_empty_choice_is_not_the_same_as_none_made() {
        let text = render(&Saved {
            owner: Some(String::new()),
            ..Saved::default()
        });
        assert_eq!(parse(&text).owner, Some(String::new()));
        assert_eq!(parse("{ \"dark\": true }").owner, None);
    }

    #[test]
    fn unknown_entries_and_other_json_are_skipped() {
        let saved = parse(
            "{ \"future\": 12, \"gone\": null, \"cut_names\": true, \"mask\": \"\\u0030\\u0037\\u0037\", \"x\": \"y\" }",
        );
        assert_eq!(saved.cut_names, Some(true));
        assert_eq!(saved.mask.as_deref(), Some("077"));
        // a character outside the first plane, written as two halves
        assert_eq!(
            parse("{ \"owner\": \"\\ud83d\\ude00\" }").owner.as_deref(),
            Some("\u{1F600}")
        );
    }

    #[test]
    fn a_damaged_file_gives_the_usual_choices() {
        for text in [
            "{ \"dark\": tru",
            "{ \"dark\" true }",
            "{ \"mask\": \"022 }",
            "[1, 2]",
            "{ \"a\": \"\\q\" }",
        ] {
            assert_eq!(parse(text), Saved::default(), "{text}");
        }
    }

    #[test]
    fn saved_choices_are_put_into_the_mount_choices() {
        let mut choices = MountChoices {
            owner: "1000".into(),
            group: "1000".into(),
            ..MountChoices::default()
        };
        let saved = Saved {
            try_out: Some(true),
            changes_file: Some("/tmp/a.fxdiff".into()),
            cut_names: Some(true),
            mount_point: Some("/mnt/xbox".into()),
            owner: Some(String::new()),
            mask: Some("077".into()),
            ..Saved::default()
        };
        apply(&saved, &mut choices);
        assert!(choices.try_out && choices.cut_names);
        assert_eq!(choices.changes_file, "/tmp/a.fxdiff");
        assert_eq!(choices.mount_point, "/mnt/xbox");
        assert_eq!(choices.mask, "077");
        // cleared on purpose, so the sudo user is not put back
        assert_eq!(choices.owner, "");
        // nothing saved for the group, so it stays as it started
        assert_eq!(choices.group, "1000");
    }
}
