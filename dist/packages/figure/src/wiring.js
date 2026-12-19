// What makes a figure's controls work: its defaults in `<pencil-controls>`, or a page's own in the
// `controls` slot. Either way, each control is marked with what it sets and each output with what
// it shows, and this sets their ranges, steps and values from the figure, follows them each frame,
// and hands what a reader does to the figure, through its public API only:
//
//   input[type=range][data-param="q"]   a slider: its min, max, step and value are the figure's
//   select[data-param="along"]          a choice's options, filled in if it has none
//   input[type=radio][data-param="along"][value="1"]   one option, by its place from 0
//   input[type=checkbox][data-param="glow"]            a choice of off and on: checked is on
//   output[data-param="q"]              the param's value, as its control says it
//   [data-readout="ratio"]              what a readout says, laid out as the figure lays it out
//   button[data-play]                   plays and pauses; input[type=range][data-time] and
//                                       output[data-time] are the time
//   button[data-step="1"], [data-step="-1"], output[data-beat], [data-captions]   beats
//   button[data-action="refine"]        presses one of the figure's actions, by its name
//
// A choice's `data-param` is the name its value has, `along`, or its param, `along.index`.
import { PHONE, paramNamed, valueText, timeText, beatAt, steps, readoutHtml } from './controls.js';

/**
 * @typedef {import('./controls.js').Param} Param
 * @typedef {import('./element.js').PencilFigure} Figure
 * @typedef {ShadowRoot | HTMLElement} Root Where controls are: the defaults' shadow root, or a page's own element.
 */

/**
 * What was found in the roots, and what each last said.
 * @typedef {object} Parts
 * @property {HTMLElement[]} play
 * @property {HTMLInputElement[]} times
 * @property {HTMLElement[]} timeOuts
 * @property {HTMLElement[]} beatOuts
 * @property {HTMLButtonElement[]} back
 * @property {HTMLButtonElement[]} next
 * @property {Element[][]} captions
 * @property {{ el: HTMLElement, param: Param, said: string | null }[]} params
 * @property {{ el: HTMLElement, id: string | undefined, said: string | null }[]} readouts
 * @property {HTMLElement[]} said
 */

/**
 * Where the focus is, in a root's document or shadow tree.
 * @param {Root} root
 */
const scopeOf = (root) => /** @type {Document | ShadowRoot} */ (root.getRootNode?.() ?? document);

/** @param {HTMLElement} el */
const isRange = (el) => el instanceof HTMLInputElement && el.type === 'range';

const ATTRIBUTES = ['data-play', 'data-time', 'data-step', 'data-action', 'data-param', 'data-readout'];

/** What a control is, as a selector that finds the same control in controls written again: its
 * `id`, or what it's marked as being for, or the menu's button. None for anything else.
 * @param {Element} el */
export function identity(el) {
  if (el.id) return `#${CSS.escape(el.id)}`;
  for (const name of ATTRIBUTES) {
    if (!el.hasAttribute(name)) continue;
    const value = el.getAttribute(name);
    let key = `${el.localName}[${name}${value ? `="${CSS.escape(value)}"` : ''}]`;
    if (el instanceof HTMLInputElement && el.type === 'radio') key += `[value="${CSS.escape(el.value)}"]`;
    return key;
  }
  return el.classList.contains('more') ? '.more' : null;
}

/** How near the edges of the screen an opened menu is shown, in CSS pixels. */
const EDGE = 8;

/**
 * The defaults' menu on a phone, which drops down from under their bar over the page. It's an auto
 * popover, so it's in the top layer, where with `position: absolute` its containing block is the
 * initial containing block, which is the page's own coordinates. Placed there where the controls
 * end, it scrolls with the page and stays under its bar with nothing to catch up. While it's open
 * it looks once a frame for where the controls are, and moves only when that has changed: when
 * something above them grows, or a fixed or sticky box carries them, or a scrolling box they're in
 * scrolls, which it follows a frame behind. It closes when its controls leave the screen, or the
 * page becomes too wide for a menu, and stops looking once it's closed or gone from the page.
 * Opened by a reader, it scrolls the page just enough to show it, if it runs past the bottom of the
 * screen, but never so far that the bar leaves the top.
 * @param {HTMLElement} menu
 * @param {AbortSignal} signal
 */
