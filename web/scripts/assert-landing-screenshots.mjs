#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const landingDir = path.join(__dirname, "..", "static", "img", "landing");
const listPath = path.join(
  __dirname,
  "..",
  "src",
  "data",
  "landing-screenshots.json",
);
const files = JSON.parse(fs.readFileSync(listPath, "utf8"));
const missing = files.filter(
  (name) => !fs.existsSync(path.join(landingDir, name)),
);
const heroPath = path.join(__dirname, "..", "static", "img", "code.png");
if (!fs.existsSync(heroPath)) {
  missing.push("../code.png");
}
// The demo video, recorded and rendered by `mise run demo`. A PR preview
// stages main's latest artifact, which predates the video until it lands.
const video = ["demo.mp4", "demo-poster.jpg"]
  .filter((name) => !fs.existsSync(path.join(__dirname, "..", "static", "video", name)))
  .map((name) => `../../video/${name}`);
if (video.length > 0 && process.env.GITHUB_EVENT_NAME === "pull_request") {
  console.warn(`No demo video in main's landing artifact yet: ${video.join(", ")}`);
} else {
  missing.push(...video);
}

if (missing.length > 0) {
  console.error(
    `Missing ${missing.length} landing screenshot(s) in ${landingDir}:\n  ${missing.join("\n  ")}\n` +
      "Generate the screenshots with `mise run landing` and the video with `mise run demo`.",
  );
  process.exit(1);
}

console.log(`All ${files.length} landing screenshots present in ${landingDir}`);
console.log(`Hero present at ${heroPath}`);
