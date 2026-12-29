//! Translations of the user interface. English is the source and the
//! fallback: the code is written in English, and [`tr`] / [`tr!`] look the
//! English text up in the current language's table.
//!
//! Tables are plain text in `aerophone-app/i18n/<code>.txt`, one
//! `English = Translation` pair per line (`#` starts a comment line, `\n` is
//! a line break). Placeholders like `{name}` stay as they are; a translation
//! may put them in any order. A language with no entry for a text shows the
//! English one.
//!
//! - `tr("Save")` → `&'static str`.
//! - `tr!("Saved {name} to {slot}", name, slot = s)` → `String`; each
//!   placeholder is filled from a variable of that name or `name = value`
//!   (any `Display`). Format numbers (`{:03}`) before passing them.
//! - `trn(n, "{n} scene", "{n} scenes")` → one or many.
//! - `mark("Live")` marks a text in a constant that is translated where it's
//!   shown (`tr(label)`), so the table check finds it.
//!
//! The tests check that every table entry is still used in the code, that
//! placeholders match and that every text has a translation.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    En,
    De,
    Ja,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::De, Lang::Ja];

    /// ISO 639-1 code (prefs.txt, `AE30_LANG`, table file names).
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
            Lang::Ja => "ja",
        }
    }

    /// The language's name in itself (the Settings choice).
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::Ja => "日本語",
        }
    }

    /// From a code or locale: `de`, `de-AT`, `de_DE.UTF-8`, `ja-JP`, `ja_JP`.
    pub fn from_locale(s: &str) -> Option<Lang> {
        let primary = s
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| l.code() == primary)
    }

    fn table_text(self) -> &'static str {
        match self {
            Lang::En => "",
            Lang::De => include_str!("../i18n/de.txt"),
            Lang::Ja => include_str!("../i18n/ja.txt"),
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::De => 1,
            Lang::Ja => 2,
        }
    }
}

