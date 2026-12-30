import { test, expect } from '@playwright/test';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open, drawn, events } from './helpers.js';

// Two framed panels side by side, 200 px square, 20 apart, under bands 30 high: 420 by 230 in all,
// built with their poster by global-setup.js, on a page far from their paper (pages/gapped.html).
const here = dirname(fileURLToPath(import.meta.url));
const built = resolve(here, '.built/gapped/panels.pfig');
const manifest = resolve(here, '.built/gapped/panels.json');
const skip = () => test.skip(!existsSync(built), 'target/release/pencil is missing (or its build failed), so tests/.built/gapped was not made');

const PAGE = [30, 110, 60];
// corpus/theme.style's `paper_color` and `rule`.
const PAPER = [242, 240, 235];
const RULE = [214, 212, 207];

// Where to look, as fractions of the figure's design size: around the panels, and in each. Inside a
// panel it's off its diagonal, and its dot is at the bottom.
const at = (x, y) => [x / 420, y / 230];
const POINTS = {
  gap: at(210, 130),
  band: at(150, 8),
  corner: at(0.4, 30.4),
  inside: at(50, 80),
  frame: at(100, 30.5),
  insideRight: at(270, 80),
  frameRight: at(320, 30.5),
  cornerRight: at(419.6, 229.6),
};
const EXPECTED = {
  gap: PAGE, band: PAGE, corner: PAGE, inside: PAPER, frame: RULE, insideRight: PAPER, frameRight: RULE, cornerRight: PAGE,
};

/** The colors of a screenshot of the figure at `POINTS`. */
async function colors(page) {
  const box = await page.locator('#figure').boundingBox();
  const png = (await page.screenshot({ clip: box })).toString('base64');
  return page.evaluate(async ({ data, points }) => {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext('2d');
    context.drawImage(bitmap, 0, 0);
    const out = {};
    for (const [name, [fx, fy]] of Object.entries(points)) {
      const [r, g, b] = context.getImageData(Math.floor(fx * bitmap.width), Math.floor(fy * bitmap.height), 1, 1).data;
      out[name] = [r, g, b];
    }
    return out;
  }, { data: png, points: POINTS });
}

const near = (a, b, within) => a.every((v, i) => Math.abs(v - b[i]) <= within);

function looksFramedOnThePage(seen, what) {
  for (const [name, expected] of Object.entries(EXPECTED)) {
    expect(near(seen[name], expected, 4), `${what}: the ${name} is ${seen[name]}, not ${expected}`).toBe(true);
  }
}

test.describe('what is around the panels', () => {
  test.beforeEach(skip);

  // Each backend, whichever the browser picks and WebGL2 as well, which once kept only one panel.
  for (const [backend, query] of [['', ''], [' on WebGL2', 'gl']]) test(`is the page, in the poster and in the figure that takes over from it, and nothing moves${backend}`, async ({ page }) => {
    let release;
    const held = new Promise((resolve) => { release = resolve; });
    await page.route('**/*.pfig', async (route) => {
      await held;
      await route.continue();
    });
    await open(page, 'gapped', query);
    const poster = page.locator('#poster');
    await expect(poster).toBeVisible();
    await expect(poster).toHaveJSProperty('complete', true);
    // Until the element is defined, the figure is an inline box a line high with the poster hanging out
    // of it, and `complete` is an image that has loaded, not one that's ready to paint.
    await page.waitForFunction(() => document.querySelector('#figure').shadowRoot);
    await poster.evaluate((img) => img.decode());
    expect((await events(page)).draw).toBe(0);
    const before = await page.locator('#figure').boundingBox();
    looksFramedOnThePage(await colors(page), 'the poster');

    release();
    await drawn(page);
    await expect(poster).toBeHidden();
    const after = await page.locator('#figure').boundingBox();
    expect(Math.abs(after.y - before.y)).toBeLessThanOrEqual(1);
    expect(Math.abs(after.height - before.height)).toBeLessThanOrEqual(1);
    expect(after.width).toBeCloseTo(before.width, 0);
    const canvas = await page.locator('#figure canvas').boundingBox();
    expect(Math.abs(canvas.height - before.height)).toBeLessThanOrEqual(1);
    // The frame drawn: a backend leaves the canvas clear around the panels, or it doesn't.
    await expect.poll(async () => {
      const seen = await colors(page);
      return Object.entries(EXPECTED).filter(([name, expected]) => !near(seen[name], expected, 4)).map(([name]) => `${name} ${seen[name]}`);
    }, { message: 'the figure should leave the page showing around its panels' }).toEqual([]);
  });

  test('is clear in each poster file the build wrote', async ({ page }) => {
    await open(page, 'gapped');
    const { poster } = JSON.parse(readFileSync(manifest, 'utf8'));
    const files = poster.images.flatMap((image) => [image.src, image.webp].filter(Boolean));
    expect(files.some((file) => file.endsWith('.png'))).toBe(true);
    for (const file of files) {
      const alpha = await page.evaluate(async ({ url, points }) => {
        const bitmap = await createImageBitmap(await (await fetch(url)).blob(), { premultiplyAlpha: 'none' });
        const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
        const context = canvas.getContext('2d');
        context.drawImage(bitmap, 0, 0);
        const out = {};
        for (const [name, [fx, fy]] of Object.entries(points)) {
          out[name] = context.getImageData(Math.floor(fx * bitmap.width), Math.floor(fy * bitmap.height), 1, 1).data[3];
        }
        return out;
      }, { url: `../.built/gapped/${file}`, points: POINTS });
      expect(alpha, file).toEqual({ gap: 0, band: 0, corner: 0, inside: 255, frame: 255, insideRight: 255, frameRight: 255, cornerRight: 0 });
    }
  });
});
