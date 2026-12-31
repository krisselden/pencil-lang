// A figure's frames: one `requestAnimationFrame` at a time, asked for only while there's
// something to do. `<pencil-figure>` says when what it shows has changed (`invalidate`), and is
// asked each frame whether its clock runs, to paint, and whether anything is still settling.
// It rests when the clock is stopped and nothing is settling, and asks for no more frames.

/**
 * @typedef {object} FramesHost
 * @property {() => boolean} ready Whether there's a player to draw on, on the page.
 * @property {(now: number) => boolean} moved Reads the clock, and returns whether time moved.
 * @property {(now: number) => boolean} running Whether the clock runs, or may be about to move.
 * @property {() => void} paint Draws the frame.
 * @property {(now: number) => boolean} settle Moves what moves by itself, as label springs, and
 *   returns whether any is still moving.
 * @property {(now: number) => void} woke The first frame after a rest, before anything moves.
 */

export class Frames {
  /** @type {FramesHost} */
  #host;
  /** The frame asked for, or 0. */
  #asked = 0;
  /** Whether what's shown has changed since it was painted. */
  #dirty = false;
  /** Whether it's resting: no frame since the clock stopped and everything settled. */
  #resting = true;

  /** @param {FramesHost} host */
  constructor(host) {
    this.#host = host;
  }

  /** What's shown has changed: paint it in the next frame. */
  invalidate() {
    this.#dirty = true;
    this.wake();
  }

  /** Asks for a frame, if none is asked for and there's something to draw on. */
  wake() {
    if (this.#asked || !this.#host.ready()) return;
    this.#asked = requestAnimationFrame(this.#frame);
  }

  /** Whether it's drawing frames, one after another, and not resting. */
  get busy() {
    return !this.#resting;
  }

  /** Drops the frame asked for, as when the player goes. What changed is still to paint. */
  stop() {
    cancelAnimationFrame(this.#asked);
    this.#asked = 0;
    this.#resting = true;
  }

  /** One frame: read the clock, paint if anything changed, and move what's settling.
   * Another is asked for only while the clock runs or something is still settling.
   * @param {number} now */
  #frame = (now) => {
    this.#asked = 0;
    // What settles takes one frame's step coming out of a rest, not the whole time since.
    if (this.#resting) this.#host.woke(now);
    if (this.#host.moved(now)) this.#dirty = true;
    const running = this.#host.running(now);
    if (this.#dirty) {
      this.#dirty = false;
      this.#host.paint();
    }
    const settling = this.#host.settle(now);
    this.#resting = !running && !settling;
    if (!this.#resting) this.wake();
  };
}
