/* tslint:disable */
/* eslint-disable */

export class Player {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Presses an action, by its name: sets its params, each from the figure as it stands.
     * Returns the params it set, none if the figure has no such action.
     */
    act(time: number, name: string): string[];
    /**
     * Sets up the GPU for a canvas. Takes the canvas's current size. `force_gl`
     * skips WebGPU, for testing the WebGL2 path.
     */
    static create(canvas: HTMLCanvasElement, force_gl: boolean): Promise<Player>;
    /**
     * Lets go of the GPU now, rather than whenever the page's garbage collector gets to it:
     * browsers cap how many contexts can be live at once. The player can't be used after.
     */
    destroy(): void;
    /**
     * Moves the grabbed handle to this device pixel, through its inverses, or turns the grabbed
     * view by how far the pointer has moved. Returns the params it set, one or two, together,
     * or none if no handle is grabbed.
     */
    drag(time: number, x: number, y: number): string[];
    /**
     * Draws a frame, and returns its labels as JSON, for the page's text overlay.
     */
    draw(time: number, dpr: number): string;
    /**
     * Starts a drag if a handle is within `reach` of this device pixel, or if the panel there
     * has a view a drag turns. Returns whether one was.
     */
    grab(time: number, x: number, y: number, reach: number): boolean;
    /**
     * Which handle is grabbed, counting through every panel's as `info`'s `handles` does, or −1.
     */
    grabbed(): number;
    /**
     * Where each handle is this frame, as `x, y` pairs in the canvas's device pixels, in the
     * order of `info`'s `handles`. A handle whose mark doesn't exist this frame is NaN.
     */
    handle_places(time: number): Float64Array;
    /**
     * The figure's params and duration, as JSON. `timeDriven` names the bindings whose values
     * change with time, so a page knows whether stepping one seeks time or sets it, and
     * `usesTime` says whether anything does, so a figure that never moves needs no clock.
     */
    info(): string;
    /**
     * Puts a figure `prepare` made on screen, in place of the one there. One made for another
     * player, which can't draw on this one's device, is an error.
     */
    install(figure: PreparedFigure): void;
    /**
     * Destroys the GPU device, as a browser does when it loses it (after sleep, or when its GPU
     * process restarts), for testing what a figure does then. On WebGL2 a page loses the
     * context instead, through `WEBGL_lose_context`.
     */
    lose_device(): void;
    /**
     * Whether a view is on its way somewhere, so the page should draw another frame.
     */
    moving(): boolean;
    /**
     * Moves a handle by this many device pixels from where it is, through its inverses, as an
     * arrow key does. Returns the params it set, none if the handle's mark doesn't exist this
     * frame.
     */
    nudge(time: number, index: number, dx: number, dy: number): string[];
    /**
     * Calls `callback(message)` once the GPU device is lost, so a page can start the figure again
     * on a new one at once, without waiting for a frame to fail.
     */
    on_lost(callback: Function): void;
    /**
     * Compiles new sources for this player, and makes their pipelines, which `install` then puts
     * on screen: `player.install(await player.prepare(doc, sheets, names, files))`. A compile
     * error is thrown at once, and says where it is (see `compile_error`). The promise resolves
     * once the GPU has compiled the figure's shaders, which on WebGPU is done off the thread that
     * composites the page, and rejects with the GPU's error, starting "GPU error:". Either way
     * the previous figure stays on screen until `install`, so a half-typed edit doesn't blank the
     * canvas. Nothing waits holding the player, which draws on meanwhile.
     */
    prepare(doc: string, sheets: string[], names: string[], files: any): Promise<any>;
    /**
     * As `prepare`, from a figure that `pencil compile` wrote, in place of sources: nothing is
     * parsed. A file from another build of Pencil is an error that says to compile it again.
     */
    prepare_compiled(bytes: Uint8Array | number[]): Promise<any>;
    /**
     * Computes the CPU side of a frame without drawing, to measure that cost. Returns
     * the number of stroke segments.
     */
    prepare_only(time: number, dpr: number): number;
    /**
     * A param's range this frame, as `[min, max]`. An end that follows other params is read
     * from them, so a page's control can stop where the figure does.
     */
    range(name: string, time: number): Float64Array;
    /**
     * How much room each readout needs, as JSON `[[width, height], …]` in ems, so that nothing
     * beside it moves as it changes: the most it takes at the moments a reader can reach that
     * are tried, from this time and the params the page holds. A build works out the same with
     * the same fonts.
     */
    readout_room(time: number): string;
    /**
     * What the figure's readouts say at a time, as JSON: for each label with no place, in the
     * order it's written, its text and what's laid out of it, in ems, for the page to set beside
     * the figure (`readout_json` in the core).
     */
    readouts(time: number): string;
    release(): void;
    /**
     * Hands a param back to its time binding.
     */
    release_param(name: string): void;
    /**
     * Follows the canvas to a new size in device pixels, as the page lays it out again. What
     * depends on the size is made again on the next draw.
     */
    resize(width: number, height: number): void;
    /**
     * The page's text size where the figure is, in CSS pixels, which an `em` is.
     */
    set_em(em: number): void;
    /**
     * Gives the player the page's way to measure text, for laying out expressions:
     * `(text, size in device pixels, is math) => width in device pixels`.
     */
    set_measure(measure: Function): void;
    /**
     * Takes a param over from its time binding, at this value.
     */
    set_param(name: string, value: number): void;
    /**
     * Whether the reader asked for less motion. A view then goes where it's asked at once.
     */
    set_still(still: boolean): void;
    /**
     * The earliest time a param's own binding reaches a value, so play can carry on
     * from where a reader left it. The binding is sampled, not inverted.
     */
    time_for(name: string, value: number): number;
    /**
     * Panics, which traps in WASM as a panic inside wgpu would, leaving this player unusable,
     * for testing that a page gets past one.
     */
    trap(): void;
    /**
     * A binding's value this frame, or NaN if it doesn't exist this frame.
     */
    value(name: string, time: number): number;
    /**
     * The wgpu backend in use: `BrowserWebGpu` or `Gl`.
     */
    readonly backend: string;
    /**
     * This player's number, for `let_go`.
     */
    readonly id: number;
    /**
     * Whether the GPU device is lost.
     */
    readonly lost: boolean;
}

