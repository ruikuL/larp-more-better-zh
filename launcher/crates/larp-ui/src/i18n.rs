//! Display language for the launcher UI.
//!
//! English is the source language: the code keeps writing English literals and
//! the embedded locale table maps them to the active language. A lookup miss
//! (or English itself) returns the source string unchanged.
//!
//! Two lookup paths exist:
//! * exact match for static labels and already formatted strings;
//! * template matching for strings produced by `format!()`: catalog entries
//!   may contain `{0}`, `{}` or `{name}` placeholders and the formatted text
//!   is matched against their literal parts.

use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const ZH_CN_JSON: &str = include_str!("../../../locales/zh-CN.json");

/// `true` when the active display language is Simplified Chinese.
static ZH_CN: AtomicBool = AtomicBool::new(false);

struct Template {
    /// Literal chunks between placeholders: `L0 {p0} L1 {p1} ... {pn} Ln`
    /// holds `n + 1` literals.
    literals: Vec<String>,
    /// Placeholder labels in order of appearance (`"0"`, `"name"`, `"#0"`).
    labels: Vec<String>,
    translated: String,
    /// Total number of literal characters; longer anchors are tried first.
    anchor_len: usize,
}

struct Catalog {
    exact: HashMap<String, String>,
    templates: Vec<Template>,
}

/// Parses a format-like string into its literal chunks and placeholder labels.
/// Returns `None` when the text contains no placeholders.
fn parse_template(text: &str) -> Option<(Vec<String>, Vec<String>)> {
    let mut literals = vec![String::new()];
    let mut labels = Vec::new();
    let mut anonymous = 0usize;
    let mut rest = text;
    while let Some((before, after_open)) = rest.split_once('{') {
        literals.last_mut().unwrap().push_str(before);
        let Some((token, after)) = after_open.split_once('}') else {
            literals.last_mut().unwrap().push('{');
            literals.last_mut().unwrap().push_str(after_open);
            return finish(literals, labels);
        };
        let name = token.split(':').next().unwrap_or("");
        let label = if name.is_empty() {
            let label = format!("#{anonymous}");
            anonymous += 1;
            Some(label)
        } else if !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            Some(name.to_string())
        } else if name.chars().all(|c| c.is_ascii_digit()) {
            Some(name.to_string())
        } else {
            None
        };
        match label {
            Some(label) => {
                labels.push(label);
                literals.push(String::new());
                rest = after;
            }
            None => {
                literals.last_mut().unwrap().push('{');
                literals.last_mut().unwrap().push_str(token);
                literals.last_mut().unwrap().push('}');
                rest = after;
            }
        }
    }
    literals.last_mut().unwrap().push_str(rest);
    finish(literals, labels)
}

fn finish(literals: Vec<String>, labels: Vec<String>) -> Option<(Vec<String>, Vec<String>)> {
    if labels.is_empty() {
        None
    } else {
        Some((literals, labels))
    }
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let value: serde_json::Value =
            serde_json::from_str(ZH_CN_JSON).expect("embedded zh-CN locale parses");
        let mut exact = HashMap::new();
        let mut templates = Vec::new();
        for (key, text) in value["messages"]
            .as_object()
            .expect("embedded zh-CN locale has messages")
        {
            let text = text
                .as_str()
                .expect("embedded zh-CN translation is a string")
                .to_string();
            let anchor_len;
            if let Some((literals, labels)) = parse_template(key)
                && literals.iter().any(|l| !l.is_empty())
                && literals
                    .iter()
                    .skip(1)
                    .take(labels.len().saturating_sub(1))
                    .all(|l| !l.is_empty())
            {
                anchor_len = literals.iter().map(|l| l.chars().count()).sum();
                templates.push(Template {
                    literals,
                    labels,
                    translated: text,
                    anchor_len,
                });
                continue;
            }
            exact.insert(key.clone(), text);
        }
        templates.sort_by(|a, b| b.anchor_len.cmp(&a.anchor_len));
        Catalog { exact, templates }
    })
}

/// Maps a system or user language tag to a bundled display language.
/// Only Simplified Chinese is bundled; Traditional Chinese falls back to English.
fn normalize(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().split(['.', '@']).next().unwrap_or_default();
    let tag = if tag.contains('_') {
        tag.replace('_', "-")
    } else {
        tag.to_string()
    };
    let tag = tag.to_ascii_lowercase();
    if tag == "zh"
        || tag == "zh-cn"
        || tag == "zh-hans"
        || tag.starts_with("zh-hans-")
        || tag == "zh-sg"
    {
        Some("zh-CN")
    } else if tag == "en" || tag.starts_with("en-") {
        Some("en")
    } else {
        None
    }
}

