import { test, expect, type Page } from "@playwright/test";

async function openSkillsFromNav(page: Page) {
  await page.goto("/");
  const nav = page.getByRole("navigation", { name: "Main" });
  await nav.getByRole("button", { name: "Discover" }).hover();
  await nav.getByRole("link", { name: "Skills", exact: true }).click();
}

// ── Skills Library (/skills) ────────────────────────────────────────────────

test.describe("Skills Library (/skills)", () => {
  test.beforeEach(async ({ page }) => {
    await openSkillsFromNav(page);
  });

  test("renders page heading", async ({ page }) => {
    await expect(
      page.getByRole("heading", { name: "Skills Library", level: 1 }),
    ).toBeVisible();
  });

  test("search comes before the author list, and How skills work follows the catalog", async ({
    page,
  }) => {
    const search = page.getByRole("searchbox", { name: "Search skills" });
    const authors = page.getByRole("navigation", { name: "Skills by author" });
    const howItWorks = page.getByRole("heading", { name: "How skills work", level: 2 });
    const searchBox = await search.boundingBox();
    const authorsBox = await authors.boundingBox();
    const howBox = await howItWorks.boundingBox();
    expect(searchBox!.y).toBeLessThan(authorsBox!.y);
    expect(authorsBox!.y).toBeLessThan(howBox!.y);
  });

  test("lists skill cards from curated sources", async ({ page }) => {
    await expect(page.getByRole("link", { name: /pdf/ }).first()).toBeVisible();
  });

  test("searching narrows the results", async ({ page }) => {
    const search = page.getByRole("searchbox", { name: "Search skills" });
    await search.fill("tdd");
    await expect(page.getByText(/\d+ of \d+ skills/)).toBeVisible();
    await expect(page.getByRole("link", { name: /^tdd/ })).toBeVisible();
  });

  test("an unmatched search shows the empty state", async ({ page }) => {
    await page
      .getByRole("searchbox", { name: "Search skills" })
      .fill("zzzz-not-a-real-skill");
    await expect(page.getByText("No skills match your search.")).toBeVisible();
  });

  test("the provider dropdown multi-selects and filters", async ({ page }) => {
    await page.getByRole("button", { name: /All providers/ }).click();
    await page
      .getByRole("listbox", { name: "Providers" })
      .getByRole("checkbox", { name: /Matt Pocock/ })
      .check();
    // Close the dropdown so it doesn't overlay the results.
    await page
      .getByRole("heading", { name: "Skills Library", level: 1 })
      .click();
    await expect(
      page.getByRole("button", { name: "1 provider" }),
    ).toBeVisible();
    await expect(page.getByRole("link", { name: /^tdd/ })).toBeVisible();
    await expect(page.getByRole("link", { name: /^pdf/ })).toHaveCount(0);
  });

  test("skill cards navigate to the skill detail page", async ({ page }) => {
    const card = page.getByRole("link", { name: /^pdf/ }).first();
    await expect(card).toHaveAttribute("href", "/skills/anthropic/pdf/");
    await expect(card).not.toHaveAttribute("target", "_blank");
  });

  // Anthropic relicensed pdf (with docx, pptx and xlsx) from proprietary to
  // Apache-2.0 upstream, so its card now shows a description and its license.
  test("licensed skills show their license on the card, not a proprietary notice", async ({
    page,
  }) => {
    const card = page.getByRole("link", { name: /^pdf/ }).first();
    await expect(card).toContainText("Apache-2.0");
    await expect(card).not.toContainText("Proprietary license");
  });
});

// ── Ranked source-repos aside ───────────────────────────────────────────────