function dropDown(menu, signal) {
  const controls = /** @type {HTMLElement} */ (menu.parentElement);
  const bar = controls.querySelector(':scope > .bar') ?? controls;
  const phone = matchMedia(PHONE);
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let frame = 0;
  let at = '';
  const place = () => {
    const box = controls.getBoundingClientRect();
    const where = [box.bottom + scrollY, box.left + scrollX, box.width];
    if (where.join() !== at) {
      at = where.join();
      menu.style.setProperty('--menu-top', `${where[0]}px`);
      menu.style.setProperty('--menu-left', `${where[1]}px`);
      menu.style.setProperty('--menu-width', `${where[2]}px`);
    }
    return box;
  };
  const stop = () => {
    cancelAnimationFrame(frame);
    frame = 0;
  };
  const look = () => {
    frame = 0;
    if (!menu.isConnected || !menu.matches(':popover-open')) return;
    const box = place();
    const gone = box.bottom <= 0 || box.top >= innerHeight || box.right <= 0 || box.left >= innerWidth;
    if (gone || !phone.matches) menu.hidePopover();
    else frame = requestAnimationFrame(look);
  };
  const follow = () => {
    place();
    if (!frame) frame = requestAnimationFrame(look);
  };
  const show = () => {
    const below = menu.getBoundingClientRect().bottom + EDGE - innerHeight;
    const by = Math.min(below, bar.getBoundingClientRect().top - EDGE);
    // At the end of a page the open menu adds to its height, which closing it gives back, so the
    // page can jump up then.
    if (by > 0) scrollBy({ top: by, behavior: still.matches ? 'instant' : 'smooth' });
  };
  signal.addEventListener('abort', stop);
  return { follow, stop, show };
}

export class Wiring {
  /** @type {Figure} */
  #figure;
  /** @type {Root[]} */
  #roots = [];
  /** Ends what listens on the roots.
   * @type {AbortController | null} */
  #off = null;
  /** @type {Parts | null} */
  #parts = null;
  /** Watches the bars, which hold one row on a phone.
   * @type {ResizeObserver | null} */
  #sized = null;
  /** The beat last said, by its caption's place.
   * @type {number | undefined} */
  #beatSaid = undefined;

  /** @param {Figure} figure */
  constructor(figure) {
    this.#figure = figure;
  }

