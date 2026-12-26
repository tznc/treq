// Lua hooks: new hooks are reported and do nothing, Settings shows their
// source for approval, and approved hooks change what the app does.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { fixture, git } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, mod, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const HOOK = `-- Branches start with team/.
treq.on("workspace.creating", function(e)
  return { branch = "team/" .. e.branch:gsub("^.*/", "") }
end)

treq.on("workspace.created", function(e)
  treq.log("created", e.workspace.branch)
end)
`;

async function create(page: Page, title: string): Promise<void> {
  await home(page);
  await page.keyboard.press(`${mod}+n`);
  const heading = page.getByRole("heading", { name: "New workspace" });
  await expect(heading).toBeVisible();
  await page.getByLabel("Workspaces", { exact: true }).fill(title);
  await settle(page, 1200); // the line check is debounced
  await page.getByRole("button", { name: "Create workspace" }).click();
  await expect(heading).toHaveCount(0, { timeout: 30_000 });
  await settle(page, 1500);
}

const branches = () => git("branch", "--list", "--format=%(refname:short)").toString();

test("unapproved hooks do nothing, and the app says so", async ({ page }) => {
  const dir = join(fixture().repo, ".treq/hooks");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "naming.lua"), HOOK);
  await ready(page);
  await create(page, "First task");
  expect(branches()).not.toContain("team/");
  await capture(page, {
    name: "39-hooks-01-toast",
    title: "A workspace created while hooks wait for approval",
    screen: true,
    expectations: ["A warning toast says 'Lua hooks need your approval', with a Review button"],
  });
});

test("Settings shows the source and approves it", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Repository" }).click();
  await expect(page.getByRole("tab", { name: "Repository", selected: true })).toBeVisible();
  const approve = page.getByRole("button", { name: "Approve hooks" });
  await expect(approve).toBeVisible();
  await settle(page, 900);
  await capture(page, {
    name: "39-hooks-02-review",
    title: "Settings: hooks to review",
    expectations: [
      "'Lua hooks' heading, why to read them, and Approve hooks on the right",
      "The source of .treq/hooks/naming.lua in a monospace box, indentation kept",
    ],
  });
  await approve.click();
  await expect(approve).toHaveCount(0);
  await page.mouse.move(950, 500);
  await page.mouse.wheel(0, 5000); // approved hooks move to the end
  await settle(page, 900);
  await capture(page, {
    name: "39-hooks-03-approved",
    title: "Settings: approved hooks",
    expectations: ["The help text says Approved, and the button is gone"],
  });
  await page.getByRole("button", { name: "Back", exact: true }).click();
});

test("approved hooks run and log", async ({ page }) => {
  await create(page, "Second task");
  await expect.poll(branches).toContain("team/second-task");
  await capture(page, {
    name: "39-hooks-04-renamed",
    title: "A workspace the hook renamed",
    expectations: ["Second task is in the sidebar"],
  });
  await home(page);
  await page.getByRole("tab", { name: "Logs" }).click();
  await page.getByRole("combobox", { name: "Log source" }).click();
  await page.getByRole("menuitem", { name: "Hooks" }).click();
  await expect(page.getByRole("list", { name: "Hook logs" })).toBeVisible();
  await settle(page, 1200);
  await capture(page, {
    name: "39-hooks-05-logs",
    title: "Logs: what the hooks did",
    expectations: ["A naming.lua row reads 'workspace.created: created team/second-task-…'"],
  });
});
