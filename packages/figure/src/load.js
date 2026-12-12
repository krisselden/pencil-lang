// The figure on a player: what a page asked to have shown, what's compiling, and what's in.
// `<pencil-figure>` gives it each load and tells it when a player comes up and goes (`up`,
// `down`), and hears back through a `LoadHost`.
//
// One load goes through:
//
//   asked for ──a player is up──▶ compiling ──▶ shown      (its promise: true)
//                                    ├─ a newer load ──▶ replaced   (false)
//                                    └─ the GPU can't make it ──▶ failed  (false, and `failed`)
//
// Three things are kept, and each is at most one:
//
//   asked      the sources a load asked for that aren't shown yet, and the promise it gave, until
//              that hears. A new player starts from these.
//   compiling  the scope of the compile under way, an `AbortController`. A newer compile aborts
//              it, and so does the player going, so its figure is freed and never shown.
//   last       the sources of the figure that last drew, which a new player shows again, and
//              which come back when a new figure fails on a player that has nothing on it.
//
// Sources are compiled in two steps. The first throws a compile error at once, out of `load`,
// and leaves everything as it was: the figure on screen stays, and so does a compile under way.
// The second waits for the GPU to compile the figure's shaders, while the figure on screen, or
// the poster, stays and draws on. On WebGPU the browser compiles them off the thread that
// composites the page: made with `createRenderPipeline`, every frame on the page would wait.
// The core's `prepare` takes no signal, so it runs on after an abort and what it made is freed.

/** @import { Player, PreparedFigure } from '../pkg/pencil_web.js' */

/**
 * What a figure is made from: a document, its sheets and the files they use, or a figure a build
 * compiled.
 * @typedef {{ doc: string, sheets: string[], names: string[], files: Record<string, string> }
 *   | { compiled: Uint8Array }} Sources
 */

/**
 * What the load asks of the figure, and tells it.
 * @typedef {object} LoadHost
 * @property {(player: Player) => void} shown A figure is in the player: read what it says of
 *   itself and draw it. What this throws is the figure's error, or the GPU's.
 * @property {() => void} loaded The figure shown is news: say `load`.
 * @property {(error: unknown, detail?: { fresh: true, kept: boolean }) => void} failed Sources
 *   couldn't be shown. With `detail`, it's a new figure's shaders the GPU couldn't make, and
 *   `kept` is whether the figure before it stays on screen.
 * @property {(error: unknown) => boolean} recoverable Whether an error is the GPU's, which a new
 *   player gets past.
 * @property {(error: unknown) => void} lost The GPU went away: a new player tries again.
 */

/**
 * A load that's waiting to be shown. `resolve` is gone once its promise has heard, as when the
 * figure leaves the page, though a new player still starts from its sources.
 * @typedef {{ sources: Sources, resolve: ((shown: boolean) => void) | null }} Asked
 */

export class Loader {
  /** @type {LoadHost} */
  #host;
  /** The player that's up, if one is.
   * @type {Player | null} */
  #player = null;
  /** @type {Asked | null} */
  #asked = null;
  /** @type {AbortController | null} */
  #compiling = null;
  /** @type {Sources | null} */
  #last = null;
  /** Whether the player has a figure to draw. */
  #installed = false;
  /** The sources the last `loaded` was for: shown again after a loss, they're no news.
   * @type {Sources | null} */
  #announced = null;

  /** @param {LoadHost} host */
  constructor(host) {
    this.#host = host;
  }

  /** Whether the player has a figure to draw. */
  get installed() {
    return this.#installed;
  }

