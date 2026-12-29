import { test, expect } from '@playwright/test';
import { open, drawn, onFigure, value } from './helpers.js';

// `spun.pen`: a square on the floor that the view fits, and that a reader turns, under a sheet with
// a `transition`. The view keeps to the square's middle as it turns, and a turn is no reason for it
// to travel: only a step is.

/** Where a handle is drawn, in figure widths from the figure's middle. */
const place = (page, name) =>
  onFigure(
    page,
    (f, name) => {
      const handle = [...f.shadowRoot.querySelectorAll('.handle')].find((h) => h.getAttribute('aria-label') === name);
      const [box, own] = [handle.getBoundingClientRect(), f.getBoundingClientRect()];
      return {
        x: (box.left + box.width / 2 - (own.left + own.width / 2)) / own.width,
        y: (box.top + box.height / 2 - (own.top + own.height / 2)) / own.width,
      };
    },
    name,
  );

test.describe('turning a view that fits, with a transition', () => {
  test.use({ reducedMotion: 'no-preference' });

  test('turns about what it fits, at once, and starts no move', async ({ page }) => {
    await open(page, 'spun');
    await drawn(page);
    const centered = async () => {
      const at = await place(page, 'middle');
      expect(Math.hypot(at.x, at.y)).toBeLessThan(0.01);
    };
    await centered();
    const before = await place(page, 'corner');
    const box = await page.locator('#figure').boundingBox();
    const from = { x: Math.round(box.x + box.width * 0.08), y: Math.round(box.y + box.height * 0.9) };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    for (let i = 1; i <= 8; i++) {
      await page.mouse.move(from.x + i * 12, from.y - i * 3);
      await centered();
    }
    await page.mouse.up();
    await expect.poll(() => value(page, 'turn')).toBeGreaterThan(-0.4);
    // The corner went round with the turn. A move would take half a second at the least, so once
    // the last frame is drawn, nothing more is, and the corner stays where the drag left it.
    await page.waitForTimeout(100);
    const after = await place(page, 'corner');
    expect(Math.hypot(after.x - before.x, after.y - before.y)).toBeGreaterThan(0.02);
    const draws = await page.evaluate(() => window.__pencil.draw);
    await page.waitForTimeout(400); // negative check: at rest there's nothing to poll for
    expect(await page.evaluate(() => window.__pencil.draw)).toBe(draws);
    expect(await place(page, 'corner')).toEqual(after);
    await centered();
  });

  test('still travels to a step, turned, and ends on it', async ({ page }) => {
    await open(page, 'spun');
    await drawn(page);
    await onFigure(page, (f) => f.hold('turn', 1.2));
    await page.waitForTimeout(100);
    await onFigure(page, (f) => f.hold('k', 1));
    const off = async () => {
      const at = await place(page, 'middle');
      return Math.hypot(at.x, at.y);
    };
    // On its way, the new square's middle isn't in the middle yet, and then it is.
    await expect.poll(off, { intervals: [20] }).toBeGreaterThan(0.02);
    await expect.poll(off).toBeLessThan(0.01);
    expect(await value(page, 'turn')).toBeCloseTo(1.2, 6);
  });
});
