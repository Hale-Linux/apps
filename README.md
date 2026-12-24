# Hale apps

Four small programs for people who do not want to know how a computer works. Rust, on
[`hale-ui`](https://github.com/Hale-Linux/ui). Nothing of them runs while its window is closed.

| Program            | Name (tr / en)               | What it does                                                            |
| ------------------ | ---------------------------- | ----------------------------------------------------------------------- |
| `hale-send`        | Aktar / Send                 | photos, files and text between phone and computer, by scanning a code   |
| `hale-space`       | Yer Aç / Free Up Space       | shows what fills the disk and moves what one picks to the trash         |
| `hale-backup`      | Yedek / Backup               | copies one's files to a USB disk, checks them, brings them back         |
| `hale-first-steps` | İlk Adımlar / First Steps    | what one used before, what does it here, and three more ways to begin   |

    make build                       build/hale-apps; fetches the crates, Cargo.lock says which
    make check                       formatting, lints, tests, desktop files and units
    make install DESTDIR=… PREFIX=/usr
    make links                       whether the apps in First steps are still on Flathub (network)

All four are one file with four names (hard links; copy them with `cp -a`), because most of each is the same
toolkit. They are not symbolic links: haled tells the person which app asks by the name of its file.

Desktop files are `org.halelinux.{send,space,backup,firststeps}`. Units for the person's session, enabled by
the preset of the image: `hale-first-steps.service` and `hale-backup-remind.timer`.

## Send

The phone's browser opens a page that `hale-send` serves on port **4253/tcp** of the address in the home
network, only while the window is open. The code holds `http://address:4253/#secret`. What stands behind `#`
never leaves the phone, so the page can lock everything it says with keys made from it (XChaCha20-Poly1305;
`crates/send/src/seal.rs`, `page/seal.js`). Both screens show a number; until the person says that they are
equal, the phone learns nothing, not even names of files. One code is for one phone and one visit.

What this gives and what not: somebody who listens in the network reads nothing. Somebody who can change what
the network carries could replace the page itself, because no browser takes a certificate for a computer at
home. The window says so, asks once for each network whether it is one's own, and does not serve in a Wi-Fi
without a password or outside of private addresses.

When the firewall is in the way, the window explains it and asks haled for `firewall_add_port 4253/tcp`; the
person approves that once and can undo it in Hale Center. An image that allows ports above 1024 at home, as
Fedora's workstation zone does, never shows this page. Files arrive in the downloads folder or the one that was
chosen, under a clean name, never over another file, and half ones do not stay.

## Free Up Space

Looks only at the home folder, on its own disk, and never follows links. It shows large files, downloads nobody
opened, copies (equal byte for byte), leftovers of removed apps and the trash. Nothing is chosen in advance.
Files are looked at again right before they move, everything goes to the trash and can be brought back; only
emptying the trash is final, and that button has to be held.

## Backup

    <disk>/Hale Yedek/<person · computer>/
        Dosyalar/                 the files as they are, readable anywhere
        Eski hâlleri/<date>/      what was changed or deleted since
        OKU.txt                   how to get them back without this program
        .hale/                    list of the files with checksums, journal, lock

(`Hale Backup`, `Files`, `Older versions`, `README.txt` in English.) Every file is written beside its place, read
back, compared and only then renamed. A journal finishes or undoes what a pulled plug interrupted. Older versions
make room when the disk is full. A new disk can be locked with a password (LUKS2, by UDisks2). Restore points of the
system are another thing: they live on the same disk and die with it.

`hale-backup --remind`, once a day, says one quiet word when the last backup is older than a week.

## First steps

The table is `crates/steps/data/used.json`, with an honest sentence for each program. Apps are installed by haled
(`flatpak_install`), the look is changed by `org.halelinux.Session1`. The window opens by itself once; then
`~/.local/state/hale/first-steps-seen` exists.

## Icons

`data/icons/*.svg.in` are lines on the grid of `brand`; `make.sh` makes of them what `brand` makes of its own: one file
for each size, because lines have to be heavier in small ones, for the themes `Hale` and `Hale-dark`. Other themes find
those in `hicolor`, in one bronze that can be seen on dark and on light ground.

## Tests

They use temporary folders and services that only pretend. `HALE_APPS_MOUNT=1` adds those that need root for file
systems in image files (a full disk, a second disk, NTFS pulled out while writing). `HALE_APPS_OUT=folder` keeps a
picture of every page, by day and by night, in both languages and on small screens. The page of Send is tried with
`node` when that is installed.

`tests/browser/run.sh` opens the page of Send in Chromium, WebKit and Firefox with playwright and sends a file each way;
it is not part of `make check`, because browsers are large.

## Licence

GPL-3.0-or-later, see `LICENSE`.
