//! What the window looks like.

use crate::{
    app::{Doing, Msg, Page, Steps},
    table::{Kind, Used},
    work::Look,
};
use hale_apps_common::frame::{self, group, rows, sheet, small, way};
use hale_ui::{Icon, Words, prelude::*};

/// Draws the open page.
pub fn draw(app: &Steps, env: &Env) -> Node<Msg> {
    match app.page {
        Page::Home => home(app, env),
        Page::Programs => programs(app, env),
        Page::Program(i) => app.table.used.get(i).map_or_else(|| programs(app, env), |u| program(app, u, env)),
        Page::Looks => looks(app, env),
        Page::Memo => memo(app, env),
    }
}

/// The ring and its word while something is installed.
fn activity(app: &Steps) -> (RingState, Words) {
    if app.doing.values().any(|d| *d == Doing::Asked) {
        (RingState::Waiting, t("Onayını bekliyor", "Waiting for your approval"))
    } else if app.doing.values().any(|d| *d == Doing::Working) {
        (RingState::Working, t("Kuruyor", "Installing"))
    } else {
        (RingState::Idle, Words::default())
    }
}

fn trouble(app: &Steps) -> Option<Node<Msg>> {
    let why = app.trouble.as_ref()?;
    Some(note(Tone::Bad, why, Words::default()).max_width(frame::READABLE))
}

fn home(app: &Steps, env: &Env) -> Node<Msg> {
    let go =
        |id: &str, title: Words, detail: Words, msg: Msg| way(id, None, title, detail, Words::default(), Some(msg));
    let ways = rows([
        go(
            "programs",
            t("Eskiden ne kullanıyordun?", "What did you use before?"),
            t(
                "Word, Photoshop, WhatsApp, Steam: burada karşılığını bul ve kur.",
                "Word, Photoshop, WhatsApp, Steam: find what does it here, and install it.",
            ),
            Msg::Go(Page::Programs),
        ),
        go(
            "phone",
            t("Telefonunu bağla", "Connect your phone"),
            t(
                "Fotoğraflarını kablosuz al. Telefona uygulama gerekmez.",
                "Get your photos without a cable. The phone needs no app.",
            ),
            Msg::Run("hale-send".into()),
        ),
        go(
            "looks",
            t("Görünümü seç", "Choose a look"),
            t("Aydınlık, karanlık ya da güne göre.", "Bright, dark, or by the time of day."),
            Msg::Go(Page::Looks),
        ),
        go(
            "memo",
            t("Memo ile konuş", "Talk to Memo"),
            t("Ne istediğini söylemen yeter.", "You can just say what you want."),
            Msg::Go(Page::Memo),
        ),
    ]);
    let (state, word) = activity(app);
    sheet("home", t("Hale’ye hoş geldin.", "Welcome to Hale."))
        .lead(t(
            "İstediğinden başla ya da kapat. Bu pencere kendiliğinden bir daha açılmaz; Super tuşuna basıp “ilk adımlar” yazınca gelir.",
            "Begin where you like, or close it. This window does not open by itself again; press Super and type “first steps” to see it.",
        ))
        .parts(trouble(app).into_iter().chain([ways]))
        .state(state, word, Words::default())
        .right(link(t("Kapat", "Close"), Msg::Close).id("close"))
        .draw(env)
}

fn right_of(app: &Steps, u: &Used) -> Words {
    let names = || {
        let names: Vec<&str> = u.apps.iter().filter_map(|a| app.table.apps.get(a)).map(|a| a.name.as_str()).collect();
        same(names.join(", "))
    };
    match u.kind {
        Kind::Same => t("Burada da var", "Is here, too"),
        Kind::Other => names(),
        Kind::Web => t("Tarayıcıda", "In the browser"),
        Kind::Here => u.run.as_ref().map_or_else(|| same("Memo"), |r| r.name.clone()),
        Kind::None => t("Çalışmaz", "Does not run"),
    }
}

