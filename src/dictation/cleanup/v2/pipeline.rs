//! Shared live/offline v2 decode path. Evaluation must not approximate shipping.
use super::super::{
    guard::{CleanupGuard, Policy, ProtectedTerms},
    words::Words,
};
use super::{
    decode, post, render,
    runtime::Scored,
    safety::{self, GuardMode},
};
use crate::app_settings::DictationStyle;

pub(super) fn line(
    raw: &str,
    scored: &Scored,
    mode: GuardMode,
    style: Option<DictationStyle>,
    protected: &ProtectedTerms,
    compounds: &post::CompoundVocabulary,
) -> Result<(String, Vec<decode::Action>, usize), String> {
    let words = Words::new(raw);
    let heard: Vec<_> = words.iter().collect();
    if scored.words.len() != heard.len() {
        return Err("the cleanup model answered fewer words than it was given".into());
    }
    let mut tags = decode::tags(&scored.words, &scored.decode);
    let (actions, restored) = match mode {
        GuardMode::Shipped => {
            let restored = decode::protect(
                &words,
                &mut tags,
                &CleanupGuard {
                    policy: Policy::DESKTOP,
                    protected,
                },
            );
            (render::actions_v22(&heard, &tags, &scored.decode), restored)
        }
        GuardMode::Pure => {
            let mut actions: Vec<_> = tags
                .iter()
                .map(|tag| {
                    if tag.action == decode::Action::DeleteOpener && !scored.decode.delete_openers {
                        decode::Action::Keep
                    } else {
                        tag.action
                    }
                })
                .collect();
            let restored =
                safety::enforce(&heard, &mut actions, &vec![false; heard.len()], protected);
            for (tag, action) in tags.iter_mut().zip(&actions) {
                tag.action = *action;
            }
            (actions, restored)
        }
    };
    if mode == GuardMode::Pure {
        return Ok((
            compounds.join(&render::render_pure(raw, &tags, &scored.decode)),
            actions,
            restored,
        ));
    }
    let rendered = compounds.join(&render::render_v22_styled(
        &heard,
        &tags,
        &scored.decode,
        style,
    ));
    let text = if rendered.is_empty() || rendered == heard.join(" ") {
        raw.to_owned()
    } else {
        format!(
            "{}{}{}",
            &raw[..raw.len() - raw.trim_start().len()],
            rendered,
            &raw[raw.trim_end().len()..]
        )
    };
    Ok((text, actions, restored))
}

pub(super) fn finish(text: &str) -> String {
    post::normalize_developer_tokens(&post::align_email_handles(
        &post::normalize_mixed_dot_emails(text),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::decode::{Decode, WordLogits};
    use super::*;

    #[test]
    fn pure_keeps_original_gaps_and_honors_the_opener_switch() {
        let raw = "  So\twe  uh, ship. \t";
        let words = raw.split_whitespace().count();
        let mut scored = Scored {
            words: (0..words)
                .map(|_| WordLogits {
                    action: [20., 0., 0., 0., 0.],
                    punct: [0.; 8],
                    case: [0.; 4],
                    span: [0.; 11],
                })
                .collect(),
            decode: Decode::default(),
        };
        scored.words[0].action = [0., 0., 20., 0., 0.];
        scored.words[2].action = [0., 20., 0., 0., 0.];
        let protected = ProtectedTerms::default();
        let compounds = post::CompoundVocabulary::default();
        assert_eq!(
            line(raw, &scored, GuardMode::Pure, None, &protected, &compounds)
                .unwrap()
                .0,
            "  So\twe  ship. \t"
        );
        scored.decode.delete_openers = true;
        assert_eq!(
            line(raw, &scored, GuardMode::Pure, None, &protected, &compounds)
                .unwrap()
                .0,
            "  we  ship. \t"
        );
        scored.words[0].action = [20., 0., 0., 0., 0.];
        scored.words[2].action = [20., 0., 0., 0., 0.];
        assert_eq!(
            line(raw, &scored, GuardMode::Pure, None, &protected, &compounds)
                .unwrap()
                .0,
            raw
        );
    }
}
