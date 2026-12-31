import { test, expect } from '@playwright/test';
import { open, drawn, events, onFigure } from './helpers.js';

// The figure's animation is its only clock, so whatever a page does to it, the figure follows.
// `timed.pen` is 6 s long.

test.use({ reducedMotion: 'no-preference' });

const clocked = async (page, query = '') => {
  await open(page, 'clocked', query);
  await drawn(page);
};
const time = (page) => onFigure(page, (f) => f.time);
const paused = (page) => onFigure(page, (f) => f.paused);
const said = async (page) => (({ play, pause }) => ({ play, pause }))((await events(page)).by.figure);
/** Whether time goes up or down over the next while, away from where it wraps. */
const way = (page) =>
  onFigure(page, async (f) => {
    // A change of rate waits for the browser, and time goes on the old way until then.
    await f.clock.ready;
    const before = f.time;
    await new Promise((done) => setTimeout(done, 300));
    return Math.sign(f.time - before);
  });

test.describe('what the animation says', () => {
  test('it has the document\'s settings, and is the one `getAnimations` gives', async ({ page }) => {
    await clocked(page);
    expect(
      await onFigure(page, (f) => {
        const { duration, iterations, direction, fill, easing } = f.clock.effect.getTiming();
        return [f.getAnimations().length, f.getAnimations()[0] === f.clock, f.clock.id, duration, iterations, direction, fill, easing];
      }),
    ).toEqual([1, true, 'pencil figure', 6000, Infinity, 'normal', 'both', 'linear']);
  });
});

test.describe('from the page\'s CSS', () => {
  test('`animation-direction: reverse` plays it backward', async ({ page }) => {
    await clocked(page, 'class=back');
    await expect.poll(() => time(page)).toBeGreaterThan(4);
    expect(await way(page)).toBe(-1);
  });

  test('`animation-iteration-count: 1` plays it once, and leaves it at its end', async ({ page }) => {
    await clocked(page, 'class=once');
    await onFigure(page, (f) => (f.time = 5.7));
    await expect.poll(() => paused(page)).toBe(true);
    expect(await time(page)).toBe(6);
    expect(await said(page)).toEqual({ play: 0, pause: 1 });
    // Play starts it over.
    await onFigure(page, (f) => f.play());
    expect(await paused(page)).toBe(false);
    await expect.poll(() => time(page)).toBeLessThan(3);
  });

  test('`animation-duration` plays the whole figure in that long', async ({ page }) => {
    await clocked(page, 'class=quick');
    await onFigure(page, (f) => f.pause());
    await onFigure(page, (f) => (f.clock.currentTime = f.clock.effect.getTiming().duration / 2));
    expect(await time(page)).toBeCloseTo(3, 6);
  });

  test('`animation-play-state` pauses it and plays it, as does the class going', async ({ page }) => {
    await clocked(page, 'class=waits');
    expect([await paused(page), await time(page)]).toEqual([true, 0]);
    await onFigure(page, (f) => f.classList.remove('waits'));
    await expect.poll(() => time(page)).toBeGreaterThan(0.1);
    expect(await paused(page)).toBe(false);
    await onFigure(page, (f) => f.classList.add('waits'));
    await expect.poll(() => said(page)).toEqual({ play: 1, pause: 1 });
    // A trip out of view changes nothing about who decides.
    await page.evaluate(() => scrollTo(0, 2500));
    await page.waitForTimeout(300);
    await page.evaluate(() => scrollTo(0, 0));
    await page.waitForTimeout(300); // negative check: it stays paused
    expect(await paused(page)).toBe(true);
    await onFigure(page, (f) => f.classList.remove('waits'));
    await expect.poll(() => said(page)).toEqual({ play: 2, pause: 1 });
  });

  test('a reader\'s Pause wins over the page\'s CSS', async ({ page }) => {
    await clocked(page, 'class=waits');
    await onFigure(page, (f) => f.pause());
    await onFigure(page, (f) => f.classList.remove('waits'));
    await page.waitForTimeout(400); // negative check
    expect([await paused(page), await time(page)]).toEqual([true, 0]);
  });

  test('`animation-timeline: view()` moves it as the page scrolls', async ({ page }) => {
    await clocked(page, 'class=scrolled');
    test.skip(!(await page.evaluate(() => CSS.supports('animation-timeline: view()'))), 'no scroll timelines here');
    const at = async (y) => {
      await page.evaluate((to) => scrollTo(0, to), y);
      await page.waitForTimeout(150);
      return time(page);
    };
    const [top, middle, back] = [await at(0), await at(150), await at(0)];
    expect(middle).toBeGreaterThan(top + 0.3);
    expect(back).toBeCloseTo(top, 3);
    expect(await paused(page)).toBe(false);
    expect(await said(page)).toEqual({ play: 0, pause: 0 });
  });

  test('an `animation` of the page\'s own leaves a clock with the document\'s settings', async ({ page }) => {
    await clocked(page, 'class=fades');
    expect(await onFigure(page, (f) => f.clock.effect.getTiming().duration)).toBe(6000);
    await expect.poll(() => time(page)).toBeGreaterThan(0.1);
  });

  test('one put on it as it plays, and taken off, keeps its time', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => (f.time = 2));
    await onFigure(page, (f) => f.classList.add('fades'));
    await expect.poll(() => onFigure(page, (f) => f.clock.animationName ?? null)).toBe(null);
    await expect.poll(() => time(page)).toBeGreaterThan(2.1);
    await onFigure(page, (f) => f.classList.remove('fades'));
    await expect.poll(() => onFigure(page, (f) => f.clock.animationName ?? null)).toBe('pencil-clock');
    expect(await time(page)).toBeGreaterThan(2.1);
    expect(await onFigure(page, (f) => f.getAnimations().length)).toBe(1);
  });

  test('a page that makes every animation too short to see leaves one a reader can play', async ({ page }) => {
    await clocked(page, 'body=less');
    await expect.poll(() => time(page)).toBeGreaterThan(0.1);
    expect(await paused(page)).toBe(false);
  });
});

