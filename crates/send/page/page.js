(() => {
  const PIECE = 1 << 20;
  const turkish = (navigator.language || "").toLowerCase().startsWith("tr");
  const t = (tr, en) => turkish ? tr : en;
  const $ = (id) => document.getElementById(id);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  let visit, version = 0, over = false, failures = 0, busy = 0;

  document.documentElement.lang = turkish ? "tr" : "en";
  document.title = t("Aktar", "Send");
  $("pick").textContent = t("Fotoğraf veya dosya seç", "Choose photos or files");
  $("here-title").textContent = t("Bilgisayardan gelenler", "From the computer");
  $("text-title").textContent = t("Yazı veya bağlantı", "Text or a link");
  $("send").textContent = t("Bilgisayara gönder", "Send to the computer");

  function show(title, lead, state) {
    $("title").textContent = title;
    $("lead").textContent = lead;
    $("state").textContent = state;
  }

  function finish(title, lead) {
    over = true;
    show(title, lead, t("Bitti", "Done"));
    $("open").hidden = $("code").hidden = true;
    document.body.classList.remove("busy");
  }

  const lost = () => finish(t("Bağlantı kapandı.", "The connection is closed."),
    t("Bilgisayarda Aktar penceresini açıp kodu yeniden okut.", "Open Send on the computer and scan the code again."));

  async function post(path, body) {
    const stop = new AbortController();
    const late = setTimeout(() => stop.abort(), 100000);
    try {
      const r = await fetch(path, { method: "POST", body, signal: stop.signal, cache: "no-store" });
      if (r.status === 403) throw Object.assign(new Error("refused"), { refused: true });
      if (!r.ok) throw new Error(String(r.status));
      return new Uint8Array(await r.arrayBuffer());
    } finally {
      clearTimeout(late);
    }
  }

  // Says something again when the network blinks. Whatever is said twice does no harm.
  async function say(order, piece) {
    for (let n = 0; ; n++) {
      try {
        return await visit.say(order, piece);
      } catch (e) {
        if (e.refused || n >= 8 || over) throw e;
        await wait(500 * (n + 1));
      }
    }
  }

  const size = (n) => {
    const units = ["B", "kB", "MB", "GB"];
    let i = 0;
    while (n >= 1000 && i < 3) { n /= 1000; i++; }
    return n.toLocaleString(turkish ? "tr" : "en", { maximumFractionDigits: n < 10 && i > 1 ? 1 : 0 }) + " " + units[i];
  };

  function row(list, name, detail) {
    const li = document.createElement("li"), div = document.createElement("div");
    const a = document.createElement("span"), b = document.createElement("small"), line = document.createElement("i");
    a.className = "name"; a.textContent = name; b.textContent = detail;
    div.append(a, b); li.append(div, line); list.append(li);
    return { li, div, say: (s, kind) => { b.textContent = s; b.className = kind || ""; }, part: (p) => { line.style.width = p * 100 + "%"; } };
  }

  function turn(by) {
    busy += by;
    document.body.classList.toggle("busy", busy > 0);
    $("state").textContent = busy > 0 ? t("Aktarıyor, ekran açık kalsın", "Sending, keep the screen on") : t("Bağlı", "Connected");
  }

  const reasons = {
    full: t("Bilgisayarda yer yok", "No space on the computer"),
    gone: t("Durduruldu", "Stopped"),
    refused: t("Kaydedilemedi", "Could not be saved"),
  };

  async function put(file, line) {
    turn(1);
    try {
      let answer;
      for (;;) {
        [answer] = await say({ op: "put", name: file.name, size: file.size });
        if (answer.error !== "busy") break;
        await wait(1000);
      }
      const id = answer.id;
      for (let at = 0; !answer.error && at < file.size;) {
        const piece = new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer());
        [answer] = await say({ op: "piece", id, at }, piece);
        if (!answer.error) at = answer.at;
        line.part(at / file.size);
      }
      if (!answer.error) [answer] = await say({ op: "end", id });
      line.part(0);
      if (answer.error) line.say(reasons[answer.error] || reasons.refused, "bad");
      else line.say(t("Bilgisayarda", "On the computer"), "good");
    } catch (e) {
      line.part(0);
      line.say(t("Gitmedi", "Not sent"), "bad");
    }
    turn(-1);
  }

  async function get(offer, line, button) {
    button.hidden = true;
    turn(1);
    try {
      const parts = [];
      let at = 0;
      do {
        const [answer, piece] = await say({ op: "get", id: offer.id, at });
        if (answer.error || (!piece.length && offer.size)) throw new Error("gone");
        parts.push(new Blob([piece]));
        at += piece.length;
        line.part(offer.size ? at / offer.size : 1);
      } while (at < offer.size);
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob(parts));
      a.download = offer.name;
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(a.href), 60000);
      line.say(t("Telefonda", "On the phone"), "good");
    } catch (e) {
      line.say(t("Gelmedi", "Did not arrive"), "bad");
      button.hidden = false;
    }
    line.part(0);
    turn(-1);
  }

  const known = new Map();
  function offers(all, texts) {
    const now = new Set([...all, ...texts].map((o) => o.id));
    for (const [id, line] of known) if (!now.has(id)) { line.li.remove(); known.delete(id); }
    for (const o of all) {
      if (known.has(o.id)) continue;
      const line = row($("offers"), o.name, size(o.size));
      const button = document.createElement("button");
      button.textContent = t("İndir", "Download");
      button.onclick = () => get(o, line, button);
      line.div.append(button);
      known.set(o.id, line);
    }
    for (const o of texts) {
      if (known.has(o.id)) continue;
      const li = document.createElement("li"), pre = document.createElement("pre");
      pre.textContent = o.text;
      li.append(pre);
      $("offers").append(li);
      known.set(o.id, { li });
    }
    $("here").hidden = known.size === 0;
  }

  async function follow() {
    while (!over) {
      try {
        const [news] = await visit.say({ op: "news", version });
        failures = 0;
        version = news.version;
        if (news.state === "refused") {
          return finish(t("Bilgisayar bağlantıyı kabul etmedi.", "The computer did not accept."), t("Yanlışlıkla olduysa kodu yeniden okut.", "If that was a mistake, scan the code again."));
        }
        const open = news.state === "open";
        $("code").hidden = open;
        $("open").hidden = !open;
        if (open) {
          show(t("Bilgisayara bağlısın.", "You are connected."), t("Seçtiklerin bilgisayardaki klasöre gider.", "What you choose goes to the folder on the computer."), "");
          turn(0);
          offers(news.offers, news.texts);
        }
      } catch (e) {
        if (e.refused || ++failures > 6) return lost();
        await wait(1000 * failures);
      }
    }
  }

  $("files").onchange = async () => {
    const files = [...$("files").files];
    $("files").value = "";
    const lines = files.map((f) => row($("moving"), f.name, size(f.size)));
    for (let i = 0; i < files.length && !over; i++) await put(files[i], lines[i]);
  };

  $("write").onsubmit = async (e) => {
    e.preventDefault();
    const text = $("text").value;
    if (!text.trim()) return;
    try {
      const [answer] = await say({ op: "text", text });
      if (answer.error) throw new Error(answer.error);
      $("text").value = "";
      $("state").textContent = t("Yazı bilgisayarda", "The text is on the computer");
    } catch (e) {
      $("state").textContent = t("Yazı gitmedi", "The text was not sent");
    }
  };

  window.addEventListener("beforeunload", (e) => { if (busy > 0) e.preventDefault(); });

  async function begin() {
    show(t("Bağlanıyor…", "Connecting…"), "", "");
    const secret = location.hash.slice(1);
    if (!/^[\w-]{43}$/.test(secret)) return lost();
    let device = sessionStorage.getItem("device");
    if (!device) {
      device = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
      sessionStorage.setItem("device", device);
    }
    const ua = navigator.userAgent;
    const name = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) ? "iPad" : (/Android[^;]*; ([^;)]+)/.exec(ua) || [])[1] || (/Android/.test(ua) ? "Android" : "");
    visit = new Visit(Seal.fromAddress(secret), device, name === "K" ? "Android" : name, post);
    try {
      if (await visit.begin() === "taken") {
        return finish(t("Bu kod başka bir telefonda açık.", "Another phone uses this code."), t("Bilgisayarda yeni bir kod oluşturup onu okut.", "Make a new code on the computer and scan that."));
      }
    } catch (e) {
      return lost();
    }
    $("code").textContent = visit.code;
    $("code").hidden = false;
    show(t("Bilgisayarda aynı sayı mı yazıyor?", "Does the computer show the same number?"), t("Öyleyse bilgisayarda “Evet”e bas.", "If so, press “Yes” on the computer."), t("Bekliyor", "Waiting"));
    follow();
  }
  begin();
})();
