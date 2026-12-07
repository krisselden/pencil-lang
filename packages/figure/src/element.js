// <pencil-figure>: a Pencil figure on a page. It owns the canvas, the labels over it, the GPU and
// the clock, so a page only says which figure and which sheets:
//
//   <pencil-figure src="unroll.pen" sheets="theme.style blog.style"></pencil-figure>
//
// Importing this module defines the element: `import '@pencil-lang/figure'`. The WASM it runs
// on is `./host.js`, which a page can call directly too.
//
// The clock is a Web Animations `Animation` on the element (`clock`), so its time, pausing and
// rate are the browser's own, and DevTools' Animations panel can scrub it. Time and a reader's input
// both set the figure's bindings, as everywhere else: nothing here works out a value of its own.
//
// The GPU starts only when the element comes near the viewport, the clock pauses while it's away,
// and both are let go when it leaves the page, since browsers cap how many contexts can be live.
// A figure that never reads time gets no clock at all. Nothing draws while nothing changes.
//
// A document or sheet that says `use "parts/arms.pen"` gets that file fetched too, from beside the
// file that says it.
//
// A build can compile a figure ahead (`pencil build`), and then a page gives that one file:
//
//   <pencil-figure compiled="tube.pfig">
//     <source media="(prefers-color-scheme: dark)" compiled="tube.dark.pfig">
//     <img src="tube.png" width="640" height="524" alt="…">
//   </pencil-figure>
//
// Its children are its poster: they show until the first frame is drawn, and stay where a figure
// can't run. With one, nothing is fetched until the figure is near the viewport, since the poster
// already has its shape. A `<source>` child picks other sources while its `media` matches, as in
// `<picture>`: the first that matches wins, and the element's own attributes are the rest. It can
// give `compiled`, or `sheets` (and `src`, which is the element's if it gives none).
// Where a page pins a theme over the reader's system, with `color-scheme` in its CSS, the element
// answers `prefers-color-scheme` in those `media` with the page's scheme (`scheme.js`).
//
// Attributes: `src` and `sheets` (space-separated URLs, in order), or `compiled`, `params`
// (`a: 0.5; beat: 2`, held as if a reader set them), `paused` to start paused, `start-time` to
// run on the page's clock, and `gl` to skip WebGPU. With `start-time="0"` the figure's time is
// how long the page has been open, as an animation's `startTime` of 0 on the document's timeline
// is, wherever the figure was out of view, until a reader pauses it or sets its time. A page can also pick its sheets in script, by setting `sheets` as soon as the element
// is defined: changes made before that script finishes are fetched once.
// Its labels are an em of the text where it sits, and follow when a reader changes their text size.
// `reload()` fetches the sources again, for a page that watches them change.
// A handle is dragged with a mouse, a pen or a finger, or tabbed to and moved with the keys. A touch
// within a handle's reach drags it and doesn't scroll the page; anywhere else on the figure the
// page scrolls and zooms as it would over an image. Nothing in the figure is text to select, and a
// drag never selects the page's. The element does all this itself: a page needs no CSS for it.
// A view in space that a reader turns (`handle view`) is a handle the size of its panel: a drag
// anywhere on it that isn't on a mark's handle turns the view, as the arrow keys on it do, and a
// touch there doesn't scroll the page.
// A figure's shaders are compiled while the one before it, or its poster, stays on screen: on
// WebGPU the browser does that off the thread that composites the page, so the page doesn't stop.
// A figure asked for after another that's still compiling takes its place. Its handles and keys
// wait for it too.
// A browser can lose the GPU under a figure, after sleep or when its GPU process restarts. The
// figure then starts its GPU again, keeping its sources, time, held params and whether it's
// paused, and shows its poster meanwhile. It tries at once, after a second and after five, then
// says `error` (with `detail.gpu`), and tries once more each time the page is shown.
// `controls` asks for the default controls, as `<video controls>` does: play and time when anything
// follows time, beat stepping with its caption, a control for each param a handle doesn't set, and
// the readouts. They're `<pencil-controls slot="controls">`, a child whose shadow root holds them,
// styled through `::part` and custom properties (`controls.js`). A build writes it into the page,
// with every size reserved, and disabled until the figure loads (the Astro component does); a page
// that wrote none gets one when the figure loads. Without the attribute they're hidden, and what a
// page put in `<pencil-controls>` stays, as `<video controls>` does. A page with its own fills the `controls` slot
// with inputs and outputs marked `data-param="q"` or `data-readout="ratio"`, and the element sets
// their ranges, steps and values and follows them each frame (`wiring.js`), with or without the
// attribute. `readouts` is what the readouts say this frame. A figure's actions are buttons there
// too: `act('refine')` presses one, which sets its params, each from the figure as it stands, and
// a page's own button marked `data-action="refine"` does the same.
// Events: `load` when a figure is compiled and its shaders are ready, `draw` after each frame
// drawn, `resize` when its drawn size or its em changes (its `detail.em`, in CSS pixels), `input`
// when a reader drags a param or presses an action (its `detail.name` and `detail.value`, and
// `detail.values`, every param that one move set, by name: two for a point dragged in two
// dimensions, and as many as an action sets), `play` and `pause`,
// `error` (its `detail.error`) when one can't load or draw, and `recover` when one that said
// `error` because it lost its GPU draws again. An `error` for a new figure's shaders, which the GPU
// couldn't make, has `detail.kept`: `true` when the figure before stays on screen, and `false` when
// the player had none, as for the first figure, or after a new player started, which then shows
// the figure that drew before, if there was one.
import { Player, let_go, figure_size, figure_size_compiled, ready, isReady, gather, ahead } from './host.js';
import { LABEL_CSS, LabelLayer, fonts } from './labels.js';
import { match } from './fit.js';
import { follow, settle, unfollow } from './scheme.js';
import { CONTROLS_CSS, hasControls, markup, shape } from './controls.js';
import { Wiring, identity } from './wiring.js';

// How long time runs before it loops, for a figure that declares no `duration`.
const LOOP = 10;
// How near a handle a pointer has to be to take it, in CSS pixels.
const REACH = 24;
// How far from the viewport the GPU starts, so a figure is drawn by the time it's scrolled to.
const NEAR = '200px';

// How long a figure has to draw after starting again before a loss counts as a new one.
const SETTLED = 30_000;
// When a figure that has lost its GPU tries again: at once, then after a moment for a GPU process
// that's restarting, then a little longer. After those it says `error`.
const RETRIES = [0, 1000, 5000];

const fetchText = async (url) => {
  const response = await fetch(new URL(url, document.baseURI));
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  return response.text();
};

const CSS = `
/* Nothing in a figure is text to select, and a long press on it shows no callout: a handle is
   pressed and held to be dragged. WebKit doesn't carry the host's down, so each part says it. */
:host { display: block; }
:host, .stage *, ::slotted(*) { -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; -webkit-tap-highlight-color: transparent; }
:host([hidden]) { display: none; }
.stage { position: relative; overflow: hidden; width: 100%; }
canvas { display: block; width: 100%; aspect-ratio: var(--pencil-aspect, 16 / 9); outline: none; }
/* The poster: the element's children, until the first frame. It has the figure's shape, and the
   canvas waits under it at the same size, so nothing moves when they swap. */
slot { display: none; }
.stage.waiting slot { display: block; }
.stage.waiting canvas { position: absolute; inset: 0; height: 100%; aspect-ratio: auto; opacity: 0; }
::slotted(source) { display: none; }
::slotted(img), ::slotted(picture) { display: block; width: 100%; height: auto; }
.em { position: absolute; left: 0; top: 0; width: 1em; height: 0; visibility: hidden; pointer-events: none; }
/* Something to focus over each handle: a reader on a keyboard tabs to it and moves it with the
   arrow keys. Its ring is two tones, so it shows on any paper. A pointer takes it within the
   handle's reach, the circle its ::before fills, and a touch there drags the handle and doesn't
   scroll the page. Anywhere else on the figure the touch goes to the canvas, which leaves the
   page to scroll and zoom as it would over an image. */
.handles { position: absolute; inset: 0; pointer-events: none; }
.handle { position: absolute; left: -14px; top: -14px; width: 28px; height: 28px; border-radius: 50%; outline: none; will-change: transform; pointer-events: auto; touch-action: none; }
.handle::before { content: ''; position: absolute; inset: ${14 - REACH}px; border-radius: 50%; clip-path: var(--reach, none); }
/* With no figure on the GPU, as while the poster shows or a new player compiles the figure's
   shaders, a handle can't be dragged, so it takes no pointer, and a touch on it scrolls the page.
   The keys still find it. */
.stage:not(.live) .handle { pointer-events: none; touch-action: auto; }
.handle:focus-visible { outline: 2px solid var(--pencil-focus, currentColor); outline-offset: 1px; box-shadow: 0 0 0 2px var(--pencil-focus-halo, Canvas); }
.handle[hidden] { display: none; }
/* A view a reader turns is its whole panel: a drag anywhere on it that isn't a mark's handle turns
   it, so the panel takes every touch, and the page scrolls from outside it. Leaving up and down
   to the page would have a browser cancel any turn that wasn't almost exactly sideways. Its ring
   is inside the panel's edge, where the stage doesn't clip it. */
.handle.view { left: 0; top: 0; border-radius: 0; will-change: auto; }
.handle.view::before { content: none; }
.handle.view:focus-visible { outline-offset: -4px; box-shadow: inset 0 0 0 2px var(--pencil-focus-halo, Canvas); }
.said { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
slot[name='controls'] { display: block; }
${LABEL_CSS}`;

