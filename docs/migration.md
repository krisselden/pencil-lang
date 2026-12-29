# Moving the site's figures to Pencil

This is where the move is tracked: the order to work in, what's done, and under that every figure source in the site's posts,
what each one is as mathematics, what a reader does with it, what Pencil already has for it, and what it lacks. `goals.md` holds
what's open in the language and the host in general, and points here for the site.

The inventory was written on 2026-11-14 by a session that read the site's components against Pencil as of `e62e58e`. The order
and the log below are kept by hand since. A figure's entry is updated when it's ported or when what it lacks is built, and
nothing else in the inventory has been reread.

## Order

Where the move stands, and which step is next, is in [issue 7](https://github.com/krisselden/pencil-lang/issues/7) and the
issues it lists, since 2026-11-21. The steps below are the plan, and the record of what each found.

Set with Kris on 2026-11-14. **The Doyle series goes first:** it's the furthest along and likely the first to be
published. Its four posts are worked in the series' order: `doyle-spiral-shader`, `doyle-spiral-period`, `doyle-spiral-touch`,
`doyle-spiral-solve`.

**The shader post's three GLSL figures stay GLSL:** `doyle.glsl` (`DoyleSpiral`, the hero), `gradient.glsl` and
`circle-distance.glsl`. The post is about writing a shader, so the shader is the subject and not a way to draw one. They keep the
site's `Shader.astro`, beside Pencil figures on the same page. That takes two features off the list, since nothing else in the
posts needs them: a fill that reads the pixel's position, and a field that names its nearest circle.

A post doesn't have to move all at once. A figure that isn't ported keeps drawing through the site's own system, so each step
below can ship when it's done.

0. **The host, before any post:** the element as a package and the Astro component (`goals.md`, The host). Tried on
   `pencil-lang.dev`, then on a figure that's already done. `SquareZ` in the shader post is the smallest, and `LatticeMapping`
   and `RollTube` in the period post are the ones with controls.

   **Built 2026-11-15:** `@pencil-lang/figure` in `packages/figure`, with `<Figure>` for Astro, and `pencil-lang.dev` draws
   through it. Left: the blog installs it and one done figure goes through it. The blog is on the same Astro, 7.

   **Tried 2026-11-17, in a scratch copy of the blog:** the package, packed as npm would ship it, installs there, and a
   page with the squaring figure builds with `pencil` and again without it, from the figures the first build kept
   (`goals.md`, The blog on Pencil). The figure runs. Left: publishing the package to npm, which is Kris's to do, then the
   same in the blog itself, with `SquareZ` in its post. Found on the way: the blog's theme toggle sets `data-theme` on
   the page, and the element picked a figure's dark sheets by `prefers-color-scheme` alone, so a reader who toggled would
   have had the page in one theme and its figures in the other.

   **Published 2026-11-17** as `@pencil-lang/figure@0.0.1`. **Built 2026-11-18,** for 0.0.2: a figure follows the
   scheme a page pins with `color-scheme` in its CSS, which the blog's toggle already sets, for its sheets and its
   poster (`packages/figure/src/scheme.js`). Left: publishing 0.0.2, and `SquareZ` in its post.
1. **Keyboard use, with the host.** Kris: accessibility matters, so a ported figure keeps the keys it has on the site, and none
   is ported without them. Twelve figures have them (see "Keyboard, hover and linked panels").
   1. Each handle is something a reader can tab to, named for its point, with a visible focus.
   2. Arrow keys move the focused handle, a small step, and a larger one with Shift, as the site does. The core takes the nudge
      through the handle's own inverse, which `drag_value` already does for a pointer, and keeps the param in its range.
   3. ← and → step beats.

   **Built 2026-11-14** in the element, and tried on `004-bounds`, which has both a handle and steps (`goals.md`, The
   element). Left: a screen reader hasn't been tried on it.
2. **`doyle-spiral-shader`.** Of its 12 sources, 3 stay GLSL and `SquareZ` is done. The other 8:
   1. Ports with what exists, done on 2026-11-15: `ScaledCopy` (`014-scaled-copy`), `LogNearest` (`015-log-nearest`) and
      `UnwrapMorph` (`016-unwrap`), whose one circle per period turned out to be a range.
   2. A color per instance in `curves` and `dots`: `ArmColors`, which the period post places too. **Built 2026-11-24:** a
      collection's `stroke` and a `dots` fill read its variables and `with` names (`language.md`, `decisions.md`), and
      `ArmColors` is `017-arm-colors`.
   3. Dragging a point in two dimensions (see below for its shape): `FloorCell`. **Built 2026-11-18:**
      `handle z sets a = pointer.x, b = pointer.y`, one handle setting two params (`language.md`, `decisions.md`). It
      unblocks `FloorCell`'s free point, and `CircumcircleDemo`'s and `CircumNormals`' corners, which are ports now.
      **Done 2026-11-29:** `FloorCell` is `019-floor-cell`, one figure rather than the two planned here: its two plots sit
      in one plane, the line over the grid, so it needed no panels of different sizes (below).
   4. Panels of different sizes, which with the drag ports `FollowPixel` and `PowerViews`. **Built 2026-11-30:** a panel takes
      `span` columns, as CSS's `grid-column: span 2` (`language.md`, `decisions.md`), so a wide panel sits under two or over
      them by where it comes in the document. Left: the two ports. **Done 2026-11-30:** `FollowPixel` is
      `021-follow-pixel`, its close-up across both panels under them, following z by a `fit` in a panel with no handle,
      and `PowerViews` is `022-power-views`, its strip over the pair, with z dragged by a handle in each view of the plane.
   5. `ZoomLoop`, which needs design: a clock that doesn't loop, and a chart whose axis rescales. Its spiral half is a port.
      **Done 2026-12-02:** `023-zoom-loop`, with `duration ∞` and the element's `start-time` (see the figure's notes).
3. **`doyle-spiral-period`.** `LatticeMapping` and `RollTube` are done, and `ArmColors` comes from step 2. That leaves one port,
   `CameraLog`. It's the first post that can be all Pencil, and it can be done before the shader post's later steps. **Done
   2026-11-24:** `CameraLog` is `018-camera-log`, so every figure of the post is a corpus figure. Placing them waits on the
   package's release and on sliders in the element.
