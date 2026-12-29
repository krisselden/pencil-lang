// The demos: one entry per corpus figure, and the explainer. Paths are from the repo root, which
// is where the site serves them too. Each look is the sheets its page in `web/` (or, for a figure
// with no page, the playground) loads, in order, and `playground` is that look's id in
// `web/playground.js`, for `?figure=`.

export const REPO = 'https://github.com/krisselden/pencil-lang';
export const TREE = `${REPO}/tree/main`;
export const BLOB = `${REPO}/blob/main`;

const THEME = 'corpus/theme.style';
const DARK = 'corpus/dark.style';

export interface Look {
  /** What the look is called, when an entry has more than one. */
  name?: string;
  pen: string;
  sheets: string[];
  /** Added after `sheets` when the reader's theme is dark, as the figure's page does. */
  dark?: string[];
  /** Added before `dark` on a narrow screen, as the lattice's page does. */
  narrow?: string[];
  /** Its id in the playground's menu. */
  playground: string;
}

/**
 * How big a demo is drawn, named as the blog names its figures' sizes (its `docs/figures.md`, "Size by
 * importance"): `hero` a post's opening figure, `primary` a section's key figure, `supporting` one
 * that backs up the text, and `aside` a small one beside the text (the blog's side figure). A
 * figure ported from the blog has the tier the blog gives it.
 */
export type Tier = 'hero' | 'primary' | 'supporting' | 'aside';

export interface Demo {
  id: string;
  tier: Tier;
  number: string;
  title: string;
  /** A sentence or two on what it shows, from its page in `web/` or the comment atop its `.pen`.
   * Backticks mark code. */
  about: string;
  /** What a screen reader says for the figure. */
  label: string;
  /** The folder of its sources, for the GitHub link. */
  folder: string;
  looks: Look[];
  /** Params held as the figure's own page starts it, as the element's `params` attribute. */
  params?: string;
  paused?: boolean;
  /** What a choice between its looks is called, when they're not styles. */
  choose?: string;
  /** The time its page starts it at, in seconds. */
  start?: number;
}

