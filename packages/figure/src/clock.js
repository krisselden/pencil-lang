// A figure's time, which an `Animation` on the element keeps. The animation is the only clock:
// nothing here keeps a time or a pause beside it that could disagree, so whatever a page does to
// the animation, in CSS or in a script, the figure follows. `<pencil-figure>` reads it (`read`),
// says when it's wanted (`run`), and plays, pauses and seeks it for a reader.
//
// It's a CSS animation, `pencil-clock`, that the element's shadow styles put on the host. It has
// no keyframes. What the document says is in `:host`, where any rule of the page's wins over it,
// so a page sets a figure's direction or count with `animation-direction` and
// `animation-iteration-count`, and drives it with `animation-timeline`. What a script sets with
// `updateTiming` wins over both, as it does for any CSS animation.
//
// A scripted animation with the document's settings stands in where there can't be a CSS one:
// a page's own `animation` on the element took its place, the element isn't displayed, or the
// figure's time runs on for ever, which CSS has no duration for.
//
// The figure's time is the animation's `progress` through a pass, times the document's duration.
// So a page's own duration plays it slower or faster.
//
// What's remembered here is what the animation last said, for when a new one takes over: a CSS
// animation goes when its element does, or when it's hidden, and comes back at its start.

const NAME = 'pencil-clock';

/** The clock's keyframes, which are empty: it moves nothing itself. */
export const CLOCK_CSS = `@keyframes ${NAME} {}`;

/** A CSS animation shorter than a frame can't be watched. A page's reset for less motion often
 * makes every animation that short, and a reader can still ask for the figure to play. */
const FRAME = 1000 / 60;

/** A time in an animation's own units: milliseconds, or percent on a scroll timeline.
 * @param {unknown} time */
const amount = (time) => (typeof time === 'number' ? time : (/** @type {{ value?: number } | null} */ (time)?.value ?? 0));

/** Whether a pass goes back through the figure.
 * @param {string | undefined} direction
 * @param {number} pass */
const backward = (direction, pass) =>
  direction === 'reverse' || (direction === 'alternate' && pass % 2 === 1) || (direction === 'alternate-reverse' && pass % 2 === 0);

export class Clock {
  /** The `:host` rule that starts the CSS animation, which has the document's settings. */
  #style;
  /** @type {() => number} */
  #startTime;
  /** @type {HTMLElement | null} */
  #element = null;
  #name = '';
  /** @type {Animation | null} */
  #animation = null;
  /** Whether the animation is a scripted one, standing in. */
  #standin = false;
  /** The document's duration in seconds, `Infinity` for one that runs on. */
  #duration;
  /** The document's direction, as CSS writes it.
   * @type {PlaybackDirection} */
  #direction = 'normal';
  /** Whether a figure has said its duration. */
  #timed = false;
  /** Whether the figure starts paused: the attribute, or a reader who asked for less motion. */
  #still = false;
  /** Whether time is the page's, until a reader pauses or seeks.
   * @type {boolean | null} */
  #tied = null;
  /** While the figure is out of view: whether it plays when it's back, and whether that takes
   * `play()`, because a script had taken it over from CSS.
   * @type {{ plays: boolean, scripted: boolean } | null} */
  #away = null;
  /** Where the last seek went. The end of a pass is also the start of the next, so the animation
   * alone can't say which was meant.
   * @type {{ at: number, progress: number | null, time: number, pass: number } | null} */
  #sought = null;

  // What the animation last said.
  #time = 0;
  #pass = 0;
  #rate = 1;
  /** @type {boolean | null} */
  #paused = null;
  /** Whether a script or a reader paused or played it, and not CSS. */
  #chosen = false;