4. **`doyle-spiral-touch`.** `BoundsConstruction` is done, and `ScaledCopy` comes from step 2.
   1. Port: `LimaconTangency`. **Done 2026-11-30:** `020-limacon-tangency`, with the view refitting on k and not on a
      drag, as the site's does.
   2. Newton's steps as values: `DoyleFlower`.
      **Done 2026-12-16:** `028-doyle-flower`. Its steps are a `sequence` whose terms carry each step's values and
      gradients, and its view is sized from `solve`'s answer, so it's locked to the circles. Its residual is a plain
      number, not in exponent notation (issue #49), and its legend is the page's.
   3. A view that pitches and that the reader turns: `LevelCurve`. Turning it needs keys too.
      **Done 2026-12-04:** `024-level-curve`, with `up: z`, `pitch` and `handle view` (see "The three 3D figures").
   4. `SkewSliders`, which needs design: a button that runs a step and writes params. It needs Newton's steps too.
      **Done 2026-12-16:** `027-skew-sliders`. The button is an `action`, with the step's slopes as `∇F` and `∇G`.
      "All six touch" is a label in the figure, shown by its sheet, since a readout that's hidden says a dash.
5. **`doyle-spiral-solve`.** Nothing is done and nothing is a port.
   1. `NewtonLine`, once unequal axis scales are settled one way or the other.
      **Done 2026-12-16:** `030-newton-line`. The document draws a unit of y 0.27 as long as one of x and says so, which is
      the site's stretch. Kris picked it over 0.5 on seeing both.
   2. `DigitsChart`: Newton's steps from step 4, scaling y in the document, and without hover until that's decided. What hover
      shows has to be reachable by keys.
      **Done 2026-12-16:** `029-digits-chart`. A step slider picks the bar the readout is about, in place of hover, so
      keys and touch reach it. A digit is drawn 0.19 tall, the chart's own vertical scale, and the error is said as
      10 to minus its digits.
   3. `NewtonDoyle` last, since it needs Newton's steps, the turning view, panels of different sizes and moves between views.
6. **After the series,** by what's closest:
   - `limacon`: `MedianConstruction` and `TriangleLayers` are ports. `LimaconConstruction` needs beats per panel, or linked
     elements.
   - `circumcenter`: `circumcircle.glsl` is a port by extending `011-circumcircle`, which was written from it and is close.
     `CircumCot` is a port. `CircumcircleDemo` and `CircumNormals` are ports once step 2's drag exists.
   - `involute`: `Unroll` is done, so the post only needs the host.

**Not being ported:** the shader post's three GLSL figures, and the home page's hero (`hero.glsl`), which Kris wouldn't bother
with either. The logo can stay the site's own.

**How a point is dragged in two dimensions.** From Kris, on what Desmos does and how it feels:

- **A point written from two params is dragged by setting them.** Desmos allows this only for a point that is `(a, b)` or
  `a + b·i`, and that's the rule to take: the point's coordinates are the params, so there's nothing to invert, and each param
  stops at its own range. `FloorCell`'s free point, `CircumcircleDemo`'s and `CircumNormals`' corners, and `FollowPixel`'s w are
  all this. **Built 2026-11-18,** written out rather than inferred, as Kris prefers: `handle z sets a = pointer.x,
  b = pointer.y` for `z = a + b·i`. A point `(a, b)` gives the same two lines.
- **Anything else keeps an explicit inverse,** as `handle P sets a = …` has now, extended to give a point for two params:
  `FollowPixel`'s z in the spiral sets w through the inverse map, and `PowerViews`' z is dragged in two panels. **Built
  2026-11-18** in the same form: each of the two params gets its own expression in the pointer, which can read it as a point
  (`real(ln(pointer))`), as Kris's lattice does with `z = a + b·ω`. `FollowPixel`'s z by its inverse map can be written now;
  that figure and `PowerViews` waited on panels of different sizes (step 4), built on 2026-11-30.
- **No inverse is solved for.** Desmos also drags a point that's a function of one param by solving for it, which is convenient,
  and has two faults Kris has met: the param can jump out of its range, and when several handles share a param, some one-to-one
  and some many-to-one, dragging a many-to-one handle makes the others jump between its solutions. The explicit conversion is
  easier to understand. So "automatic inverses" (`decisions.md`, Not built from the specs) stays not built.

**The blog's constrained points, as handles** (checked 2026-11-18). A blog handle takes `constrain`, a function from the
pointer to the nearest allowed point (`src/lib/plot.ts`). Every use in the posts is below, with its region and the handle
that gives it. A curve is one param and its expression; a region of the plane is two params, whose ranges give a box in
their own coordinates (a parallelogram on a lattice, with `z = a + b·ω`), and anything else is in the two expressions,
which are the constrain function written out. None needed anything the language lacks: `min`, `max`, `clamp`, `atan2`,
`ln` of a point and a `fn` were enough. `crates/pencil-core/tests/constrain.rs` drags every one of them but the
`LimaconConstruction` drivers and compares where it lands with the blog's function, ported to Rust: `BoundsConstruction`
and `LogNearest` in the corpus figures themselves, the rest as the handle in the table in a small figure. The drivers are
argued from the form only: each is z₁'s handle about another point the construction finds (x₂, the hub), and the
construction isn't ported.

| Figure, point | Region | Handle |
|---|---|---|
| `FloorCell`, the free point | A rectangle in the plane (not a box in the lattice's coefficients) | `handle P sets px = pointer.x, py = pointer.y`, the rectangle as the two ranges. Done in `019-floor-cell`, a shorter rectangle (below) |
| `FollowPixel`, w | A rectangle on the grid | The same. Done in `021-follow-pixel` |
| `FollowPixel`, z | The rectangle's image in the spiral | `handle z sets wx = real(to_grid(pointer)), wy = imag(to_grid(pointer))`, with `fn to_grid` the log and the linear map back; the ranges keep w in the rectangle. Done in `021-follow-pixel` |
| `PowerViews`, z (in two panels) | A rectangle with two disks taken out, about 0 (radius 0.25) and 1 (radius 0.1), pushed out along the radius | `fn out(p, c, r) = c + (p - c)·max(1, r/max(abs(p - c), 1e-12))`, and `zx = real(out(out(pointer, 0, 0.25), 1, 0.1))`, `zy` its `imag`; the rectangle as the ranges. Done in `022-power-views`, a handle in each view of the plane, and a pointer right on a center goes out along 1 (below) |
| `CircumCot`, B | A segment of y = 1 | `handle B sets m = pointer.x`, with `m in 0.12..2.1` |
| `CircumCot`, C | The circle about 0 through B, whose radius follows m | `handle C sets phi = atan2(pointer.y, pointer.x)` |
| `LimaconTangency`, z | The limaçon, by the pointer's angle about 1 | `handle z sets angle = atan2(pointer.y, pointer.x - 1)`. Done in `020-limacon-tangency` |
| `MedianConstruction`, C; `LimaconConstruction`, C | An arc of the unit circle, 15° to 40° (45° in the second) | `handle C sets phi = atan2(pointer.y, pointer.x)`, the arc as the range |
| `MedianConstruction`, z | An arc whose ends follow C: \|β\| ≤ 2φ − 1.5° | `handle z sets beta = atan2(pointer.y, pointer.x)`, with `param beta in -(2·phi - 1.5·π/180)..2·phi - 1.5·π/180` |
| `LimaconConstruction`, z₁ and each panel's driver | A circle about a point the construction finds (x₁, x₂, the hub) | `handle z1 sets t = atan2(pointer.y - x1.y, pointer.x - x1.x)`; several handles set t |
| `BoundsConstruction`, P; `LogNearest`, x | An arc; a segment | Done, in `004-bounds` and `015-log-nearest`. `LogNearest`'s lower end differs (below) |
| `TriangleLayers`, eˢ; `FloorCell`, x | A segment of a line | `handle E sets es = pointer.x`. `FloorCell`'s is done in `019-floor-cell`, `x = pointer.x + 3` |

What doesn't carry over, none of it a region:

- **`LimaconConstruction` nudges t off one angle,** where two of its lines coincide and the construction has no answer. In
  Pencil the construction's values are absent there instead (`language.md`, Values that may not exist), so nothing is
  needed. Writing the nudge would take `sign` or `floor` as a conditional.
- **`PowerViews` clamps to the rectangle first, then pushes out of the disks;** a handle's expressions come first and its
  ranges after. They agree wherever the disks are clear of the rectangle's edges, as they are.
- **`FollowPixel`'s z reads the log's angle,** which jumps by a turn on the negative real axis, so w jumps by the period
  there, in the blog as here.
- **`PowerViews` drags z in two panels** of different sizes, which step 4 built on 2026-11-30. Done in `022-power-views`
  with a handle in each.
- **`PowerViews` leaves a pointer right on 0 at 0 in the blog,** where z has no log, so no power of it is drawn, and one
  right on 1 at 1, where k and log z are 0: its push divides by the distance, or by 1 when that's 0. 0 is the middle of the
  view of the circles, so a click can land right on it. `022-power-views` takes such a pointer out along 1, to 0.25
  or 1.1: `fn radius(d) = d + max(0, 1e-12 - abs(d))` gives it a way out, and `out` scales `radius(p - c)`.
- **`LogNearest`'s x stops at 0.72 in `015-log-nearest`,** and at e^−0.35 + 0.02 ≈ 0.7247 in the blog, so below 0.7247 the
  corpus lets x go 0.0047 further. Left as it is.

**A field, and what a style can read of it.** The inventory asked for "a field that names its nearest circle" so that
`DoyleSpiral`'s arms could be colored. Kris's point: that shader isn't a list of circles drawn fast. It samples a pixel and asks
which circle of infinitely many is nearest, and nothing in it could be traced, so it doesn't reconcile with styling a mark by its
instances. Nothing in the posts needs this now. If something does, the direction is that what a style can read of a mark depends
on the mark's form, as it already does in practice: a field offers `self.dist`, a curve `self.t`, a curve in space `self.z`, a
dot `self.x` and `self.y`. A field would offer the pixel's position and values it computes there, such as which cell it's in,
and a form that can't offer a name says so. That's a set of names per form, and not every form has every one.

**Done so far**

| Date | What | For |
|---|---|---|
| 2026-11-05 | `corpus/003-unroll`, `004-bounds` | `Unroll`, `BoundsConstruction` |
| 2026-11-06 | `corpus/006-square`, `007-lattice` | `SquareZ`, `LatticeMapping` |
| 2026-11-14 | Points in space, a viewport's `yaw`, `self.z` along a curve, and `corpus/013-tube` | `RollTube` |
| 2026-11-14 | A range that follows other params: `param p = 2 in 0..q step 1` | The p ≤ q of `LatticeMapping`, `ArmColors`, `DoyleFlower` |
| 2026-11-14 | `pencil build`, posters, and the element's poster and `<source>` children | Every figure (`goals.md`, The host) |
| 2026-11-14 | Handles a reader can tab to, arrow keys that move them, and ← → for beats | The 12 figures with keys on the site |
| 2026-11-15 | `corpus/014-scaled-copy` | `ScaledCopy` |
| 2026-11-15 | `corpus/015-log-nearest` | `LogNearest` |
| 2026-11-15 | `corpus/016-unwrap`, and one circle per period as a range | `UnwrapMorph` |

**How it was checked.** Every component was read, with the libraries it draws through (`plot.ts`, `construction.ts`, `wire3d.ts`,
`doyle.ts`, `Shader.astro`). On the Pencil side, every "lacks" claim below was checked against `language.md` and the code, and the
ones marked *(tried)* were written as small `.pen` files outside the repo and run through `pencil ir` or `pencil render`. The
error a probe gave is quoted where it's the evidence.

**Counting.** The posts place 33 figures from 31 sources: `ScaledCopy` is in two posts, and so is `ArmColors`, with different props.
The home page's hero canvas and the header's logo are listed apart, at the end. Tiers are the site's `size` prop (`hero`, `primary`,
`supporting`), and `aside` for a figure floated beside the text in a `SideFigure`.

**Sizes.**

- **Done:** a Pencil figure is already this figure.
- **Port:** everything it needs exists today.
- **Feature:** a port once one named feature exists (or two, where said).
- **Design:** needs a decision about the language or the model before it can be built.
- **Stays:** stays the site's own shader, by Kris's choice (see Order).

## The whole list

| Component | Post | Tier | Pencil today | Lacks | Size |
|---|---|---|---|---|---|
| `CircumcircleDemo` | circumcenter | supporting | Related: `011-circumcircle` | Dragging a point in two dimensions (built 2026-11-18) | Port |
| `circumcircle.glsl` | circumcenter | supporting | Part: `011-circumcircle` | Nothing, without its hue drift | Port |
| `CircumNormals` | circumcenter | supporting | None | Dragging a point in two dimensions (built 2026-11-18) | Port |
| `CircumCot` | circumcenter | supporting | None | Nothing | Port |
| `Unroll` | involute | primary | Same: `003-unroll` | Nothing | Done |
| `LimaconConstruction` | limacon | primary | Related: `lab/explainer` | Separate beats per panel | Design |
| `TriangleLayers` | limacon | primary | None | Nothing | Port |
| `MedianConstruction` | limacon | primary | Related: `lab/explainer/limacon/pedal.pen` | Nothing | Port |
| `DoyleSpiral` (`doyle.glsl`) | doyle-spiral-shader | hero | Related: `007-lattice`'s spiral | Not being ported. It would lack coloring a field by which circle is nearest | Stays |
| `ScaledCopy` | doyle-spiral-shader, doyle-spiral-touch | aside | Same: `014-scaled-copy` | Nothing | Done |
| `FollowPixel` | doyle-spiral-shader | primary | Same: `021-follow-pixel` | Nothing | Done |
| `gradient.glsl` | doyle-spiral-shader | aside | None | Not being ported. It would lack a fill that reads the pixel's position | Stays |
| `circle-distance.glsl` | doyle-spiral-shader | supporting | Related: `001-circle` with `bands.style` | Not being ported. It would lack a fill that reads the pixel's position | Stays |
| `SquareZ` | doyle-spiral-shader | aside | Same: `006-square` | Nothing | Done |
| `PowerViews` | doyle-spiral-shader | primary | Same: `022-power-views` | Nothing | Done |
| `UnwrapMorph` | doyle-spiral-shader | primary | Same: `016-unwrap` | Nothing | Done |
| `LogNearest` | doyle-spiral-shader | supporting | Same: `015-log-nearest` | Nothing | Done |
| `FloorCell` | doyle-spiral-shader | supporting | Same: `019-floor-cell` | Nothing | Done |
| `ArmColors` | doyle-spiral-shader, doyle-spiral-period | primary | Same: `017-arm-colors` | Nothing | Done |
| `ZoomLoop` | doyle-spiral-shader | primary | Same: `023-zoom-loop` | Nothing | Done |
| `LatticeMapping` | doyle-spiral-period | primary | Same: `007-lattice` | Nothing | Done |
| `RollTube` | doyle-spiral-period | primary | Same: `013-tube` | Nothing | Done |
| `CameraLog` | doyle-spiral-period | primary | Same: `018-camera-log` | Nothing | Done |
| `LimaconTangency` | doyle-spiral-touch | primary | Same: `020-limacon-tangency` | Nothing | Done |
| `LevelCurve` | doyle-spiral-touch | supporting | Same: `024-level-curve` | Nothing | Done |
| `DoyleFlower` | doyle-spiral-touch | primary | Same: `028-doyle-flower` | Nothing | Done |
| `SkewSliders` | doyle-spiral-touch | primary | Same: `027-skew-sliders` | Nothing | Done |
| `BoundsConstruction` | doyle-spiral-touch | primary | Same: `004-bounds` | Nothing | Done |
| `NewtonLine` | doyle-spiral-solve | aside | Same: `030-newton-line` | Nothing | Done |
| `NewtonDoyle` | doyle-spiral-solve | primary | Same: `032-newton-doyle` | Nothing | Done |
| `DigitsChart` | doyle-spiral-solve | supporting | Same: `029-digits-chart` | Nothing | Done |
| Hero canvas (`hero.glsl`) | home page | — | None | Field coloring, pointer as input, a page overlay | Design |
| Logo (`FlowerMark`) | every page | — | None | Output as SVG | Design |

Keyboard use isn't in this table, because no figure needs it to be ported, but twelve of them have it on the site and would lose
it. See "Keyboard, hover and linked panels".

## What every port needs from the host

The site wraps each figure in HTML that Pencil doesn't own, and `<pencil-figure>` doesn't build any of it yet:

- **Controls from params.** Since 2026-11-27 the element has them: `<pencil-figure controls>`, which the Astro component writes
  at build, with a param's caption, `param q "arms" = …`, as its words, and radios, a select or a checkbox for a choice
  (`language.md`, Controls and readouts). The playground (`web/playground.js`) builds its own from the same `info`. Every
  interactive figure here has them. A slider whose maximum follows another (p ≤ q in `ArmColors`, `DoyleSpiral`, `DoyleFlower`, `LatticeMapping`)
  is said in the document since 2026-11-14: `param p = 2 in 0..q step 1`, which the figure enforces and a page reads through
  `info.params` and `figure.range` (`language.md`, Documents). Five layer checkboxes (`TriangleLayers`) are choices
  `{"off": 0, "on": 1}` read by `show` *(tried)*, so a host only needs to draw a two-option choice as a checkbox.
- **Readouts.** Most figures have a one-line monospace readout of computed values. Since 2026-11-27 a `label` without `at` is
  one, said beside the figure in the element's controls, with a label's `digits`, `format` and `$…$`. The element's `value`
  reads any binding too (`004-bounds` keeps `ring_count` for this). The formatting a label lacks is still the page's: fixed decimals with a sign column,
  exponent notation with superscript exponents (`DigitsChart`, `NewtonDoyle`, `DoyleFlower`), and yes/no text (`CameraLog`).
- **Captions and step counts.** Beat captions and `i / n` exist in the core. `BoundsConstruction`'s port already has them.
- **Legends, colored identities and panel titles with formulas.** `LatticeMapping`'s legend and live identity, `Unroll`'s colored
  sentence, `NewtonDoyle`'s axis names over the plot. A panel's title and formula are Pencil's; the rest stays page HTML, using the
  element's `colors`.
- **Thumbnails.** `VisualToc` clones a plot's SVG or captures a shader's frame for its cards. A figure would need a capture from the
  element's canvas.
- **Tap to pause, pausing offscreen, a still frame for reduced motion.** The element has all three already.

## The five shaders

**Three of the five stay GLSL** (see Order): `gradient.glsl`, `circle-distance.glsl` and `doyle.glsl`, which are the shader post's
subject. What's below about them is what a port would have taken, kept in case that changes. `circumcircle.glsl` is still a
port, and `hero.glsl` was always the site's.

Pencil draws fields and styles them with expressions, and `011-circumcircle` and `012-limacon` are ports of shaders like these. What
it can't do, checked for all five:

- A style value can't read where the pixel is. `fill: rgb(255·x, 0, 0)` is "unknown name `x`", on a facet and on `paper` alike, and
  `paper` can't read `self.dist` either *(tried)*.
- A stroke can't change color along its length: `stroke: hue(self.t)` is "unknown name `self.t`", which only `width` has *(tried)*.
- A segment and a polygon have no sides ("`s` has no sides"), and a region's `::outside` takes no `fill_opacity` *(tried)*, so a
  glow around a straight line has to be its distance written as an `sdf` curve. That works.

**`gradient.glsl`: color = (x, y, 1).** The point of the figure is position as color, so it isn't decoration. Not expressible
honestly. Two half-plane `sdf` curves, `x − 2` and `y − 2`, with `blend: add` and fills from `self.dist`, render the same picture
*(tried)*, but that reads a coordinate as a distance. **Needs:** a fill that reads the pixel's position, for instance `self.x` and
`self.y` in fills as `dots` already have in sizes, or a mark that is the whole plane.

**`circle-distance.glsl`: d = |z| − r, used three ways.** Blue set by the sign of d, a wave `0.05·cos(200(d − 0.05t))`, and a Moffat glow
`h / (h⁴ + 15d⁴)^¼`, added and run through `tanh`. Sliders for r and h. All of the circle is expressible today: `circle(0, r)` with
`::inside` and `::outside` fills from `self.dist` and `time`, `blend: add`, and `paper { tone: tanh }`, as `012-limacon` does, with
params r and h. The wave and glow are the subject (the uses of a distance), not decoration. Only the gradient under it, carried over
from the figure before, needs the same position-in-a-fill feature. Without it, it's a port on a plain background.

**`circumcircle.glsl`: the circumcircle of three points chasing each other along a Lissajous curve.** `011-circumcircle` is a part of
it, restyled: the curve, the triangle, the corners and the circle, with both sides lit additively so the plane doesn't flash as the
circle turns through a line. Still to add, all expressible today:

- The params: speed, glow, x and y frequencies (`step 1`), phases, the offsets of B and C, and the two show toggles as choices.
  Speed is better as the element's `playbackRate` than as a param, since a `duration` can't read a param and the loop is 2π/0.35 s.
- The centroid, its path (a parametric curve of the summed phasors), and dots at the centroid and the circumcenter.
- The triangle tinted by the sign of D = det(B − A, C − A): a region fill from `sign(D)`.
- A glow on the edges: each edge's distance as an `sdf` curve.

**Decoration:** the hue drifting around the circle with angle and time. It has no meaning, and it's the one thing that can't be drawn.

**`doyle.glsl` (`DoyleSpiral`, the shader post's hero): the Doyle spiral, every pixel mapped back to the lattice.** Its parts:

- **The shape is expressible today.** The pixel's lattice point is w = A·(ln|z| + i·arg z)/(2πi). `floor` picks its cell, and the
  distance is the least of its corners' circle distances. Written as one `sdf` curve with real `ln`, `atan2` and `floor`, it renders
  the spiral at q = 7, p = 2 without skew *(tried)*. Complex `ln` isn't allowed in a field ("a curve's field can't use `intersect`,
  `line`, `ray`, `exists` or `otherwise` directly"), since `ln(0)` doesn't exist, so `ln(sqrt(x² + y²))` and `atan2(y, x)` stand in.
- **The skew** would come from `solve`, as in `007-lattice`. Not tried inside a field.
- **The zoom loop** divides z by c(t·q·(1 + ω)), which is a function of `time`. Fields read time.
- **The arm colors are what's missing.** The color is the hue of (row mod n)/n for the nearest circle, and a field can't hand a style
  the index of what it's nearest to. `mod` can't be in a field either ("can't differentiate `Mod` yet") *(tried)*.
- **The other route is a `circles` collection.** It can color each circle's `::inside` by its own variables *(tried)*. But sides are
  capped at 256 a collection (300 gives "`cc` has 300 circles with sides, and the limit is 256" *(tried)*), and they cost about
  0.09 ms a circle. A rough count from the lattice's area in log space puts q = 24 at about 400 circles above half a pixel on a
  page-sized canvas, so it's over the cap and about 35 ms a frame.
- **Needs:** a field that names which circle a pixel is nearest, which a style can color, or instanced sides with culling, which
  `goals.md` already names as the way past the cap.
- **Decoration:** `0.6·tanh(−d·px) + 0.4` darkens each circle toward its rim, and has no meaning.

**`hero.glsl` (home page):**

- **The math:** an unskewed Doyle spiral (q = 25, p = 9), hue by lattice axis, and the same zoom loop.
- **Everything else is decoration with no mathematical meaning:** an embossed relief lit from the pointer (`dFdx` of a height field),
  a fBm noise texture on the fills, a pool of light, and radial and size fades.
- **It also composites** premultiplied over the page's paper, under CSS masks, with parameter sets per theme.
- **Pencil lacks:**
  - the pointer as an input that isn't a drag (`pointer` exists only inside `handle`)
  - screen-space derivatives and noise
  - a transparent overlay
  - the field index above
- **It's a page background, not a figure,** and probably stays a shader the site owns. Pencil could at most supply the spiral's field.

## `DigitsChart`

**A bar chart, computed live.** For the spiral a radio picks ((1,3), (2,7) or (9,25)), Newton's method runs from (0, 1). Each step's
bar is its correct digits, −log₁₀|(F, G)|, capped at 16. It also has:

- guides at 4, 8 and 12, a dashed limit at 16
- a value label on each bar, and "step i" under it
- series that stop at convergence
- hover: the bar under the pointer goes solid, and the readout gives that step's error in exponent notation.

**As marks, nearly all of it exists.**

- A bar is a `region` of four points with a computed height.
- `{digits}` labels its value.
- The guides are segments.
- A bar past convergence hides with `show: e − 1e-14`, which compiles *(tried)*.
- Bindings evaluate in f64 on the CPU, so 16 digits are representable. The GPU only draws.

**What's missing:**

- **Newton's iterates as values.** `solve` gives only the converged answer. A step needs F and G's partial derivatives, which Pencil
  has symbolically but can't name: `D(f)(1)` and `derivative(f(x), x)` are both unknown *(tried)*. The same gap blocks
  `DoyleFlower` and `NewtonDoyle`.
- **Hover.** `:hover` doesn't parse *(tried)*, and nothing gives a frame the pointer's position.
- **Unequal scales:** 7 categories by 0–18 digits at 2:1. A view always has equal scales (decision of 2026-11-06), so the document
  would scale its own y, which for a chart is harmless.
- **Charts in general.** PLAN's charts aren't built, but this one doesn't need them: it is marks over computed values.

## The three 3D figures

None of them uses depth sorting, hidden-line removal or lighting. All three are orthographic, and what each needs beyond a dropped
coordinate:

| Figure | Surface and marks | Reader turns it | Translucent polygons | Grid lines on a surface | Clipping | Drawn over what |
|---|---|---|---|---|---|---|
| `LevelCurve` | h = \|z − 1\| / (\|z\| + 1) over a square around 1: a 17 × 17 mesh, the floor, the level curve (the limaçon) at height 0 dashed and at k, a plane at k | Drag anywhere: yaw free, pitch clamped to 0.1–1.45 | The plane at k, fill 0.22 | Mesh lines in both directions, through 1 so the cone's tip is on them | Points off the square break the line | Fixed order: plane over mesh, level curve over both, whatever the view. A label sits at whichever plane corner is rightmost on screen |
| `RollTube` | A strip of log space bent onto a cylinder by a roll slider (0 to 1), rotated by a turn slider, rows along ω colored by row mod p, lattice dots, the period A as a dashed arrow | Sliders only, no drag | None | The rows are lines on the surface, clipped to the strip | Rows clipped to the strip by parameter | Each line is split per sample into front and back, back drawn faint (opacity 0.25) first, front strong. Dots only in front |
| `NewtonDoyle` | Two height fields, F and G over (μ, ν), as wireframes with the zero contour on the floor, the tangent plane at the current step, a 3 × 2 grid on that plane, its zero line, a normal arrow | Drag, with both views' yaw and pitch linked | The tangent plane, fill 0.16 | Wireframe lines at power-of-ten levels that fade with zoom | The tangent plane clipped to \|z\| ≤ 1.05 (Sutherland–Hodgman), wireframe broken past it | Fixed order |

What Pencil has toward these: a `fn` can project, and `curves` collections can draw a mesh, so `LevelCurve`'s marks could be written
today as 2D curves of projected points, with yaw and pitch as params on sliders. What it lacks:

- **A view the reader turns:** a drag that isn't on a mark and sets two params. A handle is on a mark and sets one (`handle P sets
  a = …`, with no second `sets`, and a `grab` holds one handle).
- **Style that changes along a line** with depth (`RollTube`'s front and back). Built: a curve's `width` and `opacity` read
  `self.z`, and the stroke is cut where they change (`language.md`, Points in space).
- **Linked views:** two panels share params already, so `NewtonDoyle`'s linked yaw and pitch would follow from the first item.
- **A polygon clipped to a box** in 3D. In 2D after projection, a region can be clipped by writing its corners, but not generally.

A 3D form (points with three coordinates and a camera in the viewport) replaces the hand projection. Built: `(x, y, z)`, drawn
looking down z, with a viewport's `yaw`, and since 2026-12-04 a `pitch`, `up: z` as `wire3d.ts` has it, and `handle view`, the
view's own handle, which a drag anywhere in the panel or the keys on it turn. `LevelCurve` is `024-level-curve`. A handle
now sets two params, and the view's is on no mark, so the first item of the list above is built, and the third follows
from it. `NewtonDoyle` is `032-newton-doyle`, and didn't need the polygon cut off at a box: its floor is laid out from the view.

## Keyboard, hover and linked panels

**Keyboard.** The site gives every draggable point arrow keys (a tenth of a grid cell, a whole one with Shift) and every
step-through construction ← and →. It comes with the host, before the posts (see Order). These twelve figures have it:

- **Handles:** `CircumcircleDemo`, `CircumNormals`, `CircumCot`, `TriangleLayers`, `MedianConstruction`, `LimaconConstruction`,
  `FollowPixel`, `PowerViews`, `LogNearest`, `FloorCell`, `LimaconTangency`, `BoundsConstruction`.
- **Steps:** `BoundsConstruction`, `MedianConstruction`, `LimaconConstruction`.

`key` isn't a statement *(tried)*, and doesn't need to be: since 2026-11-14 the element does both (`goals.md`, "The element").
It steps beats on ← and →, and each handle is a tab stop that the arrows move, through the handle's inverse at the point's
place plus a step (`frame::nudge_value`). The site's step is a tenth of a grid cell, and the element's is a hundredth of the
figure's shorter side, since a figure has no grid of its own.

**Hover.**

- `DigitsChart` highlights a bar and changes its readout, and the hero lights from the pointer.
- Every handle's ring also grows on hover and focus, which is cosmetic and the element could do.
- `:hover` isn't built (SPEC/15), and a frame has no pointer input outside a drag.

**Linked panels.** No figure points at a thing in one panel to show it in another. What they link instead:

- **A shared param:** a point dragged in one panel moves its image in the others. `FollowPixel` (w on the grid, z in the spiral)
  and `PowerViews` (z in two panels) do this, and `LimaconConstruction` does it across four panels, each with its own driver handle.
  A handle inside a panel compiles *(tried)*, and panels share params, so this is built, except that their points are free in two
  dimensions.
- **3D rotation:** `NewtonDoyle` links it across its two views.

So "pointing at a thing in one panel and seeing it in the others" (`goals.md`, Not built) unblocks no figure on the site yet.

**Separate beats per panel.** `LimaconConstruction` is four constructions in a 2 × 2 grid, sharing φ and t, each stepped on its own
(8, 6, 5 and 8 beats), with one caption that follows whichever panel moved last. A figure has one `beat`. There are two ways:

- beats per panel, which is a language change
- four `<pencil-figure>` elements that the page links through their `input` events and `value`

## Labels

**No figure sets a label with KaTeX.** KaTeX on the site is in the prose and callouts only. Every label in every figure is plain SVG
text in one of four roles (name, note, tick, display), with a halo, and Unicode for the mathematics:

- subscripts: x₁, z₂, vₖ
- superscripts: z², z⁻¹, eˢ, e⁻²ˢ, eⁱᵗ, 2⁶⁴
- primes and accents: A′, 1/z̄ with a combining macron, |z|, ω, √2

A facet's formula is HTML in italics. Pencil's labels, themes' roles and panel formulas already cover this. What's left:

- **Glyphs.** `goals.md` notes the math font has ᵗ but not ⁱ. Not checked: ˢ, ⁻ and the combining macron in the video font.
- **Text that changes with the figure.** `CircumCot`'s angle reads "C" or "180° − C", and its cotangent "cot C" or "−cot C",
  depending on the side of the chord. A label's text can't choose. Two labels with `show` in the sheet do it.
- **Labels in a collection:**
  - `PowerViews`' "+1 turn", "−2 turns" lines and `ZoomLoop`'s minute ticks vary in number. `labels` isn't a statement *(tried)*.
    `022-power-views` writes the twelve turn labels there can be, six each way, and its sheet shows those in view.
  - Where the count is fixed, writing each label works: axis numbers in `CircumcircleDemo` and `CircumNormals`.
- **Exponent notation** in readouts is the page's. A label's `digits` writes fixed decimals only.
- **Fixed screen size for right-angle marks** (`TriangleLayers`) and angle arcs at a pixel radius (`DoyleFlower`). `rightangle`'s
  `size` is in the figure's units, in the document.

## Each figure

What the summary table compresses. "Reader" is everything a reader can do besides tap to pause.

### circumcenter

**`CircumcircleDemo`** (supporting)

- **Draws:** triangle ABC, the perpendicular bisectors of AB and AC, the circumcircle about O = A + w, and vectors u = B − A,
  v = C − A, w from A. When D = det(u, v) is near 0 it draws only u and v. Grid and numbered axes.
- **Reader:** drags A, B and C freely, with keys. Readout D and R = |w|.
- **Pencil:** `circle(A, B, C)`, `perpendicular`, `midpoint` and `arrow` exist. `circle(A, B, C)` becomes a line at D = 0 rather than
  vanishing, which is truer than the site.
- **Lacks:** nothing to drag in two dimensions since 2026-11-18: `handle A sets ax = pointer.x, ay = pointer.y`. The grid
  can be a `curves` collection, and its numbers written out.

**`CircumNormals`** (supporting)

- **Draws:** the triangle, the lines at B and C perpendicular to BA and CA, meeting at A′ opposite A, right-angle marks at B and C,
  and the circle on diameter AA′.
- **Reader:** drags A, B and C, with keys.
- **Lacks:** nothing, since two-dimensional drag was built on 2026-11-18. It's a port.

**`CircumCot`** (supporting)

- **Draws:** a circle of radius √(m² + 1) about O, the chord at x = m from A = (m, −1) to B = (m, 1), C on the circle, triangle CAB,
  right triangle O, M, B, and angle arcs at O and C. Labels cot C and csc C, which change with C's side of the chord.
- **Reader:** drags B along y = 1 (m clamped) and C around the circle, with keys. Readout of C, cot C and csc C.
- **Pencil:** two one-dimensional handles. Moving B keeps C's angle, which a param φ does by itself.
- **Lacks:** nothing. The changing label text is two labels and `show`.

**`circumcircle.glsl`** (supporting): see "The five shaders".

### involute

**`Unroll`** (primary): done as `003-unroll`. The site's slider is in degrees and seeks through the inverse of the easing. The
element's play hands back at the matching time, as `goals.md` describes.

### limacon

**`LimaconConstruction`** (primary)

- **Draws:** four ruler-and-compass constructions of the limaçon, each in its own panel: squaring, pedal, conchoid, roulette.
  - All start from C = e^{iφ}, x₁ = sec φ and the orthogonal circle of radius tan φ.
  - They include inversion and reflection, a compass, Pascal's circle, and three angle marks.
  - The roulette adds 36 faint circles through 1, whose envelope is the curve.
- **Reader:**
  - Steps each panel on its own, with buttons and keys.
  - Drags C (φ, 15° to 45°) and z₁ (t) in every panel, plus a driver handle in three panels that appears from its beat.
  - A readout checks the four panels agree on |z₂ − 1| / (|z₂| + 1).
  - The views refit when a drag ends.
- **Pencil:** `lab/explainer` tells the same four constructions as one story for video, from the central circle in hyperbolic
  terms, so it's related, not the same. Handles in panels compile. `fit` ignores a param a handle has taken over, which is close to
  refitting at the end of a drag. Not checked in a browser.
- **Lacks:** separate beats per panel (see above).

**`TriangleLayers`** (primary)

- **Draws:** with a = eˢ:
  - xy = 1 and x² − y² = 1, in two branches each
  - the circle about (sinh s, 0) of radius cosh s
  - the circle about (cosh s, 0) of radius sinh s
  - the semicircle of radius e⁻ˢ
  - two filled triangles and right-angle marks
  - k = tanh s
- **Reader:** drags eˢ along the axis (1.4 to 2.3) and toggles five layers.
- **Lacks:** nothing in the language. The layers are choices read by `show`. The marks' fixed screen size becomes a world size.

**`MedianConstruction`** (primary)

- **Draws:** seven beats: Pascal's circle, a tangent meeting the ray at angle β in m, the pedal curve |m| = cosh² s·cos β + sinh² s
  of Pascal's circle seen from 0, a Thales circle, and the foot z with 1/z̄.
- **Reader:**
  - Steps, with keys. Drags C (φ) and z (β, clamped to ±(2φ − 1.5°)).
  - z appears from beat 6. Readout of β, |z|, 1/|z| and |m|.
- **Pencil:** `004-bounds` already has a pedal curve, captioned beats and a handle. β's clamp depends on φ, so it goes in a
  binding with `clamp`, not the param's range.
- **Lacks:** nothing.

### doyle-spiral-shader

**`DoyleSpiral`** (hero): stays GLSL. See "The five shaders". Controls: q 3–30, p 0–q, arms along {ω, 1, 1 + ω}, which is the choice that
`param axis in {ω, 1, 1 + ω}` was built from.

**`ScaledCopy`** (aside, in two posts): done as `014-scaled-copy`.

- **Draws:** the log spiral zᵗ with z = R·e^{iθ}, R = 1.45 and θ = 40°, eight circles on it at n = −6…1 of radius K·Rⁿ that touch
  their neighbors, a radial tick in each showing its turn, and a copy at a continuous s moving from circle 0 to circle 1, with a
  dashed trail.
- **Reader:** watches a 4.2 s loop.
- **Pencil:** zᵗ is `exp(t·log z)`, so circle n and its tick are circle 0's multiplied by zⁿ, in a `circles` collection and a
  `curves` one, and the copy is circle 0 multiplied by zˢ. The loop's timing is the site's, as beats with lengths (arrive, glide,
  leave) whose `self.life` fades the copy, and `param s` is bound to the glide, eased as the site eases it.
- **Differs from the site:** a reader can also hold s, and step the three beats with ← and →, where the site only loops. The
  poster is the site's still under reduced motion, at 1.8 s.
- **Checked:** the copy's circle, through its own field, is circle 0's image under w ↦ zˢw for s across 0 to 1, and its tick is
  too; the eight circles are that image at whole n and touch their neighbors to 1e-12; time eases s from 0 to 1 over the glide
  (`crates/pencil-core/tests/corpus.rs`). `pencil check` agrees with the oracle to 1/255 at five times and three held s.

**`FollowPixel`** (primary): done as `021-follow-pixel`, three panels: two of 400 × 380 side by side, and the close-up
under them across both and the gap, 812 × 324.8.

- **Draws:**
  - The spiral and the grid of `doyleMap(4, 12)`.
  - The cell and bounding triangle of a point w, carried into the spiral as curved shapes, and the three candidate circles with the
    nearest filled.
  - The distance circle about z = c(w), touching the nearest one.
  - A red marker when the nearest corner on the flat grid isn't the nearest circle.
  - A close-up that follows z, sized by the distance.
- **Reader:** drags w in a window on the grid, or z in the spiral (through the inverse map), with keys. Readout of the three
  distances.
- **Pencil:**
  - The map and its `solve` are `007-lattice`'s, at p = 4 and q = 12, and the way back is written out:
    `fn to_grid(z) = A·unskewed(ln(z)) / (2·π·i)`, with S undone as the linear map it is.
  - w is two params in the site's window, `handle w sets wx = pointer.x, wy = pointer.y` on the grid, and
    `handle z sets wx = real(to_grid(pointer)), wy = imag(to_grid(pointer))` in the spiral. The ranges keep w in the
    window a coordinate at a time, as the site's clamp does. Each handle is in its own panel's block.
  - The cell, its half and its corners are `019-floor-cell`'s `floor` steps and cross product. Which corner is least by a
    measure, the first of any that tie, is one `fn pick`, used for the edge distance in the spiral and for the distance
    to w on the grid.
  - The window's edge and the diagonal are segments in groups, drawn on the grid and `through spiral`. The cell and the
    triangle are regions, which can't go through a map, so in the spiral they're regions bounded by arcs written through
    it, `fn along(from, to, t) = spiral(from + (to - from)·t)`, one arc to an edge.
  - The candidates are a `circles` collection over a list of the three corners, and their centers a `dots` collection.
    The nearest is drawn over them as a circle of its own, its inside filled.
  - The solid part of the line toward the nearest center ends at `intersect(ray(z, nearest_center), nearest_circle, 0)`,
    which doesn't exist from inside a circle, so it's drawn exactly when z is outside.
  - The red ring's `show` is `pick_loses`, 1 when the grid's pick isn't the nearest and 0 when it is.
  - The spiral's view fits the window's four edges through the map, with 4% around them, as the site's `fitView`. The
    close-up's is `fit: close_frame, pad: 0`, a circle about z of three distances' radius, held between 0.15 and 1.3
    of k|z|. A fit leaves out what a handle in its own panel sets, and the close-up has no handle, so it follows z wherever
    either handle moves it. That needed nothing new.
  - `narrow.style` for a phone, as `007`, `017` and `018` have: panels of 168 × 160 over a close-up of 344 × 137.6, so a
    title fits its band, which at the wide sheet's 0.4× it doesn't.
- **Differs from the site:**
  - A readout's words can't change with a value, so where the site says `−0.09 (in), 0.11, 0.22 · grid’s pick wins`,
    Pencil says `−0.09, 0.11, 0.22 · grid’s pick −0.09`: below 0 is inside, and the grid's pick wins when its distance is
    the least. The numbers are set as mathematics, upright, which also keeps the box from cutting off the italic overhang of
    a last digit, as it did in the label's own italic.
  - The panels are 12 px apart, as the site's facets are, under 26 px bands for their titles, and the close-up is as wide
    as both with the gap, so it keeps the site's 2.5 to 1.
  - Every circle of the site's grid points is drawn, where the site leaves out those under 0.6% of the spiral's half-width,
    or 0.5% of the close-up's height: a collection costs nothing for what's too small to see. All the grid's dots are
    too, where the site keeps those in its view.
  - The corners on the grid are drawn as in `019-floor-cell`, hollow with a 1.5 px rim, and the nearest filled at 6 px;
    the site's points have a 3.5 px rim.
  - The window's edge is four dashed segments, so its dashes start again at each corner, where the site's is one loop.
  - The "0" on the grid settles off what's drawn, where the site's sits at a fixed offset.
- **Checked** (`crates/pencil-core/tests/corpus.rs`), against the map worked out in the test from the site's own Newton's
  method, `solveDoyleSkew` ported, whose μ, ν and k are `solve`'s to 1e-12:
  - The 149 circles the spiral draws are the map's circles at the site's grid points, and each touches its six
    neighbors, to a part in 10¹².
  - Across a 43 × 39 sweep of the window, its edges and corners included, and at 12 places more (the site's start, a
    cell's two edges and its diagonal, four grid points, and four where the grid's pick loses), to a part in 10¹² of |z|:
    - z is c(w), the triangle is the cell ⌊a⌋ + ⌊b⌋ω and the half the shader's test picks, and it holds w.
    - The three candidates are the map's circles at its corners, and each touches the other two.
    - The filled one has the least |z − c| − k|c| of the three, the first of any that tie, and none of the 49 circles
      about the cell has a nearer edge. Each corner is the nearest somewhere: 459, 613 and 617 times.
    - The circle about z reaches just to the filled one's edge and touches it, from inside when z is in it (1554 times)
      and from outside when it isn't (135). The solid line is drawn exactly when it isn't, from z to the filled one's
      edge, as long as the distance, toward its center.
    - The red ring is around the corner nearest w, and drawn exactly when that corner isn't the filled one's, 164 times.
      Where two corners are as near w (82 times), it's around one of them, and the first where they tie exactly.
  - The curved cell and triangle, sampled as a frame draws them, in the spiral and in the close-up, go back to their edges
    on the grid at the same parameter by the test's own inverse, to 2e-15, edge by edge and corner to corner, and their
    chords stray 0.05 px from the curve at most. The diagonal is the grid's. On the grid they're the corners.
  - A drag at c(w) gives w back, to 2e-15, one past the window's image gives the inverse kept in the window, and on the
    grid w is the pointer kept in the window. The spiral's and the grid's views don't move with w. The close-up's is
    centered on z, three distances from it up and down within 0.15 and 1.3 of k|z|, at 2.5 to 1, and the circle about z
    leaves 11.5% of its height at least. The spiral's view is within 4e-6 of its width of a fit of the window's whole
    image, and 1.2e-5 of the site's from 61 points a side.
  - At four places, each arrow key moves z and w the way it points, within 45°. At the window's corners, the two keys
    that point out of it do nothing on the grid, and in the spiral, where the corner is turned, one or two do.
  - The readout is the three distances, least first, and the grid's pick's, to two places.
  - The panels sit as said, under either sheet.

  `pencil check` agrees with the oracle to 1/255 in all three panels at eight w (the start, two corners of the window, a
  cell's diagonal, a grid point and three where the grid's pick loses), light and dark, and at the start under the narrow
  sheet. Drawn in the playground at 1633 ×
  919 and 375 × 812 (738 × 699 and 279 × 264 of its 812 × 768.8), light and dark, where at 375 the top titles overflow
  their bands, the playground having no narrow sheet; and on a bare `<pencil-figure controls>` with the site's sources,
  782 × 740 and, with the narrow sheet, 343 × 345, to the site's 782 and 343 wide. A drag of z in the spiral and of w on
  the grid, and the keys on each, moved w, and the close-up followed. A drag in the close-up does nothing: it has no
  handle, as on the site.

**`gradient.glsl`** and **`circle-distance.glsl`**: stay GLSL. See "The five shaders".

**`SquareZ`** (aside): done as `006-square`. The site builds each label from pieces measured one by one; Pencil's expressions
replaced that.

**`PowerViews`** (primary): done as `022-power-views`, three panels, a wide one over two, 732 × 696.8.

- **Draws:**
  - The steps a·w and bi·w for each power w = zᵖ, p from −n to n.
  - Circles at the powers with radius k|zᵖ|.
  - The spiral zᵗ, log z as its tangent at 1, and |z| and arg z.
  - The same steps in log space as a staircase, with lines at whole turns.
- **Reader:** slider n (1–10). Drags z in either of two panels, with keys. Readout of z, |z|, arg z and the slope.
- **Pencil:**
  - The strip is first in the document with `style panel.steps { span: 2 }`, over the site's two 360 × 340 panels 12 px
    apart, and as tall as 2.5 makes it, 292.8. The views of the plane are the site's fixed windows, 2.6 either side of 0
    across the pair and the strip as tall, so both are written from `let A = 340 / 360`, the panels' shape.
  - zᵗ is `exp(t·log z)`, as in `014-scaled-copy`, so each power, the spiral and the steps are one `fn power(t)`.
  - The steps are two `curves` collections, real parts and imaginary parts, each instance `for s in {1, -1}, j in (1 + s)
    / 2..n - 1 with m = power(s), w = power(s·j)`: from w = zʲ toward zⁿ it multiplies by m = z, and from z⁻ʲ toward z⁻ⁿ by
    1/z, real(m) copies of w and then imag(m) copies of i·w, as the site builds them. The first step, from 1 to z, is two
    curves of its own, for its stronger color, rather than a second collection.
  - An arrow whose length changes is a curve `t·v for t in 0..1` with `head: 14px; head_span: 5/6`, which holds its head to
    half the arrow, as the site's `min(14, len/2)`. An `arrow` takes no `head_span`.
  - The log view fits two corners the document works out with the site's `frameLog`, with no pad, so the turn lines and
    their labels can reach its left edge. It has no handle, so it refits on a drag as the site's does. The turn lines are a
    `curves` collection `for m in 1..turns` with `±`, and the labels are written for the six there can be each way, shown
    in the sheet by `turns`.
  - z is one handle in each view of the plane, `handle z sets zx = real(kept(pointer)), zy = imag(kept(pointer))`, from
    one `group drag()`. The slope is where the log view's line crosses x = 1, an `intersect`, so it's absent when the line is
    upright.
  - `narrow.style` is the strip over the pair at a phone's size, 168 px panels, as `017-arm-colors` and `018-camera-log`
    have, with the formulas left out.
- **Differs from the site:**
  - A pointer right on 0 or on 1 goes out of its disk along 1, where the site leaves z there (see "The blog's constrained
    points").
  - The readout writes `arg z = 41° = 0.72` where the site writes `41° (0.72)`, as mathematics rather than in a fixed
    font, with a whole number whole and a part that rounds to 0 left out, `z = 0.25` and `z = i`. Where |z| is 1 the slope
    readout is `—`, and the site's says Infinity.
  - The strip's strokes, heads and points are as big as the pair's. The site draws the strip 850 units across in 732 px,
    so its are 0.86 as big there.
  - The labels' names, log and arg, are upright, as mathematics sets them, where the site sets all of them in its italic.
  - The powers' names sit where the site's do, and the other labels settle off the lines, so `a`, `bi`, `|z|`, `arg z`,
    `log z` and the turns can sit a few pixels from the site's places. A turn line at the very top of the log view, as at
    |z| = 0.25 and n = 4, keeps its label in the panel, under it, where the site's is cut off.
  - A key moves z a hundredth of the figure's shorter side, 0.117 in the strip and 0.101 in the pair at 1633 × 919, where
    the site's moves it 0.1.
  - On a phone the narrow sheet leaves the formulas out, and the element keeps the slider and the readout behind its menu.
    The site wraps its titles onto two lines and shows both under the figure.
  - The site leaves out circles under 0.0104 across, and the figure draws them, under the powers' points.
- **Checked** (`crates/pencil-core/tests/corpus.rs`), at 11 values of z across its rectangle, its corner and the edges of
  both disks, on the unit circle and on and near the negative real axis included, and at n = 1, 2, 4, 7 and 10, against
  zᵖ by repeated multiplication, apart from the figure's exp:
  - Each step from zᵖ is an arrow from 0 to real(m)·zᵖ and one from there to zᵖ⁺ˢ, square to zᵖ and |imag(m)|·|zᵖ| long,
    and the steps reach every power from z⁻ⁿ to zⁿ once, 2n in all. The line joins the powers in order, and both views
    of the plane draw them. To a part in 10¹² of 1 + |zᵖ|.
  - The circle at zᵖ has radius k|zᵖ| and touches the next, its center k|zᵖ| + k|zᵖ⁺¹| from it; the faint circles are
    about 0 through every power but 1, and the blue and green dots are each power's length and direction. To 10⁻¹².
  - The spiral is zᵖ at each whole t from −n to n, every point it's drawn through is zᵗ, and its line passes within
    0.044 px of each power in view (under 0.1 is asserted).
  - Its velocity at 1, by a central difference on the figure's own curve, is log z to a part in 10⁸, along the tangent
    line, and the arrow on it runs from 1 to 1 + log z.
  - The log view's points are p·log z, the angle counting on and not wrapped, and exp takes them to zᵖ; each step's corner
    is the log of |z|·zᵖ, and its blue and green dots and faint lines are the logs of the plane's. To 10⁻¹².
  - The log view is the site's `frameLog` to 10⁻¹² of its width, for every z and n; the turn lines are every whole turn
    in view and no other, as wide as the view, at most five in these cases and never a seventh anywhere; each shown label
    is its line's, by the left edge, and the rest are hidden.
  - A drag in either view, at 653 pointers across and past the rectangle and in and on both disks, is the site's
    `clampZ`, to 10⁻⁹, but for a pointer right on a center; the same pointer in either view sets the same z; neither view
    moves; the log view refits.
  - Every arrow key moves z its way in both views, the two that would leave a corner of the rectangle do nothing, and Left
    beside the disk about 0 stops z on its edge.
  - The readout is z, |z|, arg z in degrees and radians, and the slope, worked out from z.

  `pencil check` agrees with the oracle to 1/255 at six settings, n from 1 to 10 with z at the start, in each half plane,
  at the corner and on the disk about 0, and under the dark sheet and the narrow one. Drawn beside the site's own figure
  at 1633 × 919 and 375 × 812, light and dark: in the playground (734 × 699 and 324 × 309 of its 732 × 696.8), and on a
  page with the element's controls and the narrow sheet below 600 px (960 × 914, and 343 × 343 of 344 × 344.3), with a
  drag in each view, the keys on each handle and the slider.

**`UnwrapMorph`** (primary): done as `016-unwrap`.

- **Draws:** one period of the lattice's circles and the rows along 1 and ω, through fₜ(u) = (e^{tu} − 1)/t + 1. At t = 0 that's the
  flat strip, and at t = 1 it's the spiral. Copies a turn above and below fade out as t grows, and the rows are folded mod 2π.
- **Reader:** slider t.
- **Pencil:**
  - Circles map their centers in `with`, with radius k·e^{t·Re u}, which is k·|fₜ′(u)|. Rows are parametric curves of fₜ.
  - **One circle per period is a range,** not a condition. The site's test keeps the grid point whose N = 2aα + 2bβ − aβ − bα,
    twice its inner product with A, is in −|A|² ≤ N < |A|². For each a, N rises with b, so those b are a run of whole numbers,
    and so are the b whose Re u is in the window, since Re u rises with b too (for 0 < p ≤ q). So `for a in -16..16, b in
    first_b(a)..last_b(a)`, with `floor` for the ceilings. It's a whole-number test, as the site's is, so nothing ties at ±π.
  - The fold is `u − 2πi·floor(Im u / 2π + ½)`, and a curve breaks at the jump, so flat a row comes in pieces, and wrapped they
    join.
  - fₜ is 0/0 at t = 0. The slider runs from 0, and the map bends by `max(t, 0.0001)`, which is off the flat limit by about
    bend·|u|²/2, under a thousandth here and far under a pixel.
  - The view fits how far the circles reach at the ends of the window, a quarter turn apart, which is the spiral's bounds once
    wrapped, and room for the copies while it's flat. `fit` can't name a `circles` collection, which the site fits by every circle.
- **Differs from the site:** the framing, above. The site switches to u + 1 below a ten-thousandth, and Pencil has no piecewise
  values, so it bends by that much instead.
- **Checked** (`crates/pencil-core/tests/corpus.rs`):
  - At t = 0, ½ and 1, the drawn (a, b), read from the collection's own ranges, are each in the window and in the turn −π to π,
    none twice, and every lattice point of the window in a 161 × 161 box has exactly one copy drawn, a whole period apart. The
    copies above and below are the same pairs.
  - Each circle is (e^{tu} − 1)/t + 1 with radius k·e^{t·Re u} at t = 0.3 and 0.55, eᵘ with k|eᵘ| at t = 1, where each touches its
    six neighbors to 1e-9, and u + 1 with radius k at t = 0 to within the bound above. 1 stays at 1. Wrapped, the rows run through
    the circles' centers, and flat, they stay in the turn.
  - `pencil check` agrees with the oracle at t = 0, 0.2, 0.55, 0.8 and 1, and under the dark sheet at 0.3.

**`LogNearest`** (supporting): done as `015-log-nearest`.

- **Draws:** two number lines, the real line and a log line with its own scale. Dots at 1, e, e² and at 0, 1, 2, the nearest one on
  each line highlighted, and shaded intervals where the two disagree.
- **Reader:** drags x along the top line, with keys. Readout of each nearest and whether they disagree.
- **Pencil:** segments, dots, `dots` and `curves` collections, and one handle. Log's nearest is `clamp(floor(ln x + 0.5), 0, 2)`.
  The line's is the nearer end of the cell x is in, `floor(ln x)` held to 0 or 1, by whether x is past the cell's arithmetic
  mean. The highlighted dots are dots of their own, drawn over the plain ones, since a `dots` collection has one fill.
- **Differs from the site:** the readout stays page HTML, from the bindings `near_line`, `near_log` and `disagree`. `ln x` is
  labeled, which the site leaves unnamed.
- **Checked:** across 4001 values of x, each highlighted dot is the nearest by its line's distance, found by trying all three; ln x
  sits on the log line in the scale its dots are on; and x is in a shaded stretch, on each line, exactly where the two choices
  differ (`crates/pencil-core/tests/corpus.rs`). `pencil check` agrees with the oracle at six x across the range, and under the
  dark sheet.

**`FloorCell`** (supporting): done as `019-floor-cell`, one figure, 560 × 436.

- **Draws:** a number line with ⌊x⌋'s gap highlighted, its two ends as candidates and the nearer filled, and under it the
  Eisenstein lattice with a point's cell, its triangle half, the steps +1, +ω and +1 + ω, and the nearest corner filled.
- **Reader:** drags x on the line, and drags a free point on the lattice, with keys. Readout of the floors.
- **One figure, not two.** The site's two plots are one `<Figure>` with one caption and one readout, and the point is the
  analogy: the same floor on a line and on a slanted grid. So they stay one figure, without panels: the line is drawn in the
  same plane above the grid, `on_line(v) = (v − 3, 2.76)`, as `015-log-nearest` puts two lines in one plane. A step along 1 is
  as long on both, which the site's two plots didn't quite have (78 and 87.5 px). Two figures would also have made the
  line's keys slow: the element moves a handle a hundredth of the figure's shorter side, which for a 90 px strip is its 2 px
  floor, under three hundredths of a step.
- **Pencil:** segments, regions, arrows, dots, a `dots` collection whose row's range reads its column, two handles, one of
  them setting two params, and two readouts. The cell is `floor(a) + floor(b)·ω` for a = x + y/√3, b = 2y/√3; the half is
  the sign of the cross product `imag(conj(P − cell)·(1 + ω))`, as the shader's `eisenstein_tri` has it; and the nearest of
  the three corners is picked by `floor` steps, the first of any that tie, as the site's `reduce` does. The candidates are
  dots of their own, hollow (paper fill, accent stroke) under a filled one.
- **Differs from the site:** the free point's y stays within ±1.6 rather than ±1.87, so the cell, ⌊b⌋ + 1 rows up at most,
  never reaches the line above it; the site's grid plot clipped the cell at its edges instead. Its x keeps the site's ±2.6, so
  at the far right and left a corner and its label can still leave the frame, as on the site, for under a quarter of a
  percent of the rectangle. The line's numbers are tinted by `n` in the
  sheet, the readout is the figure's own (`floor(3.70) = 3` and `floor(0.52, 0.35) = (0, 0)`, the site's with a space), and
  +1, +ω and +ω+1 are set as mathematics, with "floor" upright, as a function's name.
- **Checked** (`crates/pencil-core/tests/corpus.rs`): across 2009 values of x, its ends and whole and half values
  included, the gap's ends are ⌊x⌋ and ⌊x⌋ + 1, x is drawn inside it in the dots' scale, and the filled end is the nearest of
  all seven whole numbers; every gap 0 to 5 is reached. Across a 63 × 43 sweep of the free point's rectangle, edges and corners
  included, the cell is ⌊a⌋ + ⌊b⌋ω solved for here, the parallelogram and the three steps are from it, the triangle is the half
  that holds P, and the filled corner is P's nearest of the 49 grid points about its cell; both halves and all three corners
  are chosen. The cell's corners and its "+ω+1" stay under the line's numbers, read from the
  figure's own `top` and settled labels. Ties go to the first, as the site's `reduce`: x at a half fills ⌊x⌋, and on the
  grid an edge, the diagonal (whose cross product is 0, the +1 half) and both centroids fill the cell's corner; on a grid
  point, that point is filled. Both handles drag to their ranges' ends past every corner, and arrow keys move
  the free point their own way, or do nothing at an edge they'd leave. `pencil check` agrees with the oracle at six settings
  across the ranges, corners included, light and dark.

**`ArmColors`** (primary, in two posts): done as `017-arm-colors`, two panels.

- **Draws:**
  - The spiral's circles, one per period, colored by arm: hue = (row mod n)/n, with n arms along the chosen direction (or rings when
    n = 0).
  - Each arm's exact spiral through its circles.
  - On the grid, each row's segments and dots in its arm's color.
  - The second placement (`period p={2} q={7}`) starts at those values and adds the period A as an arrow with a clause in the
    readout.
- **Reader:** sliders q (3–16) and p (0–q), arms along ω, 1 or 1 + ω.
- **Pencil:** one circle per period is a range, as in `016-unwrap`, whose window in b divides by how fast Re u rises with b,
  which is 0 at p = 0, so that end needs its own range. Circles take per-instance fills on their sides *(tried)*. A `curves`
  stroke and a `dots` fill can't read their variables: "unknown name `s`" and "unknown name `n`" *(tried)*. There's one curve and one row of dots per arm, and the number of
  arms follows p.
- **Lacks:** nothing since a collection's colors were made per instance on 2026-11-24.
- **Built:** the arms' direction is a choice of three, and a row is `sign(real(along))·imag(conj(along)·w) / imag(ω)`, the
  cross product counted in rows, upward: a along ω, b along 1 and b − a along 1 + ω, as the site and `doyle.glsl` number
  them, so along ω an arm's hue is (a mod p)/p, as the shader post states. No one orientation of the cross product gives all
  three, and upward does. The number of arms is the rows the period crosses, `abs(row(A))`, which is p, q − p or q by
  direction, and the arms' starts are r times one row up. Rings are a second `curves` collection, empty unless the rows close.
  The second placement is `period.style` over `plain.style`, with `params="p: 2; q: 7"` on the page.
- **Differs from the site:** the site's window cut circles that still reached the corner at large k, and this one's outer
  edge is ln(3.4/(1 − k)), past the corner. The arms run as far as the circles' window and no further. The colors are
  `hue`'s, OKLCH at L 0.68 and C 0.14 from 0°, where the site fills at L 0.74 and C 0.12 and draws lines at L 0.5, from 25°:
  `hue` is the language's one ramp, and works on the dark paper as well. The fill's opacity, 0.55, and the rim, 0.75 px of
  ink, are the site's.
- **Not as planned:** p = 0 didn't need a range of its own. The circles are a parallelogram in (a, b), one side from N and
  one from Re u, so a's range is its corners', and at p = 0, where Re u doesn't change along b, the slope it divides by is
  held a hair above 0, which makes the same whole-number test. p = q needed the corners too: there Re u doesn't change
  along a, and the unwrap's fixed `-16..16` for a can't be relied on. The grid has a line per row, not one per arm: an arm
  is every nth row.
- **Checked** (`crates/pencil-core/tests/corpus.rs`): for every q from 3 to 16 and p from 0 to q, the circles drawn are one of
  each period, none twice, every lattice point of the window in a 121 × 121 box has its copy drawn, and there are at most
  160, under the 256 for filled sides. Each circle drawn touches its six neighbors, to 1e-9 of their radii, at eight (p, q)
  from (3, 3) to (16, 16), which doesn't take `solve`'s word. For 11 (p, q) and all three directions, 2000 and more circles
  each have the arm their row says, and lie on their arm's curve, or ring, within the stretch drawn, to 1e-9. Every
  segment of the arms, rings, grid rows and points the frame draws, at five (p, q) and all three directions, is in the hue of
  the arm it's on, read back from where it is. Along ω at p = 3 the circle and the point at a = 1 are hue 1/3 and at
  a = 2 and −1, 2/3. The period sheet draws A from 0. `pencil check` agrees with the oracle to 1/255 at p = 0, 3, 5 and 16,
  along all three, and under the dark sheet.

**`ZoomLoop`** (primary): two panels.

- **Draws:**
  - The spiral of p = 4, q = 8 zooming forever: a step along 1 + ω is a pure scaling, so scale ZOOM^{frac(t/2.5)} loops seamlessly.
    Circles are colored by their 1 + ω arm.
  - A chart of doublings against time: the sawtooth with the reset, and the line without it that reaches float32's 2⁶⁴ after some
    minutes. Its time axis doubles as the page stays open, with ticks in minutes and hours and a "now" marker.
- **Reader:** watches. Time is the page's clock.
- **Pencil:** the spiral half is a port, with fills per circle on sides. Whether a frame's circles fit under the 256 cap wasn't
  counted.
- **Lacks:**
  - A clock that doesn't loop. A figure without a `duration` loops on 10 s.
  - Tick labels that vary in number.
  - A chart's axis that rescales with time. A `fit` view could do the rescaling, since it is a function of time.
- **Done 2026-12-02** as `023-zoom-loop`:
  - The clock is `duration ∞`, and a page runs it on the page's clock with `start-time="0"`, after the Web Animations API's
    `duration: Infinity` and an animation's `startTime` (`decisions.md`).
  - The chart is drawn in its own units, time as a fraction of its axis and doublings of the 64, so its viewport holds while
    the axis doubles, which is an expression of `time`, and it needs no unequal scales.
  - Its five tick labels are written out, each shown while the axis reaches it, in minutes only. A phone shows every other
    one once there are three.
  - The sawtooth's 60 teeth are a `curves` collection while they're wide enough to see, and a band after.
  - The spiral is eight starts along 1 and their steps along 1 + ω, every circle once: 88 circles, under the cap.

### doyle-spiral-period

**`LatticeMapping`** (primary): done as `007-lattice`, four panels. The legend and the live identity line stay page HTML.

**`RollTube`** (primary)

- **Draws:** the strip 0 ≤ Im < 2π of log space, bent onto a cylinder of radius 1/roll and turned, with rows along ω colored by
  row mod p, lattice dots, and the period A as a dashed arrow. Back faint, front strong.
- **Reader:** sliders p (1–3), roll (0–1) and turn (0–360°).
- **Pencil:** done as `013-tube` (`web/tube.html`). Each row is a curve of points in space, color by row mod p is three
  collections, and the sheet fades and thins the far side from `self.z`. The view `fit`s the strip in place of the site's zoom,
  and `roll` stops at 0.01, since Pencil can't write the flat limit of a cylinder of radius 1/roll.
- **Lacks:** nothing.

**`CameraLog`** (primary): done as `018-camera-log`, two panels.

- **Draws:**
  - In log space, the camera's square as the wavy curve x = c₀ + ln(H / max(|cos(y − c₁)|, |sin(y − c₁)|)), filled to the left.
  - The camera moves by t steps of 1 + ω, or by a pure zoom.
  - What the camera sees: the circles under z ↦ e^{−c}z over a faint copy of where they started, colored by arm (two colors).
- **Reader:** a choice of path, and a slider for t. Readout of whether circles and colors line up.
- **Pencil:**
  - A region bounded by an arc and the view's corners.
  - A `circles` collection drawn twice.
  - Two collections for even and odd arms.
  - The yes/no readout from bindings, on the page.
- **Lacks:** nothing.
- **Built:** the path is a choice whose values are the step per unit of t, log c(1 + ω) or its length straight out, so
  c = t·path, and both go as far for the same t. t steps by hundredths, as the site's slider does, so a reader lands on the
  whole steps. The arms are one `dots` collection and one `circles`, each colored by `mix(accent, blue, mod(a, 2))`, not two
  collections. The circles are two collections, the start and what's seen, since a `circles` collection can't go through a
  map, and each is one per period, the seen one's window moving with Re c. The readout stays page HTML.
- **Checked** (`crates/pencil-core/tests/corpus.rs`): e^{−c} of every point of the camera's edge, and of the start's, is on the
  square's edge to 1e-12, and the region is bounded by the same curve. c is t steps of log c(1 + ω), worked out apart from
  the figure, and the zoom is real, so it scales without turning. After one and two whole steps every circle on the screen
  is one it started on, in the other arm after one and the same after two, and after a zoom, or half a step, none is. Each
  circle seen is e^{−c} times its own, with c worked out apart from the figure, and its start touches its six neighbors. Both
  collections are one per period, 43 circles each. `pencil check` agrees with the oracle to 1/255 at five t on both paths
  and under the dark sheet, once the seen circles' fill stopped being a quarter, which lands on a rounding tie.

### doyle-spiral-touch

**`LimaconTangency`** (primary): done as `020-limacon-tangency`, 520 × 440.

- **Draws:**
  - The limaçon |z − 1| = k(|z| + 1), with r(θ) = 2k(1 + k cos θ)/(1 − k²) about 1.
  - The circle at 1 of radius k, and the circle at z of radius k|z| touching it.
  - The triangle 0, 1, z through the touch point, with length labels k, k|z|, |z| and 1 placed clear of the lines.
  - Crossings with the unit circle at e^{±iφ}, φ = 2 asin k.
- **Reader:** slider k. Drags z along the limaçon by its angle about 1, which it keeps as k changes. Keys. Readout of the ratio.
- **r(θ), derived again:** with z = 1 + r·e^{iθ}, |z − 1| = r and |z|² = 1 + 2r cos θ + r², and squaring r/k − 1 = |z| gives
  r = 2k(1 + k cos θ)/(1 − k²), the formula above and the site's. Squaring adds no branch: r/k − 1 = |z| needs r ≥ k, which
  comes to |1 + k·e^{iθ}|² ≥ 0. The `.pen`'s opening comment says this.
- **Pencil:** a param for the angle, `handle z sets angle = atan2(pointer.y, pointer.x - 1)`, so as k changes z keeps its angle
  and rides the curve; the curve as `parametric`, from `fn r(t)`; the two circles as `circle(C, T)`; the touch point as k
  from 1 toward z; the lengths as labels `away` from the corner across from their side, square to it, which `settle`; the
  unit-circle crossings as a `dots` collection with `±`; the ratio as a readout. `viewport { fit: limacon zero circle_1, pad:
  0.075 }` is the site's `fitView`: none of them reads the angle, and a fit leaves out the params a handle sets anyway, so
  it refits on k and not on a drag, as the site does.
- **Differs from the site:**
  - The readout writes all three numbers to three places, `4.450∕2.959 = 1.504`, where the site writes the first two to two
    (`4.45/2.96`): a label has one `digits`.
  - The far crossing's number is written whole when it is, `3`, `9` and `24` at k = 0.5, 0.8 and 0.92, where the site writes
    `3.00`: a label writes a whole number whole.
  - The lengths are set as mathematics, so their bars and the length 1 are upright, where the site sets all of them in its
    italic.
  - The view fits the curve from 41 of its points, the site from 180, so it can be up to 0.13% of its width tighter. The
    pad keeps the whole curve inside.
  - Lines end square, not round, so the two radii meet cleanly at the touch point.
  - On a phone, the element keeps k and the readout behind its menu: the readout doesn't fit beside the menu's button at
    375 px. The site shows both under the figure.
- **Checked** (`crates/pencil-core/tests/corpus.rs`), at k from 0.05 to 0.92 (seven values, both ends included) and z's angle
  at nine places round the curve, both axis crossings and both ends of its range included, each against the curve found
  apart from the figure, by bisection along the ray from 1:
  - Every point the curve is drawn through has |z − 1| = k(|z| + 1), to a part in 10¹² of |z| + 1, and is bisection's point
    at its parameter; the line is one closed loop, and its chords stay within 0.07 px of the curve (under 0.1 is asserted).
    The axis crossings are (1 + k)/(1 − k) and its reciprocal, where their dots are, and the far one's number is that
    crossing.
  - The circle at 1 has radius k and the circle at z radius k|z|, and they touch from outside: their centers are k + k|z|
    apart, the touch point is on both and on the segment from 1 to z, and the side from z to 1 is drawn as the two radii. To
    a part in 10¹².
  - The curve meets the unit circle at angle ±2 asin k, to 1e-12, found by bisection on the figure's own curve, where the
    two dots are, and the circle at z there has radius k.
  - A drag sets only the angle, to the pointer's angle about 1, and leaves the view as it was; as k changes z keeps that
    angle on each k's curve, to 1e-12. The angle's binding reads no param, so setting k never hands it back. The view is the
    curve, 0 and the circle at 1 with 7.5% around them, to 0.13% of its width, the same at every angle, and wider as k grows.
  - At k = 0.3, 0.665 and 0.92, arrow keys take z to the curve at the angle of the moved pointer, as a drag would, two or
    more of the four keys move it everywhere, and at the near crossing Down and Up go on across θ = ±π. As on the site,
    that's by angle and not by the nearest point: where the curve runs nearly along the ray from 1, near its dimple at
    k = 0.92, a 4.4 px key can carry z 3.6 px the other way.
  - The readout says (|z| + 1)/|z − 1| and its quotient, which is 1/k to 1e-12, as written at three places.
  - The four lengths sit clear of the lines, at least 0.78 px at 520 × 440, each outside its own side, at 23 angles for
    each k. Not where z is on the axis, where the triangle is flat and has no outside.

  `pencil check` agrees with the oracle to 1/255 at six settings, k from 0.05 to 0.92 with z on both sides and on both axis
  crossings, light and dark. Drawn in the playground at 1633 × 919 and 375 × 812 (793 × 671 and 359 × 304 of its 520 × 440),
  light and dark, with a drag that left the view and a change of k that refit it, and on a bare `<pencil-figure controls>`,
  672 × 569 and 343 × 290 to the site's 673 × 570 and 343 × 291.

**`LevelCurve`** (supporting): see "The three 3D figures". Slider k, drag to turn.

- **Done 2026-12-04** as `024-level-curve`. What differs from the site's:
  - The plane covers the mesh below it and is covered by the mesh above, where the site drew it over all of the mesh.
  - A drag turns it a radian for half the panel's shorter side, so it turns as if held at any size. The site's 0.01
    radians a pixel is about twice that at its size.
  - The window holds the patch however it's turned, so it's drawn a little smaller: 32.5 pixels a unit to the site's 35.
  - The arrow keys turn it, and the level curve's ends at the patch's edge are exact, where the site's were the nearest
    of 360 samples.

**`DoyleFlower`** (primary)

- **Draws:**
  - The circle at 1 and its six neighbors c(±1), c(±ω), c(±(1 + ω)) under the skew after n Newton steps from (0, 1).
  - The target limaçon, and the three limaçons through each pair.
  - The arms exp(t log z), and the tangent at 1.
  - The three angles between the tangent directions, labeled in degrees, which add to 180°.
- **Reader:** sliders q (3–30), p (0–q) and Newton step (0–5). Readout of k, the residual and the angles. The view is locked to the
  solved k.
- **Pencil:** `solve` gives the converged skew, so n = 5 is `007-lattice`'s.
- **Lacks:** Newton's steps as values, so a step can be chosen. A `fn` can't recurse, and a step needs derivatives that can't be named
  *(tried)*. One shape this could take is a step count on `solve`. `lab/zoom`'s choice for this figure's view (locked to the circles)
  is in JavaScript, not Pencil.

**`SkewSliders`** (primary)

- **Draws:** p = 2, q = 7, the circle at 1 and six neighbors under a skew (μ, ν) set by hand, with k from the 1 + ω pair, so that
  pair touches by construction. The limaçon of k.
- **Reader:**
  - Sliders ν and μ, continuous.
  - A button that takes one Newton step and writes the result back into both sliders, and a button that resets them.
  - Readout of F, G and whether they're zero.
- **Pencil:** the drawing is a port. Reset is the element releasing params.
- **Lacks:** a button that runs an algorithm and writes params, which `goals.md`'s table counts as Desmos's actions and says a frame
  stays a function of its inputs. The step itself also needs Newton's steps as values.

**`BoundsConstruction`** (primary): done as `004-bounds`. The site's arrow keys (steps, and moving P) are the only thing missing.

**`ScaledCopy`**: under doyle-spiral-shader.

### doyle-spiral-solve

**`NewtonLine`** (aside)

- **Draws:** f(x) = x² − 2, and five Newton guesses from 2.8. Each tangent grows down to the axis in turn, and √2 is marked. An
  8.8 s loop.
- **Pencil:** the guesses are five `let`s, since f′ = 2x is written by hand. The tangents use `trim` and beats with lengths.
- **Lacks:** unequal scales. The view is 2.9 wide by 10 tall at 320 × 300, and Pencil always has equal scales, so the document
  would have to scale y and say so.

**`NewtonDoyle`** (primary): three panels, a wide one over two 3D views.

- **Draws:**
  - In the (μ, ν) plane, the zero curves F = 0 and G = 0, each step's two tangent-plane zero lines, and the arrow from vₖ to vₖ₊₁,
    over a power-of-ten grid that fades with zoom.
  - The 3D views are the surfaces F and G (see "The three 3D figures").
- **Reader:**
  - Slider: step 0–4.
  - Moving it flies the view along the van Wijk and Nuij path, across about 10⁷ of zoom, and the subject is the shallowest step in
    frame.
  - Drag to turn both 3D views together.
  - Readout of vₙ to 7 decimals and |f| in exponent notation.
- **Pencil:**
  - Zero curves are `implicit` curves, which trace.
  - The fading grid is `curves` with `show` reading `view.width`.
  - `lab/zoom` chose this figure's motion ("subject held, with a quick zoom-out") in JavaScript.
- **Lacks:**
  - Newton's steps as values.
  - Moving between two beats' views along a path (`goals.md`, Views: not built in Pencil).
  - 3D. Panels of different sizes were built on 2026-11-30.
  - Not checked: whether single precision on the GPU holds across 10⁷ of zoom.

**`DigitsChart`** (supporting): see its section above.

### Home page and header

**Hero canvas** (`HeroCanvas.astro`, `hero.glsl`): see "The five shaders".

**Logo** (`FlowerMark.astro`)

- **Draws:** seven circles of a Doyle flower: z ∈ {1, A, B, B/A, A/B, 1/A, 1/B}, radius k|z| with k = 0.25. A sits on the limaçon,
  and B is solved by Newton's method so it touches A. They are sampled at build time into CSS keyframes, a 7 s ping-pong with the
  easing baked in, paused offscreen and off under reduced motion. An inline SVG at 1.6 rem, in `currentColor`.
- **Pencil:** the math is a port: `solve` for B, a `circles` collection, a param on a timeline.
- **Lacks:** an SVG output, or a still or keyframed export. Pencil draws to a GPU canvas, a PNG or an MP4, and a GPU context in every
  page's header for a logo would be the wrong trade.

## Summary

**Coverage today, of 31 sources:**

- **Done: 14.** `Unroll`, `BoundsConstruction`, `SquareZ`, `LatticeMapping`, `RollTube`, `ScaledCopy`, `LogNearest`,
  `UnwrapMorph`, `ArmColors`, `CameraLog`, `FloorCell`, `LimaconTangency`, `FollowPixel` and `PowerViews`, which are corpus
  figures.
- **Port: 4.** Everything they need exists, and they aren't written yet: `circumcircle.glsl` (by extending `011`), `CircumCot`,
  `TriangleLayers` and `MedianConstruction`.
- **One feature: 4.** `CircumcircleDemo`, `CircumNormals`, `NewtonLine` and `DoyleFlower`.
- **Two features: 1.** `DigitsChart`.
- **Since 2026-11-18,** when dragging a point in two dimensions was built, `CircumcircleDemo`, `CircumNormals` and
  `FloorCell` are ports, and `FollowPixel` and `PowerViews` need one feature, panels of different sizes. Since 2026-11-30,
  when that was built, they're ports too. The counts above are as of the inventory, but for what's been done since.
- **Design: 5.** `LimaconConstruction`, `ZoomLoop`, `LevelCurve`, `NewtonDoyle` and `SkewSliders` (`ZoomLoop` and
  `LevelCurve` are done since). The hero and the logo
  are design too.
- **Stays GLSL: 3.** `DoyleSpiral`, `gradient.glsl` and `circle-distance.glsl`.

**In the Doyle series,** which goes first: 23 sources. 15 are done (`SquareZ`, `LatticeMapping`, `RollTube`,
`BoundsConstruction`, `ScaledCopy`, `LogNearest`, `UnwrapMorph`, `ArmColors`, `CameraLog`, `FloorCell`, `LimaconTangency`,
`FollowPixel`, `PowerViews`, `ZoomLoop`, `LevelCurve`), 3 stay GLSL, none is a port, 2 need one
feature (`DoyleFlower`, `NewtonLine`), 1 needs two (`DigitsChart`), and 2 need design (`SkewSliders`,
`NewtonDoyle`).

**Missing features, by how many figures need each.** The table counts the 31 sources plus the hero and logo. "Alone" means the figure
is ported once this exists and nothing else does.

| Feature | Needed by | Alone | Kind |
|---|---|---|---|
| Keys: handles a reader can tab to, arrows that move them and step beats | 12 (listed under Keyboard) | 0 to draw, and all 12 to ship: no figure is ported without them (see Order) | Element, plus a nudge through the handle's inverse |
| Dragging a point in two dimensions | 5: `CircumcircleDemo`, `CircumNormals`, `FloorCell`, `FollowPixel`, `PowerViews` | 3 | Language: **built 2026-11-18**, a handle that sets two params, each by its own expression in the pointer (see Order) |
| Newton's steps as values (or derivatives a figure can name) | 4: `DoyleFlower`, `DigitsChart`, `NewtonDoyle`, `SkewSliders` | 1 | Language |
| Panels of different sizes and layouts (a wide strip over two) | 3: `FollowPixel`, `PowerViews`, `NewtonDoyle` (`FloorCell` turned out not to need it: one plane, line over grid) | 0 | Sheet: **built 2026-11-30**, a panel that spans columns (see Order). `FollowPixel` and `PowerViews` are done with it |
| 3D: a view that pitches and that the reader turns | 2: `LevelCurve`, `NewtonDoyle` | 1 | Language and element: **built 2026-12-04**, `up: z`, `pitch` and `handle view`. `LevelCurve` is done with it |
| A fill that reads the pixel's position | 0, now that `gradient.glsl` and `circle-distance.glsl` stay GLSL | 0 | Style: not planned |
| A field that names its nearest circle, or sides past the 256 cap | 0, now that `DoyleSpiral` stays GLSL and the hero is the site's (`ZoomLoop` needs 88 circles) | 0 | Core and shader: not planned |
| Unequal axis scales | 2: `NewtonLine`, `DigitsChart` | 1 | Viewport: decided against on 2026-11-06, unless asked for |
| Hover, or the pointer as an input outside a drag | 2: `DigitsChart`, hero | 0 | Design: a frame stays a function of its inputs |
| A color per instance in `curves` and `dots` | 1: `ArmColors` (and `RollTube`, `CameraLog` more simply) | 1 | Style: **built 2026-11-24**, a collection's `stroke` and a `dots` fill read its variables |
| Separate beats per panel | 1: `LimaconConstruction` | 1 | Design, or linked elements |
| A clock that doesn't loop, and axes whose ticks vary | 1: `ZoomLoop` | 0 | Language: **built 2026-12-02**, `duration ∞` and the element's `start-time`. Ticks are written out |
| Moving between two views along a path | 1: `NewtonDoyle` | 0 | Sheet: **built 2026-12-18**, a panel's `transition`. `NewtonDoyle` is done with it |
| Buttons that run a step and write params | 1: `SkewSliders` | 0 | Design: actions |
| SVG output | 1: the logo | 0 | Host |
| Stroke color along a line | 1: `circumcircle.glsl`'s hue drift, which is decoration | 0 | Style |

Host work that isn't a language feature but every port needs, in rough count:

- sliders and choices built from params: about 20 figures (`pencil-lang.dev` has them; the element and the blog don't)
- readouts: about 16
- a two-option choice drawn as a checkbox: `TriangleLayers`

**Not needed by any figure:** pointing at a thing in one panel to show it in another, KaTeX in labels, charts as a general
feature (`DigitsChart` is marks), clipping (`in clip(…)`), and general lists.
