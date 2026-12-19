// A figure's poster: what the element's own children show until a frame is drawn. It shows
// while the canvas has nothing on it, and again whenever the canvas is a new one.

export class Poster {
  /** @type {HTMLElement} */
  #element;
  /** @type {HTMLElement} */
  #stage;
  /** Whether a frame has been drawn since the canvas was made. */
  #drawn = false;

  /**
   * @param {HTMLElement} element The figure, whose children are the poster.
   * @param {HTMLElement} stage What says `waiting` while the poster shows.
   */
  constructor(element, stage) {
    this.#element = element;
    this.#stage = stage;
  }

  /** Whether the element has a poster: any child that isn't a `<source>`, a script, or in a
   * slot, as its controls are. */
  get present() {
    return [...this.#element.children].some(
      (child) => child.localName !== 'source' && child.localName !== 'script' && !child.hasAttribute('slot'),
    );
  }

  /** A frame was drawn: the poster gives way. */
  drew() {
    if (this.#drawn) return;
    this.#drawn = true;
    this.refresh();
  }

  /** The canvas is a new one, or has nothing on it: the poster shows again. */
  cleared() {
    this.#drawn = false;
    this.refresh();
  }

  /** Shows the poster until a frame is drawn. Asked again when a poster arrives or goes. */
  refresh() {
    this.#stage.classList.toggle('waiting', !this.#drawn && this.present);
  }
}
