//! What became of things, in words.

use crate::{
    app::News,
    pages::name,
    restore,
    run::{End, Outcome},
    state::State,
};
use hale_apps_common::{count, time};
use hale_ui::{Words, lang::bytes, prelude::*};
use rustix::io::Errno;
use std::path::PathBuf;

/// Bad news.
pub(crate) fn bad(title: Words, detail: Words) -> News {
    News { tone: Tone::Bad, title, detail }
}

fn good(title: Words, detail: Words) -> News {
    News { tone: Tone::Good, title, detail }
}

/// What to say after a run.
pub(crate) fn backed(out: &Outcome) -> News {
    let kept = t(
        "Şimdiye kadar yazılanlar duruyor, bir dahaki sefere kaldığı yerden sürer.",
        "What was written so far stays, and the next backup goes on from there.",
    );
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
        End::Stopped => {
            News { tone: Tone::Care, title: t("Yedek yarıda durduruldu.", "The backup was stopped."), detail: kept }
        }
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
                t(
                    format!("“{f}” diskte bozulmuş ya da yazılamadı."),
                    format!("“{f}” is damaged on the disk or could not be written."),
                )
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
                t(
                    format!("{} {} daha gerekiyor.", back.tr, more.tr),
                    format!("{} {} more is needed.", back.en, more.en),
                ),
            )
        }
        restore::End::Gone => bad(t("Diskle bağlantı koptu.", "The disk went away."), back),
    }
}

/// What to say when everything was read again.
pub(crate) fn checked(n: usize, damaged: &[PathBuf]) -> News {
    let Some(first) = damaged.first() else {
        let n = count(n, "dosyanın", "file", "files");
        return good(
            t("Yedeğin sağlam.", "Your backup is sound."),
            t(format!("{} hepsi okundu.", n.tr), format!("All of {} read.", n.en)),
        );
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
    good(
        t("Diski çekebilirsin.", "You can unplug the disk."),
        t("Bilgisayardan ayrı bir yerde sakla.", "Keep it somewhere away from the computer."),
    )
}

pub(crate) fn prepared() -> News {
    good(
        t("Disk hazır.", "The disk is ready."),
        t("Takınca parolasını sorar.", "It asks for its password when you plug it in."),
    )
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
        Errno::ACCESS | Errno::PERM | Errno::ROFS => t("Bu diske yazmaya izin yok.", "This disk cannot be written to."),
        Errno::NOSPC | Errno::DQUOT => t("Diskte hiç yer yok.", "There is no space on the disk."),
        _ => t(
            "Diske yazılamadı. Çıkarıp yeniden tak.",
            "The disk could not be written to. Unplug it and plug it in again.",
        ),
    }
}

pub(crate) fn cannot_read(e: Option<Errno>) -> Words {
    eprintln!("hale-backup: the backup cannot be read: {e:?}");
    t(
        "Yedek okunamadı. Diski çıkarıp yeniden tak.",
        "The backup could not be read. Unplug the disk and plug it in again.",
    )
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
