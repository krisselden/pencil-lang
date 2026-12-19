// The GPU under a figure: one player on one canvas, started when the figure is near the viewport,
// started again when the browser loses its device or context, and let go when the figure leaves
// the page. `<pencil-figure>` asks it to `start()`, tells it what it sees (`lost`, `drew`,
// `shown`, `stop`), and hears back through a `GpuHost`.
//
// Its lifetimes are scopes (`scope.js`), one inside the other:
//
//   life       from the first `start()` to `stop()`. `#run` is its one loop, and everything else
//              is inside it, so `stop()` ends everything by ending this.
//     try      one pass of the loop: a start, and the player it made for as long as it draws.
//              It ends when the player is lost, and the player is let go of as it ends.
//     pause    the wait before the next try, which a `start()` cuts short.
//     context  a WebGL2 context being brought back for the next try, beside the pause.
//
// Trying again is the loop. What's left of the waits (`RETRIES`: at once, after a second, after
// five) is the loop's own, and so is whether a try is the first:
//
//   for (;;) {
//     try once, until it's lost        a start that fails while trying again is a loss too
//     it had settled?                  then the waits are all back
//     no waits left?                   give up, until the page is shown again or `start()`
//     pause, and bring the context back
//     not near the viewport?           wait for `start()`
//   }
//
// A try has settled when it has drawn for a while since it started (`SETTLED`), or the reader
// has come back to the page while it drew. After giving up there are no waits left, so being
// asked again is one more try, which gives up again if it's lost before it settles.
//
// `state` says where the loop is: `off` (no life, or waiting for `start()`), `starting`, `up`,
// `waiting` (pausing, or its context coming back) and `gaveUp`.
//
// A WebGL2 canvas keeps its context for life, and a browser counts a canvas's context against its
// cap until the canvas is collected, which WebKit can leave for a long while. So a lost WebGL2
// context is brought back on the same canvas for the next player. One that isn't back in two
// seconds gets a new canvas, as a WebGPU canvas always does.
import { Player, let_go, ready } from './host.js';
import { fonts } from './labels.js';
import { match } from './fit.js';
import { Bell, Scope, dispose } from './scope.js';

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
 *   `again` when it's a start after a loss, so what it shows first is no news. If this throws,
 *   the start has failed, and the player is let go of.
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
 * @property {boolean} seen Whether the reader has come back to the page while it drew.
 * @property {(error: unknown) => void} end Ends its try, now: it was lost.
 */

/**
 * @typedef {{ kind: 'off' }
 *   | { kind: 'starting' }
 *   | Up
 *   | { kind: 'waiting' }
 *   | { kind: 'gaveUp', error: unknown }} GpuState
 */

