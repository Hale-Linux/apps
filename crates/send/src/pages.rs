//! What the window looks like.

use crate::{
    app::{Guest, How, Msg, Send, Transfer},
    hub::Fail,
    net::Network,
    work::{Door, Standing},
};
use hale_apps_common::{
    count,
    frame::{self, button, group, main_button, rows, sheet, small, way},
    portal::is_web,
    shown,
};
use hale_ui::{Words, lang::bytes, prelude::*};

/// Draws what there is to see.
pub fn draw(app: &Send, env: &Env) -> Node<Msg> {
    let none = Words::default;
    let again = || button(t("Yeniden bak", "Look again"), Msg::Again).id("again");
    match (&app.standing, &app.guest) {
        (None, _) => sheet("begin", t("Ağa bakılıyor.", "Looking at the network."))
            .state(RingState::Working, t("Bir an", "One moment"), none())
            .draw(env),
        (Some(Standing::NoNetwork), _) => sheet("nothing", t("Bilgisayar bir ev ağında değil.", "The computer is not in a home network."))
            .lead(t(
                "Aktarmak için bilgisayar ve telefon aynı ağda olmalı. Telefonun bağlı olduğu Wi-Fi ağına bağlan; bu pencere kendiliğinden devam eder.",
                "To send files, the computer and the phone have to be in the same network. Connect to the Wi-Fi your phone uses; this window goes on by itself.",
            ))
            .state(RingState::Waiting, t("Ağı bekliyor", "Waiting for a network"), none())
            .right(again())
            .draw(env),
        (Some(Standing::OpenWifi(n)), _) => sheet("open", t("Bu ağda aktarılmaz.", "Not in this network."))
            .lead(t(
                format!("“{}” parolasız bir ağ, yakındaki herkes içinde. Dosyaların için parolalı bir ağa, en iyisi evindekine bağlan.", n.name),
                format!("“{}” has no password, so everybody nearby is in it. For your files, connect to a network with a password, best the one at home.", n.name),
            ))
            .state(RingState::Waiting, t("Ağı bekliyor", "Waiting for a network"), none())
            .right(again())
            .draw(env),
        (Some(Standing::Unknown(n)), _) => trust(n, env),
        (Some(Standing::Failed(why)), _) => sheet("failed", t("Aktar başlayamadı.", "Send could not start."))
            .lead(why)
            .state(RingState::Failed, none(), none())
            .right(button(t("Klasör seç", "Choose a folder"), Msg::Folder).id("folder"))
            .right(main_button(t("Yeniden dene", "Try again"), Msg::Again).id("again"))
            .draw(env),
        (Some(Standing::Serving(_, _, Door::Shut)), Guest::None) => door(app, env),
        (Some(Standing::Serving(n, _, d)), Guest::None) => code(app, n, *d, env),
        (_, Guest::Knocks(name, number)) => compare(name, *number, env),
        (_, Guest::In(name)) => inside(app, name, env),
    }
}

fn trust(n: &Network, env: &Env) -> Node<Msg> {
    sheet("trust", t(format!("“{}” senin ağın mı?", n.name), format!("Is “{}” your network?", n.name)))
        .lead(t(
            "Evindeki ya da güvendiğin bir ağsa devam et. Bu soru her ağ için bir kere gelir.",
            "Go on if it is the one at home or one that you trust. This is asked once for each network.",
        ))
        .parts([small(t(
            "Kafe, otel, okul gibi yerlerde devam etme. Aktardıkların kilitlenir ve ağı dinleyen biri okuyamaz; ama ağı yöneten kötü niyetli biri araya girip telefonuna başka bir sayfa gösterebilir.",
            "Not in a café, a hotel or a school. What you send is locked, and somebody who listens cannot read it; but somebody who runs the network with bad intent could step in between and show your phone another page.",
        ))])
        .right(main_button(t("Evet, benim ağım", "Yes, it is mine"), Msg::Trust).id("trust"))
        .draw(env)
}

fn note_of(app: &Send) -> Option<Node<Msg>> {
    let (tone, words) = app.news.as_ref()?;
    Some(frame::news(*tone, words, Words::default()))
}

