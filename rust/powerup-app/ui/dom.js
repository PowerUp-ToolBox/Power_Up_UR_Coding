// The window's DOM helpers (ADR 0019, DESIGN v2.72): the small builders
// the editor and the settings drawers share, and the render-root rule.
// Text is only ever set as textContent, and no style attribute is ever
// written (the CSP has style-src 'self'); a size that must be computed is
// set through CSSOM.

export const $ = (id) => document.getElementById(id);

export function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = text;
  return node;
}

/** A button; `className` '' is the primary look, 'secondary' the outlined
 * one, 'link' the text button in accent-text. */
export function button(label, action, className = 'secondary') {
  const node = element('button', className, label);
  node.type = 'button';
  if (action) node.addEventListener('click', action);
  return node;
}

/** A caption line; `extra` adds a class, such as 'settings-problem'. */
export function note(text, extra = '') {
  return element('p', extra ? `settings-note ${extra}` : 'settings-note', text);
}

/** A labelled row: the label (and its help under it) on the left, the
 * control on the right; it wraps when narrow. A label element, so a click
 * on the words reaches the control. */
export function row(label, control, help) {
  const line = element('label', 'settings-row');
  const words = element('span', 'settings-words');
  words.append(element('span', 'settings-label', label));
  if (help) words.append(element('span', 'settings-help', help));
  line.append(words, control);
  return line;
}

/** The same row as a div, for controls that are buttons (a click on the
 * words must not press them). */
export function plainRow(label, control, help) {
  const line = element('div', 'settings-row');
  const words = element('span', 'settings-words');
  words.append(element('span', 'settings-label', label));
  if (help) words.append(element('span', 'settings-help', help));
  line.append(words, control);
  return line;
}

/** A drawer group: an uppercase title (Title Case in code, drawn
 * uppercase by style) over a card of rows. Empty children are left out. */
export function group(title, ...children) {
  const box = element('section', 'group');
  if (title) box.append(element('h3', 'group-title', title));
  const card = element('div', 'group-box');
  card.append(...children.flat().filter(Boolean));
  box.append(card);
  return box;
}

/** A switch: a checkbox drawn as a toggle (`role=switch`), carrying its
 * `data-key`, so focus restore and change handlers find it. */
export function switchBox(key, checked, onChange, options = {}) {
  const box = element('input', 'switch');
  box.type = 'checkbox';
  box.setAttribute('role', 'switch');
  box.checked = Boolean(checked);
  box.disabled = Boolean(options.disabled);
  if (key) box.dataset.key = key;
  if (options.label) box.setAttribute('aria-label', options.label);
  box.addEventListener('change', () => onChange(box.checked));
  return box;
}

/** A select of `{value, label, disabled}` rows. */
export function selectBox(key, rows, value, onChange, options = {}) {
  const box = element('select');
  for (const choice of rows) {
    const option = element('option', '', choice.label);
    option.value = choice.value;
    if (choice.disabled) option.disabled = true;
    box.append(option);
  }
  box.value = value ?? '';
  box.disabled = Boolean(options.disabled);
  if (key) box.dataset.key = key;
  if (options.label) box.setAttribute('aria-label', options.label);
  box.addEventListener('change', () => onChange(box.value));
  return box;
}

/** A one-line text box that reports on change (blur or Enter). */
export function textBox(key, value, placeholder, onChange) {
  const box = element('input');
  box.type = 'text';
  box.spellcheck = false;
  box.autocomplete = 'off';
  box.value = value ?? '';
  box.placeholder = placeholder ?? '';
  if (key) box.dataset.key = key;
  if (onChange) box.addEventListener('change', () => onChange(box.value));
  return box;
}

/** A row of controls side by side. */
export function inline(...children) {
  const box = element('div', 'settings-inline');
  box.append(...children.filter(Boolean));
  return box;
}

/** An SVG element. The root is a copy of index.html's
 * `#picture-template` svg, and its children take that root's namespace,
 * so no namespace URL is written here (and nothing is parsed from a
 * string). */
export function svg(tag, attributes = {}) {
  const root = $('picture-template').content.firstElementChild;
  const node = tag === 'svg' ? root.cloneNode(false) : document.createElementNS(root.namespaceURI, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, String(value));
  return node;
}

/** The node in `root` with this `data-key`, compared as a string (so no
 * selector is built from a key). */
