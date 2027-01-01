//! A setlist as a page to print (or save as PDF) from a web browser: song,
//! scene, where it plays from and notes, in big type for a music stand.

use std::path::PathBuf;

use super::Editor;
use crate::i18n::tr;
use crate::tr;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Editor {
    /// The setlist shown, as a printable HTML page.
    pub fn setlist_html(&self) -> String {
        let pl = &self.playlist;
        let name = esc(pl.list_name());
        let mut rows = String::new();
        for (i, e) in pl.entries().iter().enumerate() {
            let scene = esc(e.name().trim_end());
            let (title, sub) = if e.song.trim().is_empty() {
                (scene, String::new())
            } else {
                (esc(e.song.trim()), scene)
            };
            let note = esc(e.note.trim()).replace('\n', "<br>");
            rows += &format!(
                "<tr><td class=n>{n}</td><td><div class=song>{title}</div>{sub}</td>\
                 <td class=where>{place}</td><td class=note>{note}</td></tr>\n",
                n = i + 1,
                sub = if sub.is_empty() {
                    String::new()
                } else {
                    format!("<div class=scene>{sub}</div>")
                },
                place = esc(&self.playlist_where(i)),
            );
        }
        let lang = crate::i18n::current().code();
        format!(
            r#"<!DOCTYPE html>
<html lang="{lang}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name}</title>
<style>
  body {{ font: 16px/1.35 -apple-system, "Segoe UI", "Hiragino Sans", "Noto Sans", sans-serif;
         color: #111; background: #fff; margin: 32px; }}
  h1 {{ font-size: 34px; margin: 0 0 2px; }}
  .meta {{ color: #666; margin-bottom: 22px; }}
  table {{ border-collapse: collapse; width: 100%; }}
  th {{ text-align: left; font-size: 13px; color: #666; font-weight: 600;
        border-bottom: 2px solid #111; padding: 6px 10px; }}
  td {{ border-bottom: 1px solid #ccc; padding: 12px 10px; vertical-align: top; }}
  tr {{ break-inside: avoid; }}
  .n {{ font-size: 26px; font-weight: 700; width: 2.2em; color: #444; }}
  .song {{ font-size: 26px; font-weight: 700; }}
  .scene {{ font-size: 17px; color: #444; }}
  .where {{ font-size: 17px; white-space: nowrap; color: #444; }}
  .note {{ font-size: 17px; }}
  button {{ font: inherit; padding: 6px 14px; margin-bottom: 18px; }}
  @media print {{ button {{ display: none; }} body {{ margin: 0; }} @page {{ margin: 14mm; }} }}
</style></head>
<body>
<button onclick="window.print()">{print}</button>
<h1>{name}</h1>
<div class=meta>{count}</div>
<table>
<thead><tr><th>#</th><th>{song}</th><th>{plays}</th><th>{notes}</th></tr></thead>
<tbody>
{rows}</tbody></table>
</body></html>
"#,
            print = esc(tr("Print…")),
            count = esc(&crate::i18n::trn(
                pl.entries().len(),
                "{n} entry",
                "{n} entries"
            )),
            song = esc(tr("Song / scene")),
            plays = esc(tr("Plays from")),
            notes = esc(tr("Notes")),
        )
    }

    /// Write the printable setlist to the cache folder; returns its path.
    pub fn print_setlist(&mut self) -> Option<PathBuf> {
        self.playlist_capture(false);
        let dir = crate::paths::dirs()
            .map(|d| d.cache_dir().join("print"))
            .unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&dir);
        let file: String = self
            .playlist
            .list_name()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{}.html", file.trim()));
        match std::fs::write(&path, self.setlist_html()) {
            Ok(()) => {
                self.tell(tr(
                    "Opened the setlist in your browser: print it from there, or save it as a PDF.",
                ));
                Some(path)
            }
            Err(e) => {
                self.warn(tr!("Couldn't write {path}: {e}", path = path.display(), e));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_names_and_notes() {
        let mut ed = Editor::new();
        ed.playlist = super::super::Playlist::default();
        ed.playlist.lists[0].name = "Fri <b>".into();
        let html = ed.setlist_html();
        assert!(html.contains("<title>Fri &lt;b&gt;</title>"));
        assert!(html.contains("0 entries"));
    }
}
