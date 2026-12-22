import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { parseArgs } from "node:util";

const ED25519_SPKI = Buffer.from("302a300506032b6570032100", "hex");
const COMMENT = "trusted comment: ";

const { values: options } = parseArgs({
  options: {
    installer: { type: "string" },
    version: { type: "string" },
    base: { type: "string" },
    notes: { type: "string" },
    key: { type: "string" },
    out: { type: "string" },
  },
});
for (const name of ["installer", "version", "base", "notes", "key", "out"]) {
  if (!options[name]) throw new Error(`option manquante : --${name}`);
}

const read = (path) => readFileSync(path, "utf8").trim();
const lines = (wrapped) => Buffer.from(wrapped, "base64").toString("utf8").split("\n");

function check(installer, signature, publicKey, version) {
  const key = Buffer.from(lines(publicKey)[1], "base64");
  const [, signed, comment, sealed] = lines(signature);
  const seal = Buffer.from(signed, "base64");
  if (seal.subarray(0, 2).toString() !== "ED") throw new Error("signature d'un type inattendu");
  if (!seal.subarray(2, 10).equals(key.subarray(2, 10))) {
    throw new Error("installeur signé avec une autre clé que celle de l'app");
  }
  const spki = Buffer.concat([ED25519_SPKI, key.subarray(10)]);
  const ed25519 = createPublicKey({ key: spki, format: "der", type: "spki" });
  const digest = createHash("blake2b512").update(readFileSync(installer)).digest();
  const trusted = comment.trimEnd().slice(COMMENT.length);
  const bound = Buffer.concat([seal.subarray(10), Buffer.from(trusted)]);
  if (
    !comment.startsWith(COMMENT) ||
    !verify(null, digest, ed25519, seal.subarray(10)) ||
    !verify(null, bound, ed25519, Buffer.from(sealed, "base64"))
  ) {
    throw new Error("signature refusée");
  }
  if (!trusted.split("\t").includes(`version:${version}`)) {
    throw new Error(`signature faite pour une autre version que ${version} : ${trusted}`);
  }
}

const signature = read(`${options.installer}.sig`);
check(options.installer, signature, read(options.key), options.version);

const url = new URL(basename(options.installer), options.base).href;
const platform = { signature, url };
const manifest = {
  version: options.version,
  notes: read(options.notes),
  pub_date: new Date().toISOString(),
  platforms: { "windows-x86_64": platform, "windows-x86_64-nsis": platform },
};
writeFileSync(options.out, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`signature vérifiée, ${options.out} écrit pour ${url}`);
