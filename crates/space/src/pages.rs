//! What the window looks like.

use crate::{
    app::{Doing, Msg, News, Page, Space},
    scan::{Report, Seen, Thing},
    trash::{Emptied, Why},
};
use hale_apps_common::{
    count,
    frame::{self, group, rows, sheet, way},
    number, shown, time,
};
use hale_ui::{Item, Words, item, lang::bytes, lang::percent, prelude::*};
use std::path::Path;

/// How long the button has to be held to empty the trash, in milliseconds.
const HOLD: f32 = 1200.0;

/// Draws the open page.
pub fn draw(app: &Space, env: &Env) -> Node<Msg> {
    match (&app.report, app.page) {
        (None, _) => looking(app, env),
        (Some(r), Page::Home) => home(app, r, env),
        (Some(r), Page::Trash) => trash(app, r, env),
        (Some(_), _) => list(app, env),
    }
}

/// The ring, a word for it, and more about it.
type Activity = (RingState, Words, Words);

fn activity(app: &Space) -> Activity {
    let working = |word, detail| (RingState::Working, word, detail);
    let of = |n: usize, all: usize| t(format!("{n} / {all}"), format!("{n} of {all}"));
    match app.doing {
        Some(Doing::Looking(Seen::Files(n))) => {
            working(t("Bakıyor", "Looking"), if n == 0 { Words::default() } else { count(n, "dosya", "file", "files") })
        }
        Some(Doing::Looking(Seen::Compared(done, all))) => {
            let part = percent(done as f32 / all.max(1) as f32);
            working(t("Kopyaları arıyor", "Looking for copies"), part)
        }
        Some(Doing::Throwing(n, all)) => working(t("Taşıyor", "Moving"), of(n, all)),
        Some(Doing::Returning) => working(t("Geri getiriyor", "Bringing back"), Words::default()),
        Some(Doing::Emptying(n, all)) => working(t("Boşaltıyor", "Emptying"), of(n.min(all), all)),
        None if app.news.as_ref().is_some_and(|n| n.tone == Tone::Bad) => {
            (RingState::Failed, Words::default(), Words::default())
        }
        None => (RingState::Idle, Words::default(), Words::default()),
    }
}

fn news(app: &Space) -> Option<Node<Msg>> {
    let n = app.news.as_ref()?;
    let mut all = vec![note(n.tone, &n.title, &n.detail)];
    if !app.last.is_empty() && app.doing.is_none() {
        let back = link(t("Geri getir", "Bring back"), Msg::Undo).id("undo").size(15.0).node();
        all.push(back.pad_each(18.0, 0.0, 0.0, 0.0));
    }
    Some(column(all).gap(6.0).width(FILL).max_width(frame::READABLE))
}

fn looking(app: &Space, env: &Env) -> Node<Msg> {
    let (state, word, detail) = activity(app);
    if app.failed {
        return sheet("failed", t("Dosyalarına bakılamadı.", "Your files could not be looked at."))
            .lead(t("Hiçbir şey değişmedi. Biraz sonra yeniden dene.", "Nothing was changed. Try again in a moment."))
            .state(RingState::Failed, Words::default(), Words::default())
            .right(action(t("Yeniden bak", "Look again"), Msg::Look))
            .draw(env);
    }
    sheet("looking", t("Diskte ne var, bakılıyor.", "Looking at what is on the disk."))
        .lead(t(
            "Bu bir iki dakika sürebilir. Hiçbir şey silinmez, yalnızca bakılır.",
            "This can take a minute or two. Nothing is deleted, this only looks.",
        ))
        .state(state, word, detail)
        .draw(env)
}

/// Whether it is time to do something about it.
fn is_low(r: &Report) -> bool {
    r.free < 10_000_000_000 || r.free < r.total / 20
}

