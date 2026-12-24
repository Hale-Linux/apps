//! What the window looks like.

use crate::{
    app::{Backup, Doing, Msg, Page},
    disks::{Cover, Disk},
    run::{Progress, Why},
};
use hale_apps_common::{
    count,
    frame::{self, button, main_button, reaching, rows, sheet, way},
    shown, time,
};
use hale_ui::{Words, item, lang::bytes, prelude::*};
use std::path::Path;

/// How long the button that erases a disk has to be held, in milliseconds.
const HOLD: f32 = 2500.0;

/// Draws the open page.
pub fn draw(app: &Backup, env: &Env) -> Node<Msg> {
    match app.page {
        Page::Unlock => unlock(app, env),
        Page::Prepare => prepare(app, env),
        Page::Settings => settings(app, env),
        Page::Skipped => skipped(app, env),
        _ => home(app, env),
    }
}

/// The ring, a word for it, and more about it.
pub(crate) fn activity(app: &Backup) -> (RingState, Words, Words) {
    let of = |done: u64, all: u64| {
        let (a, b) = (bytes(done), bytes(all));
        if all == 0 { Words::default() } else { t(format!("{} / {}", a.tr, b.tr), format!("{} of {}", a.en, b.en)) }
    };
    let (word, detail) = match app.doing {
        None if app.news.as_ref().is_some_and(|n| n.tone == Tone::Bad) => {
            return (RingState::Failed, Words::default(), Words::default());
        }
        None => return (RingState::Idle, Words::default(), Words::default()),
        Some(Doing::Backing(Progress::Looking(0))) => (t("Başlıyor", "Starting"), Words::default()),
        Some(Doing::Backing(Progress::Looking(n))) => {
            (t("Neler değişmiş, bakıyor", "Looking for changes"), count(n, "dosya", "file", "files"))
        }
        Some(Doing::Backing(Progress::Copying(a, b))) => (t("Yedekliyor", "Backing up"), of(a, b)),
        Some(Doing::Restoring(a, b)) => (t("Geri getiriyor", "Bringing back"), of(a, b)),
        Some(Doing::Checking(a, b)) => (t("Denetliyor", "Checking"), of(a, b)),
        Some(Doing::Moment) => (t("Bir an", "One moment"), Words::default()),
    };
    (RingState::Working, word, detail)
}

/// What came of the last thing, with a link when it leads somewhere.
pub(crate) fn news(app: &Backup, link_to: Option<Node<Msg>>) -> Option<Node<Msg>> {
    let n = app.news.as_ref()?;
    let all = std::iter::once(frame::news(n.tone, &n.title, &n.detail)).chain(link_to);
    Some(column(all).gap(12.0).width(FILL).max_width(frame::READABLE))
}

fn part(app: &Backup) -> Option<Node<Msg>> {
    let (done, all) = match app.doing? {
        Doing::Backing(Progress::Copying(a, b)) | Doing::Restoring(a, b) | Doing::Checking(a, b) if b > 0 => (a, b),
        _ => return None,
    };
    Some(progress(done as f32 / all as f32).bytes(done, all).node().width(FILL))
}

