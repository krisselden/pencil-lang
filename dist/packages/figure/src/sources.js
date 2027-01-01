// A figure's sources, fetched: its document and sheets with the files they use, or a figure a
// build compiled. `<pencil-figure>` says which it wants now (`wanted`), asks whenever that may
// have changed (`request`), and is handed what arrived (`load`, `loadCompiled`).
//
// One fetch is under way at most, in its own scope (`scope.js`). Asking for other sources ends
// that scope, which cancels its requests, and starts another: only the last asked for arrives.
// Asking again for the sources last fetched does nothing, so a `<source>` whose media matches
// again, or an attribute set to what it was, fetches nothing. `reload()` forgets them first.
//
// A fetch that fails is said (`failed`) and not tried again: the same sources are fetched again
// only by `reload()`, or after others.

import { ahead, gather, ready } from './host.js';
import { Scope, dispose } from './scope.js';

/**
 * Which sources a figure wants: a compiled figure's URL, or its document's and its sheets', in
 * order.
 * @typedef {{ compiled: string } | { src: string, sheets: string[] }} Wanted
 */

/**
 * What the fetch asks of the figure, and hands it.
 * @typedef {object} SourcesHost
 * @property {() => boolean} connected Whether the figure is on the page, so it's worth fetching.
 * @property {() => Wanted | null} wanted Which sources the figure wants now, if it says.
 * @property {() => void} begun A fetch of other sources has begun.
 * @property {(doc: string, sheets: string[], used: { names: string[], files: Record<string, string> }) => unknown} load
 *   A document and its sheets arrived. What this throws, as a compile error, is `failed`.
 * @property {(bytes: Uint8Array) => unknown} loadCompiled A compiled figure arrived.
 * @property {(error: unknown) => void} failed The sources couldn't be fetched, or loaded.
 */

/**
 * A file's text, as part of a scope: ending it cancels the request.
 * @param {string} url
 * @param {Scope} scope
 */
const fetchText = async (url, scope) => {
  const response = await fetch(new URL(url, document.baseURI), { signal: scope.signal });
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  return response.text();
};

export class Sources {
  /** @type {SourcesHost} */
  #host;
  /** Whether a fetch is waiting for the task that asked for it to finish. */
  #queued = false;
  /** Which sources were last fetched, or are being: asked for again, they aren't fetched again.
   * @type {string | null} */
  #fetched = null;
  /** The fetch under way.
   * @type {Scope | null} */
  #fetching = null;

  /** @param {SourcesHost} host */
  constructor(host) {
    this.#host = host;
  }

  /** Fetches what the figure wants, if it isn't what was last fetched, once the task that asked
   * is done: so `src` and `sheets` set one after the other, or set by a page's script just after
   * the element is parsed, fetch once. */
  request() {
    if (this.#queued) return;
    this.#queued = true;
    queueMicrotask(() => {
      this.#queued = false;
      if (this.#host.connected()) void this.#fetch();
    });
  }

  /** Fetches the sources again, as after a file changed. */
  reload() {
    this.#fetched = null;
    this.request();
  }

  /** Ends the fetch under way, as when the figure leaves the page. What it was fetching is
   * forgotten, so a figure put back fetches it again. */
  stop() {
    if (!this.#fetching) return;
    this.#fetching[dispose]();
    this.#fetching = null;
    this.#fetched = null;
  }

  /** One fetch, in place of the one under way. */
  async #fetch() {
    const wanted = this.#host.wanted();
    if (!wanted) return;
    const key = JSON.stringify(wanted);
    if (key === this.#fetched) return;
    this.#fetched = key;
    this.#fetching?.[dispose]();
    const scope = new Scope();
    this.#fetching = scope;
    this.#host.begun();
    try {
      if ('compiled' in wanted) {
        this.#host.loadCompiled(await scope.within(this.#compiled(wanted.compiled, scope)));
      } else {
        const names = [wanted.src, ...wanted.sheets];
        const texts = await Promise.all(names.map((name) => fetchText(name, scope)));
        const used = await scope.within(gather(names, texts, (file) => fetchText(file, scope)));
        const [doc = '', ...sheets] = texts;
        this.#host.load(doc, sheets, used);
      }
    } catch (error) {
      // Its scope ended as others were asked for, or the figure left: nothing to say.
      if (!scope.disposed) this.#host.failed(error);
    } finally {
      if (this.#fetching === scope) this.#fetching = null;
      scope[dispose]();
    }
  }

  /**
   * A compiled figure's bytes, with the core ready to read them.
   * @param {string} compiled
   * @param {Scope} scope
   */
  async #compiled(compiled, scope) {
    const url = new URL(compiled, document.baseURI);
    /** @type {Uint8Array | null} */
    let bytes = null;
    // The page may have started on it already (`ahead`, in host.js).
    const early = await ahead(url.href);
    if (early) {
      try {
        bytes = new Uint8Array(await early.arrayBuffer());
      } catch {}
    }
    if (!bytes) {
      const response = await fetch(url, { signal: scope.signal });
      if (!response.ok) throw new Error(`${compiled}: ${response.status}`);
      bytes = new Uint8Array(await response.arrayBuffer());
    }
    await ready();
    return bytes;
  }
}