fn home(app: &Space, r: &Report, env: &Env) -> Node<Msg> {
    let (state, word, detail) = activity(app);
    let (free, total) = (bytes(r.free), bytes(r.total));
    let title = if is_low(r) {
        t(format!("Yer azaldı, {} boş.", free.tr), format!("Space is running low: {} free.", free.en))
    } else {
        t(format!("{} boş yer var.", free.tr), format!("There is {} of free space.", free.en))
    };
    let mut parts: Vec<Node<Msg>> = news(app).into_iter().collect();
    parts.push(bar(r, env));
    let all = ways(r);
    let nothing = all.is_empty();
    if nothing {
        parts.push(frame::lead(t(
            "Dosyaların arasında boşuna yer tutan bir şey görünmüyor.",
            "Nothing among your files seems to take up space for no reason.",
        )));
    }
    let apps = way(
        "apps",
        None,
        t("Uygulamalar", "Apps"),
        t("Kullanmadıklarını kaldırırsan yer açılır", "Removing the ones you do not use frees space"),
        Words::default(),
        Some(Msg::ShowApps),
    );
    parts.push(rows(all.into_iter().chain([apps])));
    if r.unread > 0 {
        let n = count(r.unread, "klasör", "folder", "folders");
        parts.push(frame::small(t(
            format!("{} okunamadı, içi hesaba katılmadı.", n.tr),
            format!("{} could not be read and is not counted.", n.en),
        )));
    }
    let lead = t(
        format!("Disk {}. Aşağıdakilere bak, istemediklerini sen seç. Kendiliğinden hiçbir şey silinmez.", total.tr),
        format!(
            "The disk has {}. Have a look below and choose what you do not want. Nothing is deleted by itself.",
            total.en
        ),
    );
    sheet("home", title)
        .lead(lead)
        .parts(parts)
        .state(state, word, detail)
        .right(link(t("Yeniden bak", "Look again"), Msg::Look).id("look").enabled(app.doing.is_none()))
        .draw(env)
}

/// The groups that have something in them.
fn ways(r: &Report) -> Vec<Node<Msg>> {
    let sum = |all: &[Thing]| bytes(all.iter().map(|t| t.room).sum());
    let mut all = Vec::new();
    let mut add = |id, n: usize, title, detail, size: Words, page| {
        if n > 0 {
            all.push(way(id, None, title, detail, size, Some(Msg::Go(page))));
        }
    };
    let files = |n| count(n, "dosya", "file", "files");
    add(
        "films",
        r.films.len(),
        t("Filmler ve videolar", "Films and videos"),
        files(r.films.len()),
        sum(&r.films),
        Page::Films,
    );
    add(
        "large",
        r.large.len(),
        t("Diğer büyük dosyalar", "Other large files"),
        files(r.large.len()),
        sum(&r.large),
        Page::Large,
    );
    let quiet = t("Üç aydan uzun süredir dokunulmamış", "Not touched for more than three months");
    add("still", r.still.len(), t("Eski indirilenler", "Old downloads"), quiet, sum(&r.still), Page::Still);
    let copies: u64 = r.copies.iter().map(crate::copies::Copies::room).sum();
    let once = t("Her birinden bir tane kalır", "One of each stays");
    add(
        "copies",
        r.copies.len(),
        t("Aynı dosyanın kopyaları", "Copies of the same file"),
        once,
        bytes(copies),
        Page::Copies,
    );
    let left = count(r.left.len(), "uygulama", "app", "apps");
    add(
        "left",
        r.left.len(),
        t("Kaldırılan uygulamalardan kalanlar", "Left over from removed apps"),
        left,
        sum(&r.left),
        Page::Left,
    );
    let thrown = count(r.thrown, "öğe", "item", "items");
    add("trash", r.thrown, t("Çöp kutusu", "Trash"), thrown, bytes(r.sizes.trash), Page::Trash);
    all
}

