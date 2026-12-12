import { test, expect } from '@playwright/test';
import { open, drawn, events, figureOf } from './helpers.js';

// A figure's fetch is a lifetime inside the figure's time on the page (`sources.js`): a figure
// that leaves while its sources are on their way cancels the requests, says nothing, and fetches
// them again if it's put back.
test('a figure that leaves the page cancels the fetch of its sources', async ({ page }) => {
  // Each request for the figure's document, with the signal it was made with.
  await page.addInitScript(() => {
    const fetch = window.fetch;
    window.__fetches = [];
    window.fetch = (input, init) => {
      if (String(input instanceof Request ? input.url : input).endsWith('circle.pen')) window.__fetches.push(init?.signal ?? null);
      return fetch(input, init);
    };
  });
  // The first is held, so the figure leaves while it's under way.
  let held = null;
  let requests = 0;
  await page.route('**/circle.pen', async (route) => {
    requests += 1;
    if (requests === 1) held = route;
    else await route.continue();
  });

  const figure = await open(page, 'circle');
  await expect.poll(() => page.evaluate(() => window.__fetches.length)).toBe(1);
  expect(await page.evaluate(() => window.__fetches[0]?.aborted)).toBe(false);

  // An error it says once it's off the page reaches no listener on the document.
  await figure.evaluate((f) => {
    window.__said = [];
    f.addEventListener('error', (e) => window.__said.push(String(e.detail?.error?.message ?? e.detail?.error)));
    window.__home = f.parentNode;
    window.__figure = f;
    f.remove();
  });
  expect(await page.evaluate(() => window.__fetches[0].aborted)).toBe(true);
  // The request's failure has been heard by whatever would hear it.
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 0)));
  expect(await page.evaluate(() => window.__said)).toEqual([]);
  expect((await events(page)).load).toBe(0);
  await held.abort().catch(() => {});

  // Put back, it fetches them again, and draws.
  await page.evaluate(() => window.__home.append(window.__figure));
  await expect(figureOf(page)).toBeVisible();
  await drawn(page);
  expect(await page.evaluate(() => window.__fetches.length)).toBe(2);
  expect(await page.evaluate(() => window.__said)).toEqual([]);
});