#[cfg(windows)]
fn system_languages() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            flags: u32,
            count: *mut u32,
            names: *mut u16,
            size: *mut u32,
        ) -> i32;
    }

    const MUI_LANGUAGE_NAME: u32 = 8;
    let (mut count, mut size) = (0, 0);
    // SAFETY: a null buffer queries the required count of UTF-16 units.
    if unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut size,
        )
    } == 0
    {
        return Vec::new();
    }
    let mut names = vec![0; size as usize];
    // SAFETY: the UTF-16 output buffer contains size units.
    if unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut size)
    } == 0
    {
        return Vec::new();
    }
    names
        .split(|&unit| unit == 0)
        .take_while(|tag| !tag.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(not(windows))]
fn system_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|tag| !tag.is_empty()))
        .into_iter()
        .collect()
}

/// Selects the display language. Precedence: an explicit tag (`--lang`), the
/// `LARP_LANGUAGE` environment variable, the Windows UI language, then English.
/// `None`, `"auto"` and `"system"` skip to the system language.
pub fn init(explicit: Option<&str>) -> &'static str {
    let specified = explicit.map(str::trim).filter(|tag| !tag.is_empty());
    let env = specified
        .is_none()
        .then(|| std::env::var("LARP_LANGUAGE").ok())
        .flatten();
    let chosen = match specified.or(env.as_deref()) {
        Some(tag) if !tag.eq_ignore_ascii_case("auto") && !tag.eq_ignore_ascii_case("system") => {
            normalize(tag).unwrap_or("en")
        }
        _ => system_languages()
            .iter()
            .find_map(|tag| normalize(tag))
            .unwrap_or("en"),
    };
    set_language(chosen)
}

/// Switches the active language at runtime and returns the normalised tag.
pub fn set_language(tag: &str) -> &'static str {
    let tag = normalize(tag).unwrap_or("en");
    ZH_CN.store(tag == "zh-CN", Ordering::Release);
    language()
}

pub fn language() -> &'static str {
    if ZH_CN.load(Ordering::Acquire) {
        "zh-CN"
    } else {
        "en"
    }
}

/// Translates a UI string by exact match. Unknown strings and the English
/// language return the input unchanged.
pub fn tr(s: &str) -> &str {
    if s.is_empty() || !ZH_CN.load(Ordering::Acquire) {
        return s;
    }
    catalog().exact.get(s).map(String::as_str).unwrap_or(s)
}

/// Translates a formatted UI string: exact matches win, otherwise the text is
/// matched against the catalog's placeholder templates. Returns `None` when
/// nothing matches, so callers can keep using the original `&str`.
pub fn tr_dynamic(s: &str) -> Option<String> {
    if s.is_empty() || !ZH_CN.load(Ordering::Acquire) {
        return None;
    }
    let catalog = catalog();
    if let Some(hit) = catalog.exact.get(s) {
        return Some(hit.clone());
    }
    for template in &catalog.templates {
        if let Some(filled) = fill_matching(template, s) {
            return Some(filled);
        }
    }
    None
}

