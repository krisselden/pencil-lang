import { test, expect } from '@playwright/test';
import { open, drawn, events, value, handleOf, centerOf, onFigure, tabToHandle } from './helpers.js';

// A view a reader turns: `handle view`. The whole panel is its handle, under the marks' own.
test.describe('a view that turns', () => {
  test.beforeEach(async ({ page }) => {
    await open(page, 'turned');
    await drawn(page);
  });

  /** The canvas's box, and how many CSS pixels of drag are a radian: half its shorter side. The
   * figure counts in the canvas's own pixels, which are whole, so it's worked out from those. */
  const panel = async (page) => {
    const canvas = page.locator('#figure canvas');
    const box = await canvas.boundingBox();
    const [width, height] = await canvas.evaluate((c) => [c.width, c.height]);
    const half = Math.min(width, height) / 2;
    return { box, radian: (half * box.width) / width, down: (half * box.height) / height };
  };

  test('a mouse drag away from any mark turns the view, sends input, and leaves it focused', async ({ page }) => {
    const { box, radian, down } = await panel(page);
    const from = { x: box.x + box.width * 0.25, y: box.y + box.height * 0.75 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    for (let i = 1; i <= 8; i++) await page.mouse.move(from.x + i * 10, from.y - i * 3);
    await page.mouse.up();

    // Right turns it and up tilts it toward side-on, a radian for half the panel's shorter side.
    await expect.poll(() => value(page, 'turn')).toBeCloseTo(80 / radian, 3);
    expect(await value(page, 'tilt')).toBeCloseTo(0.5 - 24 / down, 3);
    expect(await value(page, 'a')).toBe(1);
    const log = await events(page);
    expect(log.input.length).toBeGreaterThan(0);
    expect(Object.keys(log.input.at(-1).values).sort()).toEqual(['tilt', 'turn']);
    expect(log.input.at(-1).values.turn).toBeCloseTo(await value(page, 'turn'), 6);

    // Its handle is the whole panel, and the keys carry on from where the pointer left it.
    const view = handleOf(page, 'view');
    await expect(view).toBeFocused();
    const handle = await view.boundingBox();
    for (const side of ['x', 'y', 'width', 'height']) expect(handle[side]).toBeCloseTo(box[side], 0);
    const before = await value(page, 'turn');
    await page.keyboard.press('ArrowRight');
    await expect.poll(() => value(page, 'turn')).toBeGreaterThan(before);
  });

  test('a press on a mark with a handle drags the mark and not the view', async ({ page }) => {
    const mark = handleOf(page, 'P');
    await expect(mark).toBeVisible();
    const from = await centerOf(mark);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    for (let i = 1; i <= 6; i++) await page.mouse.move(from.x - i * 8, from.y);
    await page.mouse.up();

    await expect.poll(() => value(page, 'a')).toBeLessThan(0.9);
    expect(await value(page, 'turn')).toBe(0);
    expect(await value(page, 'tilt')).toBe(0.5);
    await expect(mark).toBeFocused();
  });

  test('across goes round and round, and the tilt stops at its limits and comes back at once', async ({ page }) => {
    const { box, radian, down } = await panel(page);
    // Whole pixels all the way: a browser may round where a mouse is.
    const from = { x: Math.round(box.x) + 20, y: Math.round(box.y + box.height / 2) };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    // Past π, the turn comes back in at −π.
    const across = 20 * Math.ceil((3.3 * radian) / 20);
    for (let i = 1; i <= 20; i++) await page.mouse.move(from.x + (across * i) / 20, from.y);
    const wrapped = across / radian - 2 * Math.PI;
    await expect.poll(() => value(page, 'turn')).toBeCloseTo(wrapped, 3);
    // Far past the tilt's limit, and then back a little: the view follows from the limit.
    for (let i = 1; i <= 10; i++) await page.mouse.move(from.x + across, from.y + i * 60);
    await expect.poll(() => value(page, 'tilt')).toBe(1.45);
    await page.mouse.move(from.x + across, from.y + 600 - 15);
    await expect.poll(() => value(page, 'tilt')).toBeCloseTo(1.45 - 15 / down, 3);
    await page.mouse.up();
    expect(await value(page, 'turn')).toBeCloseTo(wrapped, 3);
  });

  test('Tab reaches the view, a 2D slider that says both angles, and arrows turn it', async ({ page }) => {
    const view = await tabToHandle(page, 'view');
    await expect(view).toBeFocused();
    await expect(view).toHaveAttribute('role', 'slider');
    await expect(view).toHaveAttribute('aria-roledescription', '2D slider');
    await expect(view).toHaveAttribute('aria-valuetext', 'turn = 0, tilt = 0.5');

    await page.keyboard.press('ArrowRight');
    await expect.poll(() => value(page, 'turn')).toBeGreaterThan(0);
    const step = await value(page, 'turn');
    expect(step).toBeLessThan(0.1);
    expect(await value(page, 'tilt')).toBe(0.5);
    await page.keyboard.press('ArrowLeft');
    await expect.poll(() => value(page, 'turn')).toBeCloseTo(0, 9);
    // Down tilts it toward straight down, as a drag down does, and Shift goes ten times as far.
    await page.keyboard.press('ArrowDown');
    await expect.poll(() => value(page, 'tilt')).toBeCloseTo(0.5 + step, 6);
    await page.keyboard.press('Shift+ArrowUp');
    await expect.poll(() => value(page, 'tilt')).toBeCloseTo(0.5 - 9 * step, 6);
    await expect(view).toHaveAttribute('aria-valuetext', /^turn = 0, tilt = 0\.\d+$/);
    // The key is the view's: the page didn't scroll under it.
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
    // The mark's own handle is the next stop.
    await page.keyboard.press('Tab');
    await expect(handleOf(page, 'P')).toBeFocused();
  });

  test('a touch drag on the panel turns the view and doesn\'t scroll the page', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'pixel-7', 'CDP touch input is Chromium only; run on the Chromium phone');
    const cdp = await page.context().newCDPSession(page);
    const send = (type, p) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: p ? [{ x: p.x, y: p.y, id: 1 }] : [] });
    const { box, radian, down } = await panel(page);
    expect(await page.evaluate(() => document.scrollingElement.scrollHeight > innerHeight)).toBe(true);
    // A finger moving up the screen, which would scroll the page down over an image.
    const from = { x: box.x + box.width * 0.3, y: box.y + box.height * 0.8 };
    await send('touchStart', from);
    for (let i = 1; i <= 12; i++) {
      await send('touchMove', { x: from.x + i * 2, y: from.y - i * 3 });
      await page.waitForTimeout(16);
    }
    await send('touchEnd');

    await expect.poll(() => value(page, 'tilt')).toBeCloseTo(0.5 - 36 / down, 2);
    expect(await value(page, 'turn')).toBeCloseTo(24 / radian, 2);
    expect(await page.evaluate(() => window.scrollY)).toBe(0);

    // From the text under it, the same swipe scrolls the page and turns nothing.
    const text = await centerOf(page.locator('#text'));
    const turned = await value(page, 'turn');
    await send('touchStart', text);
    for (let i = 1; i <= 12; i++) {
      await send('touchMove', { x: text.x, y: text.y - i * 12 });
      await page.waitForTimeout(16);
    }
    await send('touchEnd');
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(50);
    expect(await value(page, 'turn')).toBe(turned);
  });
});