fn programs(app: &Steps, env: &Env) -> Node<Msg> {
    let found = app.table.find(&app.typed);
    let search = field("search", t("Programın adı", "The name of the program"), app.typed.clone(), Msg::Type)
        .limit(60)
        .on_submit(Msg::First)
        .node()
        .width(FILL)
        .max_width(820.0);
    let mut parts = vec![search];
    if found.is_empty() {
        parts.push(frame::lead(t(
            "Bunu bilmiyoruz. Keşfet’te adıyla arayabilir ya da Memo’ya “bunun yerine ne kullanayım” diye sorabilirsin.",
            "We do not know that one. You can search for it in Discover, or ask Memo what to use instead.",
        )));
        parts.push(rows([
            way(
                "store",
                None,
                t("Keşfet’i aç", "Open Discover"),
                Words::default(),
                Words::default(),
                Some(Msg::Run("plasma-discover".into())),
            ),
            way(
                "memo",
                None,
                t("Memo ile konuş", "Talk to Memo"),
                Words::default(),
                Words::default(),
                Some(Msg::Go(Page::Memo)),
            ),
        ]));
    } else {
        parts.push(rows(found.iter().map(|&i| {
            let u = &app.table.used[i];
            let id = format!("used {}", u.id);
            if env.width >= 700.0 {
                way(&id, None, &u.name, Words::default(), right_of(app, u), Some(Msg::Go(Page::Program(i))))
            } else {
                way(&id, None, &u.name, right_of(app, u), Words::default(), Some(Msg::Go(Page::Program(i))))
            }
        })));
    }
    let (state, word) = activity(app);
    sheet("programs", t("Eskiden ne kullanıyordun?", "What did you use before?"))
        .back(t("İlk Adımlar", "First Steps"), Msg::Back)
        .parts(parts)
        .state(state, word, Words::default())
        .draw(env)
}

fn program(app: &Steps, u: &Used, env: &Env) -> Node<Msg> {
    let mut lines: Vec<Node<Msg>> = Vec::new();
    if let Some(own) = &u.run {
        let id = format!("run {}", own.program);
        lines.push(way(
            &id,
            None,
            &own.name,
            t("Hazır, kurmak gerekmez", "Already here"),
            t("Aç", "Open"),
            Some(Msg::Run(own.program.clone())),
        ));
    }
    let mut failed = Vec::new();
    for id in &u.apps {
        let Some(offer) = app.table.apps.get(id) else { continue };
        let (right, on) = match app.doing.get(id) {
            _ if app.installed.contains(id) => (t("Aç", "Open"), Some(Msg::Open(id.clone()))),
            Some(Doing::Asked) => (t("Onayını bekliyor", "Waiting for your approval"), None),
            Some(Doing::Working) => (t("Kuruluyor", "Installing"), None),
            Some(Doing::Failed(why)) => {
                let title = t(format!("{} kurulamadı.", offer.name), format!("{} was not installed.", offer.name));
                failed.push(note(Tone::Bad, title, why).max_width(frame::READABLE));
                (t("Yeniden dene", "Try again"), Some(Msg::Install(id.clone())))
            }
            None => (t("Kur", "Install"), Some(Msg::Install(id.clone()))),
        };
        lines.push(way(&format!("app {id}"), None, same(offer.name.clone()), &offer.line, right, on));
    }
    if let Some(web) = &u.web {
        let host = web.trim_start_matches("https://").trim_start_matches("www.").split('/').next().unwrap_or_default();
        lines.push(way(
            "web",
            None,
            t("Tarayıcıda aç", "Open in the browser"),
            same(host.to_owned()),
            Words::default(),
            Some(Msg::Browse(web.clone())),
        ));
    }
    if u.id == "siri" {
        lines.push(way(
            "memo",
            None,
            t("Memo ile konuş", "Talk to Memo"),
            Words::default(),
            Words::default(),
            Some(Msg::Go(Page::Memo)),
        ));
    }
    let (state, word) = activity(app);
    let busy = state != RingState::Idle;
    let mut parts: Vec<Node<Msg>> = trouble(app).into_iter().chain(failed).collect();
    parts.push(rows(lines));
    if busy {
        parts.push(small(t(
            "Bu pencereyi kapatabilirsin, kurulum sürer.",
            "You can close this window, the installation goes on.",
        )));
    }
    sheet("program", &u.name)
        .lead(&u.line)
        .back(t("Hepsi", "All"), Msg::Back)
        .parts(parts)
        .state(state, word, Words::default())
        .draw(env)
}