test.describe("Source repos aside", () => {
  test.beforeEach(async ({ page }) => {
    await openSkillsFromNav(page);
  });

  test("lists source repos ranked by stars", async ({ page }) => {
    const aside = page.getByRole("complementary", {
      name: /Source repositories by stars/,
    });
    await expect(aside.getByText("Source repos")).toBeVisible();
    const topRepo = aside.getByRole("listitem").first();
    await expect(
      topRepo.getByRole("checkbox", { name: /Superpowers/ }),
    ).toBeVisible();
    await expect(topRepo).toContainText(/★ \d/);
  });

  test("checking a repo in the aside filters the catalog by that provider", async ({
    page,
  }) => {
    const aside = page.getByRole("complementary", {
      name: /Source repositories by stars/,
    });
    const box = aside.getByRole("checkbox", { name: /Microsoft/ });
    await box.check();
    await expect(box).toBeChecked();
    await expect(
      page.getByRole("button", { name: "1 provider" }),
    ).toBeVisible();
    await expect(
      page.getByRole("link", { name: /^azure-ai Microsoft/ }),
    ).toBeVisible();
    await expect(page.getByRole("link", { name: /^pdf/ })).toHaveCount(0);
  });

  test("each repo links to its author page and GitHub", async ({ page }) => {
    const topRepo = page
      .getByRole("complementary", { name: /Source repositories by stars/ })
      .getByRole("listitem")
      .first();
    await expect(
      topRepo.getByRole("link", { name: "Superpowers author page" }),
    ).toHaveAttribute("href", /^\/skills\/[^/]+\/?$/);
    await expect(
      topRepo.getByRole("link", { name: "Superpowers on GitHub" }),
    ).toHaveAttribute("href", /^https:\/\/github\.com\//);
  });
});

// ── Skill detail page (file browser) ────────────────────────────────────────

test.describe("Skill detail page", () => {
  test.beforeEach(async ({ page }) => {
    await openSkillsFromNav(page);
    await page
      .getByRole("link", { name: /^mcp-builder/ })
      .first()
      .click();
  });

  test("renders skill heading and repo GitHub link", async ({ page }) => {
    await expect(
      page.getByRole("heading", { name: "mcp-builder", level: 1 }),
    ).toBeVisible();
    await expect(page.getByTestId("repo-github-link")).toHaveAttribute(
      "href",
      "https://github.com/anthropics/skills/tree/main/skills/mcp-builder",
    );
  });

  test("offers an Open in Treq deep link for the skill", async ({ page }) => {
    await expect(
      page.getByRole("link", { name: "Open in Treq" }),
    ).toHaveAttribute("href", "treq://skill/install?id=anthropic%2Fmcp-builder");
  });

  test("file tree lists the skill files", async ({ page }) => {
    await expect(page.getByRole("button", { name: "SKILL.md" })).toBeVisible();
    await expect(
      page.getByRole("button", { name: "mcp_best_practices.md" }),
    ).toBeVisible();
  });

  test("SKILL.md is part of the page, with credit to its author and license", async ({
    page,
  }) => {
    await expect(page.getByTestId("skill-body")).toContainText("MCP");
    await expect(page.getByTestId("skill-credit")).toContainText(
      "Apache-2.0 license",
    );
  });

  test("the file browser opens on the next file and loads it", async ({
    page,
  }) => {
    // Content is fetched live from GitHub's raw CDN, so give the network
    // request more headroom than the default UI-interaction assertions.
    test.setTimeout(30_000);
    await expect(page.getByTestId("viewer-path")).toHaveText(
      "reference/evaluation.md",
    );
    await expect(page.getByTestId("viewer-body")).toContainText("MCP", {
      timeout: 20_000,
    });
  });

  test("clicking another file swaps the preview and its GitHub link", async ({
    page,
  }) => {
    await page.getByRole("button", { name: "mcp_best_practices.md" }).click();
    await expect(page.getByTestId("viewer-path")).toHaveText(
      "reference/mcp_best_practices.md",
    );
    await expect(page.getByTestId("viewer-github-link")).toHaveAttribute(
      "href",
      "https://github.com/anthropics/skills/blob/main/skills/mcp-builder/reference/mcp_best_practices.md",
    );
  });

  test("breadcrumb link returns to the Skills Library", async ({ page }) => {
    await page.getByRole("link", { name: "Skills Library" }).click();
    await expect(
      page.getByRole("heading", { name: "Skills Library", level: 1 }),
    ).toBeVisible();
  });

  test("shows a detected license label", async ({ page }) => {
    await expect(
      page.getByRole("heading", { name: "mcp-builder", level: 1 }),
    ).toBeVisible();
    await expect(page.getByTestId("license-badge")).toHaveText("Apache-2.0");
  });

  test("markdown files default to a Preview tab, with Code as a second tab", async ({
    page,
  }) => {
    test.setTimeout(30_000);
    const tabs = page.getByTestId("skill-file-browser").getByRole("tablist");
    await expect(tabs.getByRole("tab", { name: "Preview" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(tabs.getByRole("tab", { name: "Code" })).toHaveAttribute(
      "aria-selected",
      "false",
    );
    const viewerBody = page.getByTestId("viewer-body");
    // The rendered markdown file has an h1; it being visible proves the
    // markdown was rendered rather than shown as raw source.
    await expect(
      viewerBody.getByRole("heading", { level: 1 }).first(),
    ).toBeVisible({ timeout: 20_000 });
  });

  test("switching to the Code tab shows the raw markdown source", async ({
    page,
  }) => {
    test.setTimeout(30_000);
    const viewerBody = page.getByTestId("viewer-body");
    await expect(
      viewerBody.getByRole("heading", { level: 1 }).first(),
    ).toBeVisible({ timeout: 20_000 });
    await page.getByTestId("skill-file-browser").getByRole("tab", { name: "Code" }).click();
    await expect(page.getByTestId("skill-file-browser").getByRole("tab", { name: "Code" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(viewerBody.getByRole("heading", { level: 1 })).toHaveCount(0);
    await expect(viewerBody).toContainText("#");
  });
});

// ── Relicensed skill detail page ────────────────────────────────────────────

test.describe("Relicensed skill detail page", () => {
  test.beforeEach(async ({ page }) => {
    await openSkillsFromNav(page);
    await page.getByRole("link", { name: /^pdf/ }).first().click();
  });

  test("shows the file browser and Open in Treq, with no proprietary callout", async ({
    page,
  }) => {
    await expect(
      page.getByRole("heading", { name: "pdf", level: 1 }),
    ).toBeVisible();
    await expect(page.getByTestId("proprietary-callout")).toHaveCount(0);
    await expect(page.getByTestId("skill-file-browser")).toBeVisible();
    await expect(page.getByRole("link", { name: "Open in Treq" })).toBeVisible();
    await expect(page.getByTestId("repo-github-link")).toHaveAttribute(
      "href",
      "https://github.com/anthropics/skills/tree/main/skills/pdf",
    );
  });
});

// ── Skill detail page — mobile ──────────────────────────────────────────────

test.describe("Skill detail page on mobile", () => {
  test.use({ viewport: { width: 375, height: 667 } });

  test.beforeEach(async ({ page }) => {
    await page.goto("/");
    // The navbar collapses to a hamburger at this width.
    await page.getByLabel("Toggle navigation bar").click();
    const nav = page.getByRole("navigation", { name: "Main" });
    await nav.getByRole("button", { name: "Discover" }).filter({ visible: true }).click();
    await nav
      .getByRole("link", { name: "Skills", exact: true })
      .filter({ visible: true })
      .click();
    await page
      .getByRole("link", { name: /^mcp-builder/ })
      .first()
      .click();
  });

  test("shows a file dropdown instead of the folder tree", async ({ page }) => {
    await expect(page.getByLabel("Choose a file")).toBeVisible();
    await expect(
      page.getByRole("button", { name: "SKILL.md" }),
    ).not.toBeVisible();
  });

  test("picking a file from the dropdown updates the preview", async ({
    page,
  }) => {
    await expect(page.getByTestId("viewer-path")).toHaveText(
      "reference/evaluation.md",
    );
    await page
      .getByLabel("Choose a file")
      .selectOption("reference/mcp_best_practices.md");
    await expect(page.getByTestId("viewer-path")).toHaveText(
      "reference/mcp_best_practices.md",
    );
  });
});