test.describe('from a script', () => {
  test('`pause()` and `play()` on it are the figure\'s, with their events and its button', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => f.clock.pause());
    await expect.poll(() => said(page)).toEqual({ play: 0, pause: 1 });
    expect(await paused(page)).toBe(true);
    const t = await time(page);
    // Scrolling away and back doesn't start it.
    await page.evaluate(() => scrollTo(0, 2500));
    await page.waitForTimeout(300);
    await page.evaluate(() => scrollTo(0, 0));
    await page.waitForTimeout(400); // negative check
    expect([await paused(page), await time(page)]).toEqual([true, t]);
    await onFigure(page, (f) => f.clock.play());
    await expect.poll(() => said(page)).toEqual({ play: 1, pause: 1 });
    await expect.poll(() => time(page)).toBeGreaterThan(t + 0.1);
  });

  test('`currentTime` set while it\'s paused is drawn, and it plays on from there', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => f.pause());
    await page.waitForTimeout(100);
    const before = (await events(page)).draw;
    await onFigure(page, (f) => (f.clock.currentTime = 4000));
    await expect.poll(async () => (await events(page)).draw).toBeGreaterThan(before);
    expect(await time(page)).toBeCloseTo(4, 6);
    await onFigure(page, (f) => f.play());
    expect(await time(page)).toBeGreaterThan(3.99);
  });

  test('paused on its way back, it plays on back', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => {
      f.clock.effect.updateTiming({ direction: 'alternate' });
      f.clock.currentTime = 8000;
    });
    await expect.poll(() => way(page)).toBe(-1);
    await onFigure(page, (f) => f.pause());
    const t = await time(page);
    await page.waitForTimeout(100);
    await onFigure(page, (f) => f.play());
    expect(await way(page)).toBe(-1);
    expect(await time(page)).toBeLessThan(t);
    // A seek stays in the pass back too.
    await onFigure(page, (f) => (f.time = 3));
    expect(await way(page)).toBe(-1);
    expect(await time(page)).toBeLessThan(3);
  });

  test('`updateTiming` wins over the page\'s CSS', async ({ page }) => {
    await clocked(page, 'class=back');
    await onFigure(page, (f) => f.clock.effect.updateTiming({ direction: 'normal' }));
    await onFigure(page, (f) => (f.time = 1));
    expect(await way(page)).toBe(1);
  });

  test('a `playbackRate` or `reverse()` on it is what the figure says', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => (f.time = 4));
    await onFigure(page, (f) => (f.clock.playbackRate = 0.5));
    expect(await onFigure(page, (f) => f.playbackRate)).toBe(0.5);
    await onFigure(page, (f) => f.clock.reverse());
    expect(await way(page)).toBe(-1);
    expect(await onFigure(page, (f) => f.playbackRate)).toBe(-0.5);
  });

  test('the time is the animation\'s when it\'s asked, before the next frame', async ({ page }) => {
    await clocked(page);
    expect(
      await onFigure(page, (f) => {
        const times = [];
        f.clock.currentTime = 2000;
        times.push(f.time);
        f.pause();
        f.clock.currentTime = 3000;
        times.push(f.time);
        f.clock.currentTime = 1500;
        times.push(f.time);
        return times;
      }),
    ).toEqual([2, 3, 1.5].map((t) => expect.closeTo(t, 6)));
  });

  test('one that\'s canceled is stopped, and Play carries on', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => (f.time = 2));
    await onFigure(page, (f) => f.clock.cancel());
    await expect.poll(() => paused(page)).toBe(true);
    await onFigure(page, (f) => f.play());
    await expect.poll(() => time(page)).toBeGreaterThan(2.1);
  });
});