/// The disk as a line, with names and sizes under it.
fn bar(r: &Report, env: &Env) -> Node<Msg> {
    let s = r.sizes;
    let own = s.films + s.pictures + s.music + s.other + s.apps + s.trash;
    let used = r.total.saturating_sub(r.free);
    let p = env.palette();
    let tone = |by: f32| Some(Ink::Raw(p.accent.mix(p.panel, by)));
    let parts: Vec<(Words, u64, Option<Ink>)> = [
        (t("Filmler", "Films"), s.films, tone(0.0)),
        (t("Fotoğraflar", "Photos"), s.pictures, tone(0.3)),
        (t("Müzik", "Music"), s.music, tone(0.5)),
        (t("Diğer dosyalar", "Other files"), s.other, tone(0.65)),
        (t("Uygulama verileri", "App data"), s.apps, Some(Ink::Raw(p.text3.mix(p.panel, 0.15)))),
        (t("Çöp kutusu", "Trash"), s.trash, Some(Ink::Red)),
        (
            t("Sistem ve uygulamalar", "System and apps"),
            used.saturating_sub(own),
            Some(Ink::Raw(p.text3.mix(p.panel, 0.55))),
        ),
        (t("Boş", "Free"), r.free, None),
    ]
    .into_iter()
    .filter(|(_, size, _)| *size > 0)
    .collect();
    let total = r.total.max(1) as f32;
    let line = row(parts.iter().map(|(_, size, ink)| {
        let piece = space().width(Length::Fill((*size as f32 / total).max(0.008))).height(26.0);
        paint(piece, *ink)
    }))
    .gap(2.0)
    .width(FILL)
    .radius(hale_ui::tokens::RADIUS)
    .clip();
    let in_a_row = if env.width < 760.0 { 3 } else { 4 };
    let names = parts.chunks(in_a_row).map(|some| {
        let mut all: Vec<Node<Msg>> = some
            .iter()
            .map(|(name, size, ink)| {
                let words = column([
                    text(name).size(14.0).medium().lines(1).node(),
                    text(bytes(*size)).size(14.0).ink(Ink::Text2).node(),
                ]);
                row([paint(space().width(4.0).height(34.0), *ink), words.width(FILL)]).gap(10.0).width(FILL)
            })
            .collect();
        all.resize_with(in_a_row, || space().width(FILL));
        row(all).gap(20.0).width(FILL)
    });
    let mut all = vec![line];
    all.extend(names);
    column(all).gap(14.0).width(FILL).max_width(820.0)
}

fn paint(node: Node<Msg>, ink: Option<Ink>) -> Node<Msg> {
    match ink {
        Some(ink) => node.back(ink),
        None => node.edge(Ink::Border, [1.0; 4]),
    }
}

/// The name of a file or folder.
fn name(path: &Path) -> String {
    shown(&path.file_name().unwrap_or_default().to_string_lossy())
}

/// Where it is, in words.
fn place(path: &Path) -> Words {
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => same(shown(&p.to_string_lossy().replace('/', " › "))),
        None => t("Ev klasörün", "Your home folder"),
    }
}

fn joined(a: Words, b: Words) -> Words {
    t(format!("{} · {}", a.tr, b.tr), format!("{} · {}", a.en, b.en))
}

fn items(app: &Space) -> Vec<Item> {
    let day = |ns: i64| time::ago(ns / 1_000_000, app.now());
    if app.page == Page::Copies {
        let all = app.report.iter().flat_map(|r| &r.copies);
        return all
            .map(|c| {
                let n = number(c.others.len());
                let k = place(&c.kept.path);
                let more = if c.others.len() == 1 { "copy goes" } else { "copies go" };
                let detail = t(
                    format!("Kalan: {} · {} kopya gider", k.tr, n.tr),
                    format!("Stays in: {} · {} {more}", k.en, n.en),
                );
                item(name(&c.kept.path)).detail(detail).right(bytes(c.room()))
            })
            .collect();
    }
    let left = app.page == Page::Left;
    let one = |(thing, room): (&Thing, u64)| {
        let when = day(thing.last);
        let (title, detail) = if left {
            (app_name(&name(&thing.path)), t(format!("Son kullanım {}", when.tr), format!("Last used {}", when.en)))
        } else {
            let mut path = name(&thing.path);
            if thing.inside.is_some() {
                path.push('/');
            }
            (path, joined(place(&thing.path), when))
        };
        item(title).detail(detail).right(bytes(room))
    };
    app.listed().into_iter().map(one).collect()
}

