import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../..", import.meta.url));
const fixtures = join(repo, "crates", "app", "src", "updates", "fixtures");
const expected = JSON.parse(readFileSync(join(fixtures, "latest-9.1.0.json"), "utf8"));
const signature = expected.platforms["windows-x86_64"].signature;
const installer = readFileSync(join(fixtures, "installer.txt"));
const throwaway = join(fixtures, "throwaway.pub");
const folder = mkdtempSync(join(tmpdir(), "palaclips-manifest-"));

after(() => rmSync(folder, { recursive: true, force: true }));

function write({ bytes = installer, version = "9.1.0", key = throwaway } = {}) {
  const setup = join(folder, "PalaClips_9.1.0_x64-setup.exe");
  const notes = join(folder, "notes.md");
  const out = join(folder, "latest.json");
  writeFileSync(setup, bytes);
  writeFileSync(`${setup}.sig`, signature);
  writeFileSync(notes, `${expected.notes}\n`);
  rmSync(out, { force: true });
  const options = { installer: setup, version, base: "http://127.0.0.1:8765/", notes, key, out };
  const args = Object.entries(options).flatMap(([name, value]) => [`--${name}`, value]);
  const { status, stderr } = spawnSync(process.execPath, [join(repo, "scripts", "update-manifest.mjs"), ...args], {
    encoding: "utf8",
  });
  return { status, stderr, read: () => JSON.parse(readFileSync(out, "utf8")) };
}

test("the_manifest_of_a_release_is_the_one_the_apps_are_tested_with", () => {
  const { status, stderr, read } = write();
  assert.equal(status, 0, stderr);
  const { pub_date: written, ...manifest } = read();
  const { pub_date: _, ...rest } = expected;
  assert.deepEqual(manifest, rest);
  assert.equal(new Date(written).toISOString(), written);
});

test("no_manifest_is_written_for_an_installer_that_an_app_would_refuse", () => {
  const changed = Buffer.from(installer);
  changed[0] ^= 1;
  const official = join(repo, "crates", "app", "update-key.pub");
  for (const [wrong, reason] of [
    [{ bytes: changed }, /signature refusée/],
    [{ version: "9.2.0" }, /signature faite pour une autre version/],
    [{ key: official }, /signé avec une autre clé/],
  ]) {
    const { status, stderr, read } = write(wrong);
    assert.notEqual(status, 0);
    assert.match(stderr, reason);
    assert.throws(read);
  }
});
