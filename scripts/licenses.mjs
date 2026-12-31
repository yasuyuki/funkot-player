// Writes src/lib/open-source-licenses.json, the list behind "Open source licenses" in the ⋯ menu,
// from what the app ships: Rust crates, bundled npm packages and Android libraries.
//
//   node scripts/licenses.mjs           rewrite the list
//   node scripts/licenses.mjs --check   fail when the list no longer matches the dependencies
//
// Needs `npm ci`, the core checkout beside this one, cargo-about and a JDK from 17 to 24.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const CARGO_ABOUT = "0.9.3";
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const inputs = path.join(root, "scripts/licenses");
const output = path.join(root, "src/lib/open-source-licenses.json");
const manifest = path.join(root, "src-tauri/Cargo.toml");
const read = (...parts) => readFileSync(path.join(...parts), "utf8");
const run = (command, args) => execFileSync(command, args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] });

/** @typedef {{ name: string, version: string, license: string, source: string, texts: string[] }} Package */

// cargo-about fills in a template when a crate ships no licence file. A template names nobody, so
// take the crate's own file when it has one under another name, or the upstream copyright line.
function completeText(license, crate, copyrights) {
  if (license.source_path || !/<year>/.test(license.text)) return license.text;
  const dir = path.dirname(crate.manifest_path);
  const own = readdirSync(dir).find(name => new RegExp(`^licen[sc]e.*${license.id}`, "i").test(name));
  if (own) return read(dir, own);
  const copyright = copyrights[crate.repository ?? crate.name];
  if (copyright === undefined) {
    throw new Error(`${crate.name} ${crate.version} ships no ${license.id} text. Add the copyright line of ${crate.repository} to scripts/licenses/copyrights.json.`);
  }
  return license.text.replace(/^Copyright \(c\) <year>.*\n/m, copyright && `${copyright}\n`);
}

/** @returns {Package[]} */
function rustPackages(temp) {
  const version = run("cargo-about", ["--version"]).trim();
  if (version !== `cargo-about ${CARGO_ABOUT}`) throw new Error(`Need cargo-about ${CARGO_ABOUT}, found ${version}`);
  run("cargo", ["fetch", "--locked", "--manifest-path", manifest]);
  const file = path.join(temp, "about.json");
  // Offline, so the result depends on the locked crates alone.
  run("cargo-about", ["generate", "--fail", "--locked", "--offline", "--format", "json", "-c", path.join(inputs, "about.toml"), "-m", manifest, "-o", file]);
  const copyrights = JSON.parse(read(inputs, "copyrights.json"));
  const packages = new Map();
  for (const license of JSON.parse(readFileSync(file, "utf8")).licenses) {
    for (const { crate } of license.used_by) {
      if (["funkot-player", "funkot-player-core", "funkot-shell"].includes(crate.name)) continue;
      const own = crate.name === "funkot-core";
      const entry = packages.get(crate.id) ?? {
        name: crate.name, version: crate.version, licenses: new Set(), texts: [],
        source: own ? "https://github.com/yasuyuki/funkot-autodj" : `https://crates.io/crates/${crate.name}/${crate.version}`,
      };
      entry.licenses.add(license.id);
      entry.texts.push(own && license.id === "MIT" ? read(path.dirname(crate.manifest_path), "../LICENSE") : completeText(license, crate, copyrights));
      packages.set(crate.id, entry);
    }
  }
  return [...packages.values()].map(({ licenses, ...rest }) => ({ ...rest, license: [...licenses].sort().join(" AND ") }));
}

/** @returns {Promise<Package[]>} */
async function npmPackages() {
  const { output: chunks } = await build({ root, logLevel: "error", build: { write: false } });
  const names = new Set(chunks.flatMap(chunk => chunk.moduleIds ?? [])
    .flatMap(id => id.match(/node_modules\/((?:@[^/]+\/)?[^/]+)/)?.[1] ?? []));
  return [...names].map(name => {
    const dir = path.join(root, "node_modules", name);
    const { version, license } = JSON.parse(read(dir, "package.json"));
    const files = readdirSync(dir).filter(file => /^licen[sc]e/i.test(file));
    if (!files.length) throw new Error(`${name} ships no licence file`);
    return { name, version, license, source: `https://www.npmjs.com/package/${name}/v/${version}`, texts: files.map(file => read(dir, file)) };
  });
}