/// `com.spotify.Client` is called Spotify by everybody.
pub(crate) fn app_name(id: &str) -> String {
    let parts: Vec<&str> = id.split('.').collect();
    let plain = ["desktop", "app", "client", "application", "linux", "gui"];
    let last = parts.last().copied().unwrap_or(id);
    let best =
        if plain.contains(&last.to_lowercase().as_str()) && parts.len() > 2 { parts[parts.len() - 2] } else { last };
    let mut letters = best.replace('_', " ").chars().collect::<Vec<_>>();
    if let Some(first) = letters.first_mut().filter(|c| c.is_ascii_lowercase()) {
        first.make_ascii_uppercase();
    }
    letters.into_iter().collect()
}

fn list(app: &Space, env: &Env) -> Node<Msg> {
    let (title, lead) = match app.page {
        Page::Films => (
            t("Filmler ve videolar", "Films and videos"),
            t(
                "En büyüğü en üstte. Kendi çektiklerin de burada olabilir.",
                "The largest first. Some may be videos you made yourself.",
            ),
        ),
        Page::Large => (
            t("Diğer büyük dosyalar", "Other large files"),
            t(
                "En büyüğü en üstte. Ne olduğunu bilmediğin dosyaya önce bak.",
                "The largest first. Look at a file before it goes if you do not know it.",
            ),
        ),
        Page::Still => (
            t("Eski indirilenler", "Old downloads"),
            t(
                "Üç aydan uzun süredir değişmemişler ve son açılanlar arasında yoklar.",
                "They have not changed for more than three months, and you have not opened them lately.",
            ),
        ),
        Page::Copies => (
            t("Aynı dosyanın kopyaları", "Copies of the same file"),
            t(
                "İçleri birebir aynı. Seçtiğin her dosyadan bir tane kalır, fazlası gider.",
                "Their content is exactly the same. One of each you choose stays, the rest goes.",
            ),
        ),
        _ => (
            t("Kaldırılan uygulamalardan kalanlar", "Left over from removed apps"),
            t(
                "Uygulamayı bir daha kurarsan ayarların ve içindeki veriler yeni baştan başlar.",
                "If you install the app again, its settings and data start afresh.",
            ),
        ),
    };
    let (state, word, detail) = activity(app);
    let all = items(app);
    let n = app.chosen.len();
    let empty = all.is_empty();
    let picked: Vec<bool> = app.listed().iter().map(|(thing, _)| app.chosen.contains(&thing.path)).collect();
    let every = !picked.is_empty() && picked.iter().all(|p| *p);
    let mut parts: Vec<Node<Msg>> = news(app).into_iter().collect();
    if empty {
        parts.push(frame::lead(t("Burada bir şey kalmadı.", "There is nothing left here.")));
    } else {
        let words = if every { t("Hiçbirini seçme", "Choose none") } else { t("Hepsini seç", "Choose all") };
        let head = row([
            group(count(all.len(), "öğe", "item", "items")).width(FILL),
            link(words, Msg::All).id("all").size(15.0).enabled(app.doing.is_none()).node(),
        ]);
        parts.push(head.width(FILL).max_width(820.0));
        parts.push(choices("list", all, picked, Msg::Toggle).height(FILL).max_width(820.0));
    }
    let detail = if app.doing.is_none() && n > 0 {
        let (n, size) = (number(n), bytes(app.gain()));
        t(format!("{} seçili, {}", n.tr, size.tr), format!("{} chosen, {}", n.en, size.en))
    } else {
        detail
    };
    let mut page = sheet("list page", title)
        .lead(lead)
        .back(t("Disk", "Disk"), Msg::Go(Page::Home))
        .fills(column(parts).gap(12.0).fill())
        .state(state, word, detail);
    if !empty {
        let on = n > 0 && app.doing.is_none();
        if env.width >= 760.0 {
            page = page.right(link(t("Göster", "Show"), Msg::Show).id("show").enabled(on));
        }
        page = page.right(action(t("Çöp kutusuna taşı", "Move to trash"), Msg::Throw).enabled(on));
    }
    page.draw(env)
}

