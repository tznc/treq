import { test, expect } from '@playwright/test';

// The demo video (web/demo): a thumbnail under the hero copy that opens a
// full-width lightbox.
const THUMB = 'Play the Treq demo video';

async function settled(read: () => Promise<boolean>) {
  // The hero text slides in and the hero lines are measured after load.
  await expect(async () => expect(await read()).toBe(true)).toPass();
}

test.describe('Landing demo video', () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test('previews muted on a loop in the hero copy column', async ({ page }) => {
    await page.goto('/');
    const thumb = page.getByRole('button', { name: THUMB });
    const preview = thumb.locator('video');
    await expect(thumb).toBeVisible();
    await expect(preview).toHaveAttribute('src', /\/video\/demo\.mp4$/);
    await expect(preview).toHaveAttribute('poster', /\/video\/demo-poster\.jpg$/);
    expect(await preview.evaluate((v: HTMLVideoElement) => [v.muted, v.loop, v.autoplay, v.playsInline])).toEqual([
      true,
      true,
      true,
      true,
    ]);
    const heading = page.getByRole('heading', { level: 1 });
    await settled(async () => {
      const [h, t] = [await heading.boundingBox(), await thumb.boundingBox()];
      return !!h && !!t && Math.abs(h.x - t.x) <= 1 && t.y > h.y + h.height;
    });
  });

  test('stays clear of the screenshot and above the git line', async ({ page }) => {
    await page.goto('/');
    const thumb = page.getByRole('button', { name: THUMB });
    const shot = page.getByRole('img', { name: /^Treq with the feat\/empty-event-message workspace open/ });
    const rail = page.locator('section[aria-label="Hero"] svg line');
    await expect(rail).toHaveCount(1);
    await settled(async () => {
      const [t, s, r] = [await thumb.boundingBox(), await shot.boundingBox(), await rail.boundingBox()];
      return !!t && !!s && !!r && t.x + t.width < s.x && t.y + t.height + 9 < r.y;
    });
  });

  test('opens a full-width lightbox and closes on Escape', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: THUMB }).click();
    const dialog = page.getByRole('dialog', { name: 'Treq demo' });
    await expect(dialog).toBeVisible();
    const video = dialog.locator('video');
    await expect(video).toHaveAttribute('src', /\/video\/demo\.mp4$/);
    expect(await video.evaluate((v: HTMLVideoElement) => v.controls)).toBe(true);
    const box = await video.boundingBox();
    expect(box?.width).toBeGreaterThan(1440 * 0.8);
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  });

  test('closes from its close button', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: THUMB }).click();
    const dialog = page.getByRole('dialog', { name: 'Treq demo' });
    await dialog.getByRole('button', { name: 'Close' }).click();
    await expect(dialog).toBeHidden();
  });

  test('keeps the preview still for reduced motion', async ({ browser }) => {
    const context = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    await page.goto('/');
    const preview = page.getByRole('button', { name: THUMB }).locator('video');
    await expect(preview).toBeVisible();
    // The preference is read after hydration.
    await expect.poll(() => preview.evaluate((v: HTMLVideoElement) => [v.autoplay, v.paused])).toEqual([false, true]);
    await context.close();
  });
});
