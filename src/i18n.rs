//! One UI language per app instance, shared by egui and native worker windows.
//! Only publish a new selection after the settings file has been saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    System,
    Korean,
    English,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Korean => "ko",
            Self::English => "en",
        }
    }

    pub fn parse(code: &str) -> Self {
        match code {
            "ko" => Self::Korean,
            "en" => Self::English,
            _ => Self::System,
        }
    }

    // Persist the preference, not the language it resolves to on this PC.
    fn use_english(self, ui_lang_id: u16) -> bool {
        match self {
            // PRIMARYLANGID: Korean (0x12) in the low 10 bits, any sublanguage.
            Self::System => ui_lang_id & 0x03ff != 0x12,
            Self::English => true,
            Self::Korean => false,
        }
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn select(language: Language) {
    let ui_lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    ENGLISH.store(language.use_english(ui_lang), Ordering::Relaxed);
}

#[test]
fn system_uses_windows_ui_language_unless_explicitly_overridden() {
    for id in [0x0412, 0x0812, 0x0409, 0x0809, 0x0411, 0x040c, 0] {
        assert_eq!(Language::default().use_english(id), !matches!(id, 0x0412 | 0x0812));
        assert!(Language::English.use_english(id));
        assert!(!Language::Korean.use_english(id));
    }
}

pub fn english() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_LANGUAGE.get() { return v == Language::English; }
    ENGLISH.load(Ordering::Relaxed)
}

// Render both translations without affecting concurrent Korean UI tests.
#[cfg(test)]
thread_local! {
    pub static TEST_LANGUAGE: std::cell::Cell<Option<Language>> = const { std::cell::Cell::new(None) };
}

pub fn tr(ko: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { ko }
}

// Both formats are type-checked by rustc; only format the selected one.
macro_rules! tr_format {
    ($ko:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if crate::i18n::english() {
            format!($en $(, $arg)*)
        } else {
            format!($ko $(, $arg)*)
        }
    };
}

pub fn window_title() -> String {
    format!("{} · {}", crate::brand::NAME,
        tr("Windows용 화면 캡처 및 녹화", "Screen Capture & Recording for Windows"))
}
