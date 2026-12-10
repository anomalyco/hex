//! Labs › Only my languages' row under General › Language.

use super::*;
use crate::transcription::models::TranscriptionModelId;

const TRIGGER: &str = "auto-languages-control-trigger";

fn shows(text: &str, rt: &Runtime<Ui>) -> bool {
    texts(rt).iter().any(|shown| shown == text)
}

#[test]
fn your_languages_shows_only_on_a_limitable_auto_with_the_lab_on() {
    let rt = runtime("auto-languages", true, GOLDEN_SIZE);
    assert!(rt.find("auto-languages").is_some());
    assert!(shows("English, Spanish", &rt));
    assert!(shows("Auto only picks from these", &rt));

    // A language other than Auto, a model with no Auto to limit, and the
    // lab off each hide it.
    let changes: [fn(&mut Ui); 3] = [
        |ui| ui.settings.transcription.language = "en".into(),
        |ui| ui.settings.transcription.model = TranscriptionModelId::ParakeetV2,
        |ui| ui.settings.labs.only_my_languages = false,
    ];
    for change in changes {
        let mut rt = runtime("auto-languages", true, GOLDEN_SIZE);
        change(&mut rt.state);
        rt.invalidate();
        settle(&mut rt);
        assert!(rt.find("auto-languages").is_none());
    }
}

/// Parakeet v3's menu, by name: Bulgarian, Croatian, Czech, Danish, Dutch,
/// English, …
#[test]
fn your_languages_toggles_each_language_and_keeps_the_menu_open() {
    let mut rt = runtime("auto-languages-script", true, GOLDEN_SIZE);
    assert!(shows("Blocks alphabets these languages don't use", &rt));
    tap(&mut rt, TRIGGER);
    assert_eq!(rt.state.open, Some(Menu::Pick("auto-languages")));
    tap(&mut rt, "auto-languages-control-item1");
    assert_eq!(rt.state.settings.labs.auto_languages, ["en", "es", "hr"]);
    assert_eq!(rt.state.open, Some(Menu::Pick("auto-languages")));
    assert!(shows("3 languages", &rt));
    tap(&mut rt, "auto-languages-control-item5");
    assert_eq!(rt.state.settings.labs.auto_languages, ["es", "hr"]);
    tap(&mut rt, "auto-languages-control-deselect-all");
    assert!(rt.state.settings.labs.auto_languages.is_empty());
    assert!(shows("Any language", &rt));
}
