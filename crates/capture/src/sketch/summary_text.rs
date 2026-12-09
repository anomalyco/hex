//! App-provided text made safe for the summary's single-line header, beside
//! the rest of `sketch`.

/// Longest app-provided name shown in a summary header.
pub(super) const HEADER_CHARS: usize = 200;
/// Longest page address shown in a summary header.
pub(super) const URL_CHARS: usize = 512;

/// An app-provided string on one line, with `[` and `]` escaped so a window title, app name, or
/// page address can't forge the summary's trusted `[hex-annotate …]` header (or the line under
/// it) with a newline, a bracket, or a control character.
pub(super) fn header_value(raw: &str, max: usize) -> String {
    let line: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let squashed = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let escaped = squashed.replace('[', "\\[").replace(']', "\\]");
    if escaped.chars().count() <= max {
        escaped
    } else {
        let cut: String = escaped.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

/// The summary header's target line: the app and window title, or the phone's device and app,
/// with every app-provided part made safe for one line.
pub(super) fn header_target(
    target: &crate::model::TargetInfo,
    device: Option<&crate::model::DeviceInfo>,
) -> String {
    let app = target
        .app
        .as_deref()
        .map(|app| header_value(app, HEADER_CHARS))
        .filter(|app| !app.is_empty());
    let mut out = app.clone().unwrap_or_else(|| "Display".into());
    if let Some(title) = &target.window_title {
        let title = header_value(title, HEADER_CHARS);
        if !title.is_empty() && Some(title.as_str()) != app.as_deref() {
            out.push_str(&format!(" “{title}”"));
        }
    }
    if let Some(device) = device {
        out = header_value(&device.name, HEADER_CHARS);
        if out.is_empty() {
            out = "Display".into();
        }
        if let Some(app) = &device.app {
            out.push_str(&format!(" · {}", header_value(app, HEADER_CHARS)));
            let short = device
                .app_short_version
                .as_deref()
                .filter(|v| !v.is_empty());
            let build = device.app_version.as_deref().filter(|v| !v.is_empty());
            match (short, build) {
                (Some(short), Some(build)) if short != build => {
                    out.push_str(&format!(" {short} ({build})"));
                }
                (Some(short), _) => out.push_str(&format!(" {short}")),
                (None, Some(build)) => out.push_str(&format!(" ({build})")),
                (None, None) => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values_stay_on_one_line_and_escape_brackets() {
        assert_eq!(header_value("a\nb\tc\r\0d", HEADER_CHARS), "a b c d");
        assert_eq!(header_value("  x  ]  [  ", HEADER_CHARS), "x \\] \\[");
        let long = "a".repeat(HEADER_CHARS + 5);
        let cut = header_value(&long, HEADER_CHARS);
        assert_eq!(cut.chars().count(), HEADER_CHARS);
        assert!(cut.ends_with('…'));
    }
}
