import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const SCRIPT = join(
  import.meta.dirname,
  "../../scripts/verify-release-assets.sh",
);

const verify = (version: string, assets: string[]) =>
  spawnSync("bash", [SCRIPT, version], {
    input: assets.map((a) => `${a}\n`).join(""),
    encoding: "utf8",
  });

// Every asset of the v0.5.3 release, the last complete one.
const complete = (v: string) => [
  `treq-${v}-android-arm64.apk`,
  `Treq-${v}-darwin-aarch64.app.tar.gz`,
  `Treq-${v}-darwin-aarch64.dmg`,
  `Treq-${v}-darwin-x64.app.tar.gz`,
  `Treq-${v}-darwin-x64.dmg`,
  `Treq-${v}-linux-amd64.AppImage`,
  `Treq-${v}-linux-amd64.deb`,
  `Treq-${v}-linux-x86_64.rpm`,
  `Treq-${v}-windows-x64.exe`,
  `Treq-${v}-windows-x64.msi`,
  `treq-cli-${v}-linux-aarch64.tar.gz`,
  `treq-cli-${v}-linux-aarch64.tar.gz.sha256`,
  `treq-cli-${v}-linux-x86_64.tar.gz`,
  `treq-cli-${v}-linux-x86_64.tar.gz.sha256`,
];

describe("verify-release-assets.sh", () => {
  it("passes when every required asset is attached", () => {
    const r = verify("0.5.3", complete("0.5.3"));
    expect(r.status).toBe(0);
    expect(r.stdout).toBe("");
  });

  it("ignores optional extra assets", () => {
    const r = verify("0.5.3", [
      ...complete("0.5.3"),
      "treq-0.5.3-ios-simulator-arm64.zip",
    ]);
    expect(r.status).toBe(0);
  });

  it("fails and lists each missing asset", () => {
    const assets = complete("0.5.4").filter((a) => !a.includes("darwin-x64"));
    const r = verify("0.5.4", assets);
    expect(r.status).toBe(1);
    expect(r.stdout).toBe(
      "Treq-0.5.4-darwin-x64.app.tar.gz\nTreq-0.5.4-darwin-x64.dmg\n",
    );
  });

  it("fails when assets are from another version", () => {
    const r = verify("0.5.4", complete("0.5.3"));
    expect(r.status).toBe(1);
    expect(r.stdout.trim().split("\n")).toHaveLength(14);
  });

  it("fails when no version is given", () => {
    const r = verify("", complete("0.5.3"));
    expect(r.status).toBe(2);
  });
});