  /**
   * @param {ShadowRoot} root Where its styles go.
   * @param {number} duration The document's, in seconds, until `retime` says.
   * @param {() => number} startTime When, in seconds since the page opened, a tied figure's time is 0.
   */
  constructor(root, duration, startTime) {
    this.#style = document.createElement('style');
    root.append(this.#style);
    this.#duration = duration;
    this.#startTime = startTime;
  }

  /**
   * The figure is on the page. What it starts as, paused and tied, is taken the first time only,
   * so a figure put back is as the reader left it. It's held until it's wanted (`run`).
   * @param {HTMLElement} element
   * @param {string} name The animation's id.
   * @param {{ paused: boolean, tied: boolean }} first
   */
  attach(element, name, first) {
    if (this.#tied === null) this.#still = first.paused;
    this.#tied ??= first.tied;
    this.#element = element;
    this.#name = name;
    this.#write();
    this.find();
    this.run(false);
  }

  /** The element is off the page, perhaps only to be put somewhere else on it at once. Its CSS
   * animation is gone already. */
  leave() {
    if (!this.#animation || this.#standin) return;
    if (this.#away) this.#paused = !this.#away.plays;
    this.#away = null;
    this.#animation = null;
  }

  /** The element stayed off the page. */
  detach() {
    this.leave();
    if (this.#animation) this.#paused = this.paused;
    this.#animation?.cancel();
    this.#animation = null;
    this.#standin = false;
    this.#away = null;
    this.#element = null;
  }

  /** The `Animation`, while the figure is on the page. */
  get animation() {
    return this.#animation;
  }

  /** @param {string} name */
  set name(name) {
    this.#name = name;
    if (this.#animation) this.#animation.id = name;
  }

  /** The time last read or sought, in seconds. */
  get time() {
    return this.#time;
  }

  /** Whether it's stopped, by the reader, the page or its own end. Being out of view isn't that.
   * One that hasn't been on the page yet is. */
  get paused() {
    const animation = this.#animation;
    if (!animation) return this.#paused ?? true;
    const state = animation.playState;
    if (state === 'running') return false;
    if (this.#away) return !this.#away.plays;
    // Scrolled past either end, a scroll timeline has finished and will move again.
    return !(this.driven && state === 'finished');
  }

  get rate() {
    return this.#animation?.playbackRate ?? this.#rate;
  }

  set rate(rate) {
    this.#rate = rate;
    if (this.#animation) this.#animation.playbackRate = rate;
  }

  /** Whether a scroll timeline of the page's drives it. */
  get driven() {
    const timeline = this.#animation?.timeline;
    return !!timeline && timeline !== document.timeline;
  }

  /** Whether its time moves by itself. */
  get running() {
    const state = this.#animation?.playState;
    return state === 'running' || (this.driven && state === 'finished');
  }

  play() {
    this.#chosen = true;
    const animation = this.#animation;
    if (this.#away) {
      if (!this.#away.plays) this.#away = { plays: true, scripted: true };
    } else if (animation && animation.playState !== 'running') {
      this.#start(animation);
    }
    this.#paused = false;
  }

  /** Pauses, and time is the figure's own from here. */
  pause() {
    this.#chosen = true;
    this.#tied = false;
    const animation = this.#animation;
    if (animation) {
      // Called even when CSS has it paused, which makes the pause the script's, so it stays.
      this.#away = this.#away && { plays: false, scripted: false };
      this.#stop(animation);
    }
    this.#paused = true;
  }

  /** Time is the figure's own from here, as after a seek. */
  untie() {
    this.#tied = false;
  }

  /** Takes the time from the animation, and returns whether it moved. */
  read() {
    // One that has just gone, as when the page hides the figure, has another in its place.
    if (this.#animation?.playState === 'idle') this.find();
    const animation = this.#animation;
    if (!animation || animation.playState === 'idle') return false;
    this.#rate = animation.playbackRate;
    if (!this.#away) {
      const paused = this.paused;
      if (paused !== this.#paused) this.#chosen = paused !== this.#styledPaused();
      this.#paused = paused;
    }
    const was = this.#time;
    this.#time = this.#now(animation);
    return this.#time !== was;
  }

  /**
   * Moves the time, kept within the figure's length. The animation stays in the pass it's in, so
   * one on its way back still is.
   * @param {number} seconds
   */
  seek(seconds) {
    const time = Math.min(Math.max(0, seconds), this.#duration);
    this.#time = time;
    const animation = this.#animation;
    if (!animation) return;
    // One that had ended would play on from here.
    if (animation.playState === 'finished' && !this.driven) this.#stop(animation);
    if (!Number.isFinite(this.#duration)) {
      animation.currentTime = time * 1000;
      this.#sought = null;
      return;
    }
    const timing = animation.effect?.getComputedTiming();
    if (!timing) return;
    const last = Math.max(0, Math.ceil(timing.iterations ?? 1) - 1);
    const pass = Math.min(this.#soughtStill(animation)?.pass ?? timing.currentIteration ?? this.#pass, last);
    const along = this.#duration > 0 ? time / this.#duration : 0;
    const through = backward(timing.direction, pass) ? 1 - along : along;
    const at = amount(timing.delay) + Math.max(0, pass + through - (timing.iterationStart ?? 0)) * amount(timing.duration);
    animation.currentTime = typeof timing.duration === 'number' ? at : /** @type {any} */ (globalThis).CSS.percent(at);
    this.#pass = pass;
    this.#sought = {
      at: amount(animation.currentTime),
      progress: animation.effect?.getComputedTiming().progress ?? null,
      time,
      pass,
    };
  }

  /** Follows a figure's duration and direction, keeping the time where it is.
   * @param {number} duration
   * @param {PlaybackDirection} direction */
  retime(duration, direction) {
    const first = !this.#timed;
    this.#timed = true;
    if (duration === this.#duration && direction === this.#direction) return;
    this.read();
    const time = this.#time;
    const before = this.#duration * 1000;
    const went = this.#direction;
    // A figure that has just loaded hasn't moved, unless its page put it somewhere.
    const keep = !first || this.#sought !== null;
    this.#duration = duration;
    this.#direction = direction;
    this.#write();
    const animation = this.#animation;
    if (!animation) return;
    // Another animation takes over if the figure now runs on for ever, or doesn't any more.
    if (Number.isFinite(before) !== Number.isFinite(duration)) {
      if (this.#standin) animation.cancel();
      this.#animation = null;
      this.#standin = false;
      const away = this.#away;
      this.#away = null;
      if (away) this.#paused = !away.plays;
      this.#time = !keep ? 0 : time > duration ? time % duration : time;
      this.find();
      if (away) this.run(false);
      return;
    }
    // What isn't the document's is the page's, and stays.
    if (this.#standin && animation.effect) {
      const set = animation.effect.getTiming();
      if (set.duration === before) animation.effect.updateTiming({ duration: duration * 1000 });
      if (set.direction === went) animation.effect.updateTiming({ direction });
    }
    if (keep && !this.#tied && !this.driven) this.seek(time > duration ? time % duration : time);
    else this.read();
  }

  /**
   * Lets the animation run while it's `wanted`, and holds it while it isn't: the figure is out of
   * view, has nothing on it, or never reads time. Only what's held here starts again here, so
   * one that was paused stays paused.
   * @param {boolean} wanted
   */
  run(wanted) {
    if (!this.#animation) return;
    if (wanted) {
      const away = this.#away;
      if (away) {
        this.#away = null;
        this.#write();
        if (away.scripted && this.#animation.playState !== 'running') this.#start(this.#animation);
      }
      this.find();
      return;
    }
    // A scroll timeline is the page's to run, and the page's clock runs whatever's in view.
    if (this.#away || this.driven || (this.#tied && this.running)) return;
    this.read();
    if (this.#away) return;
    this.#away = { plays: !this.paused, scripted: false };
    // CSS holds it, so that the page's `animation-play-state` still counts afterwards. Once a
    // script has played or paused it, CSS no longer can.
    this.#write();
    if (this.#animation.playState === 'running') {
      this.#away.scripted = true;
      this.#stop(this.#animation);
    } else {
      this.#settle(this.#animation);
    }
    this.read();
  }

  /** Finds the animation that's the clock now: the CSS one if there is one to use, or the one
   * standing in. It's asked again when a CSS one starts or is canceled. */
  find() {
    const element = this.#element;
    if (!element?.isConnected) return;
    const css = Number.isFinite(this.#duration)
      ? element.getAnimations().find((each) => /** @type {CSSAnimation} */ (each).animationName === NAME && watchable(each))
      : undefined;
    if (css ? css === this.#animation : this.#standin) return;
    // A page's script canceled it, or it ended with no fill: it's still the clock, and can play.
    if (!css && this.#animation && this.#styled() >= 0 && watchable(this.#animation)) return;

    const last = this.#animation;
    if (this.#away) this.#paused = !this.#away.plays;
    const held = this.#away !== null;
    this.#away = null;
    if (held) this.#write();
    if (this.#standin) last?.cancel();
    this.#standin = !css;
    const animation = css ?? element.animate([], {
      duration: this.#duration * 1000,
      iterations: Infinity,
      direction: this.#direction,
      fill: 'both',
    });
    animation.id = this.#name;
    this.#animation = animation;
    this.#sought = null;
    if (this.#rate !== 1) animation.playbackRate = this.#rate;
    if (!this.driven) {
      this.#paused ??= css ? animation.playState === 'paused' : this.#still;
      if ((this.#chosen || !css) && this.#paused !== (animation.playState === 'paused')) {
        if (this.#paused) this.#stop(animation);
        else this.#start(animation);
      } else if (this.#tied && !this.#paused) {
        this.#start(animation);
      }
      if (this.#time !== 0 && !(this.#tied && !this.#paused)) this.seek(this.#time);
    }
    if (held) this.run(false);
  }

  /** Writes the `:host` rule. Holding it is `!important`, which here wins over the page. */
  #write() {
    if (!Number.isFinite(this.#duration)) {
      this.#style.textContent = '';
      return;
    }
    const held = this.#away ? ' animation-play-state: paused !important;' : '';
    this.#style.textContent = `:host { animation: ${NAME} ${this.#duration}s linear infinite ${this.#direction} both${this.#still ? ' paused' : ''};${held} }`;
  }

  /** Where the clock is among the element's CSS animations, or -1. */
  #styled() {
    if (!this.#element) return -1;
    const style = getComputedStyle(this.#element);
    return style.display === 'none' ? -1 : style.animationName.split(', ').indexOf(NAME);
  }

  /** Whether CSS says it's paused. */
  #styledPaused() {
    const index = this.#styled();
    if (index < 0 || !this.#element) return this.#still;
    const states = getComputedStyle(this.#element).animationPlayState.split(', ');
    return states[index % states.length] === 'paused';
  }

  /** @param {Animation} animation */
  #start(animation) {
    if (this.#tied) {
      // The page's clock, as an animation's `startTime` on the document's timeline: wherever
      // the figure was, its time is how long the page has been open, less the start.
      animation.startTime = this.#startTime() * 1000;
      return;
    }
    // A canceled one has no time, and would start over.
    if (animation.currentTime === null) this.seek(this.#time);
    try {
      animation.play();
    } catch {
      // Backward from the start of an endless run, there's nowhere to rewind to: play a pass.
      const timing = animation.effect?.getComputedTiming();
      animation.currentTime = Number.isFinite(this.#duration) ? amount(timing?.delay) + amount(timing?.duration) : 0;
      if (Number.isFinite(this.#duration)) animation.play();
    }
  }

  /** @param {Animation} animation */
  #stop(animation) {
    animation.pause();
    this.#settle(animation);
  }

  /** Ends a pause's wait, a script's or CSS's: it takes hold in the next frame, and the time
   * would move on until then.
   * @param {Animation} animation */
  #settle(animation) {
    if (animation.pending && !this.driven) animation.currentTime = animation.currentTime;
  }

  /** The last seek, if the animation is still where it went.
   * @param {Animation} animation */
  #soughtStill(animation) {
    const sought = this.#sought;
    if (!sought) return null;
    const there = amount(animation.currentTime) === sought.at && (animation.effect?.getComputedTiming().progress ?? null) === sought.progress;
    if (!there) this.#sought = null;
    return this.#sought;
  }

  /** The figure's time now, in seconds.
   * @param {Animation} animation */
  #now(animation) {
    // A clock that runs on has one pass that never ends, whose progress stays 0, as an
    // animation's `duration: Infinity` does.
    if (!Number.isFinite(this.#duration)) return Math.max(0, amount(animation.currentTime)) / 1000;
    const sought = this.#soughtStill(animation);
    if (sought) return sought.time;
    const timing = animation.effect?.getComputedTiming();
    if (!timing || animation.currentTime === null) return this.#time;
    this.#pass = timing.currentIteration ?? this.#pass;
    if (typeof timing.progress === 'number') return timing.progress * this.#duration;
    // Before or after its run with no fill, it says nothing. The figure waits where it starts
    // or stays where it ended.
    const before = amount(animation.currentTime) <= amount(timing.delay);
    const end = (timing.iterationStart ?? 0) + (before ? 0 : (timing.iterations ?? 1));
    const pass = before ? Math.floor(end) : Math.max(0, Math.ceil(end) - 1);
    if (!Number.isFinite(end)) return this.#time;
    const through = end - pass;
    return (backward(timing.direction, pass) ? 1 - through : through) * this.#duration;
  }
}

/** Whether an animation's pass is long enough to be a clock.
 * @param {Animation} animation */
function watchable(animation) {
  const duration = animation.effect?.getComputedTiming().duration;
  return typeof duration !== 'number' || duration >= FRAME;
}
