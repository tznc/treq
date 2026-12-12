// Remotion CLI config (`npm run studio`, `npm run render`). The public dir is
// web/static, where the landing capture and the site's fonts and logo live.
import { Config } from "@remotion/cli/config";

Config.setEntryPoint("src/index.ts");
Config.setPublicDir("../static");
// The landing screenshots are captured at 2x (GDK_SCALE=2), so the 1920x1080
// composition renders at 2x (3840x2160) to show them at full resolution.
// Lossless PNG frames and a low CRF keep small UI text sharp. `npm run
// encode` turns that master into the 1440p file the site serves.
Config.setScale(2);
Config.setVideoImageFormat("png");
Config.setCodec("h264");
Config.setCrf(18);
Config.setPixelFormat("yuv420p");
Config.setOverwriteOutput(true);
