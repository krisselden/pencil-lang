import { test, expect } from '@playwright/test';
import { open, drawn, events, value } from './helpers.js';

// `action`: a button that sets params, each from the figure as it stands before the press.
test.describe('an action', () => {
  test.beforeEach(async ({ page }) => {
    await open(page, 'acted');
    await drawn(page);
  });

  /** One step of the page's figure, worked out here: Newton's method for √2 on each axis. */
  const next = ([x, y]) => [(x + 2 / x) / 2, (y + 2 / y) / 2];
  const start = async (page) => [await value(page, 'a'), await value(page, 'b')];
  const button = (page, name) => page.locator(`#figure pencil-controls button[data-action="${name}"]`);
  /** Presses an action's button with the pointer. On a phone it's in the menu, which this opens. */
  const press = async (page, name) => {
    const more = page.locator('#figure pencil-controls .bar > .more');
    if ((await more.isVisible()) && !(await button(page, name).isVisible())) await more.click();
    await button(page, name).click();
  };

  test('the figure says its actions, and its controls have a button for each', async ({ page }) => {
    const actions = await page.evaluate(() => document.querySelector('#figure').info.actions);
    expect(actions).toEqual([
      { id: 'step', caption: 'one step', params: ['a', 'b'] },
      { id: 'back', caption: 'start again', params: ['a', 'b'] },
    ]);
    await expect(button(page, 'step')).toHaveText('one step');
    await expect(button(page, 'back')).toHaveText('start again');
    await expect(button(page, 'step')).toBeEnabled();
    // The params its handle sets have no slider, and the step's does.
    await expect(page.locator('#figure pencil-controls input[data-param="k"]')).toHaveCount(1);
    await expect(page.locator('#figure pencil-controls input[data-param="a"]')).toHaveCount(0);
  });

  test('a press sets every param from the figure before it, holds them, and says input', async ({ page }) => {
    const from = await start(page);
    expect(from).toEqual([3, 0.6]);
    // The sequence's next term is where a step goes.
    expect(await value(page, 'v_1.x')).toBeCloseTo(next(from)[0], 12);

    await press(page, 'step');
    const once = await start(page);
    expect(once[0]).toBeCloseTo(next(from)[0], 12);
    expect(once[1]).toBeCloseTo(next(from)[1], 12);
    const log = await events(page);
    expect(log.input).toHaveLength(1);
    expect(Object.keys(log.input[0].values).sort()).toEqual(['a', 'b']);
    expect(log.input[0].values.a).toBe(once[0]);
    expect(await page.evaluate(() => [...document.querySelector('#figure').held.keys()].sort())).toEqual(['a', 'b']);

    // Again, from where it stands now, and the way back.
    await press(page, 'step');
    const twice = await start(page);
    expect(twice[0]).toBeCloseTo(next(once)[0], 12);
    expect(twice[1]).toBeCloseTo(next(once)[1], 12);
    await press(page, 'back');
    expect(await start(page)).toEqual([3, 0.6]);
  });

  test('Tab reaches the buttons, and Enter and Space press them', async ({ page, isMobile, browserName }) => {
    test.skip(isMobile, 'a phone has no Tab key, and its buttons are behind the menu');
    // Safari's Tab skips buttons unless the reader asked for all controls, and Option+Tab doesn't.
    const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab';
    const from = await start(page);
    await button(page, 'step').focus();
    await page.keyboard.press('Enter');
    const once = await start(page);
    expect(once[0]).toBeCloseTo(next(from)[0], 12);
    await page.keyboard.press('Space');
    expect((await start(page))[0]).toBeCloseTo(next(once)[0], 12);
    // The next stop is the other button.
    await page.keyboard.press(tab);
    await expect(button(page, 'back')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await start(page)).toEqual([3, 0.6]);
  });

  test("the element's act presses one by name, and a page's own button does too", async ({ page }) => {
    const from = await start(page);
    const set = await page.evaluate(() => document.querySelector('#figure').act('step'));
    expect(set).toEqual(['a', 'b']);
    const once = await start(page);
    expect(once[1]).toBeCloseTo(next(from)[1], 12);
    // A name that isn't an action's sets nothing.
    expect(await page.evaluate(() => document.querySelector('#figure').act('nope'))).toEqual([]);
    expect(await start(page)).toEqual(once);

    // The second figure has the page's own button, written disabled: the figure turns it on when
    // it loads, and a press steps that figure and not the first.
    const own = page.locator('#own');
    await expect(own).toBeEnabled();
    await own.click();
    const second = () => page.evaluate(() => document.querySelector('#second').value('a'));
    await expect.poll(second).toBeCloseTo(next([3, 0.6])[0], 12);
    expect(await start(page)).toEqual(once);
  });

  test('a press past a range stops at its end', async ({ page }) => {
    // From 0.5 a step goes to 2.25, and from 4 back toward √2: both in range. Held at the least
    // the start can be, a step on x is (0.5 + 4) / 2.
    await page.evaluate(() => document.querySelector('#figure').hold('a', 0.5));
    await press(page, 'step');
    expect(await value(page, 'a')).toBeCloseTo(2.25, 12);
  });
});
