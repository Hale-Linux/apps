//! The pages that show what is in a backup.

use crate::{
    app::{Backup, Msg, Page},
    pages::{activity, joined, name, news, place},
    restore::From,
    work::To,
};
use hale_apps_common::{
    count,
    frame::{self, button, main_button, reaching, rows, sheet, way},
    time,
};
use hale_ui::{Item, Words, item, lang::bytes, prelude::*};
use std::path::Path;

/// Draws the open page.
pub fn draw(app: &Backup, env: &Env) -> Node<Msg> {
    match &app.page {
        Page::Folder(path) => folder(app, path, env),
        Page::File(path) => file(app, path, env),
        _ => which(app, env),
    }
}

fn which(app: &Backup, env: &Env) -> Node<Msg> {
    let all = app.found.iter().flat_map(|(_, all)| all);
    let lines = all.enumerate().map(|(i, (_, about))| {
        let when =
            if about.done > 0 { time::ago(about.done, app.now()) } else { t("Tamamlanmamış", "Not completed") };
        way(
            &format!("line {i}"),
            None,
            same(hale_apps_common::shown(&about.name)),
            when,
            Words::default(),
            Some(Msg::Open(i)),
        )
    });
    let lines = rows(lines);
    let (state, word, detail) = activity(app);
    sheet("which", t("Bu diskte birkaç yedek var.", "There are several backups on this disk."))
        .lead(t("Hangisine bakmak istiyorsun?", "Which one do you want to look into?"))
        .back(t("Yedek", "Backup"), Msg::Back)
        .parts([lines])
        .state(state, word, detail)
        .draw(env)
}

/// The link to the files that came back.
fn show(app: &Backup) -> Option<Node<Msg>> {
    let on = app.went.is_some() && app.doing.is_none();
    on.then(|| button(t("Göster", "Show"), Msg::Show).id("show").size(15.0).node())
}

fn above(path: &Path) -> Words {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => same(name(p)),
        Some(_) => t("Yedek", "Backup"),
        None => t("Disk", "Disk"),
    }
}

fn folder(app: &Backup, path: &Path, env: &Env) -> Node<Msg> {
    let Some(content) = &app.content else { return which(app, env) };
    let lines = content.list(path);
    let empty = lines.is_empty();
    let left = lines.len().saturating_sub(app.most);
    let all = lines.iter().take(app.most).enumerate().map(|(i, l)| {
        let detail = match l.folder {
            _ if l.gone => t("Sonradan silinmiş", "Deleted since"),
            Some(n) => count(n, "dosya", "file", "files"),
            None => {
                content.now.get(&l.path).map_or_else(Words::default, |e| time::ago(e.modified / 1_000_000, app.now()))
            }
        };
        let sign = if l.folder.is_some() { "/" } else { "" };
        let title = same(format!("{}{sign}", name(&l.path)));
        way(&format!("line {i}"), None, title, detail, bytes(l.size), Some(Msg::Enter(i)))
    });
    let all = rows(all);
    let top = path.as_os_str().is_empty();
    let when = time::ago(content.about.done, app.now());
    let title = if top { same(hale_apps_common::shown(&content.about.name)) } else { same(name(path)) };
    let lead = if top {
        t(
            format!("Bu yedek {} tamamlandı. Bir dosyayı seçince eski hâlleri de görünür.", when.tr),
            format!("This backup was completed {}. Choose a file to see its earlier versions, too.", when.en),
        )
    } else {
        place(path)
    };
    let (state, word, detail) = activity(app);
    let mut parts: Vec<Node<Msg>> = news(app, show(app)).into_iter().collect();
    parts.push(if empty { frame::lead(t("Burada bir şey yok.", "There is nothing here.")) } else { all });
    if left > 0 {
        let n = hale_apps_common::number(left);
        parts.push(
            button(t(format!("Kalan {} tanesini de göster", n.tr), format!("Show the other {}", n.en)), Msg::More)
                .id("more")
                .node(),
        );
    }
    let words = if top {
        t("Hepsini geri getir", "Bring everything back")
    } else {
        t("Klasörü geri getir", "Bring this folder back")
    };
    let page = sheet("folder", title).lead(lead).back(above(path), Msg::Back).parts(parts).state(state, word, detail);
    ways_back(app, page, words, lines.iter().any(|l| !l.gone), env).draw(env)
}

fn ways_back(app: &Backup, page: frame::Sheet<Msg>, words: Words, any: bool, env: &Env) -> frame::Sheet<Msg> {
    if app.doing.is_some() {
        return page.right(button(t("Durdur", "Stop"), Msg::Stop).id("stop"));
    }
    let elsewhere = button(t("Başka yere", "Somewhere else"), Msg::Restore(To::Chosen)).id("elsewhere").enabled(any);
    let page = if env.width >= 760.0 { page.right(elsewhere) } else { page };
    page.right(main_button(words, Msg::Restore(To::Home)).id("restore").enabled(any))
}

fn file(app: &Backup, path: &Path, env: &Env) -> Node<Msg> {
    let versions = app.versions();
    let items: Vec<Item> = versions
        .iter()
        .map(|v| {
            let title = match &v.from {
                From::Now => t("Yedekteki son hâli", "Latest in the backup"),
                From::Day(day) => {
                    let (d, clock) =
                        (day.get(..10).unwrap_or(day), day.get(11..16).unwrap_or_default().replace('.', ":"));
                    let d = d.split('-').rev().collect::<Vec<_>>().join(".");
                    t(format!("{d} {clock} öncesi"), format!("Before {d} {clock}"))
                }
            };
            item(title).detail(time::when(v.entry.modified / 1_000_000, app.now())).right(bytes(v.entry.size))
        })
        .collect();
    let (state, word, detail) = activity(app);
    let list =
        reaching(choice("list", items, Some(app.version), Msg::Version).flush().node().height(FILL)).height(FILL);
    let parts = news(app, show(app)).into_iter().chain([list]);
    let lead = t("Bilgisayardaki dosyanın üzerine yazılmaz.", "The file on the computer is not replaced.");
    let lead = joined(place(path), lead);
    let page = sheet("file", same(name(path)))
        .lead(lead)
        .back(above(path), Msg::Back)
        .fills(column(parts).gap(12.0).fill())
        .state(state, word, detail);
    ways_back(app, page, t("Geri getir", "Bring back"), !versions.is_empty(), env).draw(env)
}
