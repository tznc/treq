// A shell opened from a workspace's sidebar row joins that workspace's
// agent terminal: it sits beside it and its chip names the workspace's
// title, as the agent's does.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, row, settle } from "./helpers.ts";

const TITLE = "feat: handle empty event messages";
const OTHER = "feat: keyvalues cache";

test("sidebar shell: groups with its workspace's agent and names its title", async ({
  page,
}) => {
  await expect(row(page, TITLE)).toBeVisible({ timeout: 60_000 });
  focusMain();
  await row(page, TITLE).first().click();
  await settle(page, 1500);

  // An agent here, then one in another workspace, then a shell from the first row.
  await row(page, TITLE).first().hover();
  await row(page, TITLE)
    .first()
    .getByRole("button", { name: "Start agent" })
    .click();
  await settle(page, 3000);
  await row(page, OTHER).first().hover();
  await row(page, OTHER)
    .first()
    .getByRole("button", { name: "Start agent" })
    .click();
  await settle(page, 3000);
  await row(page, TITLE).first().hover();
  await row(page, TITLE)
    .first()
    .getByRole("button", { name: "Open shell" })
    .click();
  await settle(page, 2000);
  await page.mouse.move(5, 5);
  await settle(page, 500);

  await capture(page, {
    name: "35-sidebar-shell-groups",
    title: "Agent and sidebar-opened shell of one workspace",
    expectations: [
      "The shell column sits right beside its workspace's agent column",
      `Both of their headers' chips read "${TITLE}", not the branch`,
    ],
  });
  await expect(
    page.getByRole("button", { name: `Go to ${TITLE}` }),
  ).toHaveCount(2);
  const x = async (name: string) =>
    (await page.getByRole("group", { name }).boundingBox())!.x;
  const [agent, shell, other] = [
    await x("Claude 1 terminal"),
    await x("Shell terminal"),
    await x("Claude 2 terminal"),
  ];
  expect(agent).toBeLessThan(shell);
  expect(shell).toBeLessThan(other);
});
