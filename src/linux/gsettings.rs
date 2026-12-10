//! The `gsettings` command: GNOME's settings, read and written as GNOME
//! Settings itself would.

use color_eyre::eyre::{Result, WrapErr, eyre};

/// A string as a GVariant literal gsettings parses: single-quoted, with
/// quotes and backslashes escaped.
pub(crate) fn string_text(value: &str) -> String {
    let mut quoted = String::from("'");
    for character in value.chars() {
        if matches!(character, '\'' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

/// The string a GVariant string literal, as gsettings prints it, holds:
/// single- or double-quoted (GNOME double-quotes a string that contains `'`),
/// with backslash escapes. `None` when `text` isn't one.
pub(crate) fn string_value(text: &str) -> Option<String> {
    let text = text.trim();
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut value = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character == quote {
            return None;
        }
        if character != '\\' {
            value.push(character);
            continue;
        }
        let escaped = match characters.next()? {
            'a' => '\u{7}',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\u{b}',
            digits @ ('u' | 'U') => {
                let width = if digits == 'u' { 4 } else { 8 };
                let hex = characters.by_ref().take(width).collect::<String>();
                if hex.len() != width {
                    return None;
                }
                char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
            }
            other => other,
        };
        value.push(escaped);
    }
    Some(value)
}

pub(crate) fn gsettings(arguments: &[&str]) -> Result<String> {
    let output = std::process::Command::new("gsettings")
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .output()
        .wrap_err("could not run gsettings")?;
    if !output.status.success() {
        return Err(eyre!(
            "gsettings {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A GVariant `as` as gsettings prints it: `['a', 'b']` or `@as []`.
pub(crate) fn string_list(text: &str) -> Vec<String> {
    let text = text.trim().trim_start_matches("@as").trim();
    text.trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|item| {
            item.trim()
                .trim_matches(|c| c == '\'' || c == '"')
                .to_owned()
        })
        .filter(|item| !item.is_empty())
        .collect()
}

/// The items (app ids, object paths) never contain quotes or backslashes, so
/// they need no escaping.
pub(crate) fn string_list_text(items: &[&str]) -> String {
    if items.is_empty() {
        return "@as []".into();
    }
    let quoted = items
        .iter()
        .map(|item| format!("'{item}'"))
        .collect::<Vec<_>>();
    format!("[{}]", quoted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gsettings_string_lists_round_trip() {
        assert_eq!(
            string_list("['hex', 'anomaly.hex']"),
            ["hex", "anomaly.hex"]
        );
        assert!(string_list("@as []").is_empty());
        assert_eq!(string_list_text(&["anomaly.hex"]), "['anomaly.hex']");
        assert_eq!(string_list_text(&[]), "@as []");
    }

    #[test]
    fn strings_quote_for_gsettings() {
        assert_eq!(string_text("Hex"), "'Hex'");
        assert_eq!(string_text("it's \\ ok"), "'it\\'s \\\\ ok'");
    }

    /// GNOME prints a string holding `'` in double quotes, so a quoted Hex
    /// path still reads back as the command Hex wrote.
    #[test]
    fn printed_strings_read_back() {
        assert_eq!(
            string_value("'Hex: dictation'").as_deref(),
            Some("Hex: dictation")
        );
        assert_eq!(
            string_value("\"'/home/a b/hex' dictation toggle\"").as_deref(),
            Some("'/home/a b/hex' dictation toggle")
        );
        assert_eq!(string_value("'a\\\\b\\'c'").as_deref(), Some("a\\b'c"));
        assert_eq!(string_value("'caf\\u00e9'").as_deref(), Some("café"));
        for value in ["Hex", "it's \\ ok", "'/home/a b/hex' paste-last"] {
            assert_eq!(string_value(&string_text(value)).as_deref(), Some(value));
        }
        assert_eq!(string_value("@as []"), None);
        assert_eq!(string_value("'a'b'"), None);
    }
}