  /**
   * Asks for these sources to be shown, in place of whatever load was waiting, which hears
   * `false`. With a player up they're compiled now, and a compile error is thrown, leaving
   * everything as it was. Resolves once they're shown, with `true`, however long the GPU takes to
   * start, or with `false` when a load after this takes its place or they can't be made.
   * @param {Sources} sources
   * @returns {Promise<boolean>}
   */
  load(sources) {
    if (this.#player) this.#compile(this.#player, sources, false);
    this.letDown();
    return new Promise((resolve) => {
      this.#asked = { sources, resolve };
    });
  }

  /**
   * A player is up, with nothing on it: it compiles what a load asked for, or the figure that
   * drew before. After a loss (`again`), a figure the page heard of is no news.
   * @param {Player} player
   * @param {boolean} again
   */
  up(player, again) {
    this.#player = player;
    this.#installed = false;
    const sources = this.#asked?.sources ?? this.#last;
    if (!sources) return;
    try {
      this.#compile(player, sources, again);
    } catch (error) {
      this.#settle(sources, false);
      this.#host.failed(error);
    }
  }

  /** The player is gone, and what it was compiling with it. What was asked for and what last drew
   * are kept, for the next player. */
  down() {
    this.#player = null;
    this.#installed = false;
    this.#compiling?.abort();
    this.#compiling = null;
  }

  /** The load waiting hears it wasn't shown, now, though what it asked for may be later. */
  letDown() {
    const asked = this.#asked;
    if (!asked?.resolve) return;
    const { resolve } = asked;
    asked.resolve = null;
    resolve(false);
  }

  /**
   * These sources were shown, or can't be: what was asked for is done with, and its load hears.
   * @param {Sources} sources
   * @param {boolean} shown
   */
  #settle(sources, shown) {
    const asked = this.#asked;
    if (asked?.sources !== sources) return;
    this.#asked = null;
    asked.resolve?.(shown);
  }

  /**
   * Starts compiling sources for a player, in place of the compile under way. A compile error is
   * thrown before anything changes.
   * @param {Player} player
   * @param {Sources} sources
   * @param {boolean} again Whether it's the figure that drew, shown again.
   */
  #compile(player, sources, again) {
    /** @type {Promise<PreparedFigure>} */
    const pending =
      'compiled' in sources
        ? player.prepare_compiled(sources.compiled)
        : player.prepare(sources.doc, sources.sheets, sources.names, sources.files);
    this.#compiling?.abort();
    const scope = new AbortController();
    this.#compiling = scope;
    // Started again after losing its GPU, the figure the page heard of is no news. One that was
    // still compiling is, as the first one is.
    const quiet = again && sources === this.#announced;
    void this.#finish(player, pending, sources, quiet, scope.signal);
  }

  /**
   * Waits for the GPU to compile a figure's shaders, and shows it, unless a newer compile or the
   * player going has taken its place.
   * @param {Player} player
   * @param {Promise<PreparedFigure>} pending
   * @param {Sources} sources
   * @param {boolean} quiet
   * @param {AbortSignal} signal
   */
  async #finish(player, pending, sources, quiet, signal) {
    let figure;
    try {
      figure = await pending;
    } catch (error) {
      if (!signal.aborted) this.#unmade(player, sources, error, signal);
      return;
    }
    if (signal.aborted) {
      figure.free();
      return;
    }
    try {
      player.install(figure);
      this.#installed = true;
      this.#last = sources;
      // Its load hears before anything is said, so a listener's own load can't take its place.
      this.#settle(sources, true);
      this.#host.shown(player);
      // Said, so a start again after this shows it without news.
      this.#announced = sources;
      if (!quiet) this.#host.loaded();
    } catch (error) {
      // A new player tries these sources again.
      if (this.#host.recoverable(error)) {
        this.#host.lost(error);
        return;
      }
      this.#settle(sources, false);
      this.#host.failed(error);
    }
  }

  /**
   * The GPU couldn't make a figure's shaders. What failed is the new figure: the one on screen
   * stays, if the player has one. A new player has nothing on it yet, so the figure that drew
   * before comes back, unless the page asked for another as it heard.
   * @param {Player} player
   * @param {Sources} sources
   * @param {unknown} error
   * @param {AbortSignal} signal
   */
  #unmade(player, sources, error, signal) {
    if (this.#host.recoverable(error)) {
      this.#host.lost(error);
      return;
    }
    const kept = this.#installed;
    this.#settle(sources, false);
    this.#host.failed(error, { fresh: true, kept });
    const last = this.#last;
    if (kept || !last || last === sources || signal.aborted) return;
    try {
      this.#compile(player, last, true);
    } catch (error) {
      this.#host.failed(error);
    }
  }
}
