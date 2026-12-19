#!/usr/bin/env node
// After a release is published: download every file through the very address the app's updater uses and compare it with the file that was built.
//   node check-latest.mjs <dir with latest.json and the built files>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { assetName } from "./write-latest.mjs";

const dir = process.argv[2], names = readdirSync(dir), done = new Set();
for (const [platform, p] of Object.entries(JSON.parse(readFileSync(join(dir, "latest.json"), "utf8")).platforms)) {
  if (done.has(p.url)) continue;
  const file = names.find((n) => assetName(n) === decodeURIComponent(p.url.split("/").pop()));
  if (!file) throw new Error(platform + ": no built file for " + p.url);
  let why = "";
  for (let i = 0; i < 6; i++) {                        // a new file can take a moment to be served
    if (i) await new Promise((r) => setTimeout(r, 5000));
    try {
      const r = await fetch(p.url);
      why = !r.ok ? "HTTP " + r.status : Buffer.from(await r.arrayBuffer()).equals(readFileSync(join(dir, file))) ? "" : "other bytes than the built file";
    } catch (e) { why = String(e); }
    if (!why) break;
  }
  if (why) { console.error("the updater cannot get " + p.url + ": " + why); process.exit(1); }
  done.add(p.url); console.log("the updater gets " + file);
}
if (done.size < 2) { console.error("latest.json names fewer than two files"); process.exit(1); }
