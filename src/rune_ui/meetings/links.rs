//! Labs › Links in meeting transcripts: a turn's or summary's Markdown links
//! (`[label](url)` and `[label](<url>)`) drawn as their label, pressable.
//! Only links are read: a turn that starts with `- `, `1.` or `#` is speech,
//! not a list or a heading, so this never goes through `rune_kit::Markdown`.
//! Copy, export and MCP keep the Markdown source.

use std::ops::Range;

use rune::{El, Link, Span};

use super::{Paint, Ui};

/// How a transcript turn or summary shows its Markdown links.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Links {
    /// As written, `[label](url)` and all (the lab is off).
    Source,
    /// As their label in the link colour, not pressable (selection mode,
    /// where pressing the row selects the turn).
    Shown,
    /// As their label, each a link that opens its URL and a Tab stop.
    Pressable,
}

impl Links {
    pub(super) fn for_ui(ui: &Ui) -> Self {
        if crate::labs::Feature::MeetingTranscriptLinks.on(&ui.settings) {
            Self::Pressable
        } else {
            Self::Source
        }
    }

    /// The words a reader sees (and a screen reader reads) for `src`.
    pub(super) fn display(self, src: &str) -> String {
        match self {
            Self::Source => src.to_owned(),
            Self::Shown | Self::Pressable => inline_links(src).0,
        }
    }

    /// `src` as a text element, its links drawn as this says.
    pub(super) fn text(self, p: Paint, src: &str) -> El {
        if self == Self::Source {
            return rune::text(src.to_owned());
        }
        let (display, links) = inline_links(src);
        let spans: Vec<Span> = links
            .iter()
            .map(|(range, _)| {
                Span::new(range.start, range.end)
                    .color(p.accent())
                    .underline(p.accent())
            })
            .collect();
        let mut el = rune::text(display).spans(spans);
        if self == Self::Pressable && !links.is_empty() {
            for (range, url) in links {
                el = el.link(Link::new(range, url.clone()).href(url));
            }
            el = el.on_link(|ui: &mut Ui, url: &str, _: &mut rune::Tx| open(ui, url));
        }
        el
    }
}

/// Opens a transcript link in the browser or mail app. Anything but an
/// `http:`, `https:` or `mailto:` URL is ignored, so a `file:` or custom-scheme
/// link written into a transcript never runs something.
fn open(ui: &mut Ui, url: &str) {
    if !ui.live() || !opens(url) {
        return;
    }
    // `open_url`'s error text names the URL it tried, and event logs never
    // record full URLs, so the error is dropped unformatted: the log line
    // and the banner say only that a transcript link didn't open.
    if crate::desktop::opencode_catalog::open_url(url).is_err() {
        tracing::warn!("could not open a transcript link");
        ui.error = Some(crate::desktop::i18n::tr("Couldn't open").to_owned());
    }
}

