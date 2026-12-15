//! Subtitle credits a speech model invents at the end of a clip (#1141).
//! Models trained on subtitled video (Whisper, Cohere Transcribe) learned
//! that broadcast audio ends with a credit line, and on a trailing pause or
//! breath they can append one nobody said. Whisper in Turkish adds a thanks
//! for watching, or the subtitle editor's credit (#1770), and in Russian it
//! adds "Продолжение следует" or one of the subtitle community's credits.
//! In Norwegian it credits the subtitler Nicolai Winther or AI-Media, or
//! thanks the viewer for watching (#3883).
//! Only a credit at the very end is removed; the same words anywhere else are
//! kept. The thanks is a real sentence too, so a dictation that genuinely ends
//! with it loses it.

/// Credits seen appended to dictations, matched case-insensitively on their
/// letters and digits alone, so punctuation and hyphens may differ. Folding
/// is Unicode-aware, so Cyrillic П and п match; Turkish `İ` and `I` both
/// fold to `i`: lowercasing leaves a combining dot that is dropped, and the
/// dotless `ı` counts as `i`.
const CREDITS: &[&str] = &[
    "Sous-titrage Société Radio-Canada",
    "Sous-titrage ST' 501",
    "Sous-titres réalisés par la communauté d'Amara.org",
    "Sous-titres par la communauté d'Amara.org",
    "Subtitles by the Amara.org community",
    "Untertitel der Amara.org-Community",
    "İzlediğiniz için teşekkür ederim",
    "Altyazı M.K.",
    "Altyazı M.",
    "Продолжение следует",
    "Субтитры сделал DimaTorzok",
    "Субтитры делал DimaTorzok",
    "Субтитры создавались сообществом Amara.org",
    "Редактор субтитров А.Семкин Корректор А.Егорова",
    "Редактор субтитров А.Синецкая Корректор А.Егорова",
    "谢谢观看",
    "謝謝觀看",
    "感谢观看",
    "感謝觀看",
    "谢谢大家收看",
    "謝謝大家收看",
    "感谢收看",
    "感謝收看",
    "字幕由 Amara.org 社区提供",
    "字幕由 Amara.org 社群提供",
    "请不吝点赞 订阅 转发 打赏支持明镜与点点栏目",
    "請不吝點讚 訂閱 轉發 打賞支持明鏡與點點欄目",
    "未完待续",
    "未完待續",
    "优优独播剧场",
    "優優獨播劇場",
    // The longer Norwegian credit comes first so its "Norsk" goes with it.
    "Norsk teksting av Nicolai Winther",
    "Teksting av Nicolai Winther",
    "Tekstet av Nicolai Winther",
    "Undertekster av AI-Media",
    "Takk for at du så på",
];

/// A combining mark such as the dot Turkish lowercasing leaves behind (`İ`
/// becomes `i` + U+0307).
fn is_combining(character: char) -> bool {
    matches!(character, '\u{0300}'..='\u{036F}')
}

/// `text` lowercased and folded so Turkish case and dot rules do not matter.
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|character| !is_combining(*character))
        .map(|character| match character {
            'ı' => 'i',
            other => other,
        })
        .collect()
}

/// Each run of letters or digits in `text`, folded, with its byte offset.
/// Each Han character is its own token so spaceless Chinese credits match
/// regardless of surrounding Chinese text or Pangu spacing.
fn tokens(text: &str) -> Vec<(usize, String)> {
    use crate::transcription::cjk_spacing::is_han;
    let mut out = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if is_han(character) {
            if let Some(begin) = start.take() {
                out.push((begin, fold(&text[begin..index])));
            }
            out.push((index, character.to_string()));
        } else if character.is_alphanumeric() {
            start.get_or_insert(index);
        } else if is_combining(character) && start.is_some() {
            // A mark inside a word never splits the token, so the offsets of
            // the tokens after it stay on the original text.
        } else if let Some(begin) = start.take() {
            out.push((begin, fold(&text[begin..index])));
        }
    }
    if let Some(begin) = start {
        out.push((begin, fold(&text[begin..])));
    }
    out
}

/// How many letter-or-digit runs `text` has.
pub(crate) fn token_count(text: &str) -> usize {
    tokens(text).len()
}

/// `text` without the credits it ends with, and how many letter-or-digit
/// runs were removed; `None` when it ends with none.
pub(crate) fn strip(text: &str) -> Option<(String, usize)> {
    let tokens = tokens(text);
    let credits = CREDITS
        .iter()
        .map(|credit| tokens_of(credit))
        .collect::<Vec<_>>();
    let mut end = tokens.len();
    'credits: loop {
        for credit in &credits {
            let length = credit.len();
            if length <= end
                && tokens[end - length..end]
                    .iter()
                    .map(|(_, token)| token)
                    .eq(credit.iter())
            {
                end -= length;
                continue 'credits;
            }
        }
        break;
    }
    if end == tokens.len() {
        return None;
    }
    let kept = text[..tokens[end].0].trim_end_matches(|character: char| {
        character.is_whitespace()
            || matches!(
                character,
                ',' | ';' | ':' | '-' | '–' | '—' | '，' | '；' | '：' | '、'
            )
    });
    Some((kept.to_string(), tokens.len() - end))
}

