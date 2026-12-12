// Remotion CLI config (`npm run studio`, `npm run render`). The public dir is
// web/static, where the landing capture and the site's fonts and logo live.
import { Config } from "@remotion/cli/config";

Config.setEntryPoint("src/index.ts");
Config.setPublicDir("../static");
Config.setVideoImageFormat("jpeg");
Config.setJpegQuality(92);
Config.setCodec("h264");
Config.setCrf(25);
Config.setPixelFormat("yuv420p");
Config.setOverwriteOutput(true);
