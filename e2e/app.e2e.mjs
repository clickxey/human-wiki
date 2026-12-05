// Drives the real desktop app (Rust backend + SQLCipher) through tauri-driver.
import { Builder, By, until } from "selenium-webdriver";
const app = process.env.HW_APP ?? new URL("../target/debug/human-wiki", import.meta.url).pathname;
const out = process.argv[2] ?? ".";
// Where the app keeps its data (HUMAN_WIKI_DATA_DIR when the driver was started with it).
const dataDir = process.env.HW_DATA_DIR ?? `${process.env.HOME}/.local/share/app.humanwiki`;
const driver = await new Builder()
  .usingServer("http://127.0.0.1:4444/")
  .withCapabilities({ "tauri:options": { application: app }, browserName: "wry" })
  .build();
const $ = (css) => driver.wait(until.elementLocated(By.css(css)), 8000);
const xp = (x) => driver.wait(until.elementLocated(By.xpath(x)), 8000);
const shot = async (name) => (await import("fs")).writeFileSync(`${out}/${name}.png`, await driver.takeScreenshot(), "base64");
const step = async (name, fn) => { try { await fn(); console.log("ok  ", name); } catch (e) { console.log("FAIL", name, String(e.message).split("\n")[0]); await shot("fail-" + name.replace(/\W+/g, "-")); } };
const typeIn = async (el, text) => { await el.clear(); await el.sendKeys(text); };
// Svelte may re-render an element between finding and clicking it; retry on stale references.
const click = async (x) => {
  for (let i = 0; ; i++) {
    try { return await (await xp(x)).click(); } catch (e) { if (i >= 3 || !/not found|stale/i.test(e.message)) throw e; await driver.sleep(200); }
  }
};