fn trash(app: &Space, r: &Report, env: &Env) -> Node<Msg> {
    let (state, word, detail) = activity(app);
    let size = bytes(r.sizes.trash);
    let mut parts: Vec<Node<Msg>> = news(app).into_iter().collect();
    let empty = r.thrown == 0;
    let title = if empty {
        t("Çöp kutusu boş.", "The trash is empty.")
    } else {
        t(format!("Çöp kutusunda {} var.", size.tr), format!("There is {} in the trash.", size.en))
    };
    let lead = if empty {
        t("Sildiğin dosyalar önce buraya gelir.", "Files that you delete come here first.")
    } else {
        t("Boşaltınca içindekiler geri gelmez.", "Once it is emptied, nothing in it comes back.")
    };
    if !empty {
        let look = way(
            "show trash",
            None,
            t("İçine bak", "Look inside"),
            t("Gereken bir şeyi oradan geri alabilirsin", "You can take back what you still need"),
            count(r.thrown, "öğe", "item", "items"),
            Some(Msg::ShowTrash),
        );
        parts.push(rows([look]));
        if app.points > 0 {
            parts.push(frame::small(points(app.points)));
        }
    }
    let mut page = sheet("trash", title)
        .lead(lead)
        .back(t("Disk", "Disk"), Msg::Go(Page::Home))
        .parts(parts)
        .state(state, word, detail);
    if !empty {
        let held = env.held("empty");
        let words = if held > 0.0 {
            t("Basılı tut…", "Keep holding…")
        } else {
            t("Boşaltmak için basılı tut", "Hold to empty")
        };
        page = page.right(action(words, Msg::Empty).id("empty").hold(HOLD).enabled(app.doing.is_none()));
        if held > 0.0 {
            page = page.state(RingState::Closing(held), t("Boşaltılacak", "About to empty"), Words::default());
        }
    }
    page.draw(env)
}

/// What restore points mean for the room on the disk.
fn points(n: usize) -> Words {
    let n = count(n, "geri dönüş noktan", "restore point", "restore points");
    t(
        format!("{} var. Onların tuttuğu eski dosyalar, noktalar silinene kadar yer kaplar.", n.tr),
        format!("You have {}. Old files that they keep take up space until the points are deleted.", n.en),
    )
}

/// What to say when the trash has been emptied.
pub(crate) fn emptied(done: Result<Emptied, Why>, before: u64, kept: usize) -> News {
    let e = match done {
        Ok(e) if e.gone > 0 => e,
        _ => {
            return News {
                tone: Tone::Bad,
                title: t("Çöp kutusu boşaltılamadı.", "The trash could not be emptied."),
                detail: t("İçindekiler duruyor.", "Everything is still in it."),
            };
        }
    };
    let freed = bytes(e.freed);
    let title = t(format!("{} yer açıldı.", freed.tr), format!("{} of space is free now.", freed.en));
    let (tone, detail) = if e.stayed > 0 {
        let n = count(e.stayed, "öğe", "item", "items");
        (Tone::Care, t(format!("{} silinemedi.", n.tr), format!("{} could not be deleted.", n.en)))
    } else if e.freed < before / 2 && kept > 0 {
        (Tone::Care, points(kept))
    } else {
        (Tone::Good, Words::default())
    };
    News { tone, title, detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_called_what_people_call_them() {
        assert_eq!(app_name("com.spotify.Client"), "Spotify");
        assert_eq!(app_name("org.mozilla.firefox"), "Firefox");
        assert_eq!(app_name("org.telegram.desktop"), "Telegram");
        assert_eq!(app_name("org.videolan.VLC"), "VLC");
    }

    #[test]
    fn room_that_restore_points_keep_is_explained() {
        let e = |freed| Ok(Emptied { gone: 3, stayed: 0, freed });
        assert!(emptied(e(10), 1000, 2).detail.tr.contains("geri dönüş noktan"));
        assert!(emptied(e(900), 1000, 2).detail.is_empty());
        assert!(emptied(e(10), 1000, 0).detail.is_empty());
        assert_eq!(emptied(Err(Why::Full), 0, 0).tone, Tone::Bad);
    }
}