fn home(app: &Backup, env: &Env) -> Node<Msg> {
    let (state, word, detail) = activity(app);
    let last = app.state.last.as_ref();
    let title = match last {
        Some(l) => {
            let when = time::ago(l.done, app.now());
            t(format!("Son yedek {}.", when.tr), format!("Last backup {}.", when.en))
        }
        None => t("Henüz yedeğin yok.", "You have no backup yet."),
    };
    let disk = app.disk();
    let lead = match (disk, last) {
        (None, Some(l)) => t(
            format!("Yenilemek için “{}” adlı diski tak.", l.disk),
            format!("Plug in the disk “{}” to bring it up to date.", l.disk),
        ),
        (None, None) => t(
            "Bir USB disk tak. Dosyalarının birer kopyası ona yazılır; bilgisayara bir şey olursa oradan geri gelir.",
            "Plug in a USB disk. Copies of your files go there and come back if something happens to the computer.",
        ),
        (Some(d), _) => about(d),
    };
    let mut parts: Vec<Node<Msg>> = Vec::new();
    let more = (!app.skipped.is_empty() && app.doing.is_none()).then(|| {
        button(t("Neler dışarıda kaldı?", "What was left out?"), Msg::Go(Page::Skipped)).id("skipped").size(15.0).node()
    });
    parts.extend(news(app, more));
    parts.extend(part(app));
    let busy = app.doing.is_some();
    if !busy {
        if let Some(all) = app.disks.as_ref().filter(|d| d.len() > 1) {
            let picked = disk.and_then(|d| all.iter().position(|o| o.outer == d.outer));
            let items: Vec<_> =
                all.iter().map(|d| item(d.name.clone()).detail(cover(d)).right(bytes(d.size))).collect();
            let high = 68.0 * items.len().min(4) as f32;
            parts.push(reaching(choice("disks", items, picked, Msg::Pick).flush().node().height(high)));
        }
        let mut ways = Vec::new();
        if disk.is_some_and(|d| d.cover != Cover::Blank) {
            ways.push(way(
                "look",
                None,
                t("Yedeğin içine bak", "Look into the backup"),
                t("Tek bir dosyayı ya da her şeyi geri getir", "Bring back a single file or everything"),
                Words::default(),
                Some(Msg::Look),
            ));
        }
        let taken = if app.state.settings {
            t("Dosyalar ve uygulama ayarları", "Files and app settings")
        } else {
            t("Gizli olmayan bütün dosyalar", "All files that are not hidden")
        };
        ways.push(way(
            "settings",
            None,
            t("Seçenekler", "Options"),
            taken,
            Words::default(),
            Some(Msg::Go(Page::Settings)),
        ));
        parts.push(rows(ways));
    }
    let mut page = sheet("home", title).lead(lead).parts(parts).state(state, word, detail);
    page = match (disk, app.doing) {
        (_, Some(Doing::Moment)) => page,
        (_, Some(_)) => page.right(button(t("Durdur", "Stop"), Msg::Stop).id("stop")),
        (None, None) => page,
        (Some(d), None) => {
            let words = match d.cover {
                Cover::Locked => t("Kilidini aç", "Unlock"),
                _ => t("Şimdi yedekle", "Back up now"),
            };
            if d.mount.is_some() {
                page = page.right(button(t("Diski çıkar", "Eject"), Msg::Eject).id("eject"));
            }
            page.right(
                main_button(words, Msg::Start)
                    .id("start")
                    .enabled(d.cover == Cover::Locked || crate::work::is_ready(d)),
            )
        }
    };
    page.draw(env)
}

fn cover(d: &Disk) -> Words {
    match d.cover {
        _ if d.sealed => t("Yazmaya kapalı", "Cannot be written to"),
        Cover::Open => t("Parolasız", "Without a password"),
        Cover::Unlocked => t("Parolalı, kilidi açık", "With a password, unlocked"),
        Cover::Locked => t("Parolalı, kilitli", "With a password, locked"),
        Cover::Blank => t("İçi okunamıyor", "Cannot be read"),
    }
}

fn about(d: &Disk) -> Words {
    let n = &d.name;
    match d.cover {
        _ if d.sealed => t(
            format!("“{n}” takılı ama yazmaya kapalı. Üzerinde küçük bir kilit düğmesi olabilir."),
            format!("“{n}” is plugged in but cannot be written to. It may have a small lock switch."),
        ),
        Cover::Locked => t(format!("“{n}” takılı ve kilitli."), format!("“{n}” is plugged in and locked.")),
        Cover::Blank => t(
            format!("“{n}” takılı ama bu bilgisayar içini okuyamıyor. Seçenekler'den yedek için hazırlayabilirsin."),
            format!(
                "“{n}” is plugged in, but this computer cannot read it. You can prepare it for backups under Options."
            ),
        ),
        Cover::Open | Cover::Unlocked => t(
            format!("“{n}” takılı. Üzerindeki başka dosyalara dokunulmaz."),
            format!("“{n}” is plugged in. Other files on it are not touched."),
        ),
    }
}