test.describe('kept', () => {
  test('hidden and shown, or moved, it\'s where it was, and as it was', async ({ page }) => {
    await clocked(page);
    for (const change of [
      async () => {
        await onFigure(page, (f) => f.classList.add('away'));
        await page.waitForTimeout(200);
        await onFigure(page, (f) => f.classList.remove('away'));
      },
      () => onFigure(page, (f) => f.parentElement.prepend(f)),
      () => onFigure(page, (f) => document.body.prepend(f)),
    ]) {
      await onFigure(page, (f) => { f.pause(); f.time = 3; });
      const before = await said(page);
      await change();
      await page.waitForTimeout(400); // negative check
      expect(await said(page)).toEqual(before);
      expect([await paused(page), await time(page)]).toEqual([true, 3]);
      await onFigure(page, (f) => f.play());
      await expect.poll(() => time(page)).toBeGreaterThan(3.1);
      // Slowly, so a slow machine isn't into the next pass by the time it's asked.
      await onFigure(page, (f) => (f.playbackRate = 0.1));
      await change();
      await page.waitForTimeout(300);
      expect(await said(page)).toEqual({ ...before, play: before.play + 1 });
      expect(await paused(page)).toBe(false);
      expect(await time(page)).toBeGreaterThan(3.1);
      expect(await onFigure(page, (f) => f.clock.playbackRate)).toBe(0.1);
      await onFigure(page, (f) => (f.playbackRate = 1));
    }
  });

  test('out of view it stops, whoever played it, and starts again when it\'s back', async ({ page }) => {
    await clocked(page);
    for (const start of [() => {}, (f) => { f.pause(); f.play(); }]) {
      await onFigure(page, start);
      await page.evaluate(() => scrollTo(0, 2500));
      await expect.poll(() => onFigure(page, (f) => f.clock.playState)).toBe('paused');
      expect(await paused(page)).toBe(false);
      const t = await time(page);
      await page.waitForTimeout(300); // negative check
      expect(await time(page)).toBe(t);
      await page.evaluate(() => scrollTo(0, 0));
      await expect.poll(() => time(page)).not.toBe(t);
    }
  });

  test('the end of the figure is its end, not its start', async ({ page }) => {
    await clocked(page);
    await onFigure(page, (f) => { f.pause(); f.time = f.duration; });
    await page.waitForTimeout(400); // negative check
    expect(await time(page)).toBe(6);
  });
});