/**
 * A figure compiled and with its pipelines made, by `Player.prepare`, for that player's `install`.
 * Free one that's not installed, as when a newer figure took its place, to let go of its GPU
 * resources at once.
 */
export class PreparedFigure {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
}

/**
 * A document's design size, as JSON `[width, height]`, to shape its canvas before a player
 * exists to draw on it.
 */
export function figure_size(doc: string, sheets: string[], names: string[], files: any): string;

/**
 * A compiled figure's design size, as `figure_size` gives a document's.
 */
export function figure_size_compiled(bytes: Uint8Array | number[]): string;

/**
 * Which build of the core this is, as a compiled figure's `.json` writes it under `build`. Only
 * a figure with the same one can be loaded, so a build checks before a reader finds out.
 */
export function fingerprint(): string;

/**
 * LaTeX, as Desmos and MathLive copy it, as Pencil text, or the reason it has no Pencil form.
 * `functions` are the names the figure defines with `fn`, which a letter before parentheses
 * calls rather than multiplies. A page passes pasted text here when `is_latex` says it's LaTeX.
 */
export function from_latex(latex: string, functions: string[]): string;

/**
 * The built-in functions as JSON pairs of how they're written and their MathJSON heads, so a page
 * can write a head back as Pencil text.
 */
export function functions(): string;

/**
 * How text reads, stage by stage, as JSON: its tokens, then the expression it is or the
 * document's statements and IR. The AST page shows it.
 */
export function inspect(src: string): string;

/**
 * Whether pasted text is LaTeX rather than Pencil.
 */
export function is_latex(text: string): boolean;

/**
 * Lets go of a player's GPU device by its number (`Player.id`), and forgets what it was to say
 * when that's lost. For a player that can't be used any more, after a trap: its device would
 * otherwise live on, and the page's callback with it.
 */
