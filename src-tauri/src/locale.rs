use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en-US")]
    English,
}

pub fn resolve_language(setting: Option<&str>, system: Option<&str>) -> Locale {
    match setting {
        Some("zh-CN") => Locale::Chinese,
        Some("en-US") => Locale::English,
        _ if system
            .and_then(|s| s.get(..2))
            .is_some_and(|s| s.eq_ignore_ascii_case("zh")) =>
        {
            Locale::Chinese
        }
        _ => Locale::English,
    }
}

#[cfg(target_os = "macos")]
fn system_language() -> Option<String> {
    objc2_foundation::NSLocale::preferredLanguages()
        .firstObject()
        .map(|s| s.to_string())
}

#[cfg(target_os = "windows")]
fn system_language() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // LANGID uses the low 10 bits for the primary language (LANG_CHINESE = 4).
    let id = unsafe { GetUserDefaultUILanguage() };
    (id & 0x03ff == 4).then(|| "zh".to_owned())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|s| !s.is_empty()))
}

static CHINESE: AtomicBool = AtomicBool::new(false);

pub fn resolve(setting: Option<&str>) -> Locale {
    let system = match setting {
        Some("zh-CN" | "en-US") => None,
        _ => system_language(),
    };
    resolve_language(setting, system.as_deref())
}

pub fn apply(locale: Locale) -> bool {
    let chinese = locale == Locale::Chinese;
    CHINESE.swap(chinese, Ordering::Relaxed) != chinese
}

pub fn current() -> Locale {
    if CHINESE.load(Ordering::Relaxed) {
        Locale::Chinese
    } else {
        Locale::English
    }
}

pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    match current() {
        Locale::Chinese => zh,
        Locale::English => en,
    }
}

#[test]
fn language_resolution() {
    use Locale::*;
    for setting in [None, Some("system")] {
        for language in ["zh-Hans", "zh_TW", "ZH-hk"] {
            assert_eq!(resolve_language(setting, Some(language)), Chinese);
        }
        for language in [None, Some("fr"), Some("en-US")] {
            assert_eq!(resolve_language(setting, language), English);
        }
    }
    assert_eq!(resolve_language(Some("zh-CN"), None), Chinese);
    assert_eq!(resolve_language(Some("en-US"), Some("zh")), English);
}