/// The OS's language, if it's one we have: the first of the user's
/// preferred languages (macOS/iOS: AppleLanguages; Windows: the UI
/// languages; Linux: `LC_ALL`/`LC_MESSAGES`/`LANG`; Android: the system
/// locale) that we know. Otherwise English.
pub fn system() -> Lang {
    sys_locale::get_locales()
        .find_map(|l| Lang::from_locale(&l))
        .unwrap_or(Lang::En)
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Show the interface in `lang` from the next frame on.
pub fn set(lang: Lang) {
    CURRENT.store(lang.index(), Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::De,
        2 => Lang::Ja,
        _ => Lang::En,
    }
}

/// The language `AE30_LANG=en|de|ja` asks for (screenshots, tests).
pub fn env_override() -> Option<Lang> {
    std::env::var("AE30_LANG")
        .ok()
        .and_then(|v| Lang::from_locale(&v))
}

type Table = HashMap<&'static str, &'static str>;

/// `\n` in the table → a line break (the only escape).
fn unescape(s: &'static str) -> &'static str {
    if s.contains("\\n") {
        Box::leak(s.replace("\\n", "\n").into_boxed_str())
    } else {
        s
    }
}

/// Table lines → (English, translation), in file order.
fn parse(text: &'static str) -> Vec<(&'static str, &'static str)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(" = "))
        .map(|(k, v)| (unescape(k.trim()), unescape(v.trim())))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

fn table(lang: Lang) -> &'static Table {
    static TABLES: [OnceLock<Table>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    TABLES[lang.index() as usize].get_or_init(|| parse(lang.table_text()).into_iter().collect())
}

/// `english` in the current language.
pub fn tr(english: &'static str) -> &'static str {
    match current() {
        Lang::En => english,
        lang => table(lang).get(english).copied().unwrap_or(english),
    }
}

/// `one` (n = 1) or `many`, translated, with `{n}` filled in.
pub fn trn(n: usize, one: &'static str, many: &'static str) -> String {
    fill(tr(if n == 1 { one } else { many }), &[("n", &n)])
}

/// Marks a text to translate where it's shown (constants, tables).
pub const fn mark(english: &'static str) -> &'static str {
    english
}

/// Put `args` into the `{name}` placeholders of `text`.
pub fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let arg = after
            .find('}')
            .and_then(|close| Some((close, args.iter().find(|(k, _)| *k == &after[..close])?)));
        match arg {
            Some((close, (_, v))) => {
                out.push_str(&v.to_string());
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `tr!("text")` = [`tr`]; `tr!("Saved {name}", name)` or
/// `tr!("{n} scenes", n = list.len())` fills placeholders (→ `String`).
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $crate::i18n::tr($s)
    };
    ($s:literal, $($k:ident $(= $v:expr)?),+ $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::tr($s),
            &[$((stringify!($k), &$crate::__tr_arg!($k $(, $v)?) as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __tr_arg {
    ($k:ident) => {
        $k
    };
    ($k:ident, $v:expr) => {
        $v
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};

    #[test]
    fn locales() {
        assert_eq!(Lang::from_locale("de_DE.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::from_locale("ja-JP"), Some(Lang::Ja));
        assert_eq!(Lang::from_locale("EN-us"), Some(Lang::En));
        assert_eq!(Lang::from_locale("fr-FR"), None);
        assert_eq!(Lang::from_locale(""), None);
    }

    #[test]
    fn filling() {
        let name = "Lead";
        assert_eq!(
            fill(
                "Saved \"{name}\" to {slot} {x}",
                &[("name", &name), ("slot", &7)]
            ),
            "Saved \"Lead\" to 7 {x}"
        );
        assert_eq!(fill("{", &[]), "{");
        let n = 3;
        assert_eq!(crate::tr!("{n}", n), "3");
        assert_eq!(crate::tr!("{a}-{b}", a = 1, b = "x"), "1-x");
    }

    /// Unescape a Rust string literal's contents (the escapes we use).
    fn unescape_rust(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
                Some('\\') => out.push('\\'),
                // A line continuation: skip the line break and indentation.
                Some('\n') => {
                    let rest: String = chars.collect();
                    let rest = rest.trim_start().to_string();
                    out.push_str(&unescape_rust(&rest));
                    return out;
                }
                Some(c) => {
                    out.push('\\');
                    out.push(c);
                }
                None => out.push('\\'),
            }
        }
        out
    }

    /// The string literal starting at `s[0] == '"'`: (contents, rest).
    fn literal(s: &str) -> Option<(String, &str)> {
        let body = s.strip_prefix('"')?;
        let mut escaped = false;
        for (i, c) in body.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => return Some((unescape_rust(&body[..i]), &body[i + 1..])),
                _ => {}
            }
        }
        None
    }

    /// Every text the code translates: the literals passed to `tr(`,
    /// `tr!(`, `trn(` (both) and `mark(` in `src/` (CLI and this file
    /// excepted).
    fn source_texts() -> BTreeSet<String> {
        fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, files);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut texts = BTreeSet::new();
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if name == "i18n.rs" || name == "cli.rs" {
                continue;
            }
            let src = std::fs::read_to_string(&f).unwrap();
            for (i, _) in src.match_indices('(') {
                let before = &src[..i];
                let word_start = before
                    .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '!'))
                    .map_or(0, |p| p + 1);
                let word = &before[word_start..];
                let count = match word {
                    "tr" | "tr!" | "mark" => 1,
                    "trn" => 2,
                    _ => continue,
                };
                let mut rest = &src[i + 1..];
                if word == "trn" {
                    // Skip the count argument.
                    match rest.find(',') {
                        Some(c) => rest = &rest[c + 1..],
                        None => continue,
                    }
                }
                for _ in 0..count {
                    let Some((text, r)) = literal(rest.trim_start()) else {
                        break;
                    };
                    texts.insert(text);
                    rest = r.trim_start().strip_prefix(',').unwrap_or(r);
                }
            }
        }
        texts
    }

    fn placeholders(s: &str) -> BTreeSet<&str> {
        let mut set = BTreeSet::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            rest = &rest[open + 1..];
            if let Some(close) = rest.find('}') {
                let name = &rest[..close];
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    set.insert(name);
                }
            }
        }
        set
    }

    #[test]
    fn source_texts_are_clean() {
        let texts = source_texts();
        assert!(texts.len() > 100, "found only {} texts", texts.len());
        for t in &texts {
            assert_eq!(t.trim(), t, "leading/trailing space in {t:?}");
            assert!(!t.contains(" = "), "\" = \" can't be in a table key: {t:?}");
        }
    }

    #[test]
    fn tables_match_the_source() {
        let texts = source_texts();
        let mut problems = Vec::new();
        for lang in [Lang::De, Lang::Ja] {
            let mut seen = HashSet::new();
            let entries = parse(lang.table_text());
            for (en, tr) in &entries {
                if !seen.insert(*en) {
                    problems.push(format!("{}: twice: {en:?}", lang.code()));
                }
                if !texts.contains(*en) {
                    problems.push(format!("{}: not in the code (stale?): {en:?}", lang.code()));
                }
                if placeholders(en) != placeholders(tr) {
                    problems.push(format!(
                        "{}: placeholders differ: {en:?} → {tr:?}",
                        lang.code()
                    ));
                }
            }
            let missing: Vec<&String> = texts
                .iter()
                .filter(|t| !seen.contains(t.as_str()))
                .collect();
            for m in missing {
                problems.push(format!("{}: untranslated: {m:?}", lang.code()));
            }
        }
        assert!(
            problems.is_empty(),
            "{} problems:\n{}",
            problems.len(),
            problems.join("\n")
        );
    }

    #[test]
    fn lookup() {
        // (No `set`: other tests run meanwhile and expect English.)
        assert_eq!(table(Lang::De).get("Cancel"), Some(&"Abbrechen"));
        assert_eq!(table(Lang::Ja).get("Cancel"), Some(&"キャンセル"));
        assert_eq!(tr("no such text"), "no such text");
    }
}
