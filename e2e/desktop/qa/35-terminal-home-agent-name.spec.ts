// An agent started on the home repository (the default branch, no
// workspace) is named after its agent, `Claude <n>`, so its header is
// never blank; a double-click renames it.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, row, settle } from "./helpers.ts";

test("terminal: home agent is named after its agent", async ({ page }) => {
  await home(page);
  await row(page, "main").first().hover();
  await row(page, "main").first().getByRole("button", { name: "Start agent" }).click();
  await settle(page, 3000);

  const title = (column: string | RegExp) =>
    page.getByRole("group", { name: column }).getByTestId(/^terminal-title-/);
  const agent = title(/^Claude \d+ terminal$/);
  await expect(agent).toBeVisible();
  await expect(agent).toHaveAccessibleName(/^Claude \d+$/);
  await capture(page, {
    name: "35-terminal-home-agent-named",
    title: "Home agent named after its agent",
    clip: { x: 0, y: 560, width: 1400, height: 110 },
    expectations: [
      "The agent column's header reads 'Claude <n>' between the agent icon and the 'main' badge",
      "No empty gap between the icon and the branch badge",
    ],
  });

  await agent.dblclick();
  await settle(page, 600);
  await page.keyboard.type("Bootstrap openfga");
  await page.keyboard.press("Enter");
  await settle(page, 800);
  await expect(title("Bootstrap openfga terminal")).toHaveAccessibleName("Bootstrap openfga");
  await capture(page, {
    name: "35-terminal-home-agent-renamed",
    title: "Home agent renamed",
    clip: { x: 0, y: 560, width: 1400, height: 110 },
    expectations: ["The agent column's header reads 'Bootstrap openfga' beside the 'main' badge"],
  });
});