  /** Listens on these roots, a shadow root or a page's own element, and looks for what's in them
   * again.
   * @param {Root[]} roots */
  attach(roots) {
    this.#beatSaid = undefined;
    this.#off?.abort();
    const off = new AbortController();
    this.#off = off;
    this.#roots = roots;
    this.#parts = null;
    const signal = off.signal;
    for (const root of roots) {
      root.addEventListener('input', (e) => this.#input(e.target), { signal });
      root.addEventListener('change', (e) => this.#change(e.target), { signal });
      root.addEventListener('click', (e) => this.#click(/** @type {Element} */ (e.target).closest?.('button')), { signal });
      this.#menus(root, signal);
    }
    this.#sized?.disconnect();
    this.#sized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => this.fit());
    for (const root of roots) for (const bar of root.querySelectorAll('.bar')) this.#sized?.observe(bar);
  }

  /** A menu that closes with the focus in it, on Escape, gives the focus back to its button, as a
   * menu should, where a browser can leave it nowhere. The defaults' menu drops down from their
   * bar, and opening it shows it.
   * @param {Root} root
   * @param {AbortSignal} signal */
  #menus(root, signal) {
    const scope = scopeOf(root);
    for (const menu of /** @type {NodeListOf<HTMLElement>} */ (root.querySelectorAll('[popover][id]'))) {
      const button = /** @type {HTMLElement | null} */ (root.querySelector(`[popovertarget="${CSS.escape(menu.id)}"]`));
      const drops = root instanceof ShadowRoot && menu.matches('.controls > .rest') ? dropDown(menu, signal) : null;
      let inside = false;
      // Whether this heard it begin to open. A menu that controls written again open again opens
      // before this is listening, and only a reader's opening scrolls the page to show it.
      let opening = false;
      menu.addEventListener(
        'beforetoggle',
        (event) => {
          const e = /** @type {ToggleEvent} */ (event);
          opening = e.newState === 'open';
          if (e.newState === 'open') drops?.follow();
          if (e.newState === 'closed') {
            inside = menu.contains(scope.activeElement);
            drops?.stop();
          }
        },
        { signal },
      );
      menu.addEventListener(
        'toggle',
        (event) => {
          const e = /** @type {ToggleEvent} */ (event);
          if (e.newState === 'open') {
            if (opening) drops?.show();
            opening = false;
            return;
          }
          if (!inside) return;
          inside = false;
          const now = scope.activeElement;
          if (!now || now === document.body || menu.contains(now)) button?.focus();
        },
        { signal },
      );
      // Controls written again open their menu again before this hears of it.
      if (menu.matches(':popover-open')) drops?.follow();
    }
  }

  /**
   * On a phone a bar keeps one row on one line, and one that doesn't fit, as radios with long
   * words or a long caption, or that's taller than the bar, as a fraction at a large size or radios
   * whose legend WebKit sets on a line of its own, goes behind the menu with the rest, so nothing in
   * the bar is cut off. The bar is as tall either way, so nothing moves. Its button is
   * called what it opens: "More controls" beside a row, and "Controls" alone.
   */
  fit() {
    const phone = typeof matchMedia !== 'undefined' && matchMedia(PHONE).matches;
    for (const root of this.#roots) {
      const bar = root.querySelector('.bar');
      const menu = root.querySelector('.rest');
      const controls = root.querySelector('.controls');
      if (!bar || !menu || !controls) continue;
      const scope = scopeOf(root);
      const focused = /** @type {HTMLElement | null} */ (scope.activeElement);
      // A row the bar gave up comes back to see whether it fits now, as when a phone turns.
      const moved = menu.querySelector(':scope > .row[data-moved]');
      if (moved) {
        moved.removeAttribute('data-moved');
        bar.insertBefore(moved, bar.querySelector(':scope > .more'));
        controls.toggleAttribute('data-more', controls.hasAttribute('data-menu'));
        this.#parts = null;
      }
      const row = bar.querySelector(':scope > .row');
      if (phone && row && (row.scrollWidth > row.clientWidth + 0.5 || row.getBoundingClientRect().height > bar.clientHeight + 0.5)) {
        menu.prepend(row);
        row.setAttribute('data-moved', '');
        controls.setAttribute('data-more', '');
        this.#parts = null;
      }
      const more = /** @type {HTMLElement | null} */ (bar.querySelector(':scope > .more'));
      const name = bar.querySelector(':scope > .row') ? 'More controls' : 'Controls';
      if (more && more.getAttribute('aria-label') !== name) {
        more.setAttribute('aria-label', name);
        more.title = name;
      }
      // Moving what has the focus takes it away, so it's given back.
      if (focused && focused !== scope.activeElement && focused.isConnected) focused.focus({ preventScroll: true });
    }
  }

  get roots() {
    return this.#roots;
  }

  /** Whether the controls say each new beat themselves, so the figure needn't say a key's. */
  get speaks() {
    return this.#roots.length > 0 && !!this.#figure.info && this.#find().said.length > 0;
  }

  /** What's in them changed: look again. */
  forget() {
    this.#parts = null;
  }

  /**
   * @template {HTMLElement} [T=HTMLElement]
   * @param {string} selector
   * @returns {T[]}
   */
  #all(selector) {
    return this.#roots.flatMap((root) => /** @type {T[]} */ ([...root.querySelectorAll(selector)]));
  }

  /** @returns {Parts} */
  #find() {
    const info = this.#figure.info;
    return (this.#parts ??= {
      play: this.#all('[data-play]'),
      times: this.#all('input[data-time]'),
      timeOuts: this.#all('[data-time]:not(input)'),
      beatOuts: this.#all('[data-beat]'),
      back: this.#all('[data-step="-1"]'),
      next: this.#all('[data-step="1"]'),
      captions: this.#all('[data-captions]').map((list) => [...list.children]),
      params: this.#all('[data-param]')
        .flatMap((el) => {
          const param = paramNamed(info, el.dataset.param);
          return param ? [{ el, param, said: null }] : [];
        }),
      readouts: this.#all('[data-readout]').map((el) => ({ el, id: el.dataset.readout, said: null })),
      said: this.#all('[data-said]'),
    });
  }

  /** The figure has loaded: everything can be worked, and shows the figure as it stands. */
  enable() {
    for (const root of this.#roots) {
      // Only what's marked as the figure's: a page's other controls are the page's.
      for (const control of root.querySelectorAll('[data-param], [data-time], [data-play], [data-step], [data-action]')) {
        if ('disabled' in control) control.disabled = false;
      }
      // And the defaults' menu button, which a build writes disabled with the rest.
      if (root instanceof ShadowRoot) for (const more of root.querySelectorAll('.bar > .more')) /** @type {HTMLButtonElement} */ (more).disabled = false;
    }
    this.#parts = null;
    const info = this.#figure.info;
    for (const { el, param } of this.#find().params) {
      if (el instanceof HTMLSelectElement && el.options.length === 0 && param.choice) {
        param.choice.options.forEach((text, i) => el.append(new Option(text, String(i))));
      }
      if (isRange(el)) {
        const [min, max] = this.#figure.range(param.id);
        Object.assign(el, { min, max, step: param.step ?? ((param.max - param.min) / 1000 || 0.001) });
      }
    }
    for (const input of this.#find().times) Object.assign(input, { min: 0, max: this.#figure.duration, step: 0.001 });
    if (info) this.paintPlay();
    this.fit();
    this.read();
  }

  /** @param {EventTarget | null} target */
  #input(target) {
    const figure = this.#figure;
    if (!figure.info || !(target instanceof HTMLInputElement)) return;
    if (target.matches('input[type=range][data-time]')) {
      figure.pause();
      figure.time = Number(target.value);
    } else if (target.matches('input[type=range][data-param]')) {
      const param = paramNamed(figure.info, target.dataset.param);
      if (!param) return;
      figure.pause();
      figure.hold(param.id, Number(target.value));
    }
  }

  /** @param {EventTarget | null} target */
  #change(target) {
    const figure = this.#figure;
    if (!(target instanceof HTMLInputElement || target instanceof HTMLSelectElement)) return;
    if (!figure.info || !target.matches('select[data-param], input[type=radio][data-param], input[type=checkbox][data-param]')) return;
    const param = paramNamed(figure.info, target.dataset.param);
    if (!param) return;
    const input = target instanceof HTMLInputElement ? target : null;
    if (input?.type === 'checkbox') figure.hold(param.id, input.checked ? 1 : 0);
    else if (input?.type !== 'radio' || input.checked) figure.hold(param.id, Number(target.value));
  }

  /** @param {HTMLButtonElement | null | undefined} button */
  #click(button) {
    if (!button || button.disabled || !this.#figure.info) return;
    const figure = this.#figure;
    if (button.matches('[data-play]')) figure.paused ? figure.play() : figure.pause();
    else if (button.dataset.step) figure.step(Number(button.dataset.step));
    else if (button.dataset.action) figure.act(button.dataset.action);
  }

  /** Says Play or Pause. A button with a word for each shows the one that applies. */
  paintPlay() {
    const paused = this.#figure.paused;
    for (const button of this.#find().play) {
      const words = button.querySelectorAll(':scope > span');
      if (words.length === 2) {
        words[0]?.toggleAttribute('data-on', paused);
        words[1]?.toggleAttribute('data-on', !paused);
      } else {
        const text = paused ? 'Play' : 'Pause';
        if (button.textContent !== text) button.textContent = text;
      }
      button.setAttribute('aria-label', paused ? 'Play' : 'Pause');
    }
  }

  /** Reads the figure back, so the controls show what's drawn. Only what changed is written. */
  read() {
    const figure = this.#figure;
    const info = figure.info;
    if (!info || !this.#roots.length) return;
    const parts = this.#find();
    const say = (/** @type {Element} */ el, /** @type {string} */ text) => {
      if (el.textContent !== text) el.textContent = text;
    };
    const time = figure.time;
    for (const input of parts.times) {
      if (!input.matches(':focus')) input.value = String(time);
      input.setAttribute('aria-valuetext', timeText(time));
    }
    for (const out of parts.timeOuts) say(out, timeText(time));
    for (const each of parts.params) {
      const { el, param } = each;
      const value = figure.value(param.id);
      if (el instanceof HTMLInputElement && el.type === 'range') {
        // A range that follows another param is read as it stands, so the control stops where
        // the figure does.
        if (param.follows?.length) {
          const [min, max] = figure.range(param.id);
          el.min = String(min);
          el.max = String(max);
        }
        if (!el.matches(':focus') && Number.isFinite(value)) el.value = String(value);
        const text = valueText(param, value);
        if (each.said !== text) el.setAttribute('aria-valuetext', text);
        each.said = text;
      } else if (el instanceof HTMLInputElement && el.type === 'radio') {
        el.checked = Number(el.value) === Math.round(value);
      } else if (el instanceof HTMLInputElement && el.type === 'checkbox') {
        el.checked = Math.round(value) === 1;
      } else if (el instanceof HTMLSelectElement) {
        if (!el.matches(':focus') && Number.isFinite(value)) el.value = String(Math.round(value));
      } else if (el.localName !== 'input') {
        say(el, valueText(param, value));
      }
    }
    if (steps(info) && (parts.beatOuts.length || parts.captions.length)) {
      const range = info.params.find((p) => p.id === 'beat');
      const beat = Number.isFinite(figure.beat) ? figure.beat : 0;
      const at = beatAt(info, beat);
      for (const out of parts.beatOuts) say(out, at.text);
      for (const list of parts.captions) list.forEach((caption, i) => caption.toggleAttribute('data-on', i === at.caption));
      // A beat that changes is said, however it changed: which it is, and its caption, in the
      // words the element says a key's step in, which it leaves to this. Not the first, which is
      // where the figure starts and isn't news. Beats with lengths are at their start before the
      // first is done.
      const step = (info.beatLengths?.length ?? 0) > 0 && beat < 1e-6 ? 0 : at.caption + 1;
      if (this.#beatSaid !== undefined && this.#beatSaid !== step) {
        const beats = info.beats ?? [];
        const caption = beats[step - 1];
        const words = step < 1 ? 'Start' : `Step ${step} of ${beats.length}${caption ? `: ${caption}` : ''}`;
        for (const said of parts.said) say(said, words);
      }
      this.#beatSaid = step;
      for (const button of parts.back) button.disabled = beat <= (range?.min ?? 0);
      for (const button of parts.next) button.disabled = beat >= (range?.max ?? 0);
    }
    if (parts.readouts.length) {
      const said = new Map(figure.readouts.map((readout) => [readout.id, readout]));
      for (const each of parts.readouts) {
        const readout = said.get(each.id ?? "");
        const key = readout ? readout.text : '';
        if (each.said === key) continue;
        each.said = key;
        each.el.innerHTML = readoutHtml(readout);
      }
    }
  }

  detach() {
    this.#off?.abort();
    this.#off = null;
    this.#sized?.disconnect();
    this.#sized = null;
    this.#roots = [];
    this.#parts = null;
  }
}
