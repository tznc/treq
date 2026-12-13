import { loadFont } from "@remotion/fonts";
import { staticFile } from "remotion";

// The site's dark theme (web/src/css/custom.css).
export const C = {
  bg: "#0b0c0e",
  fg: "#f2f2f2",
  mute: "#8b8f97",
  blue: "#3b9cff",
  blueSoft: "#8cc5ff",
  line: "rgba(255,255,255,0.08)",
  ok: "#5be39b",
  danger: "#ff8f85",
};

export const SANS = "Familjen Grotesk";
export const MONO = "IBM Plex Mono";

// The site's own font files, from the public dir. A render waits for them.
loadFont({ family: SANS, url: staticFile("fonts/familjen-grotesk-var-latin.woff2"), weight: "400 700" });
loadFont({ family: MONO, url: staticFile("fonts/ibm-plex-mono-400-latin.woff2"), weight: "400" });
loadFont({ family: MONO, url: staticFile("fonts/ibm-plex-mono-500-latin.woff2"), weight: "500" });
