// A figure's time: where it is, whether it's paused, and the `Animation` that keeps it while it
// runs. `<pencil-figure>` says when it should run (`run`), reads it once a frame (`read`), and
// seeks it. Nothing here waits: it is state, and what changes it.
//
// The time is kept in two places and they are never both live. While the animation runs, it has
// the time and `read()` copies it out. While it doesn't, `time` is the time, and the animation is
// set from it when it next runs. A figure off the page has no animation, and keeps its time.

/**
 * @typedef {object} ClockHost
 * @property {() => number} duration The figure's length in seconds, `Infinity` for one that runs on.
 * @property {() => number} startTime When, in seconds since the page opened, a tied figure's time is 0.
 */

export class Clock {
  /** @type {ClockHost} */
  #host;
  /** @type {Animation | null} */
  #animation = null;
  #time = 0;
  #rate = 1;
  /** Whether it's paused, once the figure has been on the page to say.
   * @type {boolean | null} */
  #paused = null;
  /** Whether time is the page's, until a reader pauses or seeks.
   * @type {boolean | null} */
  #tied = null;

  /** @param {ClockHost} host */
  constructor(host) {
    this.#host = host;
  }

  /**
   * The figure is on the page: it has an animation to keep its time. What it starts as, paused
   * and tied, is taken the first time only, so a figure put back is as the reader left it.
   * @param {HTMLElement} element
   * @param {string} name The animation's id.
   * @param {{ paused: boolean, tied: boolean }} first
   */
  attach(element, name, first) {
    this.#paused ??= first.paused;
    this.#tied ??= first.tied;
    if (this.#animation) return;
    const animation = element.animate([], { id: name, duration: this.#host.duration() * 1000, iterations: Infinity });
    animation.pause();
    animation.currentTime = this.#time * 1000;
    animation.playbackRate = this.#rate;
    this.#animation = animation;
  }

  /** The figure left the page: the animation goes, and the time stays. */
  detach() {
    this.#animation?.cancel();
    this.#animation = null;
  }

  /** The `Animation`, while the figure is on the page. */
  get animation() {
    return this.#animation;
  }

  /** @param {string} name */
  set name(name) {
    if (this.#animation) this.#animation.id = name;
  }

  /** The time last read or sought, in seconds. */
  get time() {
    return this.#time;
  }

  /** Whether it's paused. One that hasn't been on the page yet is. */
  get paused() {
    return this.#paused ?? true;
  }

  get rate() {
    return this.#rate;
  }

  set rate(rate) {
    this.#rate = rate;
    if (this.#animation) this.#animation.playbackRate = rate;
  }

  /** Whether the animation is running. */
  get running() {
    return this.#animation?.playState === 'running';
  }

  /** Unpauses. Returns whether that's a change. */
  play() {
    const was = this.#paused;
    this.#paused = false;
    return was !== false;
  }

  /** Pauses, and time is the figure's own from here. Returns whether that's a change. */
  pause() {
    const was = this.#paused;
    this.#paused = true;
    this.#tied = false;
    return was !== true;
  }

  /** Time is the figure's own from here, as after a seek. */
  untie() {
    this.#tied = false;
  }

  /** Takes the time from the animation if it's running, and returns whether it is. */
  read() {
    const running = this.running;
    if (running) this.#time = this.#now();
    return running;
  }

  /**
   * Moves the time, kept within the figure's length.
   * @param {number} seconds
   */
  seek(seconds) {
    this.#time = Math.min(Math.max(0, seconds), this.#host.duration());
    if (this.#animation) this.#animation.currentTime = this.#time * 1000;
  }

  /** Follows a new figure's duration, keeping the time where it is. */
  retime() {
    const animation = this.#animation;
    if (!animation) return;
    const duration = this.#host.duration();
    const time = this.running ? this.#now() : this.#time;
    animation.effect?.updateTiming({ duration: duration * 1000 });
    this.seek(time > duration ? time % duration : time);
  }

  /**
   * Runs the animation or stops it. `wanted` is everything but the pause: the figure is near
   * the viewport, has something on it and reads time. Returns whether it has just started.
   * @param {boolean} wanted
   */
  run(wanted) {
    const animation = this.#animation;
    if (!animation) return false;
    const run = this.#paused === false && wanted;
    const running = this.running;
    if (run && !running) {
      if (this.#tied) {
        // The page's clock, as an animation's `startTime` on the document's timeline: wherever
        // the figure was, its time is how long the page has been open, less the start.
        animation.play();
        animation.startTime = this.#host.startTime() * 1000;
      } else {
        animation.currentTime = this.#time * 1000;
        animation.play();
      }
      return true;
    }
    if (!run && running) {
      this.#time = this.#now();
      animation.pause();
    }
    return false;
  }

  /** The animation's time, in seconds. */
  #now() {
    const animation = this.#animation;
    if (!animation) return 0;
    const duration = this.#host.duration();
    // A clock that runs on has one pass that never ends, whose progress stays 0, as an
    // animation's `duration: Infinity` does.
    if (!Number.isFinite(duration)) return Number(animation.currentTime ?? 0) / 1000;
    return (animation.effect?.getComputedTiming().progress ?? 0) * duration;
  }
}
