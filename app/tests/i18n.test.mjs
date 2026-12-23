import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { extname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const app = fileURLToPath(new URL("..", import.meta.url));
const src = join(app, "src");
const repo = join(app, "..");

const VISIBLE_PROPS = new Set([
  "aria-label",
  "aria-description",
  "aria-valuetext",
  "title",
  "placeholder",
  "alt",
  "label",
  "help",
  "error",
  "unit",
  "text",
  "message",
  "empty",
]);
const TEXT_PROPERTIES = new Set(["label", "title", "text", "help", "message", "placeholder", "empty"]);
const LETTER = /\p{L}/u;
const NON_ASCII_LETTER = /(?![\x00-\x7F])\p{L}/u;
const PASS_THROUGH = new Set([
  ts.SyntaxKind.QuestionQuestionToken,
  ts.SyntaxKind.BarBarToken,
  ts.SyntaxKind.AmpersandAmpersandToken,
  ts.SyntaxKind.PlusToken,
]);

function files(dir, extensions) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "node_modules" || entry.name === "target" ? [] : files(path, extensions);
    return extensions.includes(extname(entry.name)) ? [path] : [];
  });
}

function literalText(node) {
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text;
  if (ts.isTemplateExpression(node)) return node.head.text + node.templateSpans.map((span) => span.literal.text).join("");
  return null;
}

function propName(name) {
  return ts.isIdentifier(name) || ts.isStringLiteral(name) ? name.text : name.getText();
}

function shownToUser(node) {
  let current = node;
  for (;;) {
    const parent = current.parent;
    if (
      ts.isParenthesizedExpression(parent) ||
      ts.isTemplateSpan(parent) ||
      ts.isTemplateExpression(parent) ||
      (ts.isConditionalExpression(parent) && parent.condition !== current) ||
      (ts.isBinaryExpression(parent) && PASS_THROUGH.has(parent.operatorToken.kind))
    ) {
      current = parent;
      continue;
    }
    if (ts.isJsxExpression(parent)) {
      const holder = parent.parent;
      if (ts.isJsxElement(holder) || ts.isJsxFragment(holder)) return true;
      return ts.isJsxAttribute(holder) && VISIBLE_PROPS.has(propName(holder.name));
    }
    if (ts.isJsxAttribute(parent)) return VISIBLE_PROPS.has(propName(parent.name));
    if (ts.isPropertyAssignment(parent) && parent.initializer === current) return TEXT_PROPERTIES.has(propName(parent.name));
    return false;
  }
}

