// Shared by the fixture pages. It records the figures' events on `window.__pencil` so a test can
// poll them, defines the element, and takes `?gl` from the query to skip WebGPU. `?min` loads the minified
// bundle in pkg/ in place of the source files.
// The counts are of every figure on the page, and `by` has each figure's own, by its id: on a page
// with two, the other can load and draw first.
const log = (window.__pencil = { load: 0, draw: 0, resize: 0, play: 0, pause: 0, input: [], errors: [], by: {} });

// `load` and `draw` don't bubble, but a capturing listener on the document still sees them.
for (const type of ['load', 'draw', 'resize', 'play', 'pause']) {
  document.addEventListener(type, (e) => {
    if (e.target?.localName !== 'pencil-figure') return;
    log[type] += 1;
    const own = (log.by[e.target.id] ??= { load: 0, draw: 0, resize: 0, play: 0, pause: 0 });
    own[type] += 1;
  }, true);
}
document.addEventListener('input', (e) => { if (e.target?.localName === 'pencil-figure') log.input.push(e.detail); }, true);
document.addEventListener('error', (e) => {
  if (e.target?.localName === 'pencil-figure') log.errors.push(String(e.detail?.error?.message ?? e.detail?.error));
}, true);

await import(new URLSearchParams(location.search).has('min') ? '../../pkg/pencil-figure.min.js' : '../../src/element.js');

if (new URLSearchParams(location.search).has('gl')) {
  for (const figure of document.querySelectorAll('pencil-figure')) figure.setAttribute('gl', '');
}
