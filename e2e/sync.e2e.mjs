// Two real copies of the desktop app pair and sync over local TCP.
//
// Needs two tauri-driver instances, each started with its own data folder:
//   HUMAN_WIKI_DATA_DIR=/tmp/hw-a tauri-driver --port 4444 --native-port 4445
//   HUMAN_WIKI_DATA_DIR=/tmp/hw-b tauri-driver --port 4446 --native-port 4447
// (on Linux under xvfb-run and dbus-run-session, like app.e2e.mjs).
import fs from "fs";
import { Builder, By, until } from "selenium-webdriver";

const app = process.env.HW_APP ?? new URL("../target/debug/human-wiki", import.meta.url).pathname;
const out = process.argv[2] ?? ".";
const dirA = process.env.HW_DIR_A ?? "/tmp/hw-a";
const dirB = process.env.HW_DIR_B ?? "/tmp/hw-b";

async function open(port) {
  const d = await new Builder()
    .usingServer(`http://127.0.0.1:${port}/`)
    .withCapabilities({ "tauri:options": { application: app }, browserName: "wry" })
    .build();
  const xp = (x, ms = 8000) => d.wait(until.elementLocated(By.xpath(x)), ms);
  const $ = (css, ms = 8000) => d.wait(until.elementLocated(By.css(css)), ms);
  const click = async (x) => {
    for (let i = 0; ; i++) {
      try { return await (await xp(x)).click(); } catch (e) { if (i >= 3 || !/not found|stale|intercept/i.test(e.message)) throw e; await d.sleep(250); }
    }
  };
  const shot = async (name) => fs.writeFileSync(`${out}/${name}.png`, await d.takeScreenshot(), "base64");
  const invoke = (cmd, args = {}) =>
    d.executeAsyncScript(`const done = arguments[arguments.length - 1];
      window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));`, cmd, args);
  return { d, xp, $, click, shot, invoke };
}

let failed = 0;
const step = async (name, fn) => {
  try { await fn(); console.log("ok  ", name); } catch (e) { failed++; console.log("FAIL", name, String(e.message).split("\n")[0]); await A?.shot("fail-a-" + name.replace(/\W+/g, "-")).catch(() => {}); await B?.shot("fail-b-" + name.replace(/\W+/g, "-")).catch(() => {}); }
};

const A = await open(4444);
const B = await open(4446);
let code = "";
let photoId = "";

async function createVault(x, joining) {
  await x.xp("//*[contains(text(),'Choose a passphrase')]");
  if (joining) await x.click("//button[contains(text(),'Join it')]");
  const pw = await x.d.findElements(By.css("input[type=password]"));
  await pw[0].sendKeys("correct horse battery");
  await pw[1].sendKeys("correct horse battery");
  await (await x.$("button.primary")).click();
  await x.$(".code");
  await (await x.$(".check input")).click();
  await (await x.$("button.primary")).click();
}