function hardcodedStrings(path) {
  const source = ts.createSourceFile(path, readFileSync(path, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const found = [];
  const report = (node, text) => {
    const { line } = source.getLineAndCharacterOfPosition(node.getStart());
    found.push(`${relative(app, path)}:${line + 1} ${JSON.stringify(text.trim())}`);
  };
  const visit = (node) => {
    if (ts.isJsxText(node) && LETTER.test(node.text)) report(node, node.text);
    const text = literalText(node);
    if (text !== null && !ts.isImportDeclaration(node.parent) && !ts.isExportDeclaration(node.parent)) {
      if (NON_ASCII_LETTER.test(text) || (LETTER.test(text) && shownToUser(node))) report(node, text);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

function leaves(node, prefix = "") {
  return Object.entries(node).flatMap(([key, value]) => {
    const path = prefix ? `${prefix}.${key}` : key;
    return typeof value === "string" ? [[path, value]] : leaves(value, path);
  });
}

function placeholders(text) {
  return [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
}

const [fr, en, es] = ["fr", "en", "es"].map((name) => JSON.parse(readFileSync(join(src, "locales", `${name}.json`), "utf8")));

test("no visible string is written in a component", () => {
  const found = files(src, [".ts", ".tsx"])
    .filter((path) => !path.endsWith(".d.ts"))
    .flatMap(hardcodedStrings);
  assert.deepEqual(found, [], `chaînes visibles en dur (à mettre dans locales/*.json) :\n${found.join("\n")}`);
});

test("every language has the same keys and placeholders, and no empty text", () => {
  const french = new Map(leaves(fr));
  assert.deepEqual([...french].filter(([, text]) => !text.trim()), []);
  for (const [name, catalogue] of Object.entries({ en, es })) {
    const texts = new Map(leaves(catalogue));
    assert.deepEqual([...texts.keys()].sort(), [...french.keys()].sort(), name);
    for (const [key, text] of french) {
      assert.deepEqual(placeholders(texts.get(key)), placeholders(text), `${name} ${key}`);
      assert.ok(texts.get(key).trim(), `${name} ${key}`);
    }
  }
});

test("a spanish question or exclamation is opened and closed", () => {
  const count = (text, mark) => text.split(mark).length - 1;
  const forbidden = "messages.name_forbidden_characters";
  const wrong = leaves(es).filter(([key, text]) => key !== forbidden && (count(text, "¿") !== count(text, "?") || count(text, "¡") !== count(text, "!")));
  assert.deepEqual(wrong, []);
});

const RUST_CODES = /Localized::new\(\s*"([a-z0-9_]+)"\s*\)|const [A-Z_]+: &str =\s*"([a-z0-9]+_[a-z0-9_]+)"/g;

test("every code sent by rust has a text in every language", () => {
  const codes = new Set(
    files(join(repo, "crates"), [".rs"])
      .concat(files(join(app, "src-tauri", "src"), [".rs"]))
      .flatMap((path) => [...readFileSync(path, "utf8").matchAll(RUST_CODES)])
      .map((match) => match[1] ?? match[2]),
  );
  assert.ok(codes.has("quota_turned_off"), "the codes named by a constant");
  assert.ok(codes.size > 40, `${codes.size} codes`);
  const missing = [...codes].filter((code) => [fr, en, es].some((catalogue) => typeof catalogue.messages[code] !== "string"));
  assert.deepEqual(missing, []);
});

const SLINT_COMMENT = /("(?:[^"\\]|\\.)*")|\/\/.*$|\/\*[\s\S]*?\*\//gm;
const SLINT_NOT_TEXT = /@image-url\("[^"]*"\)|"[a-z]\w*(?:\.\w+)+"|^\s*import .*$|(?:commands|font-family|out property <string> \w+-font):\s*"[^"]*"/gm;

function slintStrings(source) {
  return [...source.replace(SLINT_COMMENT, "$1").replace(SLINT_NOT_TEXT, "").matchAll(/"((?:[^"\\]|\\.)*)"/g)]
    .map((match) => match[1].replace(/\\\{[^}]*\}/g, ""))
    .filter((text) => LETTER.test(text));
}

test("every text of the native interface comes from the catalogue", () => {
  const french = new Map(leaves(fr));
  const ui = files(join(repo, "crates", "app", "ui"), [".slint"]).map((path) => [relative(repo, path), readFileSync(path, "utf8")]);
  const keys = ui.flatMap(([path, source]) => [...source.replace(/^\s*import .*$/gm, "").matchAll(/"([a-z]\w*(?:\.\w+)+)"/g)].map((match) => [path, match[1]]));
  assert.ok(keys.length > 30, `${keys.length} keys`);
  assert.deepEqual(keys.filter(([, key]) => !french.has(key)), []);
  assert.deepEqual(ui.flatMap(([path, source]) => slintStrings(source).map((text) => [path, text])), []);
  assert.deepEqual(slintStrings('Text { text: Texts.t("nav.status") + "Pause"; }'), ["Pause"]);
  assert.deepEqual(slintStrings('Text { text: "Voir https://palaclips"; } // "Non"'), ["Voir https://palaclips"]);
  assert.deepEqual(slintStrings('Text { font-family: "Barlow"; text: "Pause"; }'), ["Pause"]);
});

test("every text asked by the native interface exists", () => {
  const french = new Map(leaves(fr));
  const keys = [join("crates", "app", "src"), join("crates", "app-core", "src")]
    .flatMap((dir) => files(join(repo, dir), [".rs"]))
    .filter((path) => !/(tests|testing)(\.rs$|[\\/])/.test(path))
    .flatMap((path) => [...readFileSync(path, "utf8").split("\nmod tests {")[0].matchAll(/"([a-z]\w*(?:\.\w+)+)"/g)].map((match) => [relative(repo, path), match[1]]))
    .filter(([, key]) => !/\.(json|tmp|bak|db)$/.test(key) && key !== "com.palawi.palaclips");
  assert.ok(keys.length > 60, `${keys.length} keys`);
  const known = (key) => french.has(key) || french.has(`${key}.one`);
  assert.deepEqual(keys.filter(([, key]) => !known(key)), []);
});

test("the detector catches a hardcoded string", () => {
  const probe = join(app, "tests", "fixtures", "Hardcoded.tsx");
  assert.equal(hardcodedStrings(probe).length, 5);
});