/// Attempts to parse `s` as an instance of `template` and, on success, fills
/// the translated template with the captured arguments.
fn fill_matching(template: &Template, s: &str) -> Option<String> {
    let n = template.labels.len();
    let literals = &template.literals;
    let first = &literals[0];
    if !s.starts_with(first.as_str()) {
        return None;
    }
    let mut rest = &s[first.len()..];
    let mut args: Vec<&str> = Vec::with_capacity(n);
    for sep in literals.iter().take(n).skip(1) {
        let idx = rest.find(sep.as_str())?;
        args.push(&rest[..idx]);
        rest = &rest[idx + sep.len()..];
    }
    let last = &literals[n];
    if !rest.ends_with(last.as_str()) || rest.len() < last.len() {
        return None;
    }
    args.push(&rest[..rest.len() - last.len()]);
    if args.iter().any(|arg| arg.is_empty()) {
        return None;
    }
    let mut out = String::with_capacity(template.translated.len() + 16);
    let mut rest = template.translated.as_str();
    let mut anonymous = 0usize;
    while let Some((before, after_open)) = rest.split_once('{') {
        out.push_str(before);
        let Some((token, after)) = after_open.split_once('}') else {
            out.push('{');
            out.push_str(after_open);
            return Some(out);
        };
        let name = token.split(':').next().unwrap_or("");
        let label = if name.is_empty() {
            let label = format!("#{anonymous}");
            anonymous += 1;
            Some(label)
        } else if !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            Some(name.to_string())
        } else {
            None
        };
        let value = label.and_then(|label| {
            template
                .labels
                .iter()
                .position(|l| *l == label)
                .and_then(|slot| args.get(slot))
        });
        match value {
            Some(arg) => {
                out.push_str(arg);
                rest = after;
            }
            None => {
                out.push('{');
                out.push_str(token);
                out.push('}');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Some(out)
}

/// Translates a template and fills `{0}`, `{1}`, ... (or named placeholders)
/// with `args` in positional order.
pub fn tf(template: &str, args: &[&str]) -> String {
    let translated = tr(template);
    let mut out = String::with_capacity(translated.len() + 16);
    let mut rest = translated;
    let mut next = 0usize;
    while let Some((before, after_open)) = rest.split_once('{') {
        out.push_str(before);
        let Some((token, after)) = after_open.split_once('}') else {
            out.push('{');
            out.push_str(after_open);
            return out;
        };
        let name = token.split(':').next().unwrap_or("");
        let index = if name.is_empty() {
            let index = next;
            next += 1;
            Some(index)
        } else {
            name.parse::<usize>().ok()
        };
        match index.and_then(|index| args.get(index)) {
            Some(arg) => {
                out.push_str(arg);
                rest = after;
            }
            None => {
                out.push('{');
                out.push_str(token);
                out.push('}');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Terminal column width of a Unicode scalar value: 2 for CJK / full-width
/// characters, 1 for ASCII and European Latin.
pub fn char_width(c: char) -> usize {
    if matches!(
        c as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
    ) {
        2
    } else {
        1
    }
}

/// Whether a character can be drawn as a standalone line-break unit (CJK and
/// full-width punctuation).
pub fn is_wide(c: char) -> bool {
    char_width(c) > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels_of(text: &str) -> Vec<String> {
        match parse_template(text) {
            Some((_, mut labels)) => {
                labels.sort();
                labels
            }
            None => Vec::new(),
        }
    }

    #[test]
    fn tags_normalise_to_supported_languages() {
        assert_eq!(normalize("zh"), Some("zh-CN"));
        assert_eq!(normalize("zh-CN"), Some("zh-CN"));
        assert_eq!(normalize("ZH_cn.UTF-8"), Some("zh-CN"));
        assert_eq!(normalize("zh-Hans"), Some("zh-CN"));
        assert_eq!(normalize("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(normalize("zh-SG"), Some("zh-CN"));
        assert_eq!(normalize("zh-TW"), None);
        assert_eq!(normalize("zh-Hant"), None);
        assert_eq!(normalize("en"), Some("en"));
        assert_eq!(normalize("en-GB"), Some("en"));
        assert_eq!(normalize("de-DE"), None);
        assert_eq!(normalize(""), None);
    }

    #[test]
    fn embedded_catalog_is_complete_and_keeps_placeholders() {
        let value: serde_json::Value = serde_json::from_str(ZH_CN_JSON).unwrap();
        let messages = value["messages"].as_object().unwrap();
        assert!(messages.len() > 100, "expected bundled translations");
        for (source, translated) in messages {
            let translated = translated.as_str().unwrap();
            assert!(!source.trim().is_empty(), "empty source key");
            assert!(
                !translated.trim().is_empty(),
                "{source:?} has no translation"
            );
            assert_ne!(
                source.as_str(),
                translated,
                "{source:?} was copied untranslated"
            );
            assert_eq!(
                labels_of(source),
                labels_of(translated),
                "{source:?}: placeholder mismatch"
            );
        }
    }

    #[test]
    fn template_fills_numbered_arguments_and_keeps_other_braces() {
        assert_eq!(
            tf("{0} of {1} ({0} again)", &["two", "3"]),
            "two of 3 (two again)"
        );
        assert_eq!(
            tf("missing {2}, named {name}, trailing {", &["a"]),
            "missing {2}, named {name}, trailing {"
        );
    }

    #[test]
    fn dynamic_lookup_matches_formatted_templates() {
        let (literals, labels) = parse_template("Installed {0} · {1}").unwrap();
        assert_eq!(literals, vec!["Installed ", " · ", ""]);
        assert_eq!(labels, vec!["0", "1"]);
        let template = Template {
            literals,
            labels,
            translated: "已安装 {0} · {1}".into(),
            anchor_len: 10,
        };
        assert_eq!(
            fill_matching(&template, "Installed Foo · Bar"),
            Some("已安装 Foo · Bar".into())
        );
        assert_eq!(fill_matching(&template, "Installed Foo"), None);

        let (literals, labels) = parse_template("Up to date ({v})").unwrap();
        let template = Template {
            literals,
            labels,
            translated: "已是最新 ({v})".into(),
            anchor_len: 8,
        };
        assert_eq!(
            fill_matching(&template, "Up to date (0.8.1)"),
            Some("已是最新 (0.8.1)".into())
        );
    }
}