fn tokens_of(text: &str) -> Vec<String> {
    tokens(text).into_iter().map(|(_, token)| token).collect()
}

/// Stock phrases Whisper invents for a near-silent clip with no speech in it
/// (#3573): a breath or room noise left after the last pause decodes as
/// "Thank you." or "Okay." With `auto` language the short clip is detected
/// as English even when the dictation is not. Real speech says these too, so
/// they are only dropped as the whole text of a piece the speech detector
/// heard nothing in.
const SILENCE_PHRASES: &[&str] = &[
    "Thank you",
    "Thank you very much",
    "Thank you so much",
    "Thank you for watching",
    "Thanks for watching",
    "Thanks",
    "Okay",
    "OK",
    "Bye",
    "Bye bye",
    "You",
];

/// Whether `text` is nothing but one of the [`SILENCE_PHRASES`], matched on
/// its letters and digits alone, case-insensitively.
pub(crate) fn is_silence_phrase(text: &str) -> bool {
    let tokens = tokens_of(text);
    if tokens.is_empty() {
        return false;
    }
    SILENCE_PHRASES
        .iter()
        .any(|phrase| tokens_of(phrase) == tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_phrases_match_only_as_the_whole_text() {
        assert!(is_silence_phrase(" Thank you."));
        assert!(is_silence_phrase("Okay."));
        assert!(is_silence_phrase("thanks for watching!"));
        assert!(!is_silence_phrase(""));
        assert!(!is_silence_phrase("Okay, let's go."));
        assert!(!is_silence_phrase("Toplantı yarın. Thank you."));
    }

    #[test]
    fn a_trailing_subtitle_credit_is_removed() {
        assert_eq!(
            strip("La réunion est reportée. Sous-titrage Société Radio-Canada"),
            Some(("La réunion est reportée.".into(), 5))
        );
        assert_eq!(
            strip("on se voit demain, sous-titrage société radio canada."),
            Some(("on se voit demain".into(), 5))
        );
        assert_eq!(
            strip("Merci. Sous-titres réalisés par la communauté d'Amara.org"),
            Some(("Merci.".into(), 9))
        );
    }

    #[test]
    fn chinese_subtitle_credits_are_removed_at_the_end_only() {
        assert_eq!(
            strip("会议改到明天。谢谢观看。"),
            Some(("会议改到明天。".into(), 4))
        );
        assert_eq!(
            strip("先把 PR 合并，字幕由Amara.org社区提供"),
            Some(("先把 PR 合并".into(), 9))
        );
        assert_eq!(
            strip("先把 PR 合并。字幕由 Amara.org 社区提供。"),
            Some(("先把 PR 合并。".into(), 9))
        );
        assert_eq!(
            strip("請不吝點讚 訂閱 轉發 打賞支持明鏡與點點欄目"),
            Some((String::new(), 20))
        );
        assert_eq!(strip("谢谢观看我们的产品演示。"), None);
    }

    #[test]
    fn a_credit_alone_leaves_nothing() {
        assert_eq!(
            strip(" Sous-titrage Société Radio-Canada "),
            Some((String::new(), 5))
        );
    }

    #[test]
    fn speech_without_a_trailing_credit_is_kept() {
        assert_eq!(strip("Bonjour à tous."), None);
        assert_eq!(
            strip("Sous-titrage Société Radio-Canada, c'est ce qu'on voit à la fin."),
            None
        );
        assert_eq!(strip("J'écoute Radio-Canada"), None);
        assert_eq!(strip(""), None);
    }

    #[test]
    fn a_turkish_thanks_for_watching_is_removed() {
        assert_eq!(
            strip("Toplantı yarına kaldı. İzlediğiniz için teşekkür ederim."),
            Some(("Toplantı yarına kaldı.".into(), 4))
        );
        // The dotted capital as a plain `I`, and all lowercase.
        assert_eq!(
            strip("Toplantı yarına kaldı. Izlediğiniz için teşekkür ederim"),
            Some(("Toplantı yarına kaldı.".into(), 4))
        );
        assert_eq!(
            strip("Toplantı yarına kaldı. izlediğiniz için teşekkür ederim"),
            Some(("Toplantı yarına kaldı.".into(), 4))
        );
        assert_eq!(
            strip("Toplantı yarına kaldı. İZLEDİĞİNİZ İÇİN TEŞEKKÜR EDERİM"),
            Some(("Toplantı yarına kaldı.".into(), 4))
        );
    }

    #[test]
    fn a_russian_continues_credit_is_removed() {
        assert_eq!(
            strip("Встреча перенесена. Продолжение следует..."),
            Some(("Встреча перенесена.".into(), 2))
        );
        // Unicode lowercasing folds Cyrillic case, with or without the dots.
        assert_eq!(
            strip("Встреча перенесена. ПРОДОЛЖЕНИЕ СЛЕДУЕТ!"),
            Some(("Встреча перенесена.".into(), 2))
        );
        assert_eq!(
            strip("Встреча перенесена. продолжение следует…"),
            Some(("Встреча перенесена.".into(), 2))
        );
        assert_eq!(strip("Продолжение следует..."), Some((String::new(), 2)));
    }

    #[test]
    fn a_russian_subtitle_credit_is_removed() {
        assert_eq!(
            strip("Отчёт готов. Субтитры сделал DimaTorzok"),
            Some(("Отчёт готов.".into(), 3))
        );
        assert_eq!(
            strip("Отчёт готов. субтитры делал dimatorzok"),
            Some(("Отчёт готов.".into(), 3))
        );
        assert_eq!(
            strip("Отчёт готов. Субтитры создавались сообществом Amara.org"),
            Some(("Отчёт готов.".into(), 5))
        );
        assert_eq!(
            strip("Отчёт готов. Редактор субтитров А.Семкин Корректор А.Егорова"),
            Some(("Отчёт готов.".into(), 7))
        );
        assert_eq!(
            strip("Отчёт готов. Редактор субтитров А.Синецкая Корректор А.Егорова"),
            Some(("Отчёт готов.".into(), 7))
        );
        assert_eq!(
            strip("Отчёт готов. СУБТИТРЫ СДЕЛАЛ DIMATORZOK"),
            Some(("Отчёт готов.".into(), 3))
        );
    }

    #[test]
    fn russian_credits_later_in_the_speech_are_kept() {
        // The same words followed by more speech are part of the dictation.
        assert_eq!(strip("Мы решили, что продолжение следует завтра."), None);
        assert_eq!(
            strip("Продолжение следует после перерыва, так что не уходите."),
            None
        );
        assert_eq!(strip("Субтитры сделал DimaTorzok для этого видео."), None);
    }

    #[test]
    fn a_norwegian_subtitle_credit_is_removed() {
        assert_eq!(
            strip("Møtet er flyttet. Teksting av Nicolai Winther"),
            Some(("Møtet er flyttet.".into(), 4))
        );
        assert_eq!(
            strip("Møtet er flyttet. Norsk teksting av Nicolai Winther."),
            Some(("Møtet er flyttet.".into(), 5))
        );
        assert_eq!(
            strip("Møtet er flyttet, tekstet av nicolai winther"),
            Some(("Møtet er flyttet".into(), 4))
        );
        assert_eq!(
            strip("Møtet er flyttet. Undertekster av AI-Media"),
            Some(("Møtet er flyttet.".into(), 4))
        );
        assert_eq!(
            strip("Møtet er flyttet. TAKK FOR AT DU SÅ PÅ!"),
            Some(("Møtet er flyttet.".into(), 6))
        );
        assert_eq!(
            strip("Teksting av Nicolai Winther er ikke noe jeg sa."),
            None
        );
    }

    #[test]
    fn a_truncated_turkish_credit_is_removed() {
        assert_eq!(
            strip("Toplantı yarına kaldı. Altyazı M.K."),
            Some(("Toplantı yarına kaldı.".into(), 3))
        );
        assert_eq!(
            strip("Toplantı yarına kaldı. Altyazı M."),
            Some(("Toplantı yarına kaldı.".into(), 2))
        );
        assert_eq!(
            strip("Toplantı yarına kaldı. ALTYAZI M.K."),
            Some(("Toplantı yarına kaldı.".into(), 3))
        );
    }

    #[test]
    fn the_same_words_mid_sentence_are_kept() {
        assert_eq!(
            strip("İzlediğiniz için teşekkür ederim demek istemedim."),
            None
        );
        assert_eq!(strip("Altyazı M.K. yazısını gördüm ama okumadım."), None);
    }

    #[test]
    fn a_combining_mark_inside_a_word_does_not_split_it() {
        // `İ` written as `I` plus a combining dot, and a decomposed accent:
        // the marks stay inside the word, so tokens and their byte offsets do.
        assert_eq!(token_count("I\u{0307}zledig\u{0306}iniz"), 1);
        assert_eq!(token_count("cafe\u{0301}"), 1);
        assert_eq!(
            strip("cafe\u{0301}. Altyazı M.K."),
            Some(("cafe\u{0301}.".into(), 3))
        );
    }

    #[test]
    fn counts_letter_and_digit_runs() {
        assert_eq!(token_count("Radio-Canada."), 2);
        assert_eq!(token_count("d'Amara.org"), 3);
        assert_eq!(token_count("İzlediğiniz için teşekkür ederim"), 4);
        assert_eq!(token_count("Altyazı M.K."), 3);
        assert_eq!(token_count(" , "), 0);
    }
}
