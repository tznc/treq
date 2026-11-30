// Settings: agent account profiles on the Application tab, added through the
// form and listed with each agent's default account.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

test("agent accounts: add profiles", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Application" }).click();
  await settle(page, 1200);

  const name = page.getByRole("textbox", { name: "work" });
  await name.scrollIntoViewIfNeeded();
  for (const profile of ["work", "personal"]) {
    await name.fill(profile);
    await settle(page, 300);
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await settle(page, 600);
  }
  await expect(page.getByRole("button", { name: "Remove", exact: true })).toHaveCount(2);

  // A name with spaces is refused in place.
  await name.fill("My Work");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await settle(page, 600);
  await expect(page.getByRole("button", { name: "Remove", exact: true })).toHaveCount(2);

  await capture(page, {
    name: "25-agent-accounts-01-profiles",
    title: "Settings: Agent accounts",
    expectations: [
      "An 'Agent accounts' section lists 'Claude · work' and 'Claude · personal', each with a Remove button",
      "'Default Claude account' and 'Default Codex account' selects sit above the list",
      "Below the Add row, a red error explains the allowed name characters",
    ],
  });
});

test("agent accounts: provider modes", async ({ page }) => {
  await ready(page);
  if ((await page.getByRole("button", { name: "Back", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: "Settings", exact: true }).click();
  }
  await page.getByRole("tab", { name: "Application" }).click();
  await settle(page, 1200);
  const profile = page.getByRole("textbox", { name: "work" });
  await profile.scrollIntoViewIfNeeded();
  if ((await page.getByRole("button", { name: "Remove", exact: true }).count()) === 0) {
    await profile.fill("work");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await settle(page, 800);
  }

  const name = page.getByRole("textbox", { name: "Blank for default" });
  await name.scrollIntoViewIfNeeded();
  await name.fill("deep");
  await page.getByRole("textbox", { name: "Such as opus" }).fill("opus");
  for (const [combobox, downs] of [["Effort", 3], ["Permission mode", 2]] as const) {
    await page.getByRole("combobox", { name: combobox, exact: true }).click();
    for (let i = 0; i < downs; i++) await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await settle(page, 300);
  }
  await page
    .getByRole("textbox", { name: "Added to the agent's system prompt in this mode" })
    .fill("Think it through before editing.");
  await page.getByRole("button", { name: "Save mode", exact: true }).click();
  await settle(page, 900);
  await expect(page.getByRole("button", { name: "Edit", exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "Save mode", exact: true }).scrollIntoViewIfNeeded();
  await settle(page, 500);

  await capture(page, {
    name: "25-agent-accounts-02-modes",
    title: "Settings: a provider mode",
    expectations: [
      "Under 'Modes', a row 'Claude · deep' summarizes opus, high effort and Plan, with Edit and Remove",
      "A 'Default mode for Claude' select sits above the modes",
      "The mode form is empty again, each field labelled: Provider, Name, Model, Effort, Permissions, Instructions",
    ],
  });
});

test("agent accounts: a blank mode name saves the default mode", async ({ page }) => {
  await ready(page);
  if ((await page.getByRole("button", { name: "Back", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: "Settings", exact: true }).click();
  }
  await page.getByRole("tab", { name: "Application" }).click();
  await settle(page, 1200);
  const profile = page.getByRole("textbox", { name: "work" });
  await profile.scrollIntoViewIfNeeded();
  if ((await page.getByRole("button", { name: "Remove", exact: true }).count()) === 0) {
    await profile.fill("work");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await settle(page, 800);
  }

  const modes = await page.getByRole("button", { name: "Edit", exact: true }).count();
  const model = page.getByRole("textbox", { name: "Such as opus" });
  await model.scrollIntoViewIfNeeded();
  await model.fill("sonnet");
  await page.getByRole("button", { name: "Save mode", exact: true }).click();
  await settle(page, 900);
  await expect(page.getByRole("button", { name: "Edit", exact: true })).toHaveCount(modes + 1);
  await page.getByRole("button", { name: "Save mode", exact: true }).scrollIntoViewIfNeeded();
  await settle(page, 500);

  await capture(page, {
    name: "25-agent-accounts-03-blank-mode-name",
    title: "Settings: a blank mode name",
    expectations: [
      "A mode row ending in '· default (default)' summarizes sonnet",
      "The mode name field is labelled Name, with the placeholder 'Blank for default'",
      "No select text is cut off: Effort and Permissions both read 'Default'",
    ],
  });
});

test("agent accounts: a bad mode name shows its error under the name", async ({ page }) => {
  await ready(page);
  if ((await page.getByRole("button", { name: "Back", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: "Settings", exact: true }).click();
  }
  await page.getByRole("tab", { name: "Application" }).click();
  await settle(page, 1200);
  const profile = page.getByRole("textbox", { name: "work" });
  await profile.scrollIntoViewIfNeeded();
  if ((await page.getByRole("button", { name: "Remove", exact: true }).count()) === 0) {
    await profile.fill("work");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await settle(page, 800);
  }

  const name = page.getByRole("textbox", { name: "Blank for default" });
  await name.scrollIntoViewIfNeeded();
  await name.fill("Deep Work");
  await page.getByRole("button", { name: "Save mode", exact: true }).click();
  await settle(page, 900);
  await expect(page.getByRole("alert")).toHaveCount(1);
  await settle(page, 300);

  await capture(page, {
    name: "25-agent-accounts-04-mode-name-error",
    title: "Settings: a bad mode name",
    expectations: [
      "A red error explaining the allowed name characters sits directly under the Name field",
      "Nothing red shows under Save mode",
      "The Name field still holds 'Deep Work'",
    ],
  });
});

test("agent accounts: editing a mode shows what is being edited", async ({ page }) => {
  await ready(page);
  if ((await page.getByRole("button", { name: "Back", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: "Settings", exact: true }).click();
  }
  await page.getByRole("tab", { name: "Application" }).click();
  await settle(page, 1200);
  const profile = page.getByRole("textbox", { name: "work" });
  await profile.scrollIntoViewIfNeeded();
  if ((await page.getByRole("button", { name: "Remove", exact: true }).count()) === 0) {
    await profile.fill("work");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await settle(page, 800);
  }
  if ((await page.getByRole("button", { name: "Edit", exact: true }).count()) === 0) {
    const name = page.getByRole("textbox", { name: "Blank for default" });
    await name.scrollIntoViewIfNeeded();
    await name.fill("deep");
    await page.getByRole("button", { name: "Save mode", exact: true }).click();
    await settle(page, 900);
  }

  await page.getByRole("button", { name: "Edit", exact: true }).first().click();
  await settle(page, 600);
  await expect(page.getByRole("button", { name: "Save changes", exact: true })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Cancel", exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "Save changes", exact: true }).scrollIntoViewIfNeeded();
  await settle(page, 500);

  await capture(page, {
    name: "25-agent-accounts-05-editing-mode",
    title: "Settings: editing a mode",
    expectations: [
      "An 'Editing <name>' label sits above the mode form, which holds that mode's values",
      "The form ends with a ghost Cancel beside an outline 'Save changes'",
      "No filled button is visible in the Modes section",
    ],
  });

  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await settle(page, 600);
  await expect(page.getByRole("button", { name: "Save mode", exact: true })).toHaveCount(1);
});

