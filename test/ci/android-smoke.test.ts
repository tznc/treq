import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const script = join(
  import.meta.dirname,
  "../../scripts/mobile/android-smoke.sh",
);
const attached = "treq-gpui: attached\ntauri-plugin-gpui: GPUI attached\n";

/** Runs the smoke script against a fake adb whose device log is `log`. */
function smoke(log: string) {
  const dir = mkdtempSync(join(tmpdir(), "android-smoke-"));
  const out = join(dir, "out");
  writeFileSync(join(dir, "log"), log);
  writeFileSync(
    join(dir, "adb"),
    `#!/bin/sh
case "$*" in
  "logcat" | "logcat -d") cat "${dir}/log" ;;
  "shell wm size") echo "Physical size: 1080x1920" ;;
  "shell wm density") echo "Physical density: 480" ;;
esac
`,
    { mode: 0o755 },
  );
  writeFileSync(join(dir, "sleep"), "#!/bin/sh\n", { mode: 0o755 });
  const { status } = spawnSync("bash", [script, "app.apk", out], {
    env: { ...process.env, PATH: `${dir}:${process.env.PATH}` },
  });
  const logs = readdirSync(out).filter((name) => name.startsWith("logcat"));
  return {
    status,
    logs: logs.map((name) => readFileSync(join(out, name), "utf8")),
  };
}

describe("android smoke test", () => {
  it("keeps one copy of the device log", () => {
    expect(smoke(attached)).toEqual({ status: 0, logs: [attached] });
  });

  it("fails on a crash in the device log", () => {
    expect(smoke(`${attached}panicked at src/lib.rs\n`).status).toBe(1);
  });
});
