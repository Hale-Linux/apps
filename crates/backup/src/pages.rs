//! What the window looks like, and what it says.

use crate::{
    app::{Backup, Doing, Msg, News, Page},
    disks::{Cover, Disk},
    restore,
    run::{End, Outcome, Progress, Why},
    state::State,
};
use hale_apps_common::{
    count,
    frame::{self, rows, sheet, way},
    shown, time,
};
use hale_ui::{Words, item, lang::bytes, prelude::*};
use rustix::io::Errno;
use std::path::{Path, PathBuf};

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
    let link_to = link_to.map(|l| l.pad_each(18.0, 0.0, 0.0, 0.0));
    let all = std::iter::once(note(n.tone, &n.title, &n.detail)).chain(link_to);
    Some(column(all).gap(6.0).width(FILL).max_width(frame::READABLE))
}

fn part(app: &Backup) -> Option<Node<Msg>> {
    let (done, all) = match app.doing? {
        Doing::Backing(Progress::Copying(a, b)) | Doing::Restoring(a, b) | Doing::Checking(a, b) if b > 0 => (a, b),
        _ => return None,
    };
    Some(progress(done as f32 / all as f32).bytes(done, all).node().width(FILL).max_width(820.0))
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
    let more = (!app.skipped.is_empty() && app.doing.is_none())
        .then(|| link(t("Neler dışarıda kaldı?", "What was left out?"), Msg::Go(Page::Skipped)).id("skipped").size(15.0).node());
    parts.extend(news(app, more));
    parts.extend(part(app));
    let busy = app.doing.is_some();
    if !busy {
        if let Some(all) = app.disks.as_ref().filter(|d| d.len() > 1) {
            let picked = disk.and_then(|d| all.iter().position(|o| o.outer == d.outer));
            let items: Vec<_> = all.iter().map(|d| item(d.name.clone()).detail(cover(d)).right(bytes(d.size))).collect();
            let high = 68.0 * items.len().min(4) as f32;
            parts.push(choice("disks", items, picked, Msg::Pick).height(high).max_width(820.0));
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
        ways.push(way("settings", None, t("Seçenekler", "Options"), taken, Words::default(), Some(Msg::Go(Page::Settings))));
        parts.push(rows(ways));
    }
    let mut page = sheet("home", title).lead(lead).parts(parts).state(state, word, detail);
    page = match (disk, app.doing) {
        (_, Some(Doing::Moment)) => page,
        (_, Some(_)) => page.right(link(t("Durdur", "Stop"), Msg::Stop).id("stop")),
        (None, None) => page,
        (Some(d), None) => {
            let words = match d.cover {
                Cover::Locked => t("Kilidini aç", "Unlock"),
                _ => t("Şimdi yedekle", "Back up now"),
            };
            if d.mount.is_some() {
                page = page.right(link(t("Diski çıkar", "Eject"), Msg::Eject).id("eject"));
            }
            page.right(action(words, Msg::Start).id("start").enabled(d.cover == Cover::Locked || crate::work::is_ready(d)))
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
            format!("“{n}” is plugged in, but this computer cannot read it. You can prepare it for backups under Options."),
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
        .right(action(t("Kilidini aç", "Unlock"), Msg::Unlock).enabled(!app.password.0.is_empty() && app.doing.is_none()))
        .draw(env)
}

fn prepare(app: &Backup, env: &Env) -> Node<Msg> {
    let (mut state, mut word, mut detail) = activity(app);
    let Some(disk) = app.disk() else { return home(app, env) };
    let size = bytes(disk.size);
    let warning = note(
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
    let words = if held > 0.0 { t("Basılı tut…", "Keep holding…") } else { t("Silmek için basılı tut", "Hold to erase") };
    let ready = app.is_password_good() && app.doing.is_none();
    sheet("prepare", t("Diski parolayla koru", "Protect the disk with a password"))
        .lead(t(
            "Disk kaybolursa bulan kişi dosyalarını okuyamaz. Bunun için diskin baştan hazırlanması gerekir.",
            "If the disk is lost, whoever finds it cannot read your files. For this the disk has to be set up anew.",
        ))
        .back(t("Seçenekler", "Options"), Msg::Go(Page::Settings))
        .parts(news(app, None).into_iter().chain([warning, fields, forgotten]))
        .state(state, word, detail)
        .right(action(words, Msg::Prepare).id("prepare").hold(HOLD).enabled(ready))
        .draw(env)
}

fn settings(app: &Backup, env: &Env) -> Node<Msg> {
    let taken = toggle("take settings", t("Uygulama ayarlarını da al", "Take app settings along"), app.state.settings, Msg::Settings)
        .detail(t(
            "Tarayıcı ve posta gibi uygulamaların verileri. Bunlarda açık oturumların ve parolaların da olabilir: disk parolasızsa bulan kişi onları da görür.",
            "The data of apps such as browser and mail. It may hold sessions and passwords: on a disk without a password, whoever finds it sees them too.",
        ));
    let remind = toggle("remind", t("Uzun süre geçerse hatırlat", "Remind me when it has been a while"), app.state.remind, Msg::Remind)
        .detail(t("Son yedek bir haftadan eskiyse sessiz bir bildirim gelir.", "A quiet notice when the last backup is more than a week old."));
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
    let toggles = column([taken.node().width(FILL), remind.node().width(FILL)]).gap(26.0).width(FILL).max_width(frame::READABLE);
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
        .lead(t("Gerisi yerinde. Bunlar bir sonraki yedekte yeniden denenir.", "Everything else is. The next backup tries these again."))
        .back(t("Yedek", "Backup"), Msg::Go(Page::Home))
        .fills(choice("list", items, None, |_| Msg::Go(Page::Skipped)).height(FILL).max_width(820.0))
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

/// Bad news.
pub(crate) fn bad(title: Words, detail: Words) -> News {
    News { tone: Tone::Bad, title, detail }
}

fn good(title: Words, detail: Words) -> News {
    News { tone: Tone::Good, title, detail }
}

/// What to say after a run.
pub(crate) fn backed(out: &Outcome) -> News {
    let kept = t("Şimdiye kadar yazılanlar duruyor, bir dahaki sefere kaldığı yerden sürer.", "What was written so far stays, and the next backup goes on from there.");
    match out.end {
        End::Done if out.skipped.is_empty() => {
            let (n, size) = (count(out.copied, "dosya", "file", "files"), bytes(out.bytes));
            let title = t("Yedeğin tamam.", "Your backup is complete.");
            let detail = if out.copied == 0 {
                t("Değişen bir dosya yoktu.", "No file had changed.")
            } else {
                t(
                    format!("{} ({}) yazıldı ve diskten okunarak karşılaştırıldı.", n.tr, size.tr),
                    format!("{} ({}) written, read back from the disk and compared.", n.en, size.en),
                )
            };
            good(title, detail)
        }
        End::Done => {
            let n = count(out.skipped.len(), "dosya veya klasör", "file or folder", "files or folders");
            News {
                tone: Tone::Care,
                title: t("Yedek alındı, ama eksiği var.", "The backup is done, but not complete."),
                detail: t(format!("{} dışarıda kaldı.", n.tr), format!("{} left out.", n.en)),
            }
        }
        End::Stopped => News { tone: Tone::Care, title: t("Yedek yarıda durduruldu.", "The backup was stopped."), detail: kept },
        End::Full(more) => {
            let more = bytes(more);
            bad(
                t("Diskte yer kalmadı.", "The disk is full."),
                t(
                    format!("{} daha gerekiyor. {} Daha büyük bir disk kullan ya da diskte yer aç.", more.tr, kept.tr),
                    format!("{} more is needed. {} Use a larger disk or make room on this one.", more.en, kept.en),
                ),
            )
        }
        End::Gone => bad(
            t("Diskle bağlantı koptu.", "The disk went away."),
            t(format!("{} Diski yeniden tak.", kept.tr), format!("{} Plug the disk in again.", kept.en)),
        ),
        End::NoHome => bad(t("Yedek alınamadı.", "No backup was made."), no_home()),
    }
}

/// What to say when files came back.
pub(crate) fn restored(out: &restore::Outcome) -> News {
    let n = count(out.back.len(), "dosya", "file", "files");
    let back = t(format!("{} geri geldi.", n.tr), format!("{} brought back.", n.en));
    match out.end {
        restore::End::Done if !out.failed.is_empty() => {
            let (f, more) = (name(&out.failed[0]), out.failed.len() - 1);
            let detail = if more == 0 {
                t(format!("“{f}” diskte bozulmuş ya da yazılamadı."), format!("“{f}” is damaged on the disk or could not be written."))
            } else {
                t(
                    format!("“{f}” ve {more} dosya daha diskte bozulmuş ya da yazılamadı."),
                    format!("“{f}” and {more} more are damaged on the disk or could not be written."),
                )
            };
            News { tone: Tone::Care, title: back, detail }
        }
        restore::End::Done if out.back.is_empty() => {
            good(t("Hepsi zaten yerinde.", "Everything is already there."), Words::default())
        }
        restore::End::Done if out.beside > 0 => good(
            back,
            t(
                "Yerinde başka bir hâli olanlar, adında “yedekten” yazarak yanına kondu.",
                "Where another version was in place, it was put beside it with “from backup” in its name.",
            ),
        ),
        restore::End::Done => good(back, Words::default()),
        restore::End::Stopped => News { tone: Tone::Care, title: t("Durduruldu.", "Stopped."), detail: back },
        restore::End::Full(more) => {
            let more = bytes(more);
            bad(
                t("Bilgisayarda yer kalmadı.", "There is no space left on the computer."),
                t(format!("{} {} daha gerekiyor.", back.tr, more.tr), format!("{} {} more is needed.", back.en, more.en)),
            )
        }
        restore::End::Gone => bad(t("Diskle bağlantı koptu.", "The disk went away."), back),
    }
}

/// What to say when everything was read again.
pub(crate) fn checked(n: usize, damaged: &[PathBuf]) -> News {
    let Some(first) = damaged.first() else {
        let n = count(n, "dosyanın", "file", "files");
        return good(t("Yedeğin sağlam.", "Your backup is sound."), t(format!("{} hepsi okundu.", n.tr), format!("All of {} read.", n.en)));
    };
    let (n, first) = (count(damaged.len(), "dosya", "file", "files"), name(first));
    News {
        tone: Tone::Care,
        title: t(format!("{} bozulmuş.", n.tr), format!("{} damaged.", n.en)),
        detail: t(
            format!("“{first}” gibi. Şimdi yeniden yedekle; sık olursa disk eskimiş demektir."),
            format!("Such as “{first}”. Back up again now; if this happens often, the disk is wearing out."),
        ),
    }
}

pub(crate) fn ejected() -> News {
    good(t("Diski çekebilirsin.", "You can unplug the disk."), t("Bilgisayardan ayrı bir yerde sakla.", "Keep it somewhere away from the computer."))
}

pub(crate) fn prepared() -> News {
    good(t("Disk hazır.", "The disk is ready."), t("Takınca parolasını sorar.", "It asks for its password when you plug it in."))
}

pub(crate) fn other_disk() -> Words {
    t("Takılı disk değişmiş. Hiçbir şey silinmedi.", "The disk is not the same any more. Nothing was erased.")
}

pub(crate) fn wrong_password() -> Words {
    t("Parola doğru değil.", "The password is not right.")
}

pub(crate) fn in_use() -> Words {
    t("Bu diske şu anda başka bir yedek yazılıyor.", "Another backup is being written to this disk right now.")
}

pub(crate) fn no_home() -> Words {
    t("Dosyalarının bulunduğu klasör açılamadı.", "The folder with your files could not be opened.")
}

pub(crate) fn no_backup() -> Words {
    t("Bu diskte senin yedeğin yok.", "Your backup is not on this disk.")
}

pub(crate) fn stopped() -> Words {
    t("Durduruldu. Hiçbir şey değişmedi.", "Stopped. Nothing was changed.")
}

pub(crate) fn disk_gone() -> Words {
    t("Diskle bağlantı koptu. Yeniden tak.", "The disk went away. Plug it in again.")
}

pub(crate) fn where_to() -> Words {
    t("Nereye geri gelsin?", "Where should it go?")
}

pub(crate) fn cannot_write(e: Errno) -> Words {
    eprintln!("hale-backup: the disk cannot be used: {e}");
    match e {
        Errno::ACCESS | Errno::PERM | Errno::ROFS => {
            t("Bu diske yazmaya izin yok.", "This disk cannot be written to.")
        }
        Errno::NOSPC | Errno::DQUOT => t("Diskte hiç yer yok.", "There is no space on the disk."),
        _ => t("Diske yazılamadı. Çıkarıp yeniden tak.", "The disk could not be written to. Unplug it and plug it in again."),
    }
}

pub(crate) fn cannot_read(e: Option<Errno>) -> Words {
    eprintln!("hale-backup: the backup cannot be read: {e:?}");
    t("Yedek okunamadı. Diski çıkarıp yeniden tak.", "The backup could not be read. Unplug the disk and plug it in again.")
}

/// The quiet word of the timer.
pub(crate) fn reminder(state: &State, now: i64) -> (Words, Words) {
    let last = state.last.clone().unwrap_or_default();
    let when = time::ago(last.done, now);
    (
        t(format!("Son yedek {}", when.tr), format!("Last backup {}", when.en)),
        t(
            format!("Uygun olunca “{}” diskini takıp Yedek'i açman yeter.", last.disk),
            format!("When it suits you, plug in “{}” and open Backup.", last.disk),
        ),
    )
}