export const DEMOS: Demo[] = [
  {
    id: 'circle',
    tier: 'supporting',
    number: '001',
    title: 'A breathing circle',
    about:
      'The smallest figure that exercises the whole path: an implicit curve whose radius follows time, colored on each side of its signed distance. Its second sheet bands both sides by that distance, and not a line of the figure changes.',
    label: 'A circle that breathes, its radius swinging a quarter either side of 1.',
    folder: 'corpus/001-circle',
    looks: [
      { name: 'circle.style', pen: 'corpus/001-circle/circle.pen', sheets: ['corpus/001-circle/circle.style'], playground: 'circle' },
      { name: 'bands.style', pen: 'corpus/001-circle/circle.pen', sheets: ['corpus/001-circle/bands.style'], playground: 'circle-bands' },
    ],
  },
  {
    id: 'strokes',
    tier: 'supporting',
    number: '002',
    title: 'Strokes',
    about:
      'Two figures for comparing traced strokes with SVG: a fixed circle filled on both sides, and an open wave whose width is an expression of arc length, which an SVG stroke can’t do.',
    label: 'A ring filled warm inside and cool outside, or a sine wave whose stroke widens along its length.',
    folder: 'corpus/002-strokes',
    choose: 'Figure',
    looks: [
      { name: 'ring', pen: 'corpus/002-strokes/ring.pen', sheets: ['corpus/002-strokes/filled.style'], playground: 'ring' },
      { name: 'wave', pen: 'corpus/002-strokes/wave.pen', sheets: ['corpus/002-strokes/taper.style'], playground: 'wave' },
    ],
  },
  {
    id: 'unroll',
    tier: 'primary',
    number: '003',
    title: 'Unwinding a string from a circle',
    about:
      'The end of the string traces an involute, and the triangle it makes with the center always has the area of the sector swept so far. The night sheet restyles the same document.',
    label:
      'A string unwinding from a circle. Its end traces an involute, and the triangle it makes with the center always has the area of the sector swept so far.',
    folder: 'corpus/003-unroll',
    looks: [
      { name: 'blog.style', pen: 'corpus/003-unroll/unroll.pen', sheets: ['corpus/003-unroll/blog.style'], playground: 'unroll' },
      { name: 'night.style', pen: 'corpus/003-unroll/unroll.pen', sheets: ['corpus/003-unroll/night.style'], playground: 'unroll-night' },
    ],
  },
  {
    id: 'bounds',
    tier: 'primary',
    number: '004',
    title: 'The two boundary flowers, by ruler and compass',
    about:
      'The two boundary cases of the Doyle spiral, built step by step around one circle at 1. Step through the beats, or drag P.',
    label:
      'A ruler-and-compass construction of the two boundary Doyle flowers around the circle at 1, one step at a time.',
    folder: 'corpus/004-bounds',
    looks: [{ pen: 'corpus/004-bounds/bounds.pen', sheets: ['corpus/004-bounds/blog.style'], playground: 'bounds' }],
    paused: true,
  },
  {
    id: 'tangents',
    tier: 'supporting',
    number: '005',
    title: 'A point and a circle',
    about:
      'With P outside the circle, the two tangents from P. With P inside, the chord through P at right angles to OP. Drag P.',
    label:
      'A circle and a point P. With P outside the circle, the two tangents from P are drawn. With P inside, the chord through P at right angles to OP is drawn.',
    folder: 'corpus/005-tangents',
    looks: [{ pen: 'corpus/005-tangents/tangents.pen', sheets: [THEME, 'corpus/005-tangents/plain.style'], dark: [DARK], playground: 'tangents' }],
    params: 'd: 3',
    paused: true,
  },
  {
    id: 'square',
    tier: 'aside',
    number: '006',
    title: 'Squaring z = a + bi',
    about:
      'F.O.I.L. with arrows: a copy of z scaled by a, another scaled by b and turned by i, and tip to tail they make z², at twice the angle and the length squared.',
    label:
      'z = a + bi is built from a and bi. A copy of z is scaled by a, and another by b and turned 90 degrees by i. Tip to tail they make z squared, at twice the angle and the length squared.',
    folder: 'corpus/006-square',
    looks: [{ pen: 'corpus/006-square/square.pen', sheets: [THEME, 'corpus/006-square/plain.style'], dark: [DARK], playground: 'square' }],
  },
  {
    id: 'lattice',
    tier: 'primary',
    number: '007',
    title: 'One lattice, through the maps that make a Doyle spiral',
    about:
      'Four linked panels of one lattice triangle: the lattice, its image in log space, after exp as a spiral of circles, and a close-up near 1.',
    label:
      'Four linked panels of a lattice triangle: the lattice itself, after the map to log space, after exp as a spiral of circles, and a close-up of the spiral near 1.',
    folder: 'corpus/007-lattice',
    looks: [
      {
        pen: 'corpus/007-lattice/lattice.pen',
        sheets: [THEME, 'corpus/007-lattice/plain.style'],
        narrow: ['corpus/007-lattice/narrow.style'],
        dark: [DARK],
        playground: 'lattice',
      },
    ],
  },
  {
    id: 'hearts',
    tier: 'supporting',
    number: '008',
    title: 'Bipolar hearts',
    about:
      'Two hearts in bipolar coordinates around the foci at ±1, over the grid of coordinate circles, with the two circles through a moving point on each. Its second sheet makes every line a light that glows by its distance, and they add where they cross.',
    label:
      'Two hearts in bipolar coordinates around the foci at plus and minus 1, over the grid of coordinate circles, with the two circles through a moving point on each.',
    folder: 'corpus/008-hearts',
    looks: [
      { name: 'plain.style', pen: 'corpus/008-hearts/hearts.pen', sheets: [THEME, 'corpus/008-hearts/plain.style'], dark: [DARK], playground: 'hearts' },
      { name: 'glow.style', pen: 'corpus/008-hearts/hearts.pen', sheets: ['corpus/008-hearts/glow.style'], playground: 'hearts-glow' },
    ],
  },
  {
    id: 'squaring',
    tier: 'supporting',
    number: '009',
    title: 'The squaring map',
    about:
      'A circle orthogonal to the unit circle, and a grid of lines over the square around it, raised to a power from 1 to 2. The circle becomes a limaçon, and the grid’s lines still cross at right angles, since the map is conformal.',
    label:
      'A circle through n and 1 over n with a grid over the square around it, raised to a power that moves from 1 to 2, so the circle morphs into a limaçon.',
    folder: 'corpus/009-squaring',
    looks: [{ pen: 'corpus/009-squaring/squaring.pen', sheets: [THEME, 'corpus/009-squaring/plain.style'], dark: [DARK], playground: 'squaring' }],
  },
  {
    id: 'mobius',
    tier: 'primary',
    number: '010',
    title: 'Coxeter’s loxodromic sequence, through a Möbius map',
    about:
      'Circles at the powers of w, each touching its neighbors, and their image under a Möbius map, where they still touch. When the pole lands on a circle, that circle is a line for a moment.',
    label:
      'Circles at the powers of w, each touching its neighbors, and their image under a Möbius map, where they still touch.',
    folder: 'corpus/010-mobius',
    looks: [{ pen: 'corpus/010-mobius/mobius.pen', sheets: [THEME, 'corpus/010-mobius/plain.style'], dark: [DARK], playground: 'mobius' }],
    paused: true,
    start: 3.5,
  },
  {
    id: 'circumcircle',
    tier: 'supporting',
    number: '011',
    title: 'A circumcircle, straightening into a line',
    about:
      'Warm is its negative side. When the three corners line up, the triangle turns over: the circle straightens into a line and comes back the other way round, and that side doesn’t change.',
    label:
      'A triangle and the circle through its corners, warm on one side and cool on the other. When the triangle turns over, the circle straightens into a line and comes back the other way round.',
    folder: 'corpus/011-circumcircle',
    looks: [{ pen: 'corpus/011-circumcircle/circumcircle.pen', sheets: ['corpus/011-circumcircle/plain.style'], playground: 'circumcircle' }],
  },
  {
    id: 'limacon',
    tier: 'supporting',
    number: '012',
    title: 'A limaçon, from both sides of its circles',
    about:
      'Every circle passes through one point, with its center on a circle, and each is warm inside and cool outside. They add up, and tanh keeps them in range.',
    label:
      'Twenty-four circles through one point, with their centers on a circle, each lit warm on its disk and cool outside it, adding up. The curve they all touch is a limaçon.',
    folder: 'corpus/012-limacon',
    looks: [{ pen: 'corpus/012-limacon/limacon.pen', sheets: ['corpus/012-limacon/plain.style'], playground: 'limacon' }],
  },
  {
    id: 'tube',
    tier: 'primary',
    number: '013',
    title: 'Rolling the strip into a tube',
    about:
      'The one-turn strip of the grid, with rows colored by arm, rolling up into a tube. Each row runs off the top and comes back in at the bottom as the next row of its arm, so an arm is one line wound around. Its points are in space, and the sheet fades the far side from `self.z`.',
    label:
      'The one-turn strip of the triangular grid, with rows colored by arm, rolling up into a tube whose seam joins each row to another row of the same arm.',
    folder: 'corpus/013-tube',
    looks: [{ pen: 'corpus/013-tube/tube.pen', sheets: [THEME, 'corpus/013-tube/plain.style'], dark: [DARK], playground: 'tube' }],
  },
  {
    id: 'scaled-copy',
    tier: 'aside',
    number: '014',
    title: 'A circle of the spiral, scaled and turned',
    about:
      'Multiplying by z grows a circle of a log spiral by |z| and turns it by arg z about the center, which lands it on the next circle. A copy of circle 0 is multiplied by zˢ as s runs from 0 to 1, and each circle’s tick shows the turn.',
    label:
      'A log spiral of touching circles. A copy of one circle grows and turns about the spiral’s center until it lands exactly on the next circle.',
    folder: 'corpus/014-scaled-copy',
    looks: [
      {
        pen: 'corpus/014-scaled-copy/scaled-copy.pen',
        sheets: [THEME, 'corpus/014-scaled-copy/plain.style'],
        dark: [DARK],
        playground: 'scaled-copy',
      },
    ],
  },
  {
    id: 'log-nearest',
    tier: 'supporting',
    number: '015',
    title: 'Nearest isn’t nearest after log',
    about:
      'Dots at 1, e and e² on the line are evenly spaced after log, at 0, 1 and 2. Each line marks the dot nearest x by its own distance, and they disagree between e^(n+½) and (eⁿ + eⁿ⁺¹)/2, which is shaded on both. Drag x.',
    label:
      'Two number lines: dots at 1, e and e² on the line, and at 0, 1 and 2 after taking the log. A draggable x and its nearest dot on each, with the stretches where they disagree shaded.',
    folder: 'corpus/015-log-nearest',
    looks: [
      {
        pen: 'corpus/015-log-nearest/log-nearest.pen',
        sheets: [THEME, 'corpus/015-log-nearest/plain.style'],
        dark: [DARK],
        playground: 'log-nearest',
      },
    ],
    paused: true,
  },
  {
    id: 'unwrap',
    tier: 'primary',
    number: '016',
    title: 'Unwrapping the spiral',
    about:
      'One slider from the flat strip to the Doyle spiral, through fₜ(u) = (e^(tu) − 1)/t + 1, which keeps 1 fixed. The strip holds one circle of each period, chosen by a whole-number range; the copies a turn above and below fade as it wraps, and the rows along 1 and ω curl into arms.',
    label:
      'A strip of circles in log space, one full turn tall, bending into the Doyle spiral as the slider moves from flat to wrapped, with the circle at 1 fixed.',
    folder: 'corpus/016-unwrap',
    looks: [
      {
        pen: 'corpus/016-unwrap/unwrap.pen',
        sheets: [THEME, 'corpus/016-unwrap/plain.style'],
        dark: [DARK],
        playground: 'unwrap',
      },
    ],
    paused: true,
  },
  {
    id: 'arm-colors',
    tier: 'primary',
    number: '017',
    title: 'Coloring the spiral by arm',
    about:
      'Each circle is colored by which row of the grid it’s on, along ω, 1 or 1 + ω, wrapped around by the number of arms, which is how many rows the period crosses. Each arm’s exact curve runs through its circles, and on the grid each arm is a straight row. Where the rows run along the period they close into rings. The second look adds the period A, which crosses one row of each arm.',
    label:
      'A Doyle spiral with each circle colored by its arm and each arm’s curve drawn through its circles, beside the same grid flat, where each arm is a straight row.',
    folder: 'corpus/017-arm-colors',
    looks: [
      {
        name: 'plain.style',
        pen: 'corpus/017-arm-colors/arm-colors.pen',
        sheets: [THEME, 'corpus/017-arm-colors/plain.style'],
        narrow: ['corpus/017-arm-colors/narrow.style'],
        dark: [DARK],
        playground: 'arm-colors',
      },
      {
        name: 'period.style',
        pen: 'corpus/017-arm-colors/arm-colors.pen',
        sheets: [THEME, 'corpus/017-arm-colors/plain.style', 'corpus/017-arm-colors/period.style'],
        narrow: ['corpus/017-arm-colors/narrow.style'],
        dark: [DARK],
        playground: 'arm-colors-period',
      },
    ],
  },
  {
    id: 'camera-log',
    tier: 'primary',
    number: '018',
    title: 'The camera in log space',
    about:
      'A camera at c sees the spiral times e^(−c), so in log space its square screen is a region with a wavy edge that slides by c. Steps of 1 + ω line the circles up with where they started at every whole step, and the arm colors too after p = 2; a pure zoom as far never lines up.',
    label:
      'Left, the circles’ centers in log space colored by arm, with the camera’s view shaded left of a wavy edge that slides as it moves. Right, what the camera sees, over a faint copy of where it started.',
    folder: 'corpus/018-camera-log',
    looks: [
      {
        pen: 'corpus/018-camera-log/camera-log.pen',
        sheets: [THEME, 'corpus/018-camera-log/plain.style'],
        narrow: ['corpus/018-camera-log/narrow.style'],
        dark: [DARK],
        playground: 'camera-log',
      },
    ],
    paused: true,
  },
  {
    id: 'floor-cell',
    tier: 'supporting',
    number: '019',
    title: 'Finding your cell with floor',
    about:
      'On a line, floor(x) gives the gap x is in, and only its two ends can be nearest. On the triangular grid, flooring the point’s coefficients a and b gives a slanted cell, and the sign of a cross product with its diagonal 1 + ω picks the half, so three corners are the only candidates. The nearest is filled. Drag either point.',
    label:
      'A number line with dots at whole numbers, where floor of the dragged x picks the gap and its two candidate dots; under it the triangular grid, where flooring the dragged point’s coefficients picks a parallelogram, and its diagonal picks the triangle with three candidate corners.',
    folder: 'corpus/019-floor-cell',
    looks: [
      {
        pen: 'corpus/019-floor-cell/floor-cell.pen',
        sheets: [THEME, 'corpus/019-floor-cell/plain.style'],
        dark: [DARK],
        playground: 'floor-cell',
      },
    ],
    paused: true,
  },
  {
    id: 'limacon-tangency',
    tier: 'primary',
    number: '020',
    title: 'Circles that touch the circle at 1',
    about:
      'Every circle in a Doyle spiral has radius k times its distance from 0, so the circle at z touches the circle at 1 when |z − 1| = k|z| + k: in the triangle 0, 1, z, the side across from 0 is k times the other two together. Those z make a limaçon about 1, which meets the unit circle at angle ±2 asin k, where the circle at z is as big as the one at 1. Drag z around it, and change k.',
    label:
      'A limaçon about 1, with the circle at 1 of radius k and the circle at a point z on the limaçon of radius k|z| touching it, the triangle 0, 1, z through the point where they touch with its sides labeled, and the dashed unit circle.',
    folder: 'corpus/020-limacon-tangency',
    looks: [
      {
        pen: 'corpus/020-limacon-tangency/limacon-tangency.pen',
        sheets: [THEME, 'corpus/020-limacon-tangency/plain.style'],
        dark: [DARK],
        playground: 'limacon-tangency',
      },
    ],
    paused: true,
  },
  {
    id: 'follow-pixel',
    tier: 'primary',
    number: '021',
    title: 'Following one pixel to its nearest circle',
    about:
      'Which circle of a Doyle spiral is nearest a pixel z? Unwrapped onto the flat grid, floor and one cross product with the cell’s diagonal pick the triangle the point is in, and only its three corners’ circles can hold it. Back in the spiral the same cell curves, and the real distance to each circle’s edge picks the nearest, which is filled. The corner nearest on the grid isn’t always it. Drag the pixel in either view, and the close-up follows it.',
    label:
      'Three panels: the Doyle spiral with a draggable pixel, its curved cell and triangle, and the three candidate circles with the nearest filled and a circle about the pixel reaching just to it; the same point on the flat triangular grid with its cell, diagonal and triangle; and under them a close-up that follows the pixel.',
    folder: 'corpus/021-follow-pixel',
    looks: [
      {
        pen: 'corpus/021-follow-pixel/follow-pixel.pen',
        sheets: [THEME, 'corpus/021-follow-pixel/plain.style'],
        narrow: ['corpus/021-follow-pixel/narrow.style'],
        dark: [DARK],
        playground: 'follow-pixel',
      },
    ],
    paused: true,
  },
  {
    id: 'power-views',
    tier: 'primary',
    number: '022',
    title: 'The powers of z, three ways',
    about:
      'Each power of z = a + bi is built from the one before as a copies of it plus b copies of i times it, the same right triangle every step. Circles on the powers, of radius k|zⁿ|, touch their neighbors along the spiral zᵗ, whose tangent at 1 is log z. As log length and angle, the powers are evenly spaced on a straight line, each step log|z| across and arg z up, with the whole turns the plane wraps marked across. Drag z in either view of the plane, and change how many steps.',
    label:
      'Three views of the powers of z from z to the minus n to z to the n. A wide strip shows each power built from the last by a copies of it and b copies of i times it, as arrows. Below it, circles at the powers touching along a spiral, with the faint circles about 0 through them, z as a length and an angle, and log z as the tangent at 1; beside them, the same powers as a straight staircase in log length and angle.',
    folder: 'corpus/022-power-views',
    looks: [
      {
        pen: 'corpus/022-power-views/power-views.pen',
        sheets: [THEME, 'corpus/022-power-views/plain.style'],
        narrow: ['corpus/022-power-views/narrow.style'],
        dark: [DARK],
        playground: 'power-views',
      },
    ],
    paused: true,
  },
  {
    id: 'zoom-loop',
    tier: 'primary',
    number: '023',
    title: 'A zoom that never ends',
    about:
      'For a spiral with q = 2p, a step along 1 + ω is a pure zoom, 2.56 times, that lands every circle on another of its arm, so the picture after one step is the one it started with, and the zoom can loop forever. Beside it, the same zoom in log space, in doublings against time: with no reset a straight line whose numbers overflow a 32-bit float at 2⁶⁴, and taken mod one step a sawtooth that never gets past one step. Its time runs on, and the axis doubles when now reaches its end.',
    label:
      'Left, a Doyle spiral zooming in toward its center without end, each circle colored by its arm. Right, the zoom in doublings over time: a straight line climbing to where 32-bit floats run out, a low sawtooth under it, and a dot for now on each.',
    folder: 'corpus/023-zoom-loop',
    looks: [
      {
        pen: 'corpus/023-zoom-loop/zoom-loop.pen',
        sheets: [THEME, 'corpus/023-zoom-loop/plain.style'],
        narrow: ['corpus/023-zoom-loop/narrow.style'],
        dark: [DARK],
        playground: 'zoom-loop',
      },
    ],
  },
  {
    id: 'level-curve',
    tier: 'supporting',
    number: '024',
    title: 'What a level curve is',
    about:
      'The ratio |z − 1| / (|z| + 1) as a height over the plane around 1, cut by a flat plane at height k. Where they meet is the level curve for k, and dropped to the floor it is the limaçon of points tangent to the circle at 1. Drag the figure to turn it, or use the arrow keys on it: the viewport has `up: z` and a `pitch`, and `handle view` gives the turn to the reader.',
    label:
      'A surface drawn as a red mesh over a square of the plane, a cone at 1 rising to a ridge along the negative real axis, cut by a flat gray plane. A heavy purple curve marks where they meet, and a dashed copy of it lies on the floor below.',
    folder: 'corpus/024-level-curve',
    looks: [
      {
        pen: 'corpus/024-level-curve/level-curve.pen',
        sheets: [THEME, 'corpus/024-level-curve/plain.style'],
        narrow: ['corpus/024-level-curve/narrow.style'],
        dark: [DARK],
        playground: 'level-curve',
      },
    ],
    paused: true,
  },
  {
    id: 'newton-steps',
    tier: 'supporting',
    number: '025',
    title: 'Newton’s steps toward two curves at once',
    about:
      'Newton’s method for a point on both the circle x² + y² = 4 and the hyperbola x·y = 1. Drag the start, and the path of six steps follows it. The steps are a `sequence`, written once, the path is drawn through its terms, and the step slider reads one by its index. “One step” is an `action`: it sets the start’s two params to the sequence’s next term, so the steps left are the same path, one shorter.',
    label:
      'A red circle and a blue hyperbola that cross at four points, with a path of straight steps from a purple start point to one of the crossings, a dot where each step lands, and a ring around the step the slider picks.',
    folder: 'corpus/025-newton-steps',
    looks: [
      {
        pen: 'corpus/025-newton-steps/newton-steps.pen',
        sheets: [THEME, 'corpus/025-newton-steps/plain.style'],
        narrow: ['corpus/025-newton-steps/narrow.style'],
        dark: [DARK],
        playground: 'newton-steps',
      },
    ],
    paused: true,
  },
  {
    id: 'taut-string',
    tier: 'supporting',
    number: '026',
    title: 'A string pulled tight over a disk',
    about:
      'A string from A to B with a disk in the way: straight to the disk, round it, and straight on. Drag A, and the string stays taut. It’s one `path`, two points with an arc between them, and where it meets the disk it’s a tangent, so the radius there is at a right angle to it.',
    label:
      'A gray disk with a purple string over the top of it, from a point A at the lower left to a point B at the lower right. The string is straight to the disk on each side and follows its edge between, and a radius meets it at a right angle where each straight part ends.',
    folder: 'corpus/026-taut-string',
    looks: [
      {
        pen: 'corpus/026-taut-string/taut-string.pen',
        sheets: [THEME, 'corpus/026-taut-string/plain.style'],
        narrow: ['corpus/026-taut-string/narrow.style'],
        dark: [DARK],
        playground: 'taut-string',
      },
    ],
    paused: true,
  },
  {
    id: 'skew-sliders',
    tier: 'supporting',
    number: '027',
    title: 'The skew’s two knobs, by hand',
    about:
      'The circle at 1 of a Doyle spiral and its six neighbors, for p = 2 and q = 7, with the skew’s ν and μ on sliders. The center circle is sized so the green pair touches it, and the other two pairs gap or overlap until all six sit on the dashed limaçon, where F and G read zero. “Newton step” is an `action` that moves both knobs one step of Newton’s method, its slopes written `∇F` and `∇G`.',
    label:
      'A gray circle at 1 with six neighbors around it in three colored pairs, a small and a large circle of each color on opposite sides, and a dashed limaçon through the neighbors’ centers that touch.',
    folder: 'corpus/027-skew-sliders',
    looks: [
      {
        pen: 'corpus/027-skew-sliders/skew-sliders.pen',
        sheets: [THEME, 'corpus/027-skew-sliders/plain.style'],
        narrow: ['corpus/027-skew-sliders/narrow.style'],
        dark: [DARK],
        playground: 'skew-sliders',
      },
    ],
    paused: true,
  },
  {
    id: 'doyle-flower',
    tier: 'supporting',
    number: '028',
    title: 'The flower around 1, a Newton step at a time',
    about:
      'The circle at 1 of a Doyle spiral and its six neighbors, with a limaçon for each direction of the grid: where that direction’s pair touches. Newton’s method starts from the plain grid, where every angle at 1 is 60° and nothing touches, and each step pulls the three limaçons onto the dashed one, where all six touch. The steps are a `sequence` whose terms carry each step’s values and gradients, `∇F` and `∇G`, and the view is sized from `solve`’s answer, so it holds still while the steps are taken.',
    label:
      'A gray circle at 1 with six neighbors in colored pairs, the unit circle, a limaçon in each pair’s color and a dashed one, an arm through 1 for each pair with its dashed tangent, and the three angles between the tangents marked in degrees.',
    folder: 'corpus/028-doyle-flower',
    looks: [
      {
        pen: 'corpus/028-doyle-flower/doyle-flower.pen',
        sheets: [THEME, 'corpus/028-doyle-flower/plain.style'],
        narrow: ['corpus/028-doyle-flower/narrow.style'],
        dark: [DARK],
        playground: 'doyle-flower',
      },
    ],
    paused: true,
  },
  {
    id: 'digits-chart',
    tier: 'supporting',
    number: '029',
    title: 'Correct digits after each Newton step',
    about:
      'How many digits Newton’s method has right after each step toward a Doyle spiral’s skew, from the plain grid, for three spirals. A bar is −log₁₀ of how far the two equations are from zero, so the digits about doubling with each step shows as the bars’ heights, up to the 16 a 64-bit number holds. The steps, how far off each is and how many were taken are all terms of one `sequence`, and the step slider picks the bar the readout is about.',
    label:
      'A bar chart of correct digits after each Newton step, the bars roughly doubling in height from under one digit to about fifteen, with guides every four digits and a dashed line at sixteen marked as the 64-bit limit.',
    folder: 'corpus/029-digits-chart',
    looks: [
      {
        pen: 'corpus/029-digits-chart/digits-chart.pen',
        sheets: [THEME, 'corpus/029-digits-chart/plain.style'],
        narrow: ['corpus/029-digits-chart/narrow.style'],
        dark: [DARK],
        playground: 'digits-chart',
      },
    ],
    paused: true,
  },
  {
    id: 'newton-line',
    tier: 'aside',
    number: '030',
    title: 'Newton’s method on a line',
    about:
      'Newton’s method for x² − 2: from a guess, up to the curve, and down its tangent to the axis, where the next guess is. Four steps from 2.8 reach √2 to seven digits. The guesses are a `sequence` whose slope is `f\'(x)`, and each step is two beats. The curve is steep, so a unit of y is drawn 0.27 as long as one of x, which moves no guess.',
    label:
      'The curve y = x² − 2 crossing the x axis at √2. From a guess on the right, a tangent line runs down to the axis, and where it lands is the next guess, closer to the root each time.',
    folder: 'corpus/030-newton-line',
    looks: [
      {
        pen: 'corpus/030-newton-line/newton-line.pen',
        sheets: [THEME, 'corpus/030-newton-line/plain.style'],
        dark: [DARK],
        playground: 'newton-line',
      },
    ],
  },
  {
    id: 'newton-zoom',
    tier: 'aside',
    number: '031',
    title: 'Newton’s method, with the view following',
    about:
      'Newton’s method for √2 again, with the view on each step’s triangle. The fifth triangle is more than ten million times smaller than the first. The sheet gives the view a `transition`, so it travels from each step to the next, pulling back where that keeps more in sight, and takes as long as the way there is. Step it with the slider and the view leaves from wherever it is.',
    label:
      'A curve crossing an axis at a root. A dashed line rises from a guess to the curve, and a tangent runs from there down to the axis at the next guess. The view closes in on each step in turn.',
    folder: 'corpus/031-newton-zoom',
    looks: [
      {
        pen: 'corpus/031-newton-zoom/newton-zoom.pen',
        sheets: [THEME, 'corpus/031-newton-zoom/plain.style'],
        dark: [DARK],
        playground: 'newton-zoom',
      },
    ],
  },
  {
    id: 'newton-doyle',
    tier: 'aside',
    number: '032',
    title: 'Newton’s method on two equations',
    about:
      'The two equations that make a Doyle spiral’s circles touch, solved for the skew (μ, ν) by Newton’s method from the plain grid. Above is the plane of (μ, ν), with the curve where each equation holds. Below are the two equations as surfaces over that plane, each with its tangent plane at the step’s point. Each tangent plane meets height 0 in a line, and the two lines cross at the next point. Every view closes in on what’s left of the step, to under a millionth across, and the surfaces flatten into their planes. Drag either surface to turn both.',
    label:
      'Three panels. In the first, two curves cross, and from a point two straight lines cross at the next point, joined to it by an arrow. In the other two, a surface drawn as a mesh over a floor, with a flat patch touching it above the point.',
    folder: 'corpus/032-newton-doyle',
    looks: [
      {
        pen: 'corpus/032-newton-doyle/newton-doyle.pen',
        sheets: [THEME, 'corpus/032-newton-doyle/plain.style'],
        narrow: ['corpus/032-newton-doyle/narrow.style'],
        dark: [DARK],
        playground: 'newton-doyle',
      },
    ],
    paused: true,
  },
  {
    id: 'explainer',
    tier: 'primary',
    number: 'Lab',
    title: 'Explainer: the limaçon from its central circle',
    about:
      'The first explainer, a draft: beats with captions that build the limaçon from one circle. It’s split into a file for each part of its story, which the element fetches as its `use` lines ask.',
    label: 'The limaçon built from its central circle, one captioned beat at a time, ending with the circles through 1 lighting up.',
    folder: 'lab/explainer',
    looks: [
      {
        pen: 'lab/explainer/limacon.pen',
        sheets: [THEME, DARK, 'lab/explainer/limacon.style', 'lab/explainer/caption.style'],
        playground: 'explainer',
      },
    ],
  },
];

/** A repo path as the site serves it. */
export const url = (path: string) => `/${path}`;
