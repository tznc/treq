// Fails before a render when a screenshot the video shows is missing from
// web/static, with the command that captures it.
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { shotsUsed } from "../src/timeline.ts";

const staticDir = fileURLToPath(new URL("../../static/", import.meta.url));
const needed = [
  ...shotsUsed(),
  "img/logo.svg",
  "fonts/familjen-grotesk-var-latin.woff2",
  "fonts/ibm-plex-mono-400-latin.woff2",
  "fonts/ibm-plex-mono-500-latin.woff2",
];
const missing = needed.filter((file) => !existsSync(staticDir + file));
if (missing.length > 0) {
  console.error(
    `Missing ${missing.length} demo asset(s) in ${staticDir}:\n  ${missing.join("\n  ")}\n` +
      "Capture the screenshots with `mise run landing` (or `npm run landing` in e2e/desktop) " +
      "and stage the hero with `node web/scripts/stage-landing-screenshots.mjs`.",
  );
  process.exit(1);
}
console.log(`All ${needed.length} demo assets present in ${staticDir}`);
