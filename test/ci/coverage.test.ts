import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const src = readFileSync(
  join(import.meta.dirname, "../../.github/workflows/coverage.yml"),
  "utf8",
);

// The HTML report is 80% of the artifact; scripts/coverage.sh builds it locally.
describe("coverage artifact", () => {
  it("has the lcov report and the summary, not the HTML report", () => {
    expect(src).toContain("llvm-cov report --lcov --output-path ../coverage/");
    expect(src).toContain("--summary-only > ../coverage/summary.txt");
    expect(src).not.toContain("report --html");
  });
});
