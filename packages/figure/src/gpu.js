// The GPU under a figure: one player on one canvas, started when the figure is near the viewport,
// started again when the browser loses its device or context, and let go when the figure leaves
// the page. `<pencil-figure>` asks it to `start()`, tells it what it sees (`lost`, `drew`,
// `shown`, `stop`), and hears back through a `GpuHost`.
//
// It is in one state at a time:
//
//   off       no player, and nothing on its way
//   starting  waiting for the core, the fonts, a context being brought back, and then the device
//   up        a player that can draw
//   waiting   lost, and waiting to start again
//   gaveUp    lost, and out of tries until the page is shown again or the figure is seen again
//
//   off ──start──▶ starting ──▶ up ──lost──▶ waiting ──▶ starting …
//                                      └─ out of tries ─▶ gaveUp ──shown, start──▶ starting
//
// `starting` and `waiting` each hold an `AbortController`, their scope. Entering any state aborts
// the scope of the one before, so what was on its way stops at its next `await` and can't finish
// into a state that has moved on. `stop()` is the same abort, with the player let go.
//
// It tries at once, after a second and after five (`RETRIES`), and then gives up. A start that
// fails while trying again counts as another loss. A figure that has drawn for a while since it
// started (`SETTLED`), or that the reader has come back to, has its tries back.
//
// A WebGL2 canvas keeps its context for life, and a browser counts a canvas's context against its
// cap until the canvas is collected, which WebKit can leave for a long while. So a lost WebGL2
// context is brought back on the same canvas for the next player, beside the wait and not after
// it, and a start waits for it. One that isn't back in two seconds gets a new canvas, as a WebGPU
// canvas always does.
import { Player, let_go, ready } from './host.js';
import { fonts } from './labels.js';
import { match } from './fit.js';

/** How long a figure has to draw after starting before a loss counts as a new one. */
const SETTLED = 30_000;
/** When a figure that has lost its GPU tries again: at once, then after a moment for a GPU
 * process that's restarting, then a little longer. After those it gives up. */
const RETRIES = [0, 1000, 5000];
/** How long a WebGL2 context has to come back before its canvas is given up on. */
const RESTORE = 2000;

/**
 * What the GPU asks of the figure, and tells it.
 * @typedef {object} GpuHost
 * @property {() => HTMLCanvasElement} newCanvas Puts a new canvas in place of the one before, and
 *   returns it: a canvas keeps its context for life.
 * @property {() => boolean} gl Whether to skip WebGPU.
 * @property {() => boolean} near Whether the figure is near the viewport, so it's worth starting.
 * @property {(player: Player, again: boolean) => void} up A player is up, with nothing on it yet.
 *   `again` when it's a start after a loss, so what it shows first is no news.
 * @property {() => void} down The player is gone: nothing can draw until `up`.
 * @property {(error: unknown) => void} failed The first start failed. The next `start()` tries afresh.
 * @property {(error: unknown) => void} gaveUp Lost, and out of tries.
 */

/**
 * A player that's up, and what's needed to let go of it even after it has trapped, when it can't
 * say its own number or backend.
 * @typedef {object} Up
 * @property {'up'} kind
 * @property {Player} player
 * @property {number} id
 * @property {string} backend `Gl` for WebGL2.
 * @property {WEBGL_lose_context | null} lose The canvas's way to lose and restore its context,
 *   which a lost context doesn't give.
 * @property {boolean} healthy Whether it has drawn since it started.
 */

/**
 * @typedef {{ kind: 'off' }
 *   | { kind: 'starting', scope: AbortController }
 *   | Up
 *   | { kind: 'waiting', scope: AbortController }
 *   | { kind: 'gaveUp', error: unknown }} GpuState
 */

/**
 * Resolves after `ms`, or rejects with the signal's reason if it's aborted first.
 * @param {number} ms
 * @param {AbortSignal} signal
 * @returns {Promise<void>}
 */
const sleep = (ms, signal) =>
  new Promise((resolve, reject) => {
    if (signal.aborted) {
      reject(signal.reason);
      return;
    }
    const stop = () => {
      clearTimeout(timer);
      reject(signal.reason);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', stop);
      resolve();
    }, ms);
    signal.addEventListener('abort', stop, { once: true });
  });

/**
 * What an error says, if it says anything.
 * @param {unknown} error
 */
const messageOf = (error) =>
  typeof error === 'object' && error !== null && 'message' in error ? String(error.message ?? '') : '';

/**
 * A canvas's WebGPU context, if it has one. The DOM's types don't have it yet.
 * @param {HTMLCanvasElement} canvas
 */