try {
  await step("device A: a wiki with a person and a photo", async () => {
    await createVault(A, false);
    await A.xp("//h1[text()='Upcoming']");
    const anna = await A.invoke("person_create", { fields: { given_name: "Anna", family_name: "Petrova", nicknames: [], closeness: 80, birth_date: { year: 1991, month: 3, day: 14 } } });
    if (anna.error) throw new Error(JSON.stringify(anna.error));
    const jpeg = fs.readFileSync(new URL("./fixtures/photo.jpg", import.meta.url)).toString("base64");
    photoId = await A.d.executeAsyncScript(`const done = arguments[arguments.length - 1];
      const bytes = Uint8Array.from(atob(arguments[0]), (c) => c.charCodeAt(0));
      window.__TAURI_INTERNALS__.invoke("media_add", bytes, { headers: { "x-owner-kind": "person", "x-owner-id": arguments[1] } })
        .then((m) => window.__TAURI_INTERNALS__.invoke("avatar_set", { owner: { kind: "person", id: arguments[1] }, media: m.id }).then(() => done(m.id)))
        .catch((e) => done("ERR " + JSON.stringify(e)));`, jpeg, anna.id);
    if (String(photoId).startsWith("ERR")) throw new Error(photoId);
    // Created behind the UI's back: reload so the sidebar lists her.
    await A.d.navigate().refresh();
    await A.xp("//nav//a[.//span[text()='Anna Petrova']]");
  });

  await step("device A: Add a device shows a code", async () => {
    await A.click("//a[text()='Settings']");
    await A.click("//button[text()='Add a device']");
    code = await (await A.$(".pairing .code")).getText();
    if (!/^\d{4} \d{4}$/.test(code)) throw new Error("bad code " + code);
    await A.shot("sync-a-code");
  });

  await step("device B: a wrong code is refused", async () => {
    await createVault(B, true);
    await B.xp("//h1[text()='Join your wiki']");
    await B.click("//label[.//span[text()='Type an address instead']]");
    await (await B.xp("//label[span[text()='Address shown on the other device']]/input")).sendKeys("127.0.0.1:47381");
    const wrong = code.replace(/\d$/, (d) => String((Number(d) + 1) % 10));
    await (await B.$("input.code")).sendKeys(wrong);
    await B.click("//button[text()='Join']");
    await B.xp("//*[@role='alert' and contains(text(),'match')]", 15000);
  });

  await step("device B: joins with the right code and gets the wiki", async () => {
    const input = await B.$("input.code");
    await input.clear();
    await input.sendKeys(code);
    await B.click("//button[text()='Join']");
    await B.xp("//h1[text()='Upcoming']", 20000);
    await B.click("//nav//a[.//span[text()='Anna Petrova']]");
    await B.xp("//h1[text()='Anna Petrova']");
    const img = await B.$(".portrait img");
    await B.d.wait(async () => (await B.d.executeScript("return arguments[0].naturalWidth", img)) > 0, 8000);
    const files = fs.readdirSync(`${dirB}/vault/media`);
    if (!files.includes(`${photoId}.full`)) throw new Error("photo file missing on B: " + files);
    const raw = fs.readFileSync(`${dirB}/vault/media/${photoId}.full`);
    if (raw[0] === 0xff && raw[1] === 0xd8) throw new Error("plain JPEG on B's disk");
    if (raw.equals(fs.readFileSync(`${dirA}/vault/media/${photoId}.full`))) throw new Error("B should re-encrypt with its own key");
    await B.shot("sync-b-joined");
  });

  await step("device A: shows the new device as paired", async () => {
    await A.xp("//li//strong[text()='Linux computer']", 10000);
    await A.xp("//button[text()='Add a device']");
  });

  await step("an edit on B reaches A, and A's open page reloads", async () => {
    await B.click("//a[text()='Settings']");
    const name = await B.xp("//label[span[contains(text(),\"This device's name\")]]/input");
    await name.clear();
    await name.sendKeys("Laptop B", "\t");
    const people = await B.invoke("people_list");
    const anna = people.find((p) => p.display_name === "Anna Petrova");
    const page = await B.invoke("person_page", { id: anna.id });
    const r = await B.invoke("person_update", { id: anna.id, fields: { ...page.person, nicknames: ["Annie"] } });
    if (r?.error) throw new Error(JSON.stringify(r.error));
    await A.click("//nav//a[.//span[text()='Anna Petrova']]");
    await A.xp("//h1[text()='Anna Petrova']");
    await B.click("//button[text()='Sync now']");
    await B.xp("//*[contains(text(),'Synced:')]", 15000);
    // A is showing Anna's page; the change arrives without touching A.
    await A.xp("//p[contains(@class,'aka') and contains(text(),'Annie')]", 10000);
    await A.shot("sync-a-updated");
  });

  await step("A learns B's new name; names travel with each sync", async () => {
    await A.click("//a[text()='Settings']");
    await A.xp("//li//strong[text()='Laptop B']", 10000);
  });

  await step("without pressing anything, a new person on A shows up on B", async () => {
    const r = await A.invoke("person_create", { fields: { given_name: "Bo", nicknames: [], closeness: 20 } });
    if (r.error) throw new Error(JSON.stringify(r.error));
    // The background loop pushes waiting changes to nearby devices every ~15-35 s.
    await B.xp("//nav//a[.//span[text()='Bo']]", 90000);
  });

  await step("nothing personal on disk outside the encrypted files", async () => {
    for (const dir of [dirA, dirB]) {
      for (const f of ["vault/vault.db", "vault/vault.json"]) {
        if (fs.existsSync(`${dir}/${f}`) && fs.readFileSync(`${dir}/${f}`).includes("Petrova")) throw new Error(`plain name in ${dir}/${f}`);
      }
    }
  });
} finally {
  await A.d.quit().catch(() => {});
  await B.d.quit().catch(() => {});
}
process.exit(failed ? 1 : 0);