/** The defaults' styles, made once and shared by every figure's controls the element writes. */
let controlsSheet = null;
const controlsStyles = () => {
  if (!controlsSheet && typeof CSSStyleSheet !== 'undefined' && 'replaceSync' in CSSStyleSheet.prototype) {
    controlsSheet = new CSSStyleSheet();
    controlsSheet.replaceSync(CONTROLS_CSS);
  }
  return controlsSheet;
};

/** `a: 0.5; beat: 2` as pairs. */
const parseParams = (text) =>
  (text ?? '')
    .split(';')
    .map((part) => part.split(':').map((s) => s.trim()))
    .filter(([name, value]) => name && value !== undefined && value !== '' && Number.isFinite(Number(value)))
    .map(([name, value]) => [name, Number(value)]);

export class PencilFigure extends HTMLElement {
  static observedAttributes = ['src', 'sheets', 'compiled', 'params', 'controls'];

  /** Resolves once the WASM core is ready, after which `load` checks sources at once. */
  static get ready() {
    return ready();
  }

  #stage;
  #canvas;
  #em;
  #emPx = 0;
  #layer;
  #handleLayer;
  #handles = []; // what a reader focuses for each handle, in `info.handles`' order
  #said; // what a key just did, for a screen reader
  #internals = null;
  #tabbable = false; // whether the element made itself a tab stop, for stepping beats
  #size = null;
  #player = null;
  #starting = false;
  #generation = 0;
  #sources = null; // { doc, sheets, names, files } or { compiled }: the figure last put on a player
  #announced = null; // the sources the last `load` was for: a start again shows them without news
  #wanted = null; // sources a load asked for and that aren't shown yet: a new player starts from them
  #promised = null; // `{ sources, resolve }`, the promise a load gave that's still waiting
  #loads = 0; // each load the player is asked for, in turn: only the last one asked for is shown
  #installed = false; // whether the player has a figure to draw
  #drawn = false; // whether a frame has been drawn since the canvas was made
  #children = null; // watches for a poster or a <source> arriving
  #media = []; // each <source>'s media query, and what's listening to it
  #fetched = null;
  #fetching = false;
  #info = null;
  #driven = new Set();
  #held = new Map();
  #clock = null;
  #rate = 1;
  #time = 0;
  #paused = null;
  // Whether time is the page's, from `start-time`, until a reader pauses or seeks.
  #tied = null;
  #visible = false;
  #raf = 0;
  #idle = true;
  #dirty = false;
  #fresh = false;
  #seen = null;
  #resized = null;
  // Starting again after the GPU is lost: how many times since the figure last settled, when it
  // last did, whether it has drawn since, whether it's waiting for the page to be seen again,
  // and that the `load` a start sends isn't news.
  #tries = 0;
  #restarted = 0;
  #healthy = false;
  #awaiting = false;
  #quiet = false;
  #retry = 0; // the timer for the next try
  #reported = false; // whether it said `error` since it last drew
  #playerId = -1; // the player's number and backend, which a trapped player can't say
  #backend = null;
  // A WebGL2 canvas whose context is being brought back, for the next player, and a start that
  // waits for it.
  #restoring = false;
  #restoreTimer = 0;
  #startPending = false;
  #lose = null; // the canvas's `WEBGL_lose_context`, which a lost context doesn't give
  #controlsSlot; // where the controls go, below the figure
  #wiring = new Wiring(this);
  #readouts = null; // what the readouts say, and at which time, worked out once a frame