/**
 * How a try ended.
 * @typedef {object} Ended
 * @property {unknown} error What it was lost to, or what its start failed with.
 * @property {Up | null} up The player it made, already let go of, or none.
 * @property {boolean} began Whether its start finished, so what ended it was a loss.
 * @property {boolean} settled Whether it had drawn long enough for this loss to count as a new one.
 */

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
  /** From the first `start()` to `stop()`.
   * @type {Scope | null} */
  #life = null;
  /** Rung by `start()`, and by `shown()` for one that gave up: the loop waits on it. */
  #asked = new Bell();
  /** Whether a WebGL2 context is on its way back, so the canvas has started. */
  #restoring = false;

  /**
   * @param {GpuHost} host
   * @param {HTMLCanvasElement} canvas The canvas the figure starts with.
   */
  constructor(host, canvas) {
    this.#host = host;
    this.#canvas = canvas;
    this.#adopt(canvas);
  }

  /** Where it is: `off`, `starting`, `up`, `waiting` or `gaveUp`. */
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
    if (!this.#life) {
      this.#life = new Scope();
      void this.#run(this.#life);
    } else if (this.#state.kind !== 'up' && this.#state.kind !== 'starting') {
      this.#asked.ring();
    }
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
   * The GPU went away under the figure, or a draw failed on its side. The player is let go of
   * before this returns, and the loop tries again.
   * @param {unknown} error
   */
  lost(error) {
    if (this.#state.kind === 'up') this.#state.end(error);
  }

  /** The player drew a frame. */
  drew() {
    if (this.#state.kind === 'up') this.#state.healthy = true;
  }

  /** The page was seen again, or brought back from the back/forward cache: one that gave up has
   * one more try, and one that's drawing has its tries back. */
  shown() {
    const state = this.#state;
    if (state.kind === 'gaveUp') this.#asked.ring();
    else if (state.kind === 'up' && state.healthy) state.seen = true;
  }

  /**
   * Lets go of the GPU, as when the figure leaves the page: its life ends, and everything in it.
   * A figure put back starts afresh. Returns whether it had started, in which case the canvas is
   * a new one.
   */
  stop() {
    const was = this.#state;
    const started = was.kind === 'up' || was.kind === 'starting' || this.#restoring;
    this.#state = { kind: 'off' };
    this.#life?.[dispose]();
    this.#life = null;
    if (was.kind === 'up') {
      // A browser has only so many contexts live, and loses the oldest past that.
      if (was.backend === 'Gl') was.lose?.loseContext();
      else webgpu(this.#canvas)?.unconfigure();
    }
    if (started) this.#fresh();
    return started;
  }

  /**
   * The GPU's life: try, and when it's lost, try again.
   * @param {Scope} life
   */
  async #run(life) {
    /** The waits left before giving up. */
    let waits = [...RETRIES];
    /** Whether a start is one after a loss. */
    let again = false;
    try {
      for (;;) {
        const { error, up, began, settled } = await this.#try(life, again);
        const context = up ? this.#canvasAfter(life, up) : null;
        if (!began && !again) {
          // The first start failed, and the next one asked for begins afresh.
          this.#state = { kind: 'off' };
          this.#host.failed(error);
          await Promise.all([this.#asked.heard(life), context]);
          continue;
        }
        again = true;
        if (settled) waits = [...RETRIES];
        const wait = waits.shift();
        if (wait === undefined) {
          this.#state = { kind: 'gaveUp', error };
          this.#host.gaveUp(error);
          await Promise.all([this.#asked.heard(life), context]);
        } else {
          this.#state = { kind: 'waiting' };
          await Promise.all([this.#pause(life, wait), context]);
        }
        if (!this.#host.near()) {
          // Left for when it's seen.
          this.#state = { kind: 'off' };
          await this.#asked.heard(life);
        }
      }
    } catch (error) {
      // Its life ended, in `stop()`, and every wait in it with it.
      if (!life.disposed) throw error;
    }
  }

  /**
   * One try: the core and the text faces, so labels are measured and first drawn in the fonts
   * the poster has, then a device and a player on the canvas, and then for as long as the
   * player draws. It ends when the player is lost, or its start fails, and says how.
   * @param {Scope} life
   * @param {boolean} again
   * @returns {Promise<Ended>}
   */
  async #try(life, again) {
    const scope = new Scope(life);
    const since = performance.now();
    /** @type {Up | null} */
    let up = null;
    let began = false;
    try {
      this.#state = { kind: 'starting' };
      await scope.within(Promise.all([ready(), fonts]));
      const canvas = this.#canvas;
      match(canvas);
      const player = await scope.within(Player.create(canvas, this.#host.gl()), (made) => made.destroy());
      /** @type {(error: unknown) => void} */
      let heard = () => {};
      /** @type {Promise<unknown>} */
      const lost = new Promise((resolve) => {
        heard = resolve;
      });
      /** @type {Up} */
      const now = {
        kind: 'up',
        player,
        id: player.id,
        backend: player.backend,
        lose: player.backend === 'Gl' ? (canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context') ?? null) : null,
        healthy: false,
        seen: false,
        end: (error) => {
          // Now, and not when the loop next runs: nothing may draw on a player that's gone.
          this.#state = { kind: 'waiting' };
          scope[dispose]();
          heard(error);
        },
      };
      up = now;
      this.#state = now;
      // The player is the try's: it's let go of as the try ends, after the figure has heard.
      scope.adopt(now, (gone) => this.#letGo(gone));
      scope.defer(() => this.#host.down());
      // A browser loses a GPU device after sleep or when its GPU process restarts, and says so.
      player.on_lost(() => {
        if (this.player === player) this.lost(new Error('GPU device lost'));
      });
      this.#host.up(player, again);
      began = true;
      const error = await life.until(lost);
      return { error, up, began, settled: now.healthy && (now.seen || performance.now() - since > SETTLED) };
    } catch (error) {
      // Its life ended, which is for the loop to hear.
      if (life.disposed) throw error;
      return { error, up, began, settled: false };
    } finally {
      scope[dispose]();
    }
  }

  /**
   * The wait before a try, which a `start()` cuts short.
   * @param {Scope} life
   * @param {number} wait
   */
  async #pause(life, wait) {
    if (wait === 0) return;
    const scope = new Scope(life);
    try {
      await Promise.race([scope.sleep(wait), this.#asked.heard(scope)]);
    } finally {
      scope[dispose]();
    }
  }

  /**
   * What a lost player's canvas needs before the next: a WebGL2 canvas keeps its context, lost
   * and brought back, and a WebGPU one is replaced.
   * @param {Scope} life
   * @param {Up} up
   * @returns {Promise<void> | null}
   */
  #canvasAfter(life, up) {
    const gl = up.backend === 'Gl' ? this.#canvas.getContext('webgl2') : null;
    if (gl && up.lose) return this.#bringBack(life, this.#canvas, gl, up.lose);
    this.#fresh();
    return null;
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
   * @param {Scope} life
   * @param {HTMLCanvasElement} canvas
   * @param {WebGL2RenderingContext} gl
   * @param {WEBGL_lose_context} lose
   */
  async #bringBack(life, canvas, gl, lose) {
    const scope = new Scope(life);
    const { signal } = scope;
    this.#restoring = true;
    try {
      // Only a loss whose event was cancelled can be restored, and only once that event is done.
      const back = () => {
        scope.adopt(
          setTimeout(() => lose.restoreContext(), 0),
          clearTimeout,
        );
      };
      canvas.addEventListener('webglcontextlost', back, { signal });
      /** @type {Promise<boolean>} */
      const restored = new Promise((resolve) => {
        canvas.addEventListener('webglcontextrestored', () => resolve(false), { once: true, signal });
      });
      if (gl.isContextLost()) back();
      else lose.loseContext();
      const late = await Promise.race([restored, scope.sleep(RESTORE).then(() => true)]);
      if (late) this.#fresh();
    } finally {
      this.#restoring = false;
      scope[dispose]();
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
      if (canvas === this.#canvas) this.lost(new Error('GPU context lost'));
    });
  }
}