fn unlock(app: &Backup, env: &Env) -> Node<Msg> {
    let (state, word, detail) = activity(app);
    let name = app.disk().map(|d| d.name.clone()).unwrap_or_default();
    let field = password("password", t("Diskin parolası", "Password of the disk"), &app.password.0, Msg::Password);
    let field = field.on_submit(Msg::Unlock).node().width(FILL).max_width(420.0);
    sheet("unlock", t(format!("“{name}” kilitli."), format!("“{name}” is locked.")))
        .back(t("Yedek", "Backup"), Msg::Go(Page::Home))
        .parts(news(app, None).into_iter().chain([field]))
        .state(state, word, detail)
        .right(
            main_button(t("Kilidini aç", "Unlock"), Msg::Unlock)
                .id("unlock")
                .enabled(!app.password.0.is_empty() && app.doing.is_none()),
        )
        .draw(env)
}

fn prepare(app: &Backup, env: &Env) -> Node<Msg> {
    let (mut state, mut word, mut detail) = activity(app);
    let Some(disk) = app.disk() else { return home(app, env) };
    let size = bytes(disk.size);
    let warning = frame::news(
        Tone::Bad,
        t(
            format!("“{}” diskindeki ({}) her şey silinir.", disk.name, size.tr),
            format!("Everything on “{}” ({}) will be erased.", disk.name, size.en),
        ),
        t(
            "Geri getirilemez. Üzerinde sana gereken bir şey varsa önce başka yere kopyala.",
            "It cannot be brought back. If you need anything on it, copy it somewhere else first.",
        ),
    );
    let first = password("password", t("Yeni parola", "New password"), &app.password.0, Msg::Password);
    let first = first.hint(t("En az 8 karakter", "At least 8 characters"));
    let mut second = password("again", t("Bir daha", "Once more"), &app.password.1, Msg::Again);
    if !app.password.1.is_empty() && app.password.0 != app.password.1 {
        second = second.error(t("İkisi aynı değil", "The two are not the same"));
    }
    let fields = column([first.node().width(FILL), second.node().width(FILL)]).gap(20.0).width(FILL).max_width(420.0);
    let forgotten = frame::small(t(
        "Parolayı unutursan yedeği hiç kimse açamaz, biz de açamayız. Disk başka Linux bilgisayarlarda da açılır, Windows ve Mac'te açılmaz.",
        "If you forget the password, nobody can open the backup, and neither can we. The disk also opens on other Linux computers, but not on Windows or a Mac.",
    ));
    let held = env.held("prepare");
    if held > 0.0 {
        (state, word, detail) = (RingState::Closing(held), t("Disk silinecek", "About to erase"), Words::default());
    }
    let words = if held > 0.0 {
        t("Basılı tut…", "Keep holding…")
    } else {
        t("Silmek için basılı tut", "Hold to erase")
    };
    let ready = app.is_password_good() && app.doing.is_none();
    sheet("prepare", t("Diski parolayla koru", "Protect the disk with a password"))
        .lead(t(
            "Disk kaybolursa bulan kişi dosyalarını okuyamaz. Bunun için diskin baştan hazırlanması gerekir.",
            "If the disk is lost, whoever finds it cannot read your files. For this the disk has to be set up anew.",
        ))
        .back(t("Seçenekler", "Options"), Msg::Go(Page::Settings))
        .parts(news(app, None).into_iter().chain([warning, fields, forgotten]))
        .state(state, word, detail)
        .right(main_button(words, Msg::Prepare).id("prepare").hold(HOLD).enabled(ready))
        .draw(env)
}