  constructor() {
    super();
    const root = this.attachShadow({ mode: 'open' });
    const style = document.createElement('style');
    style.textContent = CSS;
    this.#stage = document.createElement('div');
    this.#stage.className = 'stage';
    this.#stage.setAttribute('part', 'stage');
    root.append(style, this.#stage);
    this.#canvas = this.#makeCanvas();
    // One em wide and out of sight. A reader changing their text size resizes it, though nothing
    // else about the figure changes, so the labels follow.
    this.#em = document.createElement('span');
    this.#em.className = 'em';
    this.#em.setAttribute('aria-hidden', 'true');
    this.#stage.append(document.createElement('slot'), this.#canvas, this.#em);
    this.#layer = new LabelLayer(this.#stage, window.devicePixelRatio || 1);
    this.#handleLayer = document.createElement('div');
    this.#handleLayer.className = 'handles';
    this.#said = document.createElement('div');
    this.#said.className = 'said';
    this.#said.setAttribute('aria-live', 'polite');
    this.#stage.append(this.#handleLayer, this.#said);
    // The controls, the defaults or a page's own, below the figure.
    this.#controlsSlot = document.createElement('slot');
    this.#controlsSlot.name = 'controls';
    this.#controlsSlot.addEventListener('slotchange', () => this.#wire());
    root.append(this.#controlsSlot);
    // A press on the canvas or on a handle's reach comes here, and a grab captures the pointer.
    const stage = this.#stage;
    stage.addEventListener('pointerdown', this.#pointerDown);
    stage.addEventListener('pointermove', this.#pointerMove);
    stage.addEventListener('pointerup', this.#pointerEnd);
    stage.addEventListener('pointercancel', this.#pointerEnd);
    // A grab focuses its handle, and the press mustn't take the focus away again, or start a
    // selection that follows the pointer out over the page. Nor does a long press open a menu.
    const grabbing = (e) => {
      if (this.#player?.grabbed() >= 0) e.preventDefault();
    };
    stage.addEventListener('mousedown', grabbing);
    stage.addEventListener('contextmenu', grabbing);
    this.addEventListener('keydown', this.#key);
    try {
      this.#internals = this.attachInternals();
    } catch {}
  }

  // ---- The poster and the sources ----

  /** Whether the element has a poster: any child that isn't a `<source>`, a script, or in a slot,
   * as its controls are. */
  #hasPoster() {
    return [...this.children].some(
      (child) => child.localName !== 'source' && child.localName !== 'script' && !child.hasAttribute('slot'),
    );
  }

  /** Whether a node is in the controls, which change each frame and say nothing of the figure. */
  #inSlot(node) {
    for (let at = node; at && at !== this; at = at.parentNode) {
      if (at.parentNode === this && at.nodeType === 1 && at.hasAttribute('slot')) return true;
    }
    return false;
  }

  /** Shows the poster until a frame is drawn. */
  #wait() {
    this.#stage.classList.toggle('waiting', !this.#drawn && this.#hasPoster());
  }

  /** Where the sources come from now: the first `<source>` child whose media matches, or the
   * element itself. */
  #chosen() {
    for (const source of this.querySelectorAll(':scope > source')) {
      const media = source.getAttribute('media');
      if (!media || matchMedia(media).matches) return source;
    }
    return this;
  }

  /** Follows each `<source>`'s media query, so the figure changes sheets when the reader's
   * theme or the page's width does. */
  #listen() {
    for (const [query, listener] of this.#media) query.removeEventListener('change', listener);
    this.#media = [];
    if (!this.isConnected) return;
    for (const source of this.querySelectorAll(':scope > source[media]')) {
      const query = matchMedia(source.getAttribute('media'));
      const listener = () => this.#refetch();
      query.addEventListener('change', listener);
      this.#media.push([query, listener]);
    }
  }

  /** Fetches the sources, unless a poster is standing in and the figure isn't near yet. */
  #refetch() {
    if (this.#visible || !this.#hasPoster()) this.#queueFetch();
  }

  // ---- Lifecycle ----

  connectedCallback() {
    this.#paused ??= this.hasAttribute('paused') || matchMedia('(prefers-reduced-motion: reduce)').matches;
    this.#tied ??= this.hasAttribute('start-time');
    if (!this.#clock) {
      this.#clock = this.animate([], { id: this.#clockName(), duration: this.duration * 1000, iterations: Infinity });
      this.#clock.pause();
      this.#clock.currentTime = this.#time * 1000;
      this.#clock.playbackRate = this.#rate;
    }
    this.#seen = new IntersectionObserver(
      (entries) => {
        this.#visible = entries[entries.length - 1].isIntersecting;
        if (this.#visible) {
          this.#queueFetch();
          this.#start();
        }
        this.#sync();
      },
      { rootMargin: NEAR },
    );
    this.#seen.observe(this);
    this.#resized = new ResizeObserver(() => this.#follow());
    this.#resized.observe(this.#canvas);
    this.#resized.observe(this.#em);
    // Children can arrive after the element does, while the page is still being read.
    this.#children = new MutationObserver((records) => {
      if (records.every((record) => this.#inSlot(record.target))) return;
      // A `<source>` that has just arrived is answered too. What that changes comes back here
      // once, and then changes nothing.
      settle(this);
      this.#wait();
      this.#listen();
      this.#refetch();
    });
    this.#children.observe(this, { childList: true, attributes: true, subtree: true, attributeFilter: ['media', 'src', 'sheets', 'compiled'] });
    document.fonts?.addEventListener('loadingdone', this.#fontsChanged);
    document.addEventListener('visibilitychange', this.#shown);
    window.addEventListener('pageshow', this.#shown);
    follow(this);
    this.#wait();
    this.#listen();
    this.#refetch();
  }

  /** A font that arrives after text was measured without it, as the math font does the first time
   * a label needs a glyph from it: what was measured is forgotten, here and in the player. */
  #fontsChanged = () => {
    this.#layer.remeasure();
    this.#player?.set_measure(this.#layer.measure);
    this.#invalidate();
  };

  disconnectedCallback() {
    document.fonts?.removeEventListener('loadingdone', this.#fontsChanged);
    document.removeEventListener('visibilitychange', this.#shown);
    window.removeEventListener('pageshow', this.#shown);
    this.#seen?.disconnect();
    this.#resized?.disconnect();
    this.#children?.disconnect();
    unfollow(this);
    this.#listen();
    this.#visible = false;
    this.#sync();
    // Moving an element disconnects it and connects it again at once: only let go if it stays out.
    queueMicrotask(() => {
      if (!this.isConnected) this.#teardown();
    });
  }

  attributeChangedCallback(name) {
    if (name === 'params') {
      this.#hold(parseParams(this.getAttribute('params')));
    } else if (name === 'controls') {
      // As `<video controls>`: without it the defaults are hidden, and what the page wrote stays.
      if (this.#info) this.#controlsReady();
    } else {
      this.#refetch();
    }
  }

  #makeCanvas() {
    const canvas = document.createElement('canvas');
    canvas.setAttribute('part', 'canvas');
    if (this.#size) canvas.style.setProperty('--pencil-aspect', `${this.#size[0]} / ${this.#size[1]}`);
    // WebGL says so when it loses its context, and drawing on carries on drawing nothing. The
    // context is kept, to be brought back, since a browser counts a canvas's against its cap
    // until the canvas is collected, which WebKit can leave for a long while.
    canvas.addEventListener('webglcontextlost', (e) => {
      e.preventDefault();
      if (canvas !== this.#canvas) return;
      if (this.#player) this.#recover(new Error('GPU context lost'));
      else if (this.#restoring) this.#restoreLater(canvas);
    });
    canvas.addEventListener('webglcontextrestored', () => {
      if (canvas !== this.#canvas || !this.#restoring) return;
      this.#restoring = false;
      clearTimeout(this.#restoreTimer);
      this.#startIfPending();
    });
    return canvas;
  }

  /** Starts the GPU, once, when the element is near the viewport. */
  async #start() {
    if (this.#player || this.#starting) return;
    // Its WebGL context is on its way back.
    if (this.#restoring) {
      this.#startPending = true;
      return;
    }
    this.#starting = true;
    const generation = this.#generation;
    try {
      // The text faces too, so labels are measured and first drawn in the fonts the poster has.
      await Promise.all([ready(), fonts]);
      if (generation !== this.#generation) return;
      match(this.#canvas);
      const player = await Player.create(this.#canvas, this.hasAttribute('gl'));
      if (generation !== this.#generation) {
        player.destroy();
        return;
      }
      this.#player = player;
      this.#installed = false;
      this.#playerId = player.id;
      this.#backend = player.backend;
      this.#lose = player.backend === 'Gl' ? (this.#canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context') ?? null) : null;
      // A browser loses a GPU device after sleep or when its GPU process restarts, and says so.
      player.on_lost(() => {
        if (this.#player === player) this.#recover(new Error('GPU device lost'));
      });
      player.set_measure(this.#layer.measure);
      this.#setEm();
      const sources = this.#wanted ?? this.#sources;
      if (sources) {
        try {
          this.#compile(sources);
        } catch (error) {
          this.#settle(sources, false);
          this.#fail(error);
        }
      }
      // Started, so nothing is waiting to try again, and the next `load` is news.
      this.#awaiting = false;
      this.#quiet = false;
      clearTimeout(this.#retry);
      this.#retry = 0;
    } catch (error) {
      // Starting again can fail while the browser's GPU is still coming back.
      if (this.#tries && generation === this.#generation) {
        this.#starting = false;
        this.#recover(error);
      } else {
        // A load waiting on it hears now, and the next start, as when the figure is seen again,
        // still begins from what it asked for.
        this.#letDown();
        this.#fail(error);
      }
    } finally {
      if (generation === this.#generation) this.#starting = false;
    }
  }

  // ---- A lost GPU ----

  /** Whether a draw failed on the GPU's side, which a new player gets past: a trap inside the
   * WASM (`unreachable`), after which that player can't be used again ("recursive use of an
   * object"), a lost device or context, or no texture to draw into, as when a draw comes before
   * the word that the device is lost. A GPU error on a device that isn't lost is the figure's,
   * and is said at once, as any other. A trap can be the core's too: that one fails each time it's
   * tried, and is said once the tries are done. */
  #recoverable(error) {
    if (error instanceof WebAssembly.RuntimeError) return true;
    const message = String(error?.message ?? '');
    if (/recursive use of an object|^GPU (device lost|context lost|surface)/.test(message)) return true;
    if (!message.startsWith('GPU error:')) return false;
    try {
      return this.#player?.lost ?? false;
    } catch {
      return true;
    }
  }

  /**
   * The GPU went away under the figure, or a draw failed on its side: start the GPU again, keeping
   * the figure's sources, time, held params and whether it's paused, with its poster meanwhile.
   * It's tried at once, then after a second and after five, for a GPU process that's coming back,
   * and then it's an `error` (with `detail.gpu`), tried once more each time the page is shown. A
   * figure that draws again after that says `recover`. One that has drawn for a while since, or
   * that the reader has come back to, has its tries back.
   */
  #recover(error) {
    clearTimeout(this.#retry);
    this.#retry = 0;
    if (this.#healthy && performance.now() - this.#restarted > SETTLED) this.#tries = 0;
    this.#tries += 1;
    this.#dropGpu();
    const wait = RETRIES[this.#tries - 1];
    if (wait === undefined) {
      this.#awaiting = true;
      this.#reported = true;
      this.#letDown();
      this.dispatchEvent(new CustomEvent('error', { detail: { error, time: this.#time, fresh: false, gpu: true } }));
    } else if (wait === 0) {
      this.#restart();
    } else {
      this.#retry = setTimeout(() => {
        this.#retry = 0;
        this.#restart();
      }, wait);
    }
  }

  #restart() {
    this.#restarted = performance.now();
    this.#quiet = true;
    if (this.#visible) this.#start();
  }

  /** The page was seen again, or brought back from the back/forward cache. */
  #shown = () => {
    if (document.visibilityState !== 'visible') return;
    if (this.#awaiting && !this.#player) {
      // One more try, which says `error` again if it fails.
      this.#awaiting = false;
      this.#tries = RETRIES.length;
      this.#restart();
    } else if (this.#healthy) {
      this.#tries = 0;
    }
  };

  /** Lets go of a player, even one that trapped, which can't be borrowed again: its device is
   * let go of by its number. */
  #letGo(player) {
    try {
      player.destroy();
    } catch {
      let_go(this.#playerId);
    }
  }

  /** Lets go of the player, and nothing else, as `#teardown` does with the rest. The poster shows
   * again until the figure draws. A WebGL2 canvas keeps its context, lost and brought back for
   * the next player, and a WebGPU one gets a new canvas. */
  #dropGpu() {
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    this.#idle = true;
    this.#generation += 1;
    this.#starting = false;
    this.#healthy = false;
    this.#stage.classList.remove('live');
    const player = this.#player;
    this.#player = null;
    this.#installed = false;
    // The clock stops where it is, and runs again once there's a figure to draw.
    this.#sync();
    if (player) {
      this.#letGo(player);
      if (this.#backend === 'Gl') this.#restore(this.#canvas);
      else this.#freshCanvas();
    }
    this.#drawn = false;
    this.#wait();
  }

  /** Loses a WebGL2 context, if it isn't already, and brings it back, for the next player. One the
   * browser lost and doesn't bring back within two seconds is given up on, for a new canvas. */
  #restore(canvas) {
    const gl = canvas.getContext('webgl2');
    if (!gl || !this.#lose) {
      this.#freshCanvas();
      return;
    }
    this.#restoring = true;
    // Its `webglcontextlost` brings it back; one already lost is brought back now.
    if (gl.isContextLost()) this.#restoreLater(canvas);
    else this.#lose.loseContext();
    clearTimeout(this.#restoreTimer);
    this.#restoreTimer = setTimeout(() => {
      if (!this.#restoring || canvas !== this.#canvas) return;
      this.#restoring = false;
      this.#freshCanvas();
      this.#startIfPending();
    }, 2000);
  }

  /** Asks for a lost context back, once the event that says it's lost is done: only a loss whose
   * event was cancelled can be restored. One the browser lost comes back by itself, if it can. */
  #restoreLater(canvas) {
    setTimeout(() => {
      if (this.#restoring && canvas === this.#canvas) this.#lose?.restoreContext();
    }, 0);
  }

  #startIfPending() {
    if (!this.#startPending) return;
    this.#startPending = false;
    if (this.#visible) this.#start();
  }

  /** A new canvas in place of the old one, which keeps its context for life. */
  #freshCanvas() {
    this.#lose = null;
    const canvas = this.#makeCanvas();
    this.#resized?.unobserve(this.#canvas);
    this.#canvas.replaceWith(canvas);
    this.#canvas = canvas;
    this.#resized?.observe(canvas);
  }

  /** Lets go of the clock and the GPU. The figure's sources, time and held params are kept, so
   * it starts again where it was if it's put back. */
  #teardown() {
    this.#time = this.time;
    this.#clock?.cancel();
    this.#clock = null;
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    this.#idle = true;
    const started = this.#player || this.#starting || this.#restoring;
    this.#generation += 1;
    this.#starting = false;
    // Nothing waits to try again: a figure put back starts afresh.
    clearTimeout(this.#retry);
    this.#retry = 0;
    this.#awaiting = false;
    this.#quiet = false;
    this.#tries = 0;
    this.#reported = false;
    this.#restoring = false;
    this.#startPending = false;
    clearTimeout(this.#restoreTimer);
    // As a media element's `play()` does: what a load waits for isn't coming while it's out. A
    // figure put back still shows what was asked for.
    this.#letDown();
    this.#stage.classList.remove('live');
    // The controls stop listening, and an open menu stops following its bar. A figure put back
    // wires them again as it loads.
    this.#wiring.detach();
    this.#installed = false;
    if (this.#player) {
      this.#letGo(this.#player);
      this.#player = null;
      // A browser has only so many contexts live, and loses the oldest past that.
      if (this.#backend === 'Gl') this.#lose?.loseContext();
      else this.#canvas.getContext('webgpu')?.unconfigure();
      this.#lose = null;
    }
    // A canvas keeps its context for life, so a figure put back gets a new one.
    if (started) {
      const canvas = this.#makeCanvas();
      this.#canvas.replaceWith(canvas);
      this.#canvas = canvas;
      // And its poster back, until that one has drawn.
      this.#drawn = false;
      this.#wait();
    }
  }

  // ---- Sources ----

  /** Fetches the sources once the task that set them is done, so `src` and `sheets` set one
   * after the other, or set by a page's script just after the element is parsed, fetch once. */
  #queueFetch() {
    if (this.#fetching) return;
    this.#fetching = true;
    queueMicrotask(() => {
      this.#fetching = false;
      if (this.isConnected) this.#fetchSources();
    });
  }

  /** Fetches the sources again and loads them, as after a file changed. The figure on screen,
   * its time and its held params stay until the new one is compiled. */
  reload() {
    this.#fetched = null;
    this.#queueFetch();
  }

  async #fetchSources() {
    const chosen = this.#chosen();
    const compiled = chosen.getAttribute('compiled');
    if (compiled) {
      const key = JSON.stringify(['compiled', compiled]);
      if (key === this.#fetched) return;
      this.#fetched = key;
      if (this.#clock) this.#clock.id = this.#clockName();
      try {
        const url = new URL(compiled, document.baseURI);
        // The page may have started on it already (`ahead`, in host.js).
        let bytes = null;
        const early = await ahead(url.href);
        if (early) {
          try {
            bytes = new Uint8Array(await early.arrayBuffer());
          } catch {}
        }
        if (!bytes) {
          const response = await fetch(url);
          if (!response.ok) throw new Error(`${compiled}: ${response.status}`);
          bytes = new Uint8Array(await response.arrayBuffer());
        }
        await ready();
        if (key !== this.#fetched) return;
        this.loadCompiled(bytes);
      } catch (error) {
        this.#fail(error);
      }
      return;
    }
    const src = chosen.getAttribute('src') ?? this.getAttribute('src');
    if (!src) return;
    const sheets = (chosen.getAttribute('sheets') ?? this.getAttribute('sheets') ?? '').split(/\s+/).filter(Boolean);
    const key = JSON.stringify([src, sheets]);
    if (key === this.#fetched) return;
    this.#fetched = key;
    if (this.#clock) this.#clock.id = this.#clockName();
    try {
      const names = [src, ...sheets];
      const texts = await Promise.all(names.map(fetchText));
      const used = await gather(names, texts);
      if (key !== this.#fetched) return;
      const [doc, ...sheetTexts] = texts;
      this.load(doc, sheetTexts, used);
    } catch (error) {
      this.#fail(error);
    }
  }

  /** Compiles a figure from its `.pen` text and its sheets' texts, in order. A compile error is
   * thrown, with `line`, `col` and `sheet` saying where, and leaves the last figure on screen.
   * Before the GPU starts it's only checked, and shapes the element; it's drawn once the GPU is up.
   * Its shaders are compiled after, while the last figure stays on screen (`#compile`), and it
   * resolves once it's shown, with `true`, however long the GPU takes to start, or with `false`
   * when a figure asked for after it takes its place, or when it can't be made, which an `error`
   * says. Params held before keep their values if the new figure has them.
   *
   * `used` is what `gather` read: the files these texts `use`. Without it, a `use "file"` is an
   * error. An error in a used file says so in `file`, its name. */
  load(doc, sheets = [], used = {}) {
    const sources = { doc, sheets, names: used.names ?? [], files: used.files ?? {} };
    if (this.#player) this.#compile(sources);
    else if (isReady()) this.#shape(JSON.parse(figure_size(doc, sheets, sources.names, sources.files)));
    return this.#ask(sources);
  }

  /** Loads a figure a build compiled (`pencil build`, `pencil compile`), from its bytes. One that
   * another build of Pencil wrote is an error that says to compile it again, and leaves the last
   * figure, or the poster, on screen. It resolves as `load` does. */
  loadCompiled(bytes) {
    const sources = { compiled: bytes };
    if (this.#player) this.#compile(sources);
    else if (isReady()) this.#shape(JSON.parse(figure_size_compiled(bytes)));
    return this.#ask(sources);
  }

  /** Waits for these sources to be shown, in place of whatever load was waiting before. */
  #ask(sources) {
    this.#letDown();
    this.#wanted = sources;
    return new Promise((resolve) => (this.#promised = { sources, resolve }));
  }

  /** These sources were shown, or can't be: what was asked for is done with, and its load hears. */
  #settle(sources, shown) {
    if (this.#wanted === sources) this.#wanted = null;
    if (this.#promised?.sources !== sources) return;
    const { resolve } = this.#promised;
    this.#promised = null;
    resolve(shown);
  }

  /** The load waiting hears it wasn't shown, now, though what it asked for may be later. */
  #letDown() {
    const promised = this.#promised;
    this.#promised = null;
    promised?.resolve(false);
  }

  /**
   * Compiles sources for the player, which throws a compile error at once, and then waits for the
   * GPU to compile their shaders, while the figure on screen, or the poster, stays and draws on.
   * On WebGPU the browser compiles them off the thread that composites the page: made with
   * `createRenderPipeline`, every frame on the page would wait for them. Only the last figure
   * asked for is shown, and one that the GPU can't make is an `error`. One the GPU lost meanwhile
   * is compiled again on the next player. `again` is for the figure that drew, shown again.
   */
  #compile(sources, again = false) {
    const player = this.#player;
    const pending = sources.compiled
      ? player.prepare_compiled(sources.compiled)
      : player.prepare(sources.doc, sources.sheets, sources.names, sources.files);
    const ticket = ++this.#loads;
    // Started again after losing its GPU, the figure the page heard of is no news. One that was
    // still compiling is, as the first one is.
    const quiet = (this.#quiet || again) && sources === this.#announced;
    const current = () => player === this.#player && ticket === this.#loads;
    pending.then(
      (figure) => {
        if (!current()) {
          figure.free();
          return;
        }
        try {
          this.#show(player, figure, sources, quiet);
        } catch (error) {
          // A new player tries these sources again.
          if (this.#recoverable(error)) return this.#recover(error);
          this.#settle(sources, false);
          this.#fail(error);
        }
      },
      (error) => {
        if (!current()) return;
        if (this.#recoverable(error)) return this.#recover(error);
        // What failed is the new figure. The one on screen stays, if the player has one.
        const kept = this.#installed;
        this.#settle(sources, false);
        this.#fail(error, { fresh: true, kept });
        // A new player has nothing on it yet: the figure that drew before comes back, unless the
        // page asked for another as it heard.
        if (kept || !this.#sources || this.#sources === sources || !current()) return;
        try {
          this.#compile(this.#sources, true);
        } catch (error) {
          this.#fail(error);
        }
      },
    );
  }

  /** Puts a figure the player prepared on screen, and everything that follows from it. */
  #show(player, figure, sources, quiet) {
    player.install(figure);
    this.#installed = true;
    this.#sources = sources;
    // Its load hears before anything is dispatched, so a listener's own load can't take its place.
    this.#settle(sources, true);
    this.#stage.classList.add('live');
    const info = JSON.parse(player.info());
    this.#info = info;
    this.#driven = new Set(info.timeDriven);
    // Before its shape, which can draw a frame at once, with the params a reader holds.
    for (const [name, value] of this.#held) {
      if (info.params.some((p) => p.id === name)) player.set_param(name, value);
      else this.#held.delete(name);
    }
    this.#shape(info.size);
    this.#retime();
    this.#operable();
    this.#readouts = null;
    this.#controlsReady();
    this.#fresh = true;
    this.#invalidate();
    this.#sync();
    // Said, so a start again after this shows it without news.
    this.#announced = sources;
    if (!quiet) this.dispatchEvent(new Event('load'));
  }

  // ---- Controls ----

  /** What's in the controls slot: a `<pencil-controls>` by its shadow root, and a page's own
   * element as it is. */
  #controlsRoots() {
    return this.#controlsSlot
      .assignedElements()
      .map((el) => (el.localName === 'pencil-controls' && el.shadowRoot ? el.shadowRoot : el));
  }

  /** Listens to what's in the controls slot, and shows the figure in it, once there's a figure. */
  #wire() {
    this.#wiring.attach(this.#controlsRoots());
    if (this.#info) this.#wiring.enable();
  }

  /**
   * The figure has loaded: writes the default controls if the page asked for them and has none,
   * or writes them again if they were made for another kind of figure, as after a reader picks
   * another look, and turns them on. Controls a build wrote for this kind of figure are kept as
   * they are, so nothing moves.
   */
  #controlsReady() {
    const info = this.#info;
    if (!info) return;
    const asked = this.hasAttribute('controls');
    const slotted = this.querySelectorAll(':scope > [slot="controls"]');
    if (asked && slotted.length === 0 && hasControls(info)) {
      const made = document.createElement('pencil-controls');
      made.setAttribute('slot', 'controls');
      made.attachShadow({ mode: 'open' });
      this.#writeControls(made, info);
      this.append(made);
    }
    for (const host of this.querySelectorAll(':scope > pencil-controls[slot="controls"]')) {
      if (!asked) {
        // What a page put in shows, and the defaults don't. One the page wrote without a shadow
        // root of defaults, as the Astro component does without `controls`, is the page's alone.
        if (host.shadowRoot && host.dataset.shape !== 'page') this.#writeControls(host, null);
        host.hidden = host.children.length === 0;
        continue;
      }
      // A declarative shadow root that wasn't read, as in HTML a script put in the page, isn't
      // there: the element writes the defaults into one of its own.
      const unread = !host.shadowRoot || host.shadowRoot.childElementCount === 0;
      // Its template is left as a child, which isn't the page's own content.
      if (unread) for (const left of host.querySelectorAll(':scope > template[shadowrootmode]')) left.remove();
      if (!host.shadowRoot) host.attachShadow({ mode: 'open' });
      if (unread || host.dataset.shape !== shape(info)) this.#writeControls(host, info);
      // A figure with nothing to control, as another look can be, shows only what the page put in.
      host.hidden = !hasControls(info) && host.children.length === 0;
    }
    this.#wiring.attach(this.#controlsRoots());
    this.#wiring.enable();
  }

  /** Writes the defaults into a `<pencil-controls>`, as a build would for this figure as it stands,
   * or with no `info`, only what the page put in it. */
  #writeControls(host, info) {
    const root = host.shadowRoot;
    // A reader who was on a control is still on it afterwards, as one who picked a look with the
    // keyboard: the same control, found by what it's for, and a menu that was open is open still.
    const focused = root.activeElement ? identity(root.activeElement) : null;
    // An open menu opens again where it was, before the focus goes back into it, so the focus
    // doesn't scroll the page to wherever a menu not yet placed would be. The wiring places it
    // again once it's attached.
    const open = root.querySelector('[popover]:popover-open');
    const placed = open?.getAttribute('style');
    let html = '<div class="controls" part="controls"><div class="rest" part="rest"><slot></slot></div></div>';
    if (info) {
      let room = [];
      try {
        room = JSON.parse(this.#player.readout_room(this.#time));
      } catch {}
      const values = Object.fromEntries(info.params.map((p) => [p.id, this.value(p.id)]));
      const ranges = Object.fromEntries(info.params.map((p) => [p.id, this.range(p.id)]));
      const sized = { ...info, readouts: (info.readouts ?? []).map((r, i) => ({ ...r, room: room[i] })) };
      html = markup({
        info: sized,
        moment: { time: this.#time, values, ranges, readouts: this.readouts },
        paused: this.paused,
        extra: host.children.length > 0,
      });
    }
    const sheet = controlsStyles();
    if (sheet) {
      root.adoptedStyleSheets = [sheet];
      root.innerHTML = html;
    } else {
      root.innerHTML = `<style>${CONTROLS_CSS}</style>${html}`;
    }
    host.dataset.shape = info ? shape(info) : 'page';
    this.#wiring.forget();
    if (open) {
      const menu = root.querySelector('[popover]');
      if (placed) menu?.setAttribute('style', placed);
      try {
        menu?.showPopover();
      } catch {}
    }
    // Without scrolling: the control is where it was, and a menu's may be partly off the screen.
    if (focused) root.querySelector(focused)?.focus({ preventScroll: true });
  }

  /** What each readout says this frame, `{ id, text, words, math, width, height, laid }`, in the
   * order they're written: a readout is a label with no place, said beside the figure. Its layout
   * is in ems, from the left and middle of its line (`readoutHtml` in `controls.js` sets one). */
  get readouts() {
    if (!this.#player || !this.#info?.readouts?.length) return [];
    if (this.#readouts?.time !== this.#time) {
      let said = [];
      try {
        said = JSON.parse(this.#player.readouts(this.#time));
      } catch {}
      this.#readouts = { time: this.#time, said };
    }
    return this.#readouts.said;
  }

  /** Shapes the figure to its design size, so nothing moves as it loads. */
  #shape(size) {
    this.#size = size;
    this.#canvas.style.setProperty('--pencil-aspect', `${size[0]} / ${size[1]}`);
    this.#follow();
  }

  #clockName() {
    const src = this.getAttribute('src') ?? this.getAttribute('compiled');
    return `pencil ${this.id || (src ? src.split('/').pop() : 'figure')}`;
  }

  #fail(error, detail = {}) {
    this.dispatchEvent(new CustomEvent('error', { detail: { error, time: this.#time, fresh: this.#fresh, ...detail } }));
  }

  // ---- Time ----

  /** The figure's loop length in seconds: its `duration`, 10 s for one that says none, or
   * `Infinity` for one whose time runs on, `duration ∞`. */
  get duration() {
    if (this.#info?.endless) return Infinity;
    return this.#info?.duration ?? LOOP;
  }

  /** The time last drawn, in seconds. Setting it seeks, and hands every param time drives back
   * to time, as a reader setting any param hands back the params whose bindings read it. */
  get time() {
    return this.#time;
  }

  set time(seconds) {
    this.#tied = false;
    this.#seek(seconds);
    for (const name of [...this.#held.keys()]) if (this.#driven.has(name)) this.#release(name);
    this.#invalidate();
  }

  /** Whether the reader (or the page) has paused it. A figure that's offscreen or never reads
   * time doesn't run its clock either way. */
  get paused() {
    return this.#paused ?? true;
  }

  /** Plays from where it is. Each param time drives is handed back to time, carrying on from
   * where the reader left the last one they moved. */
  play() {
    this.#readouts = null;
    const moved = [...this.#held.keys()].filter((name) => this.#driven.has(name)).pop();
    if (moved && this.#player) {
      try {
        this.#seek(this.#player.time_for(moved, this.#held.get(moved)));
      } catch {}
    }
    for (const name of [...this.#held.keys()]) if (this.#driven.has(name)) this.#release(name);
    const was = this.#paused;
    this.#paused = false;
    this.#sync();
    this.#invalidate();
    this.#wiring.paintPlay();
    if (was !== false) this.dispatchEvent(new Event('play'));
  }

  pause() {
    const was = this.#paused;
    this.#paused = true;
    this.#tied = false;
    this.#sync();
    this.#wiring.paintPlay();
    if (was !== true) this.dispatchEvent(new Event('pause'));
  }

  get playbackRate() {
    return this.#rate;
  }

  set playbackRate(rate) {
    this.#rate = rate;
    if (this.#clock) this.#clock.playbackRate = rate;
  }

  /** The `Animation` that keeps the figure's time. Read it, but play, pause and seek through
   * the element, which knows when to draw. */
  get clock() {
    return this.#clock;
  }

  #clockTime() {
    const clock = this.#clock;
    if (!clock) return 0;
    // A clock that runs on has one pass that never ends, whose progress stays 0, as an
    // animation's `duration: Infinity` does.
    if (!Number.isFinite(this.duration)) return (clock.currentTime ?? 0) / 1000;
    return (clock.effect.getComputedTiming().progress ?? 0) * this.duration;
  }

  /** `start-time`: when, in seconds since the page opened, the figure's time is 0. */
  #startTime() {
    const start = Number(this.getAttribute('start-time'));
    return Number.isFinite(start) ? start : 0;
  }

  #seek(seconds) {
    this.#time = Math.min(Math.max(0, seconds), this.duration);
    if (this.#clock) this.#clock.currentTime = this.#time * 1000;
  }

  /** Follows a new figure's duration, keeping the time where it is. */
  #retime() {
    if (!this.#clock) return;
    const time = this.#clock.playState === 'running' ? this.#clockTime() : this.#time;
    this.#clock.effect.updateTiming({ duration: this.duration * 1000 });
    this.#seek(time > this.duration ? time % this.duration : time);
  }

  /** Runs the clock when the figure is playing, near the viewport and reads time, and stops it
   * otherwise. */
  #sync() {
    const clock = this.#clock;
    if (!clock) return;
    const run = this.#paused === false && this.#visible && this.#installed && !!this.#info?.usesTime;
    const running = clock.playState === 'running';
    if (run && !running) {
      if (this.#tied) {
        // The page's clock, as an animation's `startTime` on the document's timeline: wherever
        // the figure was, its time is how long the page has been open, less the start.
        clock.play();
        clock.startTime = this.#startTime() * 1000;
      } else {
        clock.currentTime = this.#time * 1000;
        clock.play();
      }
      this.#schedule();
    } else if (!run && running) {
      this.#time = this.#clockTime();
      clock.pause();
    }
  }

  // ---- Beats ----

  /** The figure's `beat` this frame. Setting it seeks time when the beat follows time, so the
   * two can't come apart, and otherwise holds the param. */
  get beat() {
    return this.value('beat');
  }

  set beat(target) {
    const param = this.#info?.params.find((p) => p.id === 'beat');
    if (!param) return;
    target = Math.min(Math.max(param.min, target), param.max);
    if (!this.#driven.has('beat')) {
      this.hold('beat', target);
      return;
    }
    // A player started again has no figure to find a beat's time in until it's in.
    if (!this.#installed) return;
    // A beat that follows time is taken to only count up, so the first moment it reaches the
    // target is found by halving. Sampling, as `time_for` does, lands just short of it.
    // A clock that runs on plays its beats once, well within an hour.
    let [lo, hi] = [0, Number.isFinite(this.duration) ? this.duration : 3600];
    for (let k = 0; k < 40; k++) {
      const mid = (lo + hi) / 2;
      if (this.#valueAt('beat', mid) >= target - 1e-9) hi = mid;
      else lo = mid;
    }
    this.time = hi;
  }

  /** Steps a beat forward or back, pausing, as a reader stepping through does. */
  step(by) {
    const beat = this.beat;
    if (!Number.isFinite(beat)) return;
    this.pause();
    this.beat = by > 0 ? Math.floor(beat + 1e-6) + by : Math.ceil(beat - 1e-6) + by;
  }

  /**
   * Presses one of the figure's actions, by its name, as its button does: sets its params, each
   * worked out from the figure as it stands, holds them, and says `input`. Returns the params it
   * set, none for a name that isn't an action's or before the figure has loaded.
   */
  act(name) {
    if (!this.#player) return [];
    const names = [...this.#player.act(this.#time, String(name))];
    this.#moved(names);
    return names;
  }

  // ---- Params ----

  /** A binding's value at a time (now, by default), or NaN if it doesn't exist then. */
  value(name, time = this.#time) {
    return this.#valueAt(name, time);
  }

  #valueAt(name, time) {
    if (!this.#player || !this.#info) return NaN;
    try {
      return this.#player.value(name, time);
    } catch {
      return NaN;
    }
  }

  /**
   * A param's range this frame, as `[min, max]`. An end that follows other params, as the `q` of
   * `0..q` does, moves with them, and the figure keeps the param inside it. `info.params` gives
   * the widest each range gets, as `min` and `max`, and the params that move it, as `follows`,
   * so a control only has to ask again for a param that follows something.
   */
  range(name, time = this.#time) {
    const param = this.#info?.params.find((p) => p.id === name);
    if (!param) return [NaN, NaN];
    if (!param.follows?.length || !this.#player) return [param.min, param.max];
    try {
      return Array.from(this.#player.range(name, time));
    } catch {
      return [param.min, param.max];
    }
  }

  /** Takes a param over from its binding, at this value, as a reader setting it does, until it's
   * released, the figure plays, or a param its binding reads is set. */
  hold(name, value) {
    this.#hold([[name, value]]);
  }

  /** Holds params together: none of them hands another back. */
  #hold(pairs) {
    this.#readouts = null;
    this.#reclaim(pairs.map(([name]) => name));
    for (const [name, value] of pairs) {
      this.#held.delete(name);
      this.#held.set(name, value);
      this.#player?.set_param(name, value);
    }
    this.#invalidate();
  }

  /**
   * A param with a binding has two drivers, its binding and the reader, and the reader's last
   * action picks. So when a reader sets params, every other held param whose binding reads one
   * of them (`reads`, in `info.params`, which the core works out) goes back to its binding, as
   * θ in Bounds goes back to closing the flower when q or the case is set. Before a figure is
   * loaded nothing is known of its bindings, so holds made then are all kept.
   */
  #reclaim(names) {
    const params = this.#info?.params;
    if (!params) return;
    for (const name of [...this.#held.keys()]) {
      if (names.includes(name)) continue;
      const reads = params.find((p) => p.id === name)?.reads ?? [];
      if (reads.some((read) => names.includes(read))) this.#release(name);
    }
  }

  /** Hands a param back to its binding, or every param with no name. */
  release(name) {
    for (const each of name === undefined ? [...this.#held.keys()] : [name]) this.#release(each);
    this.#invalidate();
  }

  #release(name) {
    this.#held.delete(name);
    this.#player?.release_param(name);
  }

  /** The params a reader or the page holds, by name. */
  get held() {
    return new Map(this.#held);
  }

  /** Every param's value this frame, by name. Setting holds each one given, together. */
  get params() {
    return Object.fromEntries((this.#info?.params ?? []).map((p) => [p.id, this.value(p.id)]));
  }

  set params(values) {
    this.#hold(Object.entries(values));
  }

  /** The figure's design size, `[width, height]` in design pixels, from its sheets. */
  get designSize() {
    return this.#size;
  }

  /** What the figure says of itself: its size, duration, beats, params, which bindings time
   * drives (`timeDriven`), and whether anything reads time (`usesTime`). */
  get info() {
    return this.#info;
  }

  /** The named colors the figure's sheets define, by name, so the page around it can match:
   * `{ paper_color: 'rgb(…)', … }`. Empty until the figure has loaded. */
  get colors() {
    return this.#info?.colors ?? {};
  }

  /** The WASM host, for measuring and debugging. */
  get player() {
    return this.#player;
  }

  get backend() {
    return this.#player?.backend ?? null;
  }

  // ---- Handles: a drag sets its param through the figure's own inverse ----

  #device(e) {
    const box = this.#canvas.getBoundingClientRect();
    return [(e.clientX - box.left) * (this.#canvas.width / box.width), (e.clientY - box.top) * (this.#canvas.height / box.height)];
  }

  #pointerDown = (e) => {
    // One pointer drags at a time, and only with the main button.
    if (!this.#installed || !e.isPrimary || e.button !== 0) return;
    const [x, y] = this.#device(e);
    try {
      if (!this.#player.grab(this.#time, x, y, REACH * (window.devicePixelRatio || 1))) return;
      this.pause();
      this.#stage.setPointerCapture(e.pointerId);
      this.#stage.style.cursor = 'grabbing';
      // The keys carry on from where the pointer leaves it.
      this.#handles[this.#player.grabbed()]?.focus({ preventScroll: true });
      this.#drag(x, y);
    } catch {}
  };

  #pointerMove = (e) => {
    if (!this.#installed) return;
    const [x, y] = this.#device(e);
    try {
      if (!this.#stage.hasPointerCapture(e.pointerId)) {
        this.#stage.style.cursor = this.#player.grab(this.#time, x, y, REACH * (window.devicePixelRatio || 1)) ? 'grab' : '';
        this.#player.release();
        return;
      }
      this.#drag(x, y);
    } catch {}
  };

  #pointerEnd = (e) => {
    if (!this.#stage.hasPointerCapture(e.pointerId)) return;
    this.#stage.releasePointerCapture(e.pointerId);
    this.#player?.release();
    this.#stage.style.cursor = '';
  };

  #drag(x, y) {
    this.#moved(this.#player.drag(this.#time, x, y));
  }

  /**
   * A handle set these params in the player, one or two: hold them here too, draw, and tell the
   * page. Two are held together, so neither hands the other back.
   */
  #moved(names) {
    if (!names?.length) return;
    const values = Object.fromEntries(names.map((name) => [name, this.#player.value(name, this.#time)]));
    this.#reclaim(names);
    for (const name of names) {
      this.#held.delete(name);
      this.#held.set(name, values[name]);
    }
    this.#invalidate();
    const [name] = names;
    this.dispatchEvent(new CustomEvent('input', { bubbles: true, detail: { name, value: values[name], values } }));
  }

  // ---- Keys: every handle can be tabbed to and moved, and beats stepped ----

  /** Whether the figure has beats to step through. */
  #steps() {
    const info = this.#info;
    return !!info && info.beats.length > 0 && info.params.some((p) => p.id === 'beat');
  }

  /**
   * Makes what a reader can do with the figure reachable without a pointer, once it's known.
   * Each handle gets something to focus, named for its mark, that says its param's value as a
   * slider does. One that sets two params is a 2D slider, as React Aria's color area calls its
   * own, and says both. A figure with beats becomes a tab stop itself, unless the page has said
   * where it is in the tab order, and a figure with either is a group, so its name is read. One
   * with neither is an image.
   */
  #operable() {
    const handles = this.#info.handles ?? [];
    const key = JSON.stringify(handles);
    if (this.#handleLayer.dataset.for !== key) {
      this.#handleLayer.dataset.for = key;
      this.#handles = handles.map((handle, index) => {
        const el = document.createElement('div');
        el.className = handle.view ? 'handle view' : 'handle';
        el.setAttribute('part', handle.view ? 'handle view' : 'handle');
        el.setAttribute('role', 'slider');
        el.setAttribute('aria-label', handle.mark);
        if (handle.params.length > 1) el.setAttribute('aria-roledescription', '2D slider');
        el.tabIndex = 0;
        el.hidden = true;
        el.addEventListener('keydown', (e) => this.#handleKey(e, index));
        return el;
      });
      // A view's handle is its panel, and goes under the marks' own.
      const views = this.#handles.filter((el) => el.classList.contains('view'));
      this.#handleLayer.replaceChildren(...views, ...this.#handles.filter((el) => !views.includes(el)));
    }
    const steps = this.#steps();
    if (steps && !this.hasAttribute('tabindex')) {
      this.tabIndex = 0;
      this.#tabbable = true;
    } else if (!steps && this.#tabbable) {
      this.removeAttribute('tabindex');
      this.#tabbable = false;
    }
    // One a reader only looks at is an image, when the page has named it.
    const named = this.hasAttribute('aria-label') || this.hasAttribute('aria-labelledby');
    if (this.#internals) this.#internals.role = steps || handles.length ? 'group' : named ? 'img' : null;
  }

  /** Puts each handle's focus where its mark is, and says its value, after a frame is drawn. */
  #placeHandles() {
    if (!this.#handles.length) return;
    let places;
    try {
      places = this.#player.handle_places(this.#time);
    } catch {
      return;
    }
    const scale = this.#canvas.clientWidth / this.#canvas.width;
    const [width, height] = [this.#canvas.clientWidth, this.#canvas.clientHeight];
    const panels = this.#info.panels ?? [];
    this.#handles.forEach((el, i) => {
      const [x, y] = [places[2 * i] * scale, places[2 * i + 1] * scale];
      const there = Number.isFinite(x) && Number.isFinite(y);
      if (el.hidden === there) el.hidden = !there;
      if (!there) return;
      if (this.#info.handles[i].view) {
        // The view's handle covers its panel.
        const [px, py, pw, ph] = panels[this.#info.handles[i].panel]?.rect ?? [0, 0, 1, 1];
        const box = `translate(${(px * width).toFixed(2)}px, ${(py * height).toFixed(2)}px)`;
        if (el.style.transform !== box) {
          el.style.transform = box;
          el.style.width = `${(pw * width).toFixed(2)}px`;
          el.style.height = `${(ph * height).toFixed(2)}px`;
        }
      } else {
        const moved = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px)`;
        if (el.style.transform !== moved) el.style.transform = moved;
      }
      // A handle can't be grabbed outside its panel, so its reach stops there, and a touch past
      // it scrolls the page. The figure's own edge already stops it.
      if (panels.length > 1 && !this.#info.handles[i].view) {
        const [px, py, pw, ph] = panels[this.#info.handles[i].panel]?.rect ?? [0, 0, 1, 1];
        const cut = [py * height - (y - REACH), x + REACH - (px + pw) * width, y + REACH - (py + ph) * height, px * width - (x - REACH)];
        const reach = cut.some((c) => c > 0) ? `inset(${cut.map((c) => `${Math.max(0, c).toFixed(1)}px`).join(' ')})` : 'none';
        if (el.style.getPropertyValue('--reach') !== reach) el.style.setProperty('--reach', reach);
      }
      // A slider has one number, so a handle that sets two gives its first as the number, and
      // says both in its text, which is what a screen reader reads.
      const params = this.#info.handles[i].params;
      const values = params.map((param) => this.#valueAt(param, this.#time));
      const [min, max] = this.range(params[0]);
      const said = [min, max, ...values].join(' ');
      if (el.dataset.said === said) return;
      el.dataset.said = said;
      el.setAttribute('aria-valuemin', String(min));
      el.setAttribute('aria-valuemax', String(max));
      el.setAttribute('aria-valuenow', String(values[0]));
      el.setAttribute('aria-valuetext', params.map((param, k) => `${param} = ${this.#format(param, values[k])}`).join(', '));
    });
  }

  /** A param's value as text: as many decimals as its step has, or three. */
  #format(name, value) {
    const step = this.#info?.params.find((p) => p.id === name)?.step;
    if (step != null) return value.toFixed((String(step).split('.')[1] ?? '').length);
    return String(Number(value.toFixed(3)));
  }

  /**
   * A key on a focused handle. An arrow moves it that way on the page, a hundredth of the
   * figure's shorter side, or a tenth with Shift, through the handle's own inverses, as a drag
   * that far would. A param with steps goes to its next one that way. On a handle that sets one
   * param, Home and End take it to the ends of its range, and Page Up and Page Down move it a
   * tenth of the range. A handle that sets two has no one range to go to the end of, so those
   * keys are the long moves on the page, as in a 2D slider: Home and End left and right, Page
   * Up and Page Down up and down, as far as Shift and an arrow.
   */
  #handleKey(e, index) {
    if (!this.#installed || e.altKey || e.ctrlKey || e.metaKey) return;
    const params = this.#info.handles[index].params;
    const [param] = params;
    const long = params.length > 1 && { Home: [-1, 0], End: [1, 0], PageUp: [0, -1], PageDown: [0, 1] }[e.key];
    const way = long || { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    try {
      if (way) {
        const { width, height } = this.#canvas;
        const step = Math.max(Math.min(width, height) / 100, 2 * (window.devicePixelRatio || 1)) * (e.shiftKey || long ? 10 : 1);
        this.pause();
        this.#moved(this.#player.nudge(this.#time, index, way[0] * step, way[1] * step));
      } else if (['Home', 'End', 'PageUp', 'PageDown'].includes(e.key)) {
        const [min, max] = this.range(param);
        const now = this.#valueAt(param, this.#time);
        const to = { Home: min, End: max, PageUp: now + (max - min) / 10, PageDown: now - (max - min) / 10 }[e.key];
        this.pause();
        this.#player.set_param(param, to);
        this.#moved([param]);
      } else {
        return;
      }
    } catch {
      return;
    }
    // The key is the handle's: the page doesn't scroll, and the figure doesn't step a beat.
    e.preventDefault();
    e.stopPropagation();
  }

  /** A key on the figure itself: ← and → step its beats, and Home and End go to the first and
   * last. What it came to is said for a screen reader, with the beat's caption. */
  #key = (e) => {
    // Keys in the controls are theirs: an arrow on a slider moves the slider.
    if (e.target !== this) return;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !this.#installed || !this.#steps()) return;
    const range = this.#info.params.find((p) => p.id === 'beat');
    if (e.key === 'ArrowRight') this.step(1);
    else if (e.key === 'ArrowLeft') this.step(-1);
    else if (e.key === 'Home' || e.key === 'End') {
      this.pause();
      this.beat = e.key === 'Home' ? range.min : range.max;
    } else return;
    e.preventDefault();
    const beats = this.#info.beats;
    const beat = this.beat;
    // Beats with lengths count the ones done, from 0. Ones without say which it's on.
    const timed = (this.#info.beatLengths?.length ?? 0) > 0;
    const n = Math.round(timed ? beat : beat + 1);
    const caption = beats[n - 1] ?? '';
    // Controls that say each new beat say this one, and a beat is said once.
    if (this.#wiring.speaks) return;
    this.#said.textContent = n < 1 ? 'Start' : `Step ${n} of ${beats.length}${caption ? `: ${caption}` : ''}`;
  };

  // ---- Drawing ----

  #invalidate() {
    this.#dirty = true;
    this.#schedule();
  }

  #schedule() {
    if (this.#raf || !this.#player || !this.isConnected) return;
    this.#raf = requestAnimationFrame(this.#frame);
  }

  /** One frame: read the clock if it runs, draw if anything changed, and move label springs.
   * Another frame is asked for only while the clock runs or a label is still settling. */
  #frame = (now) => {
    this.#raf = 0;
    // Springs coming out of a rest take one frame's step, not the whole time since the last.
    if (this.#idle) this.#layer.last = now - 1000 / 60;
    const running = this.#clock?.playState === 'running';
    if (running) {
      this.#time = this.#clockTime();
      this.#dirty = true;
    }
    if (this.#dirty) this.#paint();
    const settling = this.#layer.tick(now);
    this.#idle = !running && !settling;
    if (!this.#idle) this.#schedule();
  };

  #paint() {
    this.#dirty = false;
    // A player started again keeps the figure's info, and has nothing to draw until it's in.
    if (!this.#player || !this.#info || !this.#installed) return;
    const fresh = this.#fresh;
    this.#fresh = false;
    // Zooming or moving to another screen changes it, so it's read each frame.
    const dpr = window.devicePixelRatio || 1;
    this.#layer.dpr = dpr;
    try {
      this.#layer.update(JSON.parse(this.#player.draw(this.#time, dpr)));
    } catch (error) {
      if (this.#recoverable(error)) {
        this.#recover(error);
        return;
      }
      this.pause();
      this.dispatchEvent(new CustomEvent('error', { detail: { error, time: this.#time, fresh } }));
      return;
    }
    if (!this.#drawn) {
      this.#drawn = true;
      this.#wait();
    }
    this.#healthy = true;
    this.#placeHandles();
    this.#readouts = null;
    this.#wiring.read();
    if (this.#reported) {
      this.#reported = false;
      this.dispatchEvent(new Event('recover'));
    }
    this.dispatchEvent(new CustomEvent('draw', { detail: { time: this.#time, fresh } }));
  }

  /** An `em` is the page's text size where the figure is, so its labels match the text around
   * it at any size it's drawn. */
  #setEm() {
    const em = parseFloat(getComputedStyle(this.#canvas).fontSize);
    const changed = em !== this.#emPx;
    this.#emPx = em;
    this.#player?.set_em(em);
    return changed;
  }

  /** Keeps the canvas's pixels matched to its laid-out size. A new size clears the canvas, and
   * this runs after the frame's drawing and before it's shown, so it draws at once. */
  #follow() {
    if (!this.#player) {
      match(this.#canvas);
      return;
    }
    const [width, height] = [this.#canvas.width, this.#canvas.height];
    let em;
    try {
      this.#player.resize(...match(this.#canvas));
      em = this.#setEm();
    } catch (error) {
      if (!this.#recoverable(error)) throw error;
      this.#recover(error);
      return;
    }
    if (em || this.#canvas.width !== width || this.#canvas.height !== height) {
      this.#paint();
      this.dispatchEvent(new CustomEvent('resize', { detail: { em: this.#emPx } }));
    }
  }
}

customElements.define('pencil-figure', PencilFigure);