/// Whether a transcript link may be opened: `http:`, `https:` or `mailto:`.
fn opens(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    !rest.is_empty()
        && ["http", "https", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

/// `src` with each `[label](url)` or `[label](<url>)` replaced by `label`,
/// and each label's byte range in the result with its URL. Anything that is
/// not a complete link (unbalanced brackets, an empty label or URL, a space
/// in a bare URL) stays as written.
pub(super) fn inline_links(src: &str) -> (String, Vec<(Range<usize>, String)>) {
    let mut display = String::with_capacity(src.len());
    let mut links = Vec::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(found) = src[at..].find('[') {
        let open = at + found;
        match link_at(src, open) {
            Some((label, url, end)) => {
                display.push_str(&src[copied..open]);
                let start = display.len();
                display.push_str(label);
                links.push((start..display.len(), url.to_owned()));
                copied = end;
                at = end;
            }
            None => at = open + 1,
        }
    }
    display.push_str(&src[copied..]);
    (display, links)
}

/// The link whose `[` is at byte `open`: its label, its URL, and the byte
/// just past its `)`.
fn link_at(src: &str, open: usize) -> Option<(&str, &str, usize)> {
    let rest = &src[open + 1..];
    let close = rest.find(['[', ']'])?;
    if rest.as_bytes()[close] != b']' {
        return None;
    }
    let label = &rest[..close];
    if label.trim().is_empty() {
        return None;
    }
    let target = rest[close + 1..].strip_prefix('(')?;
    let (url, used) = if let Some(angled) = target.strip_prefix('<') {
        let end = angled.find(['<', '>', '\n'])?;
        if angled.as_bytes()[end] != b'>' || !angled[end + 1..].starts_with(')') {
            return None;
        }
        // `<`, the URL, `>` and `)`.
        (&angled[..end], end + 3)
    } else {
        let mut depth = 0usize;
        let mut end = None;
        for (index, c) in target.char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(index);
                    break;
                }
                ')' => depth -= 1,
                c if c.is_whitespace() || c.is_control() => return None,
                _ => {}
            }
        }
        let end = end?;
        (&target[..end], end + 1)
    };
    if url.trim().is_empty() {
        return None;
    }
    // `[`, the label, `]`, `(` and the target.
    Some((label, url, open + close + 3 + used))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The display text and each link as its label and URL.
    fn links(src: &str) -> (String, Vec<(String, String)>) {
        let (display, found) = inline_links(src);
        let found = found
            .into_iter()
            .map(|(range, url)| (display[range].to_owned(), url))
            .collect();
        (display, found)
    }

    #[test]
    fn text_without_links_stays_as_written() {
        assert_eq!(links("no links here"), ("no links here".into(), vec![]));
        assert_eq!(links(""), (String::new(), vec![]));
    }

    #[test]
    fn one_link_becomes_its_label() {
        assert_eq!(
            links("let's look at [ticket 317](https://example.com/browse/317) after the call"),
            (
                "let's look at ticket 317 after the call".into(),
                vec![("ticket 317".into(), "https://example.com/browse/317".into())]
            )
        );
    }

    #[test]
    fn two_links_and_the_angled_form() {
        assert_eq!(
            links("see [a](https://a.test/x) and [b c](<https://b.test/a b>)."),
            (
                "see a and b c.".into(),
                vec![
                    ("a".into(), "https://a.test/x".into()),
                    ("b c".into(), "https://b.test/a b".into())
                ]
            )
        );
    }

    #[test]
    fn links_at_the_start_and_the_end() {
        assert_eq!(
            links("[first](https://a.test) middle [last](mailto:x@y.test)"),
            (
                "first middle last".into(),
                vec![
                    ("first".into(), "https://a.test".into()),
                    ("last".into(), "mailto:x@y.test".into())
                ]
            )
        );
    }

    #[test]
    fn balanced_parentheses_stay_in_a_bare_url() {
        assert_eq!(
            links("[wiki](https://w.test/Rust_(language)) ok"),
            (
                "wiki ok".into(),
                vec![("wiki".into(), "https://w.test/Rust_(language)".into())]
            )
        );
    }

    #[test]
    fn incomplete_links_stay_as_written() {
        for src in [
            "[unclosed label(https://a.test)",
            "[label] (https://a.test)",
            "[label](https://a.test",
            "[](https://a.test)",
            "[ ](https://a.test)",
            "[label]()",
            "[label](<>)",
            "[label](https://a.test/a b)",
            "[label](<https://a.test>",
            "a ] stray [ bracket",
            "- [ ] a spoken list item",
            "# heading-like speech",
        ] {
            assert_eq!(links(src), (src.into(), vec![]), "{src}");
        }
    }

    #[test]
    fn an_inner_bracket_starts_the_link_again() {
        assert_eq!(
            links("[[doc](https://a.test)"),
            ("[doc".into(), vec![("doc".into(), "https://a.test".into())])
        );
    }

    #[test]
    fn ranges_are_bytes_in_multibyte_text() {
        let (display, found) = inline_links("дивись [документ](https://a.test) спочатку");
        assert_eq!(display, "дивись документ спочатку");
        assert_eq!(found.len(), 1);
        let (range, url) = &found[0];
        assert_eq!(&display[range.clone()], "документ");
        assert_eq!(range.start, "дивись ".len());
        assert_eq!(url, "https://a.test");
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(opens("https://example.com/doc"));
        assert!(opens("HTTP://example.com"));
        assert!(opens("mailto:someone@example.com"));
        assert!(!opens("file:///etc/passwd"));
        assert!(!opens("javascript:alert(1)"));
        assert!(!opens("hex://settings"));
        assert!(!opens("example.com"));
        assert!(!opens("https:"));
        assert!(!opens("-a https://example.com"));
    }

    #[test]
    fn the_lab_off_keeps_the_source() {
        let src = "see [the doc](https://example.com/doc) first";
        assert_eq!(Links::Source.display(src), src);
        assert_eq!(Links::Shown.display(src), "see the doc first");
        assert_eq!(Links::Pressable.display(src), "see the doc first");
    }
}