/** @returns {Package[]} */
function androidPackages(temp) {
  const metadata = JSON.parse(run("cargo", ["metadata", "--locked", "--format-version", "1", "--manifest-path", manifest]));
  const tauri = path.dirname(metadata.packages.find(item => item.name === "tauri").manifest_path);
  const android = path.join(root, "src-tauri/gen/android");
  const declared = [read(android, "app/build.gradle.kts"), read(tauri, "mobile/android/build.gradle.kts")]
    .flatMap(text => [...text.matchAll(/^\s*implementation\("([^"]+)"\)/gm)].map(match => match[1]));
  // The Kotlin plugin adds its own version of the standard library.
  declared.push(`org.jetbrains.kotlin:kotlin-stdlib:${read(android, "build.gradle.kts").match(/kotlin-gradle-plugin:([\d.]+)/)[1]}`);
  const file = path.join(temp, "android.json");
  const java = process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, "bin/java") : "java";
  run(java, ["-cp", path.join(android, "gradle/wrapper/gradle-wrapper.jar"), "org.gradle.wrapper.GradleWrapperMain",
    "-p", path.join(inputs, "android"), "--project-cache-dir", path.join(temp, "gradle"), "--no-daemon", "-q", "report",
    `-Pcoordinates=${declared.join(",")}`, `-Poutput=${file}`]);
  const apache = read(inputs, "texts/apache-2.0.txt");
  return JSON.parse(readFileSync(file, "utf8")).map(({ name, version, licenses, notices }) => {
    if (!licenses.length || !licenses.every(license => /^(The )?Apache( Software)?( License,)?( Version)? 2\.0$/.test(license))) {
      throw new Error(`${name} ${version} is under ${licenses.join(", ") || "an unknown licence"}; this script only knows Apache-2.0 here`);
    }
    return { name, version, license: "Apache-2.0", source: `https://mvnrepository.com/artifact/${name.replace(":", "/")}/${version}`, texts: [...notices, apache] };
  });
}

/** Code the toolchain links in, which no package manager lists. @returns {Package[]} */
function linkedPackages() {
  return [
    { name: "Rust standard library", version: read(root, "toolchain.versions").match(/^rust=(.+)$/m)[1].trim(), license: "MIT", source: "https://github.com/rust-lang/rust", texts: [read(inputs, "texts/rust-std.txt")] },
    { name: "LLVM libc++", version: "", license: "Apache-2.0 WITH LLVM-exception", source: "https://github.com/llvm/llvm-project", texts: [read(inputs, "texts/libcxx.txt")] },
    { name: "Microsoft Edge WebView2 Loader", version: "", license: "BSD-3-Clause", source: "https://www.nuget.org/packages/Microsoft.Web.WebView2", texts: [read(inputs, "texts/webview2-loader.txt")] },
  ];
}

const byText = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const temp = mkdtempSync(path.join(tmpdir(), "funkot-licenses-"));
let list;
try {
  const packages = [...rustPackages(temp), ...await npmPackages(), ...androidPackages(temp), ...linkedPackages()]
    .sort((a, b) => byText(a.name.toLowerCase(), b.name.toLowerCase()) || byText(a.version, b.version));
  const texts = [];
  const clean = text => text.replace(/\r/g, "").replace(/[ \t]+$/gm, "").replace(/^\n+|\n+$/g, "");
  const index = text => {
    if (!texts.includes(text)) texts.push(text);
    return texts.indexOf(text);
  };
  const rows = packages.map(({ name, version, license, source, texts: own }) => ({ name, version, license, source, texts: [...new Set(own.map(clean).sort(byText).map(index))] }));
  list = `{\n"packages": [\n${rows.map(row => JSON.stringify(row)).join(",\n")}\n],\n"texts": [\n${texts.map(text => JSON.stringify(text)).join(",\n")}\n]\n}\n`;
} finally {
  rmSync(temp, { recursive: true, force: true });
}

if (!process.argv.includes("--check")) {
  writeFileSync(output, list);
} else if (read(output).replace(/\r/g, "") !== list) {
  console.error("src/lib/open-source-licenses.json is out of date. Run: node scripts/licenses.mjs");
  process.exitCode = 1;
}