fn door(app: &Send, env: &Env) -> Node<Msg> {
    let state = match app.asking {
        Some(false) => (RingState::Waiting, t("Onayını bekliyor", "Waiting for your approval")),
        Some(true) => (RingState::Working, t("Bir an", "One moment")),
        None if app.news.as_ref().is_some_and(|n| n.0 == Tone::Bad) => (RingState::Failed, Words::default()),
        None => (RingState::Idle, Words::default()),
    };
    sheet("door", t("Telefonuna bir kapı açılmalı.", "Your phone needs a way in."))
        .lead(t(
            "Bilgisayarın dışarıdan gelen bağlantıları kapalı tutuyor. Aktar için tek bir kapı açılır; arkasında yalnızca bu pencere açıkken biri olur.",
            "Your computer keeps connections from outside shut. Send needs a single door; there is only somebody behind it while this window is open.",
        ))
        .parts(note_of(app).into_iter().chain([small(t(
            "Bir kere onaylaman yeter. İstediğin zaman Hale Merkezi’ndeki geçmişten geri alabilirsin.",
            "You approve this once. You can undo it at any time in the history of Hale Center.",
        ))]))
        .state(state.0, state.1, Words::default())
        .right(main_button(t("İzin ver", "Allow it"), Msg::OpenDoor).id("door").enabled(app.asking.is_none()))
        .draw(env)
}

fn code(app: &Send, n: &Network, door: Door, env: &Env) -> Node<Msg> {
    let side = (env.height - 330.0).clamp(168.0, 330.0);
    let code = app.code((side * env.scale) as u32).map(|p| picture(&p).radius(4.0).clip());
    let line = |n: &str, words: Words| {
        row([text(same(n.to_owned())).medium().ink(Ink::Accent).width(22.0), text(words).width(FILL)])
            .gap(8.0)
            .width(FILL)
    };
    let mut help = vec![
        line("1", t("Telefonun kamerasını aç, koda tut.", "Open the camera of your phone and point it at the code.")),
        line("2", t("Çıkan bağlantıya dokun.", "Tap the link that appears.")),
        line("3", t("İki ekrandaki sayıyı karşılaştır.", "Compare the number on both screens.")),
    ];
    if app.waiting() > 0 {
        let n = count(app.waiting(), "dosya", "file", "files");
        help.push(frame::lead(t(
            format!("Bağlanınca {} telefona sunulur.", n.tr),
            format!("{} will be offered to the phone.", n.en),
        )));
    }
    help.push(small(t(
        format!("Açılmıyorsa: telefon da “{}” ağında mı? Misafir ağları cihazları birbirinden ayırır.", n.name),
        format!("It does not open? The phone has to be in “{}”, too. Guest networks keep devices apart.", n.name),
    )));
    if door == Door::Unknown {
        help.push(small(t(
            "Güvenlik duvarına bakılamadı; bağlantıyı o da engelliyor olabilir.",
            "The firewall could not be checked; it may also be in the way.",
        )));
    }
    let help = column(help).gap(12.0).width(FILL);
    let both = if env.width >= 700.0 {
        row(code.into_iter().chain([help])).gap(36.0).items(Align::Center).width(FILL).max_width(860.0)
    } else {
        column(code.into_iter().chain([help])).gap(20.0).width(FILL)
    };
    let mut parts: Vec<Node<Msg>> = note_of(app).into_iter().chain([both]).collect();
    parts.extend(history(app));
    let page = sheet("code", t("Telefonunla bu kodu okut.", "Scan this code with your phone."))
        .lead(t("Uygulama, kablo ya da hesap gerekmez.", "No app, no cable, no account."))
        .parts(parts)
        .state(RingState::Waiting, t("Telefonunu bekliyor", "Waiting for your phone"), Words::default());
    let page = if env.width >= 760.0 {
        page.right(button(t("Bağlantıyı kopyala", "Copy the link"), Msg::CopyAddress).id("copy address"))
    } else {
        page
    };
    page.right(button(t("Yeni kod", "New code"), Msg::Again).id("again")).draw(env)
}

fn compare(name: &str, number: u16, env: &Env) -> Node<Msg> {
    let title = if name.is_empty() {
        t("Telefonda bu sayı mı yazıyor?", "Does the phone show this number?")
    } else {
        t(format!("{name} ekranında bu sayı mı yazıyor?"), format!("Does {name} show this number?"))
    };
    sheet("compare", title)
        .lead(t("Aynıysa bağlanan senin telefonun.", "If it is the same, it is your phone that connects."))
        .parts([heading(same(format!("{number:04}"))).size(92.0).figures().node()])
        .state(RingState::Waiting, t("Seni bekliyor", "Waiting for you"), Words::default())
        .right(button(t("Hayır", "No"), Msg::Decide(false)).id("no"))
        .right(main_button(t("Evet, aynı", "Yes, the same"), Msg::Decide(true)).id("yes"))
        .draw(env)
}