const webgpu = (canvas) =>
  /** @type {{ unconfigure(): void } | null} */ (/** @type {unknown} */ (canvas.getContext('webgpu')));

export class Gpu {
  /** @type {GpuHost} */
  #host;
  /** @type {HTMLCanvasElement} */
  #canvas;
  /** @type {GpuState} */
  #state = { kind: 'off' };
  /** How many times it has been lost since it last settled. */
  #tries = 0;
  /** When the last start began, by `performance.now()`. */
  #since = 0;
  /** A WebGL2 context on its way back, which a start waits for. It never rejects.
   * @type {Promise<void> | null} */
  #context = null;
  /** The scope of bringing that context back.
   * @type {AbortController | null} */
  #restoring = null;

  /**
   * @param {GpuHost} host
   * @param {HTMLCanvasElement} canvas The canvas the figure starts with.
   */
  constructor(host, canvas) {
    this.#host = host;
    this.#canvas = canvas;
    this.#adopt(canvas);
  }

  /** Which state it's in: `off`, `starting`, `up`, `waiting` or `gaveUp`. */
  get state() {
    return this.#state.kind;
  }

  /** The player, while it's up. */
  get player() {
    return this.#state.kind === 'up' ? this.#state.player : null;
  }

  /** Starts the GPU, unless it's up or already starting. A start while it waits to try again, or
   * after it gave up, tries now. */
  start() {
    if (this.#state.kind === 'up' || this.#state.kind === 'starting') return;
    void this.#begin();
  }

  /**
   * Whether a draw failed on the GPU's side, which a new player gets past: a trap inside the
   * WASM (`unreachable`), after which that player can't be used again ("recursive use of an
   * object"), a lost device or context, or no texture to draw into, as when a draw comes before
   * the word that the device is lost. A GPU error on a device that isn't lost is the figure's,
   * and is said at once, as any other. A trap can be the core's too: that one fails each time
   * it's tried, and is said once the tries are done.
   * @param {unknown} error
   */
  recoverable(error) {
    if (error instanceof WebAssembly.RuntimeError) return true;
    const message = messageOf(error);
    if (/recursive use of an object|^GPU (device lost|context lost|surface)/.test(message)) return true;
    if (!message.startsWith('GPU error:')) return false;
    try {
      return this.player?.lost ?? false;
    } catch {
      return true;
    }
  }

  /**
   * The GPU went away under the figure, or a draw failed on its side: lets go of the player and
   * starts again, at once, then after a second and after five, and then gives up.
   * @param {unknown} error
   */
  lost(error) {
    const was = this.#state;
    if (was.kind === 'up' && was.healthy && performance.now() - this.#since > SETTLED) this.#tries = 0;
    this.#tries += 1;
    this.#drop();
    const wait = RETRIES[this.#tries - 1];
    if (wait === undefined) {
      this.#enter({ kind: 'gaveUp', error });
      this.#host.gaveUp(error);
    } else if (wait === 0) {
      this.#restart();
    } else {
      void this.#retry(wait);
    }
  }

  /** The player drew a frame. */
  drew() {
    if (this.#state.kind === 'up') this.#state.healthy = true;
  }

  /** The page was seen again, or brought back from the back/forward cache: one that gave up has
   * one more try, and one that's drawing has its tries back. */
  shown() {
    const state = this.#state;
    if (state.kind === 'gaveUp') {
      // One more try, which gives up again if it fails.
      this.#tries = RETRIES.length;
      this.#restart();
    } else if (state.kind === 'up' && state.healthy) {
      this.#tries = 0;
    }
  }

  /**
   * Lets go of the GPU, as when the figure leaves the page: nothing waits to try again, and a
   * figure put back starts afresh. Returns whether it had started, in which case the canvas is a
   * new one.
   */
  stop() {
    const was = this.#state;
    const started = was.kind === 'up' || was.kind === 'starting' || this.#restoring !== null;
    this.#enter({ kind: 'off' });
    this.#tries = 0;
    this.#restoring?.abort();
    this.#restoring = null;
    this.#context = null;
    if (was.kind === 'up') {
      this.#letGo(was);
      // A browser has only so many contexts live, and loses the oldest past that.
      if (was.backend === 'Gl') was.lose?.loseContext();
      else webgpu(this.#canvas)?.unconfigure();
    }
    if (started) this.#fresh();
    return started;
  }

  /**
   * Moves to a state, and aborts what the one before had on its way.
   * @param {GpuState} next
   */
  #enter(next) {
    const was = this.#state;
    this.#state = next;
    if (was.kind === 'starting' || was.kind === 'waiting') was.scope.abort();
  }

  /** One start: the core and the text faces, so labels are measured and first drawn in the fonts
   * the poster has, then a device and a player on the canvas. */
  async #begin() {
    const scope = new AbortController();
    const { signal } = scope;
    const again = this.#tries > 0;
    this.#enter({ kind: 'starting', scope });
    this.#since = performance.now();
    try {
      if (this.#context) {
        await this.#context;
        signal.throwIfAborted();
        if (!this.#host.near()) {
          this.#enter({ kind: 'off' });
          return;
        }
      }
      await Promise.all([ready(), fonts]);
      signal.throwIfAborted();
      const canvas = this.#canvas;
      match(canvas);
      const player = await Player.create(canvas, this.#host.gl());
      if (signal.aborted) {
        player.destroy();
        return;
      }
      const lose = player.backend === 'Gl' ? (canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context') ?? null) : null;
      this.#enter({ kind: 'up', player, id: player.id, backend: player.backend, lose, healthy: false });
      // A browser loses a GPU device after sleep or when its GPU process restarts, and says so.
      player.on_lost(() => {
        if (this.player === player) this.lost(new Error('GPU device lost'));
      });
      this.#host.up(player, again);
    } catch (error) {
      if (signal.aborted) return;
      if (again) {
        // Starting again can fail while the browser's GPU is still coming back.
        this.lost(error);
      } else {
        if (this.#state.kind === 'starting') this.#enter({ kind: 'off' });
        this.#host.failed(error);
      }
    }
  }

  /**
   * Waits, and then starts again.
   * @param {number} wait
   */
  async #retry(wait) {
    const scope = new AbortController();
    this.#enter({ kind: 'waiting', scope });
    try {
      await sleep(wait, scope.signal);
    } catch {
      return;
    }
    this.#restart();
  }

  /** Starts again if the figure is near, and otherwise leaves it for when it's seen. */
  #restart() {
    if (this.#host.near()) void this.#begin();
    else this.#enter({ kind: 'off' });
  }

  /** Lets go of the player, if there is one, and of what was on its way. A WebGL2 canvas keeps
   * its context, lost and brought back for the next player, and a WebGPU one gets a new canvas. */
  #drop() {
    const was = this.#state;
    this.#enter({ kind: 'off' });
    this.#host.down();
    if (was.kind !== 'up') return;
    this.#letGo(was);
    const gl = was.backend === 'Gl' ? this.#canvas.getContext('webgl2') : null;
    if (gl && was.lose) this.#context = this.#bringBack(this.#canvas, gl, was.lose);
    else this.#fresh();
  }

  /**
   * Lets go of a player, even one that trapped, which can't be borrowed again: its device is let
   * go of by its number.
   * @param {Up} up
   */
  #letGo(up) {
    try {
      up.player.destroy();
    } catch {
      let_go(up.id);
    }
  }

  /**
   * Loses a WebGL2 context, if it isn't lost already, and brings it back, for the next player.
   * One that isn't back in two seconds is given up on, for a new canvas.
   * @param {HTMLCanvasElement} canvas
   * @param {WebGL2RenderingContext} gl
   * @param {WEBGL_lose_context} lose
   */
  async #bringBack(canvas, gl, lose) {
    const scope = new AbortController();
    const { signal } = scope;
    this.#restoring = scope;
    try {
      // Only a loss whose event was cancelled can be restored, and only once that event is done.
      const back = () =>
        setTimeout(() => {
          if (!signal.aborted) lose.restoreContext();
        }, 0);
      canvas.addEventListener('webglcontextlost', back, { signal });
      /** @type {Promise<boolean>} */
      const restored = new Promise((resolve) => {
        canvas.addEventListener('webglcontextrestored', () => resolve(false), { once: true, signal });
      });
      if (gl.isContextLost()) back();
      else lose.loseContext();
      const late = await Promise.race([restored, sleep(RESTORE, signal).then(() => true)]);
      if (late) this.#fresh();
    } catch {
      // Stopped, by `stop()`, which puts in a canvas of its own.
    } finally {
      scope.abort();
      if (this.#restoring === scope) {
        this.#restoring = null;
        this.#context = null;
      }
    }
  }

  /** A new canvas in place of the old one. */
  #fresh() {
    this.#canvas = this.#host.newCanvas();
    this.#adopt(this.#canvas);
  }

  /**
   * Listens for a canvas losing its WebGL context, after which drawing on carries on drawing
   * nothing. The loss is always cancelled, so the context can be brought back.
   * @param {HTMLCanvasElement} canvas
   */
  #adopt(canvas) {
    canvas.addEventListener('webglcontextlost', (e) => {
      e.preventDefault();
      if (canvas === this.#canvas && this.#state.kind === 'up') this.lost(new Error('GPU context lost'));
    });
  }
}
