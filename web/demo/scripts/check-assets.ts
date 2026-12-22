// Stages what the video shows into public/, the Remotion public dir: the
// site's fonts and logo from web/static, beside the clips `npm run demo` in
// e2e/desktop records into public/clips/. Fails before a render when any is
// missing, with the command that makes it.
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { clipsUsed } from "../src/timeline.ts";

const staticDir = fileURLToPath(new URL("../../static/", import.meta.url));
const publicDir = fileURLToPath(new URL("../public/", import.meta.url));
const site = [
  "img/logo.svg",
  "fonts/familjen-grotesk-var-latin.woff2",
  "fonts/ibm-plex-mono-400-latin.woff2",
  "fonts/ibm-plex-mono-500-latin.woff2",
];
for (const file of site) {
  mkdirSync(dirname(publicDir + file), { recursive: true });
  copyFileSync(staticDir + file, publicDir + file);
}
// `npm run encode` and `npm run poster` write here; it is gitignored and ffmpeg won't make it.
mkdirSync(staticDir + "video", { recursive: true });
const clips = clipsUsed().flatMap((id) => [`clips/${id}.mp4`, `clips/${id}.json`]);
const missing = clips.filter((file) => !existsSync(publicDir + file));
if (missing.length > 0) {
  console.error(
    `Missing ${missing.length} demo clip file(s) in ${publicDir}:\n  ${missing.join("\n  ")}\n` +
      "Record them with `mise run demo` (or `npm run demo` in e2e/desktop, under xvfb-run on Linux).",
  );
  process.exit(1);
}
console.log(`Staged ${site.length} site assets; all ${clips.length} clip files present in ${publicDir}`);
