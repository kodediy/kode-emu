// What a release says of its app, and the packages an update brings: only those
// with something new are downloaded (crates/kode-emu/src/update.rs).
//     node tools/make_feed.mjs APP VERSION https://where/they/will/be FOLDER
// It leaves in FOLDER latest.json, signed with TAURI_SIGNING_PRIVATE_KEY, and a
// Kode-Emu-<part>.tar.xz for each part. APP is as it goes to people: signed,
// and with Apple's ticket on it.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [app, version, where, out] = process.argv.slice(2);
if (!out) throw new Error("make_feed.mjs APP VERSION URL FOLDER");

// By what changes together. The engines go as their makers signed them, so they
// are the same until their version changes. The physics is not one of them: it
// is a library of the program, built with it and signed again each time.
const PARTS = [
  ["cad", /^Contents\/(MacOS\/solidcraft-cli$|Resources\/licenses\/solidcraft\/)/],
  ["pcb", /^Contents\/(MacOS\/kelvin$|Resources\/(pcb|licenses\/kelvin)\/)/],
  ["table", /^Contents\/Resources\/(web|library|parts|radio|examples)\//],
  ["program", /^/],
];

const sha256 = (file) => new Promise((good, bad) => {
  const sum = createHash("sha256");
  createReadStream(file).on("data", (d) => sum.update(d)).on("end", () => good(sum.digest("hex"))).on("error", bad);
});
const walk = (folder) => readdirSync(join(app, folder), { withFileTypes: true }).flatMap((f) => {
  const path = folder ? `${folder}/${f.name}` : f.name;
  if (f.isDirectory()) return walk(path);
  if (!f.isFile()) throw new Error(`${path} is neither a file nor a folder`);
  return [path];
});

mkdirSync(out, { recursive: true });
const left = new Set(walk("").sort());
const parts = [];
for (const [name, its] of PARTS) {
  const paths = [...left].filter((p) => its.test(p));
  if (!paths.length) throw new Error(`the app has nothing of ${name}`);
  paths.forEach((p) => left.delete(p));
  const pack = `Kode-Emu-${name}.tar.xz`, to = join(out, pack), list = join(out, "list");
  writeFileSync(list, paths.join("\n") + "\n");
  // The Mac's tar has xz in it, and takes how from its options; the other one, from XZ_OPT.
  const threads = process.platform === "darwin" ? ["--options", "xz:threads=0"] : [];
  execFileSync("tar", ["-cJf", to, ...threads, "-C", app, "-T", list],
    { env: { ...process.env, COPYFILE_DISABLE: "1", XZ_OPT: "-T0" }, stdio: "inherit" });
  rmSync(list);
  const files = [];
  for (const path of paths) {
    const at = join(app, path);
    files.push({ path, sha256: await sha256(at), ...(statSync(at).mode & 0o111 && { runs: true }) });
  }
  parts.push({ name, url: `${where}/${pack}`, size: statSync(to).size, sha256: await sha256(to), files });
  console.log(`${name}: ${files.length} files, ${(statSync(to).size / 1e6).toFixed(1)} MB`);
}
const signed = JSON.stringify({ version, parts }), said = join(out, "said");
writeFileSync(said, signed);
execFileSync("npx", ["--yes", "@tauri-apps/cli@2.13.1", "signer", "sign", said], { stdio: ["ignore", "ignore", "inherit"] });
writeFileSync(join(out, "latest.json"), JSON.stringify({ signed, signature: readFileSync(`${said}.sig`, "utf8").trim() }));
rmSync(said);
rmSync(`${said}.sig`);
