// What the app reads to know that there is a newer one (app/src/update.rs),
// beside the package that `tauri build` leaves and signs.
//     node tools/make_feed.mjs VERSION PACKAGE.app.tar.gz https://where/it/will/be.tar.gz > latest.json
import { readFileSync } from "node:fs";

const [version, pack, url] = process.argv.slice(2);
const signature = readFileSync(`${pack}.sig`, "utf8").trim();
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms: { "darwin-aarch64": { url, signature } } }, null, 2));