fn settings(app: &Backup, env: &Env) -> Node<Msg> {
    let taken = toggle("take settings", t("Uygulama ayarlarını da al", "Take app settings along"), app.state.settings, Msg::Settings)
        .detail(t(
            "Tarayıcı ve posta gibi uygulamaların verileri. Bunlarda açık oturumların ve parolaların da olabilir: disk parolasızsa bulan kişi onları da görür.",
            "The data of apps such as browser and mail. It may hold sessions and passwords: on a disk without a password, whoever finds it sees them too.",
        ));
    let remind = toggle(
        "remind",
        t("Uzun süre geçerse hatırlat", "Remind me when it has been a while"),
        app.state.remind,
        Msg::Remind,
    )
    .detail(t(
        "Son yedek bir haftadan eskiyse sessiz bir bildirim gelir.",
        "A quiet notice when the last backup is more than a week old.",
    ));
    let mut ways = Vec::new();
    if let Some(d) = app.disk() {
        if app.is_known(d) && d.cover != Cover::Locked {
            ways.push(way(
                "check",
                None,
                t("Yedeği denetle", "Check the backup"),
                t("Diskteki her dosya baştan sona okunur", "Every file on the disk is read from start to end"),
                Words::default(),
                Some(Msg::Check),
            ));
        }
        if d.cover != Cover::Unlocked && !d.sealed {
            ways.push(way(
                "protect",
                None,
                t("Diski parolayla koru", "Protect the disk with a password"),
                t("Diski siler ve baştan hazırlar", "Erases the disk and sets it up anew"),
                Words::default(),
                Some(Msg::Go(Page::Prepare)),
            ));
        }
    }
    let toggles = rows([taken.flush().node(), remind.flush().node()]);
    let (state, word, detail) = activity(app);
    sheet("settings", t("Seçenekler", "Options"))
        .back(t("Yedek", "Backup"), Msg::Go(Page::Home))
        .parts([toggles, rows(ways)])
        .state(state, word, detail)
        .draw(env)
}

fn skipped(app: &Backup, env: &Env) -> Node<Msg> {
    let items: Vec<_> = app
        .skipped
        .iter()
        .take(500)
        .map(|(path, why)| item(name(path)).detail(joined(place(path), because(*why))))
        .collect();
    sheet("skipped", t("Bunlar yedekte yok.", "These are not in the backup."))
        .lead(t(
            "Gerisi yerinde. Bunlar bir sonraki yedekte yeniden denenir.",
            "Everything else is. The next backup tries these again.",
        ))
        .back(t("Yedek", "Backup"), Msg::Go(Page::Home))
        .fills(
            reaching(choice("list", items, None, |_| Msg::Go(Page::Skipped)).flush().node().height(FILL)).height(FILL),
        )
        .state(RingState::Idle, Words::default(), Words::default())
        .draw(env)
}

fn because(why: Why) -> Words {
    match why {
        Why::Changing => t("Sürekli değişiyordu", "It kept changing"),
        Why::Unreadable => t("Okunamadı", "It could not be read"),
        Why::TooLarge => t("Bu disk 4 GB'tan büyük dosya almıyor", "This disk does not take files over 4 GB"),
        Why::Refused => t("Disk bu dosyayı almadı", "The disk did not take this file"),
    }
}

/// The name of a file or folder.
pub(crate) fn name(path: &Path) -> String {
    shown(&path.file_name().unwrap_or_default().to_string_lossy())
}

/// Where it is, in words.
pub(crate) fn place(path: &Path) -> Words {
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => same(shown(&p.to_string_lossy().replace('/', " › "))),
        None => t("Ev klasörün", "Your home folder"),
    }
}

pub(crate) fn joined(a: Words, b: Words) -> Words {
    t(format!("{} · {}", a.tr, b.tr), format!("{} · {}", a.en, b.en))
}
