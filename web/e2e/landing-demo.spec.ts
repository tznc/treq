import { test, expect } from '@playwright/test';

// The demo video (web/demo) peeks above the fold, under the hero.
test.describe('Landing demo video', () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test('plays muted on a loop, starting above the fold', async ({ page }) => {
    await page.goto('/');
    const video = page.getByLabel('Treq demo: one workspace per agent, with any coding agent');
    await expect(video).toBeVisible();
    await expect(video).toHaveAttribute('src', /\/video\/demo\.mp4$/);
    await expect(video).toHaveAttribute('poster', /\/video\/demo-poster\.jpg$/);
    expect(await video.evaluate((v: HTMLVideoElement) => [v.muted, v.loop, v.autoplay, v.playsInline])).toEqual([
      true,
      true,
      true,
      true,
    ]);
    const box = await video.boundingBox();
    expect(box?.y).toBeLessThan(900);
    expect(box && box.y + box.height).toBeGreaterThan(900);
  });

  test('does not cover the hero text', async ({ page }) => {
    await page.goto('/');
    const works = page.getByText(/^Works with Claude Code/);
    const video = page.getByLabel(/^Treq demo/);
    // The hero text slides in, so its box settles after load.
    await expect(async () => {
      const [text, frame] = [await works.boundingBox(), await video.boundingBox()];
      expect(text && frame && text.y + text.height <= frame.y).toBe(true);
    }).toPass();
  });

  test('leaves the hero git line showing above it', async ({ page }) => {
    await page.goto('/');
    const rail = page.locator('section[aria-label="Hero"] svg line');
    const video = page.getByLabel(/^Treq demo/);
    await expect(rail).toHaveCount(1);
    // The line is measured from the layout after load.
    await expect(async () => {
      const [line, frame] = [await rail.boundingBox(), await video.boundingBox()];
      expect(line && frame && line.y + line.height + 9 < frame.y).toBe(true);
    }).toPass();
  });

  test('is a 576px thumbnail at 1440px wide', async ({ page }) => {
    await page.goto('/');
    const box = await page.getByLabel(/^Treq demo/).boundingBox();
    expect(Math.round(box?.width ?? 0)).toBe(576);
  });

  test('stays paused for reduced motion', async ({ browser }) => {
    const context = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    await page.goto('/');
    const video = page.getByLabel(/^Treq demo/);
    await expect(video).toBeVisible();
    // The preference is read after hydration.
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => [v.autoplay, v.controls, v.paused])).toEqual([
      false,
      true,
      true,
    ]);
    await context.close();
  });
});