export function byKey(root, key) {
  for (const node of root.querySelectorAll('[data-key]')) {
    if (node.dataset.key === key) return node;
  }
  return null;
}

// PowerUp's own dialogs open now (a folder picker), and what runs when
// the last one closes.
let dialogsOpen = 0;
let dialogClosed = () => {};

/** Runs one of PowerUp's own dialogs: while it is open the window's blur
 * doesn't end test mode (DESIGN v2.72 H.4), and the window is checked
 * again once it closes. */
export async function ownDialog(open) {
  dialogsOpen += 1;
  try {
    return await open();
  } finally {
    dialogsOpen -= 1;
    if (dialogsOpen === 0) dialogClosed();
  }
}

export function ownDialogOpen() {
  return dialogsOpen > 0;
}

/** What runs when PowerUp's last own dialog closes. */
export function whenOwnDialogCloses(action) {
  dialogClosed = action;
}

/** What a focused element blocks a redraw for (DESIGN v2.72 F.3): a text
 * or number box being typed in, a prompt box, or a select (a redraw would
 * close its popup), and a slider being dragged. */
const BLOCKS_REDRAW = 'input[type=text], input[type=number], input[type=search], textarea[data-key], select, input[type=range]';

/** A select or slider that has just reported its change: its popup is
 * closed and its drag is over, so the redraw that change asks for may run
 * while it keeps the focus (the rows that depend on it show at once). */
const RELEASES_ON_CHANGE = 'select, input[type=range]';

/**
 * A render root (DESIGN v2.72 F.3): `draw()` rebuilds what the root
 * shows, the nodes in `drawn` (the root itself by default). A redraw is
 * skipped while a focused element inside those nodes is one that blocks
 * it (unless it is a select or slider whose change asked for this
 * redraw), and while a pointer is down in the root (so the control a
 * click lands on is never replaced between its mousedown and its
 * click). The skipped redraw runs on the next `focusout` from the root,
 * or just after the click when the pointer comes up. Focus goes back to
 * the element with the same `data-key` inside this root only, and the
 * root's scroll is kept.
 *
 * A changed select stays released across redraws until it is pressed
 * or a key goes down on it (either may open its popup) or the focus
 * moves on, so a reply that was already in flight when it changed can't
 * use up its redraw and leave the newer data blocked.
 */
export function renderRoot(root, draw, scroller = root, drawn = [root]) {
  let stale = false;
  let released = null;
  let pointerDown = false;
  const later = () => setTimeout(() => { if (stale) redraw(); }, 0);
  const redraw = () => {
    const active = document.activeElement;
    const focused = active && active !== document.body && root.contains(active) ? active : null;
    const editing = focused !== null && drawn.some((box) => box.contains(focused))
      && focused.matches(BLOCKS_REDRAW) && focused !== released;
    if (editing || pointerDown) {
      stale = true;
      return false;
    }
    stale = false;
    const carry = focused !== null && focused === released;
    const key = focused?.dataset?.key ?? null;
    const top = scroller.scrollTop;
    draw();
    scroller.scrollTop = top;
    const back = key ? byKey(root, key) : null;
    // Set before the focus moves, so its focusin keeps it released.
    released = carry ? back : null;
    back?.focus({ preventScroll: true });
    return true;
  };
  root.addEventListener('change', (event) => {
    if (event.target?.matches?.(RELEASES_ON_CHANGE)) released = event.target;
  });
  root.addEventListener('focusin', (event) => {
    if (event.target !== released) released = null;
  });
  root.addEventListener('keydown', (event) => {
    if (event.target === released) released = null;
  });
  root.addEventListener('pointerdown', (event) => {
    if (event.target === released) released = null;
    // A select's popup may swallow its pointerup, so a press on one
    // never holds redraws (the focused select blocks them anyway).
    if (event.target?.closest?.('select')) return;
    pointerDown = true;
  });
  const lift = () => {
    if (!pointerDown) return;
    pointerDown = false;
    // After the click this pointerup ends has been handled.
    if (stale) later();
  };
  for (const name of ['pointerup', 'pointercancel']) window.addEventListener(name, lift, true);
  window.addEventListener('blur', lift);
  root.addEventListener('focusout', (event) => {
    if (event.target === released) released = null;
    if (!stale || pointerDown) return;
    // After the focus has moved, so the new focus is known.
    later();
  });
  return { redraw, isStale: () => stale };
}