try {
  await step("create vault", async () => {
    await xp("//*[contains(text(),'Choose a passphrase')]");
    const pw = await driver.findElements(By.css("input[type=password]"));
    await pw[0].sendKeys("correct horse battery");
    await pw[1].sendKeys("correct horse battery");
    await (await $("button.primary")).click();
    const code = await (await $(".code")).getText();
    if (!/^[0-9A-Z]{4}(-[0-9A-Z]{4}){7}$/.test(code)) throw new Error("bad recovery code " + code);
    globalThis.recovery = code;
    await (await $(".check input")).click();
    await (await $("button.primary")).click();
    await xp("//h1[text()='Upcoming']");
  });
  await step("create person with birthday", async () => {
    await (await $('a[aria-label="Add a person"]')).click();
    await typeIn(await xp("//label[span[text()='First name']]/input"), "Anna");
    await typeIn(await xp("//label[span[text()='Last name']]/input"), "Petrova");
    await (await $('fieldset input[aria-label="Day"]')).sendKeys("3");
    await (await xp("//fieldset[legend[text()='Birthday']]//select/option[text()='December']")).click();
    await (await xp("//label[.//span[text()='Close']]")).click();
    await (await xp("//button[text()='Save']")).click();
    await xp("//h1[text()='Anna Petrova']");
    await xp("//dt[text()='Next birthday']");
  });
  await step("add group occasion via real backend", async () => {
    await (await $('a[aria-label="Add a group"]')).click();
    await typeIn(await xp("//label[span[text()='Name']]/input"), "Family");
    await (await xp("//button[text()='Save']")).click();
    await xp("//h1[text()='Family']");
    await (await xp("//select[@aria-label='Add someone']/option[text()='Anna Petrova']")).click();
    await (await $("form.quick button")).click();
    await xp("//ul[contains(@class,'rows')]//strong[text()='Anna Petrova']");
    await (await xp("//button[text()='Add occasion']")).click();
    await typeIn(await xp("//label[span[text()='Name']]/input"), "Reunion");
    await (await xp("//form//button[text()='Add occasion']")).click();
    await xp("//strong[text()='Reunion']");
  });
  await step("relation and gift", async () => {
    await (await xp("//nav//a[.//span[text()='Anna Petrova']]")).click();
    await (await xp("//button[text()='Add relation']")).click();
    await (await xp("//label[span[text()='Person']]/select/option[contains(text(),'(you)')]")).click();
    await (await xp("//label[span[text()='Is their']]/select/option[text()='Sibling']")).click();
    await (await xp("//form//button[text()='Add relation']")).click();
    await xp("//dt[text()='To you']");
    await (await $('input[placeholder="A gift idea"]')).sendKeys("Scarf");
    await (await xp("//button[text()='Add idea']")).click();
    await xp("//span[contains(@class,'text') and text()='Scarf']");
  });
  await step("photo upload, encrypted on disk, shown via the decrypting scheme", async () => {
    const fs = await import("fs");
    const jpeg = fs.readFileSync(new URL("./fixtures/photo.jpg", import.meta.url)).toString("base64");
    await (await xp("//nav//a[.//span[text()='Anna Petrova']]")).click();
    await xp("//h1[text()='Anna Petrova']");
    const id = await driver.executeAsyncScript(`const done = arguments[arguments.length - 1];
      const bytes = Uint8Array.from(atob(arguments[0]), (c) => c.charCodeAt(0));
      const personId = location.hash.split("/")[2];
      window.__TAURI_INTERNALS__.invoke("media_add", bytes, { headers: { "x-owner-kind": "person", "x-owner-id": personId } })
        .then((m) => window.__TAURI_INTERNALS__.invoke("avatar_set", { owner: { kind: "person", id: personId }, media: m.id }).then(() => done(m.id)))
        .catch((e) => done("ERR " + JSON.stringify(e)));`, jpeg);
    if (String(id).startsWith("ERR")) throw new Error(id);
    globalThis.photoId = id;
    const files = fs.readdirSync(`${dataDir}/vault/media`);
    if (!files.includes(`${id}.full`) || !files.includes(`${id}.thumb`)) throw new Error("media files missing: " + files);
    const raw = fs.readFileSync(`${dataDir}/vault/media/${id}.full`);
    if (raw[0] === 0xff && raw[1] === 0xd8) throw new Error("plain JPEG on disk");
    // Reload the page so the portrait renders, then check the image really decoded.
    await (await xp("//a[text()='Upcoming']")).click();
    await (await xp("//nav//a[.//span[text()='Anna Petrova']]")).click();
    const img = await $(".portrait img");
    await driver.wait(async () => (await driver.executeScript("return arguments[0].naturalWidth", img)) > 0, 8000);
    await shot("e2e-photo");
  });
  await step("upcoming and graph render", async () => {
    await (await xp("//a[text()='Upcoming']")).click();
    await xp("//ol[contains(@class,'days')]//a[text()='Anna Petrova']");
    await shot("e2e-upcoming");
    await (await xp("//a[text()='Graph']")).click();
    await $(".canvas canvas");
    await driver.sleep(2500);
    await shot("e2e-graph");
  });
  await step("reminder index follows the privacy level", async () => {
    const fs = await import("fs");
    const file = `${dataDir}/vault/reminders.json`;
    const before = fs.readFileSync(file, "utf8");
    if (before.includes("Anna")) throw new Error("name in index at the default level");
    if (!JSON.parse(before).entries.some((e) => e.kind === "birthday")) throw new Error("birthday missing from index");
    await (await xp("//a[text()='Settings']")).click();
    await (await xp("//label[contains(@class,'choice')][.//strong[text()='Full name and details']]")).click();
    await xp("//em[text()='Saved']");
    const after = fs.readFileSync(file, "utf8");
    if (!after.includes("Anna Petrova")) throw new Error("index not rewritten after the setting changed");
    await (await xp("//label[contains(@class,'choice')][.//strong[text()='Their reminder label']]")).click();
    await driver.sleep(300);
    if (fs.readFileSync(file, "utf8").includes("Anna")) throw new Error("name still in index after switching back");
    await shot("e2e-settings");
  });
  await step("agent sends today's reminders once the time has passed", async () => {
    const fs = await import("fs");
    const state = `${dataDir}/agent.json`;
    await driver.executeAsyncScript(`const done = arguments[0];
      window.__TAURI_INTERNALS__.invoke("setting_set", { scope: { kind: "global" }, key: "notify.digest_time", value: "00:00" }).then(done);`);
    const today = new Date().toLocaleDateString("sv-SE");
    for (let i = 0; i < 45 && !fs.existsSync(state); i++) await driver.sleep(1000);
    const sent = JSON.parse(fs.readFileSync(state, "utf8")).last_sent;
    if (sent !== today) throw new Error(`last_sent is ${sent}, expected ${today}`);
  });
  await step("lock and wrong passphrase", async () => {
    await click("//button[text()='Lock vault']");
    await xp("//*[text()='Enter your passphrase to open your vault.']");
    await driver.sleep(300);
    await (await $("input[type=password]")).sendKeys("wrong passphrase");
    await (await $("button.primary")).click();
    await xp("//*[@role='alert' and contains(text(),\"doesn't open\")]");
  });
  await step("photos are refused while locked", async () => {
    const result = await driver.executeAsyncScript(`const done = arguments[arguments.length - 1];
      const base = location.protocol === "http:" ? "http://hwmedia.localhost/" : "hwmedia://localhost/";
      const img = new Image();
      img.onload = () => done("loaded");
      img.onerror = () => done("refused");
      img.src = base + arguments[0] + "?thumb";`, globalThis.photoId);
    if (result !== "refused") throw new Error("photo was served while locked");
  });
  await step("unlock keeps data", async () => {
    await typeIn(await $("input[type=password]"), "correct horse battery");
    await (await $("button.primary")).click();
    await xp("//nav//span[text()='Anna Petrova']");
  });
  await step("recover with code", async () => {
    await click("//button[text()='Lock vault']");
    await (await xp("//button[text()='Forgot your passphrase?']")).click();
    await (await xp("//label[span[text()='Recovery code']]/input")).sendKeys(globalThis.recovery.toLowerCase().replaceAll("-", " "));
    const pw = await driver.findElements(By.css("input[type=password]"));
    await pw[0].sendKeys("new passphrase 2");
    await pw[1].sendKeys("new passphrase 2");
    await (await xp("//button[text()='Recover vault']")).click();
    await xp("//nav//span[text()='Anna Petrova']");
  });
} finally {
  await driver.quit();
}