fn looks(app: &Steps, env: &Env) -> Node<Msg> {
    let one = |id: &str, look: Look, title: Words, detail: Words| {
        let chosen = if app.look == Some(look) { t("Seçili", "Chosen") } else { Words::default() };
        way(id, None, title, detail, chosen, Some(Msg::Look(look)))
    };
    let all = rows([
        one(
            "auto",
            Look::Auto,
            t("Güne göre", "By the time of day"),
            t("Gündüz aydınlık, akşam karanlık.", "Bright by day, dark in the evening."),
        ),
        one("day", Look::Day, t("Hep aydınlık", "Always bright"), Words::default()),
        one("night", Look::Night, t("Hep karanlık", "Always dark"), Words::default()),
    ]);
    let more = small(t(
        "Renkleri, duvar kâğıdını ve fazlasını Memo’ya anlatabilirsin: “panel daha koyu olsun”.",
        "Colours, wallpaper and more: just tell Memo, for example “make the panel darker”.",
    ));
    sheet("looks", t("Nasıl görünsün?", "How should it look?"))
        .lead(t("Seçtiğin hemen uygulanır.", "What you choose is applied at once."))
        .back(t("İlk Adımlar", "First Steps"), Msg::Back)
        .parts(trouble(app).into_iter().chain([all, more]))
        .draw(env)
}

fn memo(app: &Steps, env: &Env) -> Node<Msg> {
    let line = |keys: Vec<&'static str>, words: Words| {
        let keys = row(keys.into_iter().map(|k| key_cap(same(k)).node())).gap(6.0).width(150.0);
        row([keys, text(words).width(FILL)]).gap(16.0).items(Align::Center).width(FILL)
    };
    let keys = column([
        line(vec!["Super"], t("Yaz, uygulama aç ya da Memo’ya sor.", "Type, open an app, or ask Memo.")),
        line(
            vec!["Super", "M"],
            t("Memo yanında durur, sohbetlerin orada kalır.", "Memo stays at the side and keeps your chats."),
        ),
    ])
    .gap(14.0)
    .width(FILL)
    .max_width(820.0);
    let hint = small(t(
        "Super, klavyede Windows ya da Command işaretli tuştur.",
        "Super is the key with the Windows or Command sign.",
    ));
    let say = [
        t("“Bluetooth kulaklığımı bağla”", "“Connect my Bluetooth headphones”"),
        t("“Bilgisayar neden yavaşladı?”", "“Why has the computer become slow?”"),
        t("“Yazıları biraz büyüt”", "“Make the text a little larger”"),
    ];
    let say = column(
        [group(t("Şöyle söyleyebilirsin", "Things you can say"))].into_iter().chain(say.map(|w| text(w).node())),
    )
    .gap(8.0);
    let (word, detail) = if app.memo {
        (
            t("Memo’yu aç", "Open Memo"),
            t("Önemli bir şey yapmadan önce sana sorar.", "It asks you before it does anything important."),
        )
    } else {
        (
            t("Memo’yu kur", "Set up Memo"),
            t(
                "Memo henüz kurulmadı. Bir iki soruyla hazır olur.",
                "Memo is not set up yet. A question or two, and it is ready.",
            ),
        )
    };
    sheet("memo", t("Söylemen yeter.", "You can just say it."))
        .lead(detail)
        .back(t("İlk Adımlar", "First Steps"), Msg::Back)
        .parts(trouble(app).into_iter().chain([keys, hint, say]))
        .right(action(word, Msg::Memo).id("open memo").icon(Icon::Right))
        .draw(env)
}
