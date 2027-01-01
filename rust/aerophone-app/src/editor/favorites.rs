//! Favorites (★) and free-text tags for scenes and tones, kept per model
//! (AE-20, AE-30: their user slots hold different things) in the OS config
//! folder's `favorites.txt`.
//!
//! Keys: presets by bank and number (MSB, LSB, PC), which never change.
//! User scenes and tones live in slots whose contents change, so a mark on
//! one is keyed by the slot plus the name it had when marked: once the
//! slot holds something with another name (overwritten, restored, a
//! setlist stored there), the mark is dropped rather than passed on to a
//! stranger. Renaming a scene or tone by saving it over itself in this app
//! carries the mark over. While a slot's name isn't known (still loading,
//! or a link that can't read tone names) its mark is kept and shown.
//!
//! File: one line per marked item, tab-separated:
//! `model  scene|tone  U|P  number  name  *  tag, tag`, where number is
//! the user slot (1-based) or `MSB.LSB.PC`, name only for user slots, and
//! `*` for a favorite. Lines starting with `#` are comments.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// What a mark is on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Item {
    /// User scene 0..600.
    UserScene(u16),
    /// Preset scene (MSB, LSB, PC).
    PresetScene(u8, u8, u8),
    /// User tone 0..512.
    UserTone(u16),
    /// Preset tone (MSB, LSB, PC).
    PresetTone(u8, u8, u8),
}

impl Item {
    pub fn is_user(self) -> bool {
        matches!(self, Item::UserScene(_) | Item::UserTone(_))
    }

    fn fields(self) -> (&'static str, &'static str, String) {
        match self {
            Item::UserScene(n) => ("scene", "U", (n + 1).to_string()),
            Item::UserTone(n) => ("tone", "U", (n + 1).to_string()),
            Item::PresetScene(m, l, p) => ("scene", "P", format!("{m}.{l}.{p}")),
            Item::PresetTone(m, l, p) => ("tone", "P", format!("{m}.{l}.{p}")),
        }
    }

    fn parse(kind: &str, bank: &str, num: &str) -> Option<Item> {
        let user = || num.parse::<u16>().ok().filter(|&n| n >= 1).map(|n| n - 1);
        let preset = || {
            let v: Vec<u8> = num.split('.').filter_map(|x| x.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0], v[1], v[2]))
        };
        match (kind, bank) {
            ("scene", "U") => user().filter(|&n| n < 600).map(Item::UserScene),
            ("tone", "U") => user().filter(|&n| n < 512).map(Item::UserTone),
            ("scene", "P") => preset().map(|(m, l, p)| Item::PresetScene(m, l, p)),
            ("tone", "P") => preset().map(|(m, l, p)| Item::PresetTone(m, l, p)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub star: bool,
    pub tags: Vec<String>,
    /// User slots: the name the slot had when marked ("" = not known).
    pub name: String,
}

#[derive(Debug, Default)]
pub struct Favorites {
    marks: BTreeMap<(String, Item), Mark>,
    /// Where it's saved; None: in memory only (demo mode, tests).
    path: Option<PathBuf>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim_end() == b.trim_end()
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ").trim().to_string()
}

/// "lead, Live ,lead" → ["lead", "Live"]: trimmed, no empty ones, no
/// repeats (ignoring case).
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split(',').map(clean).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&t)) {
            out.push(t);
        }
    }
    out
}

impl Favorites {
    /// The saved marks from the OS config folder.
    pub fn load() -> Self {
        // Tests never touch the user's file.
        if cfg!(test) {
            return Favorites::default();
        }
        let path = crate::paths::dirs().map(|d| d.config_dir().join("favorites.txt"));
        let mut f = Favorites {
            path: path.clone(),
            ..Favorites::default()
        };
        if let Some(text) = path.and_then(|p| std::fs::read_to_string(p).ok()) {
            f.parse(&text);
        }
        f
    }

