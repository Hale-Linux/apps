// Opens the page of Send in a real browser, sends and fetches a file, and takes pictures.
// node page.js ADDRESS FILE FOLDER-OF-ARRIVALS PICTURES; needs playwright and its browsers.
const { chromium, webkit, firefox } = require("playwright");
const fs = require("fs");
const path = require("path");

const [address, file, arrivals, pictures] = process.argv.slice(2);
const [kind, lang, mood] = process.env.WAY.split(" ");

(async () => {
  const browser = await { chromium, webkit, firefox }[kind].launch();
  const context = await browser.newContext({
    viewport: { width: 390, height: 780 }, deviceScaleFactor: 2, locale: lang, colorScheme: mood, acceptDownloads: true,
  });
  const page = await context.newPage();
  const errors = [];
  let drawing = false;
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && !drawing && errors.push(m.text()));
  // For a picture playwright adds a style of its own, which the page rightly refuses.
  const keep = async (name) => {
    drawing = true;
    await page.screenshot({ path: path.join(pictures, `page-${name}-${kind}-${lang.slice(0, 2)}-${mood}.png`) });
    await page.waitForTimeout(200);
    drawing = false;
  };
  await page.goto(address);
  await page.waitForSelector("#code:not([hidden])");
  await keep("0-code");
  await page.waitForSelector("#open:not([hidden])", { timeout: 15000 });
  await page.waitForSelector("#offers li");
  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#offers button")]);
  const got = fs.readFileSync(await download.path());
  await page.setInputFiles("#files", file);
  await page.waitForSelector("#moving .good", { timeout: 60000 });
  await page.fill("#text", "selam");
  await page.click("#send");
  await page.waitForFunction(() => document.getElementById("text").value === "");
  await keep("1-open");
  const sent = fs.readFileSync(file);
  if (!sent.equals(fs.readFileSync(path.join(arrivals, path.basename(file))))) errors.push("the file is not the same");
  if (!got.length) errors.push("nothing was fetched");
  await browser.close();
  console.log(errors.length ? errors.join("\n") : `fine: ${kind} ${lang} ${mood}`);
  process.exit(errors.length ? 1 : 0);
})().catch((e) => { console.error(e); process.exit(1); });
