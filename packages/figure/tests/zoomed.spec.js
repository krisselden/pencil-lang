import { test, expect } from '@playwright/test';
import { open, drawn, onFigure } from './helpers.js';

// `zoomed.pen`: a ring a tenth the size at each step, three along, which the view fits, under a
// sheet with `style panel { transition: 2; transition_out: 0.8 }`. A handle sits on the origin, so
// where it's drawn says where the view is: at step 0 the origin is the middle of the figure, at
// step 1 it's 15 figure widths to the left, and at step 2, 300.
const AT = [0, -15, -300];

/** Where the origin's handle is drawn, in figure widths from the figure's middle. */
const origin = (page) =>
  onFigure(page, (f) => {
    const handle = /** @type {HTMLElement} */ (f.shadowRoot.querySelector('.handle'));
    const [box, own] = [handle.getBoundingClientRect(), f.getBoundingClientRect()];
    return (box.left + box.width / 2 - (own.left + own.width / 2)) / own.width;
  });

/** Sets the step, and returns where the origin was drawn in each frame after, with when, in
 * seconds since the step was set, for this long. */
const stepped = (page, k, seconds) =>
  onFigure(
    page,
    (f, [k, seconds]) =>
      new Promise((resolve) => {
        const handle = /** @type {HTMLElement} */ (f.shadowRoot.querySelector('.handle'));
        const seen = [];
        const start = performance.now();
        f.hold('k', k);
        const frame = () => {
          const [box, own] = [handle.getBoundingClientRect(), f.getBoundingClientRect()];
          const at = (performance.now() - start) / 1000;
          seen.push({ at, x: (box.left + box.width / 2 - (own.left + own.width / 2)) / own.width });
          if (at >= seconds) resolve(seen);
          else requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
      }),
    [k, seconds],
  );

/** When a run of frames got to within a hundredth of a figure width of where it ended. */
const arrived = (seen) => seen.find((s) => Math.abs(s.x - seen.at(-1).x) < 0.01).at;

test.describe('a view with a transition', () => {
  test.use({ reducedMotion: 'no-preference' });

  test('travels to a new step, with no clock running, and ends where the figure asks', async ({ page }) => {
    await open(page, 'zoomed');
    await drawn(page);
    expect(await onFigure(page, (f) => f.info.usesTime)).toBe(false);
    expect(await origin(page)).toBeCloseTo(AT[0], 2);
    const seen = await stepped(page, 1, 2.6);
    // It leaves from where it was, gently, and is on its way for many frames.
    expect(Math.abs(seen[0].x - AT[0])).toBeLessThan(0.5);
    const places = new Set(seen.map((s) => s.x.toFixed(3)));
    expect(places.size).toBeGreaterThan(10);
    // A tenth the size and three along is a path about 3.3 long, so about 0.85 seconds.
    expect(seen.at(-1).x).toBeCloseTo(AT[1], 2);
    expect(arrived(seen)).toBeGreaterThan(0.4);
    expect(arrived(seen)).toBeLessThan(1.4);
    // And once there, nothing more is drawn.
    const draws = await page.evaluate(() => window.__pencil.draw);
    await page.waitForTimeout(300); // negative check: at rest there's nothing to poll for
    expect(await page.evaluate(() => window.__pencil.draw)).toBe(draws);
  });

  test('a second step on the way starts from where the view has got to', async ({ page }) => {
    await open(page, 'zoomed');
    await drawn(page);
    const first = await stepped(page, 1, 0.45);
    const before = first.at(-1).x;
    // Under way: no longer at the first view, and not at the second.
    expect(Math.abs(before - AT[0])).toBeGreaterThan(0.05);
    expect(Math.abs(before - AT[1])).toBeGreaterThan(0.05);
    const second = await stepped(page, 2, 3);
    // The frame after is near the frame before, as a figure width counts it at that zoom, and
    // nowhere near the step it was heading for or the new one.
    expect(Math.abs(second[0].x - before)).toBeLessThan(Math.max(1, Math.abs(before)) * 0.5);
    expect(second.at(-1).x).toBeCloseTo(AT[2], 1);
  });

  test('gets back out to a wider view in under a second', async ({ page }) => {
    await open(page, 'zoomed');
    await drawn(page);
    await stepped(page, 2, 2.6);
    expect(await origin(page)).toBeCloseTo(AT[2], 1);
    const back = await stepped(page, 0, 1.6);
    expect(back.at(-1).x).toBeCloseTo(AT[0], 2);
    expect(arrived(back)).toBeLessThan(1.1);
  });

  test("a handle's drag is to the view that's shown", async ({ page }) => {
    await open(page, 'zoomed');
    await drawn(page);
    // The origin's handle is in the middle. A drag a tenth of the figure to the right moves the
    // point a tenth of the view, which is 2 wide.
    const box = await page.locator('#figure').boundingBox();
    const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await page.mouse.move(middle.x, middle.y);
    await page.mouse.down();
    await page.mouse.move(middle.x + box.width / 10, middle.y, { steps: 4 });
    await page.mouse.up();
    await expect.poll(() => onFigure(page, (f) => f.value('b'))).toBeCloseTo(0.2, 1);
    // A drag moves no view: the handle's param isn't what the view fits. The handle is drawn in
    // the frame after its value changes, so it's waited for.
    await expect.poll(() => origin(page)).toBeCloseTo(0.1, 2);
  });
});

test.describe('a view with a transition, for a reader who asked for less motion', () => {
  test.use({ reducedMotion: 'reduce' });

  test('is at the new step at once', async ({ page }) => {
    await open(page, 'zoomed');
    await drawn(page);
    const seen = await stepped(page, 1, 0.5);
    // Every frame is the view it had or the view it was asked for, and it's there in a few.
    for (const { x } of seen) expect(Math.min(Math.abs(x - AT[0]), Math.abs(x - AT[1]))).toBeLessThan(0.01);
    expect(arrived(seen)).toBeLessThan(0.2);
  });
});
