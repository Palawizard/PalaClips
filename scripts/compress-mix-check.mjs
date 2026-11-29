import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { connect } from "./cdp.mjs";

const [port, outDir] = process.argv.slice(2);
mkdirSync(outDir, { recursive: true });
const { page, evaluate, close } = await connect(port);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const results = [];
async function until(what, expression, timeout = 20_000) {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    if (await evaluate(expression)) return;
    await sleep(150);
  }
  throw new Error(`${what} : rien après ${timeout} ms`);
}
async function check(label, run) {
  try {
    const detail = await run();
    results.push(true);
    console.log(`OK     ${label}${detail ? ` : ${detail}` : ""}`);
  } catch (error) {
    results.push(false);
    console.log(`ÉCHEC  ${label} : ${error.message || error.stack || error}`);
  }
}
const expect = (condition, message) => {
  if (!condition) throw new Error(message);
};
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const clipsDir = join(root, "target", "test-config", "clips");
const nav = (name) =>
  page((text) => [...document.querySelectorAll("nav button")].find((item) => item.textContent.trim().startsWith(text))?.click(), name);
const clips = () => page(() => [...document.querySelectorAll("[data-clip]")].map((card) => card.dataset.clip));
const clickButton = (text) =>
  page((label) => [...document.querySelectorAll("button")].find((button) => button.textContent.trim() === label && !button.disabled)?.click(), text);

async function gallery() {
  await page(() => document.querySelector('button[aria-label="Retour à la galerie"]')?.click());
  await sleep(300);
  await nav("Galerie");
  await until("galerie", "document.querySelectorAll('[data-clip]').length >= 3");
}
async function open(path) {
  await gallery();
  await page((target) => [...document.querySelectorAll("[data-clip]")].find((card) => card.dataset.clip === target).click(), path);
  await until("pistes", "document.querySelectorAll('.track-lane').length === 3");
  await sleep(600);
}
function outputs() {
  return readdirSync(clipsDir, { recursive: true })
    .map(String)
    .filter((name) => /_20MB(_\d+)?\.mp4$/.test(name))
    .map((name) => join(clipsDir, name));
}
function titles(file) {
  const probe = JSON.parse(
    execFileSync(join(root, "third_party", "ffmpeg", "bin", "ffprobe.exe"), [
      "-v", "error", "-select_streams", "a", "-show_entries", "stream=index:stream_tags", "-of", "json", file,
    ]).toString(),
  );
  return probe.streams.map((stream) => stream.tags?.title ?? stream.tags?.handler_name ?? "?");
}
async function setAllTracks(wanted) {
  await until("page Compression", "[...document.querySelectorAll('[role=switch]')].some((item) => item.getAttribute('aria-label') === 'Garder toutes les pistes')");
  await page((on) => {
    const toggle = [...document.querySelectorAll("[role=switch]")].find((item) => item.getAttribute("aria-label") === "Garder toutes les pistes");
    if ((toggle.getAttribute("aria-checked") === "true") !== on) toggle.click();
  }, wanted);
  await sleep(300);
}
async function compressed(allTracks) {
  const before = new Set(outputs());
  await setAllTracks(allTracks);
  await until("plan prêt", "[...document.querySelectorAll('button')].some((button) => button.textContent.trim() === 'Compresser (1)' && !button.disabled)", 30_000);
  await clickButton("Compresser (1)");
  const start = Date.now();
  while (Date.now() - start < 120_000) {
    const added = outputs().filter((file) => !before.has(file));
    if (added.length > 0) {
      await sleep(500);
      const file = added.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
      return titles(file);
    }
    await sleep(300);
  }
  throw new Error("aucun fichier compressé après 120 s");
}
const muteLane = (index) => page((place) => document.querySelectorAll(".track-lane")[place].querySelector("button[aria-pressed]").click(), index);

await until("app", "document.querySelectorAll('nav button').length > 0");
await gallery();
const [first, second] = await clips();

await check("lecteur sans changement : la piste 1 seule", async () => {
  await open(second);
  await clickButton("Compresser");
  const kept = await compressed(false);
  expect(kept.join() === "Mix complet", kept.join());
  return kept.join(", ");
});

await check("lecteur, Discord coupé : seul le Micro reste", async () => {
  await open(first);
  await muteLane(2);
  await sleep(300);
  await clickButton("Compresser");
  const kept = await compressed(false);
  expect(kept.join() === "Micro", kept.join());
  return kept.join(", ");
});

await check("lecteur, Discord coupé, toutes les pistes : Mix complet et Micro", async () => {
  await open(first);
  await clickButton("Compresser");
  const kept = await compressed(true);
  expect(kept.join() === "Mix complet,Micro", kept.join());
  return kept.join(", ");
});

await check("galerie, clip où Discord est coupé : seul le Micro reste", async () => {
  await gallery();
  await page((target) => {
    const card = [...document.querySelectorAll("[data-clip]")].find((item) => item.dataset.clip === target);
    card.parentElement.querySelector("button[aria-haspopup=menu]").click();
  }, first);
  await until("menu", "document.querySelectorAll('[role=menuitem]').length > 0");
  await page(() => [...document.querySelectorAll("[role=menuitem]")].find((item) => item.textContent.includes("Compresser")).click());
  const kept = await compressed(false);
  expect(kept.join() === "Micro", kept.join());
  return kept.join(", ");
});

close();
const passed = results.filter(Boolean).length;
console.log(`${passed} sur ${results.length}`);
process.exit(passed === results.length ? 0 : 1);