    fn parse(&mut self, text: &str) {
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 7 {
                continue;
            }
            let Some(item) = Item::parse(f[1], f[2], f[3]) else {
                continue;
            };
            let mark = Mark {
                star: f[5] == "*",
                tags: parse_tags(f[6]),
                name: if item.is_user() {
                    clean(f[4])
                } else {
                    String::new()
                },
            };
            if mark.star || !mark.tags.is_empty() {
                self.marks.insert((f[0].to_string(), item), mark);
            }
        }
    }

    fn to_text(&self) -> String {
        let mut s = String::from(
            "# Aerophone Editor favorites and tags: model, scene|tone, U(ser)|P(reset),\n\
             # slot (1-based) or MSB.LSB.PC, name (user slots), * = favorite, tags\n",
        );
        for ((model, item), m) in &self.marks {
            let (kind, bank, num) = item.fields();
            s += &format!(
                "{model}\t{kind}\t{bank}\t{num}\t{}\t{}\t{}\n",
                m.name,
                if m.star { "*" } else { "" },
                m.tags.join(", ")
            );
        }
        s
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(path, self.to_text())
            .map_err(|e| crate::tr!("Couldn't save the favorites: {e}", e))
    }

    /// The mark on `item` of `model`, which (for a user slot) now holds
    /// `name` ("" = not known).
    pub fn get(&self, model: &str, item: Item, name: &str) -> Option<&Mark> {
        let m = self.marks.get(&(model.to_string(), item))?;
        let fits =
            !item.is_user() || m.name.is_empty() || name.is_empty() || same_name(&m.name, name);
        fits.then_some(m)
    }

    pub fn starred(&self, model: &str, item: Item, name: &str) -> bool {
        self.get(model, item, name).is_some_and(|m| m.star)
    }

    /// Does `item` have tag `tag` (ignoring case)?
    pub fn has_tag(&self, model: &str, item: Item, name: &str, tag: &str) -> bool {
        self.get(model, item, name)
            .is_some_and(|m| m.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)))
    }

    /// Does one of the item's tags contain `q` (lowercase)?
    pub fn tag_matches(&self, model: &str, item: Item, name: &str, q: &str) -> bool {
        self.get(model, item, name)
            .is_some_and(|m| m.tags.iter().any(|t| t.to_lowercase().contains(q)))
    }

    /// Every tag used for `model`'s scenes (or tones), sorted.
    pub fn all_tags(&self, model: &str, scenes: bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for ((m, item), mark) in &self.marks {
            let is_scene = matches!(item, Item::UserScene(_) | Item::PresetScene(..));
            if m != model || is_scene != scenes {
                continue;
            }
            for t in &mark.tags {
                if !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
                    out.push(t.clone());
                }
            }
        }
        out.sort_by_key(|t| t.to_lowercase());
        out
    }

    /// Change the mark on `item` (holding `name`) and save.
    fn update(
        &mut self,
        model: &str,
        item: Item,
        name: &str,
        f: impl FnOnce(&mut Mark),
    ) -> Result<(), String> {
        let key = (model.to_string(), item);
        let mut m = self.get(model, item, name).cloned().unwrap_or_default();
        f(&mut m);
        if item.is_user() && !name.is_empty() {
            m.name = clean(name);
        }
        if m.star || !m.tags.is_empty() {
            self.marks.insert(key, m);
        } else {
            self.marks.remove(&key);
        }
        self.save()
    }

    pub fn toggle_star(&mut self, model: &str, item: Item, name: &str) -> Result<(), String> {
        self.update(model, item, name, |m| m.star = !m.star)
    }

    /// Set the tags from comma-separated text.
    pub fn set_tags(
        &mut self,
        model: &str,
        item: Item,
        name: &str,
        text: &str,
    ) -> Result<(), String> {
        self.update(model, item, name, |m| m.tags = parse_tags(text))
    }

    /// The slot `item` now holds `name`: drop its mark if that's another
    /// name. Returns whether anything changed (and was saved).
    pub fn slot_named(&mut self, model: &str, item: Item, name: &str) -> bool {
        let key = (model.to_string(), item);
        let stale = self
            .marks
            .get(&key)
            .is_some_and(|m| !m.name.is_empty() && !name.is_empty() && !same_name(&m.name, name));
        if stale {
            self.marks.remove(&key);
            let _ = self.save();
        }
        stale
    }

    /// User scenes were moved: `moves` lists (new slot, old slot). Marks go
    /// with their scenes; a slot that received a scene without a mark has
    /// none.
    pub fn move_user_scenes(&mut self, model: &str, moves: &[(u16, u16)]) {
        let key = |n: u16| (model.to_string(), Item::UserScene(n));
        let taken: Vec<(u16, Option<Mark>)> = moves
            .iter()
            .map(|&(to, from)| (to, self.marks.get(&key(from)).cloned()))
            .collect();
        for &(to, _) in moves {
            self.marks.remove(&key(to));
        }
        for (to, m) in taken {
            if let Some(m) = m {
                self.marks.insert(key(to), m);
            }
        }
        let _ = self.save();
    }

    /// The scene/tone in a user slot was saved again under a new name:
    /// keep its mark.
    pub fn renamed(&mut self, model: &str, item: Item, old: &str, new: &str) {
        let key = (model.to_string(), item);
        if self.get(model, item, old).is_some() {
            if let Some(m) = self.marks.get_mut(&key) {
                m.name = clean(new);
                let _ = self.save();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_moved_scenes() {
        let mut f = Favorites::default();
        f.toggle_star("AE-30", Item::UserScene(1), "One").unwrap();
        f.set_tags("AE-30", Item::UserScene(3), "Three", "lead")
            .unwrap();
        // Swap 1 and 3.
        f.move_user_scenes("AE-30", &[(1, 3), (3, 1)]);
        assert!(f.starred("AE-30", Item::UserScene(3), "One"));
        assert!(!f.starred("AE-30", Item::UserScene(1), "Three"));
        assert!(f.has_tag("AE-30", Item::UserScene(1), "Three", "lead"));
        // Move 3 to 5 over an unmarked 4 and 5.
        f.move_user_scenes("AE-30", &[(3, 4), (4, 5), (5, 3)]);
        assert!(f.get("AE-30", Item::UserScene(3), "").is_none());
        assert!(f.starred("AE-30", Item::UserScene(5), "One"));
    }

    #[test]
    fn text_round_trip() {
        let mut f = Favorites::default();
        f.toggle_star("AE-30", Item::UserScene(11), "Lucky Lead")
            .unwrap();
        f.set_tags(
            "AE-30",
            Item::UserScene(11),
            "Lucky Lead",
            "lead, live ,LEAD,",
        )
        .unwrap();
        f.toggle_star("AE-20", Item::PresetScene(85, 64, 3), "")
            .unwrap();
        f.set_tags("AE-30", Item::PresetTone(71, 72, 5), "", "brass")
            .unwrap();
        f.toggle_star("AE-30", Item::UserTone(511), "My\tTone")
            .unwrap();
        let text = f.to_text();
        let mut g = Favorites::default();
        g.parse(&text);
        assert_eq!(g.marks, f.marks);
        let m = g.get("AE-30", Item::UserScene(11), "Lucky Lead").unwrap();
        assert!(m.star);
        assert_eq!(m.tags, ["lead", "live"]);
        assert_eq!(
            g.get("AE-30", Item::UserTone(511), "").unwrap().name,
            "My Tone"
        );
        // Junk lines are skipped.
        g.parse("AE-30\tscene\tU\t0\tx\t*\t\nnonsense\n");
        assert_eq!(g.marks.len(), f.marks.len());
    }

    #[test]
    fn demo_mode_never_saves() {
        let dir = std::env::temp_dir().join(format!("ae-fav-test-{}", std::process::id()));
        let file = dir.join("favorites.txt");
        let mut ed = crate::editor::Editor::new();
        ed.favorites = Favorites {
            path: Some(file.clone()),
            ..Favorites::default()
        };
        ed.favorites
            .toggle_star("AE-30", Item::UserScene(20), "Mine")
            .unwrap();
        let saved = std::fs::read_to_string(&file).unwrap();
        ed.connect_demo(None);
        assert!(!ed.favorites.starred("AE-30", Item::UserScene(20), "Mine"));
        ed.favorites
            .toggle_star("AE-30", Item::UserScene(1), "Demo")
            .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
        ed.disconnect();
        assert!(ed.favorites.starred("AE-30", Item::UserScene(20), "Mine"));
        assert!(!ed.favorites.starred("AE-30", Item::UserScene(1), "Demo"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn models_are_separate() {
        let mut f = Favorites::default();
        f.toggle_star("AE-30", Item::UserScene(0), "A").unwrap();
        assert!(f.starred("AE-30", Item::UserScene(0), "A"));
        assert!(!f.starred("AE-20", Item::UserScene(0), "A"));
        assert!(f.all_tags("AE-20", true).is_empty());
    }

    #[test]
    fn user_slot_marks_follow_the_name() {
        let mut f = Favorites::default();
        let it = Item::UserScene(5);
        f.toggle_star("AE-30", it, "Solo").unwrap();
        f.set_tags("AE-30", it, "Solo", "jazz").unwrap();
        // Unknown name (still loading): kept and shown.
        assert!(f.starred("AE-30", it, ""));
        assert!(!f.slot_named("AE-30", it, ""));
        // Something else in the slot: not shown, and dropped once seen.
        assert!(!f.starred("AE-30", it, "INIT SCENE"));
        assert!(f.slot_named("AE-30", it, "INIT SCENE"));
        assert!(!f.starred("AE-30", it, "Solo"));
        // Renamed by saving it over itself: the mark goes along.
        f.toggle_star("AE-30", it, "Solo").unwrap();
        f.renamed("AE-30", it, "Solo", "Solo 2");
        assert!(f.starred("AE-30", it, "Solo 2"));
        assert!(!f.slot_named("AE-30", it, "Solo 2 "));
        // Presets don't care about names.
        let p = Item::PresetTone(71, 72, 0);
        f.toggle_star("AE-30", p, "").unwrap();
        assert!(f.starred("AE-30", p, "whatever"));
        // Unstarred without tags: gone.
        f.toggle_star("AE-30", p, "").unwrap();
        assert!(f.get("AE-30", p, "").is_none());
    }

    #[test]
    fn tags_filter_and_search() {
        let mut f = Favorites::default();
        f.set_tags("AE-30", Item::PresetScene(85, 64, 0), "", "Ballad, warm")
            .unwrap();
        f.set_tags("AE-30", Item::UserScene(1), "X", "warm")
            .unwrap();
        f.set_tags("AE-30", Item::PresetTone(71, 72, 1), "", "bright")
            .unwrap();
        assert_eq!(f.all_tags("AE-30", true), ["Ballad", "warm"]);
        assert_eq!(f.all_tags("AE-30", false), ["bright"]);
        assert!(f.has_tag("AE-30", Item::UserScene(1), "X", "WARM"));
        assert!(f.tag_matches("AE-30", Item::PresetScene(85, 64, 0), "", "bal"));
        assert!(!f.tag_matches("AE-30", Item::UserScene(1), "Y", "warm"));
    }
}
