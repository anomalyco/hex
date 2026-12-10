//! Spoken clock-time formatting for model-tagged `NUMBER` spans.
//!
//! Requires an explicit time marker (`am`/`pm`, `o'clock`, `hours`/`local`/
//! `utc`/`gmt`/timezone) or an unpunctuated preceding time preposition
//! (`"at"`, `"by"`, `"around"`, `"until"`, `"from"`, ...) so bare two-number
//! pairs in prose (`"ten thirteen"`) stay as heard.

use super::int_words;

fn hour(word: &str) -> Option<u128> {
    int_words(&[word.to_owned()]).filter(|hour| (1..=12).contains(hour))
}

/// Formats `words` as `HH:MM` (or `H am`/`pm`) when anchored as a clock time.
pub(super) fn time(words: &[String], time_lead: bool, time_follower: bool) -> Option<String> {
    if words.len() < 2 {
        return None;
    }
    let mut core = words.to_vec();
    let mut ampm = String::new();
    if matches!(
        core.last().map(String::as_str),
        Some("am" | "pm" | "a.m" | "p.m")
    ) {
        ampm = core.pop().unwrap_or_default().replace('.', "");
    } else if core.len() >= 3 {
        let tail = [core[core.len() - 2].as_str(), core[core.len() - 1].as_str()];
        if tail == ["a", "m"] || tail == ["p", "m"] {
            ampm = tail.concat();
            core.truncate(core.len() - 2);
        }
    }
    if core.is_empty() {
        return None;
    }
    let clock_anchor = core.last().is_some_and(|word| {
        matches!(
            word.as_str(),
            "hours" | "local" | "utc" | "gmt" | "est" | "pst" | "cet"
        )
    });
    if clock_anchor {
        core.pop();
    }
    let suffixed = |time: String| {
        if ampm.is_empty() {
            time
        } else {
            format!("{time} {ampm}")
        }
    };
    if core.len() == 2 && core[1] == "o'clock" {
        return hour(&core[0]).map(|hh| suffixed(format!("{hh}:00")));
    }
    if !ampm.is_empty() && core.len() == 1 {
        return hour(&core[0]).map(|hh| format!("{hh} {ampm}"));
    }
    if core.len() >= 2 {
        let explicit_anchor = !ampm.is_empty() || clock_anchor || time_follower;
        if !explicit_anchor && !time_lead {
            return None;
        }
        let split = if core.len() >= 3
            && core[0] == "twenty"
            && matches!(core[1].as_str(), "one" | "two" | "three")
        {
            2
        } else {
            1
        };
        let hh = if ampm.is_empty() {
            int_words(&core[..split]).filter(|hh| *hh <= 23)?
        } else {
            hour(&core[0])?
        };
        if !explicit_anchor && matches!(hh, 19 | 20) {
            return None;
        }
        let rest = &core[split..];
        if rest[0] == "oh" && rest.len() == 2 {
            // "four oh one" stays a digit string unless am or pm says it
            // is a time.
            if ampm.is_empty() {
                return None;
            }
            let mm = int_words(&rest[1..]).filter(|mm| (1..=9).contains(mm))?;
            return Some(format!("{hh}:{mm:02} {ampm}"));
        }
        let explicit_minutes =
            rest.len() == 1 && rest[0].len() == 2 && rest[0].bytes().all(|b| b.is_ascii_digit());
        let mm = int_words(rest).filter(|mm| *mm <= 59 && (explicit_minutes || *mm >= 10))?;
        return Some(suffixed(format!("{hh}:{mm:02}")));
    }
    None
}
