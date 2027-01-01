// A scope: what's under way for one purpose, and what to let go of when that purpose ends.
// Ending it (disposing it) aborts its signal and then lets go of what it holds, last taken first.
//
// It's shaped as JavaScript's explicit resource management is, so that this:
//
//   const scope = new Scope();
//   try {
//     const player = await scope.within(Player.create(canvas, gl), (player) => player.destroy());
//     …
//   } finally {
//     scope[dispose]();
//   }
//
// is, once every browser a figure runs in has the syntax (Safari from 27.3), this:
//
//   using scope = new Scope();
//   const player = await scope.within(Player.create(canvas, gl), (player) => player.destroy());
//
// The syntax can't be used before then: a page loads these files as they are, and `using` is a
// syntax error where it isn't known, which stops the whole module. `defer`, `adopt` and `use` are
// `DisposableStack`'s, and a `Scope` adds the signal and `within`.
//
// Disposing releases what a scope holds. It doesn't stop an `await`: what was awaited still
// arrives, and `within` is where a scope that ended meanwhile is noticed, once, in place of a
// check after each `await`.
//
// A scope is a lifetime, and lifetimes nest: `new Scope(parent)` ends when its parent does, and
// before it, so nothing outlives what started it. A loop that tries something again makes a
// scope inside itself for each try, and ends it before the next:
//
//   for (;;) {
//     const attempt = new Scope(life);
//     try { … } finally { attempt[dispose](); }
//   }
//
// Three ways to wait in one: `within` for something that finishes by itself, `until` for
// something that may never, which stops waiting the moment the scope ends, and `sleep`.

/**
 * The symbol `using` calls to let go of something: the browser's, or where it has none, the name
 * polyfills give it, so an object disposable here is disposable to them too.
 * @type {typeof Symbol.dispose}
 */
export const dispose = Symbol.dispose ?? /** @type {any} */ (Symbol.for('Symbol.dispose'));

/**
 * Resolves after `ms`, or rejects with the signal's reason if it's aborted first.
 * @param {number} ms
 * @param {AbortSignal} signal
 * @returns {Promise<void>}
 */
export const sleep = (ms, signal) =>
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

/** @implements {Disposable} */
export class Scope {
  #abort = new AbortController();
  /** What to do as it ends, in the order it was taken on.
   * @type {(() => void)[]} */
  #held = [];

  /** @param {Scope} [parent] A scope this one is inside: it ends when that one does, and first. */
  constructor(parent) {
    if (!parent) return;
    if (parent.disposed) this.#abort.abort(parent.signal.reason);
    // The listener goes when this scope ends, so a parent that outlives many holds none of them.
    else parent.signal.addEventListener('abort', () => this[dispose](), { signal: this.signal });
  }

  /** Aborted as the scope ends: give it to `fetch`, to `addEventListener`, and to a scope inside
   * this one. */
  get signal() {
    return this.#abort.signal;
  }

  /** Whether it has ended. */
  get disposed() {
    return this.#abort.signal.aborted;
  }

  /**
   * Does this as the scope ends, or now if it has ended.
   * @param {() => void} release
   */
  defer(release) {
    if (this.disposed) release();
    else this.#held.push(release);
  }

  /**
   * Takes on a value that isn't disposable, with how to let go of it.
   * @template T
   * @param {T} value
   * @param {(value: T) => void} release
   * @returns {T}
   */
  adopt(value, release) {
    this.defer(() => release(value));
    return value;
  }

  /**
   * Takes on something disposable.
   * @template {Disposable} T
   * @param {T} resource
   * @returns {T}
   */
  use(resource) {
    this.defer(() => resource[dispose]());
    return resource;
  }

  /**
   * Waits for a promise as part of this scope. If the scope ended meanwhile, what arrived is let
   * go of with `release`, an error it failed with is dropped, and this throws the signal's
   * reason: so one `catch` that returns when the scope is `disposed` covers every wait in it.
   * @template T
   * @param {Promise<T>} promise
   * @param {(value: T) => void} [release]
   * @returns {Promise<T>}
   */
  async within(promise, release) {
    let value;
    try {
      value = await promise;
    } catch (error) {
      this.signal.throwIfAborted();
      throw error;
    }
    if (this.disposed) {
      release?.(value);
      throw this.signal.reason;
    }
    return value;
  }

  /**
   * Waits for something that may never come, as a loss or a reader's return, as part of this
   * scope: it stops waiting, with the signal's reason, the moment the scope ends.
   * @template T
   * @param {Promise<T>} promise
   * @returns {Promise<T>}
   */
  until(promise) {
    return new Promise((resolve, reject) => {
      const { signal } = this;
      if (signal.aborted) {
        reject(signal.reason);
        return;
      }
      const stop = () => reject(signal.reason);
      signal.addEventListener('abort', stop, { once: true });
      promise.then(
        (value) => {
          signal.removeEventListener('abort', stop);
          resolve(value);
        },
        (error) => {
          signal.removeEventListener('abort', stop);
          reject(error);
        },
      );
    });
  }

  /**
   * Waits `ms` as part of this scope, and stops waiting the moment it ends.
   * @param {number} ms
   */
  sleep(ms) {
    return sleep(ms, this.signal);
  }

  /** Ends the scope: aborts its signal, then lets go of what it holds, last taken first. Ending
   * it again does nothing. */
  [dispose]() {
    if (this.disposed) return;
    this.#abort.abort();
    const held = this.#held.reverse();
    this.#held = [];
    for (const release of held) release();
  }
}

/**
 * Something one part of the code waits to hear, and another rings: `start()` rings for a loop
 * that's waiting to be asked. A ring nobody is waiting for is lost.
 */
export class Bell {
  /** @type {Set<() => void>} */
  #waiting = new Set();

  /** Wakes everything waiting. */
  ring() {
    const waiting = [...this.#waiting];
    this.#waiting.clear();
    for (const wake of waiting) wake();
  }

  /**
   * Resolves at the next ring, or rejects with the scope's reason if it ends first.
   * @param {Scope} scope
   * @returns {Promise<void>}
   */
  heard(scope) {
    return new Promise((resolve, reject) => {
      const { signal } = scope;
      if (signal.aborted) {
        reject(signal.reason);
        return;
      }
      const wake = () => {
        signal.removeEventListener('abort', stop);
        resolve();
      };
      const stop = () => {
        this.#waiting.delete(wake);
        reject(signal.reason);
      };
      this.#waiting.add(wake);
      signal.addEventListener('abort', stop, { once: true });
    });
  }
}