fn line(i: usize, t_: &Transfer) -> Node<Msg> {
    let size = bytes(t_.size);
    let (detail, right) = match &t_.how {
        How::Offered => {
            (t("Telefonda indirilmeyi bekliyor", "Waits on the phone to be fetched"), t("Vazgeç", "Take back"))
        }
        How::Moving(done) => {
            let d = bytes(*done);
            (t(format!("{} / {}", d.tr, size.tr), format!("{} of {}", d.en, size.en)), t("Durdur", "Stop"))
        }
        How::Arrived(Some(_)) => {
            (t(format!("Geldi, {}", size.tr), format!("Arrived, {}", size.en)), t("Göster", "Show"))
        }
        How::Arrived(None) => {
            (t(format!("Telefona gitti, {}", size.tr), format!("On the phone, {}", size.en)), Words::default())
        }
        How::Failed(Fail::Full) => (t("Gelmedi, diskte yer yok", "Did not arrive, the disk is full"), Words::default()),
        How::Failed(Fail::Changed) => {
            (t("Gitmedi, dosya değişti ya da silindi", "Not sent, the file was changed or deleted"), Words::default())
        }
        How::Failed(Fail::Refused) => {
            (t("Gelmedi, klasöre yazılamadı", "Did not arrive, the folder did not take it"), Words::default())
        }
        How::Failed(Fail::Stopped) => (t("Yarıda kaldı", "Not finished"), Words::default()),
    };
    let on = (!right.is_empty()).then_some(Msg::Line(i));
    way(&format!("line {}", t_.id), None, same(t_.name.clone()), detail, right, on)
}

fn history(app: &Send) -> Option<Node<Msg>> {
    if app.list.is_empty() {
        return None;
    }
    // The newest are enough to see; all of them are in the folder.
    let list = rows(app.list.iter().take(40).enumerate().map(|(i, t)| line(i, t)));
    Some(column([group(t("Gelip gidenler", "Sent and received")), list]).gap(8.0).width(FILL))
}

fn inside(app: &Send, name: &str, env: &Env) -> Node<Msg> {
    let title = if name.is_empty() {
        t("Telefonun bağlı.", "Your phone is connected.")
    } else {
        t(format!("{name} bağlı."), format!("{name} is connected."))
    };
    let folder = shown(&app.folder.file_name().unwrap_or_default().to_string_lossy());
    let mut parts: Vec<Node<Msg>> = note_of(app).into_iter().collect();
    if let Some(text_) = &app.text {
        let short: String = text_.chars().take(600).collect();
        let mut links = vec![button(t("Kopyala", "Copy"), Msg::CopyText).id("copy text").size(15.0).node()];
        if is_web(text_.trim()) {
            links.insert(
                0,
                button(t("Tarayıcıda aç", "Open in the browser"), Msg::Browse).id("browse").size(15.0).node(),
            );
        }
        let shown = text(same(short)).lines(6).max_width(frame::READABLE);
        parts.push(
            column([group(t("Telefondan gelen yazı", "Text from the phone")), shown, row(links).gap(12.0)])
                .gap(8.0)
                .width(FILL),
        );
    }
    parts.extend(history(app));
    let write = field(
        "write",
        t("Telefona yazı ya da bağlantı gönder", "Send text or a link to the phone"),
        app.typed.clone(),
        Msg::Write,
    );
    parts.push(write.limit(4000).on_submit(Msg::Say).node().width(FILL));
    parts.push(rows([
        way(
            "show folder",
            None,
            t(format!("Gelenler “{folder}” klasöründe"), format!("Files arrive in “{folder}”")),
            t("Klasörü aç", "Open the folder"),
            Words::default(),
            Some(Msg::ShowFolder),
        ),
        way(
            "folder",
            None,
            t("Başka klasör seç", "Choose another folder"),
            Words::default(),
            Words::default(),
            Some(Msg::Folder),
        ),
    ]));
    let moving = app.list.iter().filter(|t| matches!(t.how, How::Moving(_))).count();
    let (state, word) =
        if moving > 0 { (RingState::Working, t("Aktarıyor", "Sending")) } else { (RingState::Idle, Words::default()) };
    sheet("inside", title)
        .lead(t(
            "Telefondan fotoğraf seçebilir ya da buradan dosya gönderebilirsin.",
            "Choose photos on the phone, or send files from here.",
        ))
        .parts(parts)
        .state(state, word, Words::default())
        .right(button(t("Bağlantıyı kes", "Disconnect"), Msg::Again).id("again"))
        .right(main_button(t("Dosya gönder", "Send files"), Msg::Choose).id("choose"))
        .draw(env)
}