export function let_go(id: number): void;

/**
 * The colors these sheets name, as a JSON object of CSS colors, so a page can match the figure
 * it holds without its own copy of the palette.
 */
export function named_colors(sheets: string[], names: string[], files: any): string;

/**
 * What an editor writes as symbols are typed, as JSON: `names`, each written for its name after
 * a backslash, as `\to` is `→`, and `digraphs`, each written for what's typed in a label's text,
 * as `->` is. Pencil's text is the symbol, so this is only for a keyboard that lacks it.
 */
export function symbols(): string;

/**
 * The files a text uses itself, by name, each found from `name`, which is where the text came
 * from. A page fetches them, asks the same of each, and hands them all to `load`.
 */
export function uses(name: string, text: string): string[];

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_player_free: (a: number, b: number) => void;
    readonly __wbg_preparedfigure_free: (a: number, b: number) => void;
    readonly figure_size: (a: number, b: number, c: number, d: number, e: number, f: number, g: any) => [number, number, number, number];
    readonly figure_size_compiled: (a: number, b: number) => [number, number, number, number];
    readonly fingerprint: () => [number, number];
    readonly from_latex: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly functions: () => [number, number];
    readonly inspect: (a: number, b: number) => [number, number];
    readonly is_latex: (a: number, b: number) => number;
    readonly let_go: (a: number) => void;
    readonly named_colors: (a: number, b: number, c: number, d: number, e: any) => [number, number, number, number];
    readonly player_act: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly player_backend: (a: number) => [number, number];
    readonly player_create: (a: any, b: number) => any;
    readonly player_destroy: (a: number) => void;
    readonly player_drag: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly player_draw: (a: number, b: number, c: number) => [number, number, number, number];
    readonly player_grab: (a: number, b: number, c: number, d: number, e: number) => [number, number, number];
    readonly player_grabbed: (a: number) => number;
    readonly player_handle_places: (a: number, b: number) => [number, number, number, number];
    readonly player_id: (a: number) => number;
    readonly player_info: (a: number) => [number, number];
    readonly player_install: (a: number, b: number) => [number, number];
    readonly player_lose_device: (a: number) => void;
    readonly player_lost: (a: number) => number;
    readonly player_moving: (a: number) => number;
    readonly player_nudge: (a: number, b: number, c: number, d: number, e: number) => [number, number, number, number];
    readonly player_on_lost: (a: number, b: any) => void;
    readonly player_prepare: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: any) => [number, number, number];
    readonly player_prepare_compiled: (a: number, b: number, c: number) => [number, number, number];
    readonly player_prepare_only: (a: number, b: number, c: number) => [number, number, number];
    readonly player_range: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly player_readout_room: (a: number, b: number) => [number, number, number, number];
    readonly player_readouts: (a: number, b: number) => [number, number, number, number];
    readonly player_release: (a: number) => void;
    readonly player_release_param: (a: number, b: number, c: number) => void;
    readonly player_resize: (a: number, b: number, c: number) => void;
    readonly player_set_em: (a: number, b: number) => void;
    readonly player_set_measure: (a: number, b: any) => void;
    readonly player_set_param: (a: number, b: number, c: number, d: number) => void;
    readonly player_set_still: (a: number, b: number) => void;
    readonly player_time_for: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly player_trap: (a: number) => void;
    readonly player_value: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly symbols: () => [number, number];
    readonly uses: (a: number, b: number, c: number, d: number) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h0cd7678f3e2d1801: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h0cd7678f3e2d1801_48: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h0cd7678f3e2d1801_50: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h0cd7678f3e2d1801_51: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h146efee13ab832c2: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__hbfc07663410b5fe0: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen__convert__closures_____invoke__h3c17ef8c537ad48f: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen__convert__closures_____invoke__h3c17ef8c537ad48f_49: (a: number, b: number, c: any) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_destroy_closure: (a: number, b: number) => void;
    readonly __externref_drop_slice: (a: number, b: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
