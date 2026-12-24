// The button editor, always on screen (ADR 0019, DESIGN v2.72 C and D):
// the device chips in the header, the picture column (one notice, the
// picture or the list, the hint with Show as list, the pad-profile line)
// and the aside's Selected button card and Quick switches. It is one
// render root, #editor-root (F.3); the chips are drawn beside it. Picking
// a chip changes only the picture shown, never the Controller slot. Test
// mode (v2.55) is drawn in place by markTestPresses, inside this root.
import {
  ACTION_GROUPS, PROFILE_TABS, shownProfile, shownProfiles, mappingRows, actionFor, pairingHint,
  linuxKeys, linuxMediaKeys, pictureControls, mappingEditor, promptEditor, PROMPT_STARTERS, canAcceptInput,
  actionName, TEST_MODE_BANNER, TEST_MODE_SEND_HELP, testPressLine, testPressInput, isTestHeld,
  showsPairing, padProfileLine, padProfileRows, deviceChips, profileOff, actionHelp, pictureHint,
  headerChips, modeChip,
} from './view.js';
import { $, element, button, note, switchBox, selectBox, svg, byKey, renderRoot } from './dom.js';

let send = () => {};
let change = () => {};
let openSection = () => {};
let root = null;
let current = null;
let status = null;
let permissionPending = false;
// View state only; nothing is saved: the chip picked, the control last
// clicked, and the Show as list switch.
let pickedProfile = null;
let pickedControl = null;
let listChosen = false;
// Test mode (DESIGN v2.55): the runtime's last `testMode` state (null when
// off), whether the switch just asked for it (so a refusal can say why),
// and the profile the editor shows, which held controls are matched
// against.
let testState = null;
let testAsked = false;
let testRefused = false;
let shown = null;

const LIVE_DOTS = { idle: 'ready', listening: 'listening', thinking: 'working', speaking: 'speaking' };

function setAction(profile, control, action) {
  send({ type: 'setAction', profile, control, action });
}

/** Whether this desktop can't deliver a keys profile at all (Linux). */
function unavailable(profileId, settings) {
  if (profileId === 'keyboard') return linuxKeys(settings?.linux).disabled;
  if (profileId === 'media-keys') return linuxMediaKeys(settings?.linux).disabled;
  return false;
}

/** The profiles the chips and the editor offer, and the one shown. */
function choices(settings) {
  const list = shownProfiles(settings?.profiles, settings?.plugins, pickedProfile);
  return { list, profile: shownProfile(list, pickedProfile) };
}

/** The battery gauge's input while the slot's controller is connected. */
function batteryInput() {
  const pad = status?.controller;
  if (!pad?.connected) return null;
  return { level: pad.battery ?? null, charging: Boolean(pad.charging), wired: Boolean(pad.wired) };
}

/** The mode chip's label: where presses go now. */
export function targetLabel() {
  const mode = headerChips(status).lead.find((chip) => chip.id === 'mode');
  if (mode) return mode.label;
  const values = current?.values;
  if (!values) return '';
  return modeChip({
    controlMode: values.controlMode, harnessKind: values.harnessKind, acpAgent: values.acpAgent,
    remoteTargetKind: values.remoteTargetKind, cmuxWorkspaceRef: values.remoteCmuxWorkspace ?? null,
    appName: values.remoteAppBundleId ?? null,
  }).label;
}

/** The light bar's colour as the status token it mirrors, or null when the
 * pad isn't showing one (DESIGN v2.72 C.2): only for the slot's DualSense,
 * connected, with Light bar on. */
export function lightBarDot() {
  const dualsense = (current?.profiles ?? []).find((profile) => profile.id === 'dualsense');
  if (!dualsense?.inUse || !current?.values?.lightEnabled || !status?.controller?.connected) return null;
  if (permissionPending) return 'working';
  return LIVE_DOTS[status?.status] ?? null;
}

/** The body's stroke follows the light bar only while the DualSense in
 * the slot is the picture shown; CSS colours it, with no redraw. */
function updateLive() {
  const col = $('picture-col');
  if (!col) return;
  const dot = shown?.profile.id === 'dualsense' ? lightBarDot() : null;
  if (dot) col.dataset.live = dot;
  else delete col.dataset.live;
}

/** The battery gauge (DESIGN v2.64 A) at 22×10: an outline with a fill
 * (hidden with no reading), its cap, a bolt while charging, the words. */
export function batteryNode(gauge) {
  const node = element('span', 'battery');
  node.title = gauge.help;
  const shell = element('span', 'battery-shell');
  const fill = element('span', 'battery-fill');
  fill.dataset.tint = gauge.tint;
  fill.hidden = gauge.fraction === null;
  // CSSOM, which `style-src 'self'` allows (an inline style attribute it
  // would refuse).
  fill.style.width = `${Math.max(2, 18 * (gauge.fraction ?? 0))}px`;
  shell.append(fill);
  node.append(shell, element('span', 'battery-cap'));
  if (gauge.charging) node.append(element('span', 'battery-bolt'));
  const percent = element('span', 'battery-percent', gauge.percent);
  percent.classList.toggle('unknown', gauge.fraction === null);
  node.append(percent);
  return node;
}

function pick(profileId) {
  if (pickedProfile === profileId && shown?.profile.id === profileId) return;
  pickedProfile = profileId;
  pickedControl = null;
  root.redraw();
  renderChips();
}

/** The header's device chips (DESIGN v2.72 A.1): a radiogroup with a
 * roving tabindex; the arrow keys move the pick. */
function renderChips() {
  const box = $('device-chips');
  if (!box) return;
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.key : null;
  if (!current) {
    box.replaceChildren();
    return;
  }
  const { list } = choices(current);
  const chips = deviceChips({
    profiles: list.map((profile) => ({
      id: profile.id,
      displayName: profile.displayName,
      inUse: Boolean(profile.inUse),
      connected: (current.controllers ?? []).some((pad) => pad.connected && pad.profile === profile.id),
      off: Boolean(profile.off),
      unavailable: unavailable(profile.id, current),
    })),
    picked: pickedProfile,
    battery: batteryInput(),
  });
  box.replaceChildren(...chips.map((chip, index) => {
    const node = button('', () => pick(chip.id), chip.selected ? 'device-chip selected' : 'device-chip');
    node.setAttribute('role', 'radio');
    node.setAttribute('aria-checked', String(chip.selected));
    node.setAttribute('aria-label', chip.name);
    node.title = chip.name;
    node.tabIndex = chip.selected ? 0 : -1;
    node.dataset.key = `chip:${chip.id}`;
    const dot = element('span', 'dot');
    dot.dataset.dot = chip.dot;
    dot.setAttribute('aria-hidden', 'true');
    node.append(dot, element('span', 'chip-label', chip.label));
    if (chip.battery) node.append(batteryNode(chip.battery));
    node.addEventListener('keydown', (event) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
      let next = null;
      if (step) next = (index + step + chips.length) % chips.length;
      else if (event.key === 'Home') next = 0;
      else if (event.key === 'End') next = chips.length - 1;
      if (next === null) return;
      event.preventDefault();
      pick(chips[next].id);
      byKey(box, `chip:${chips[next].id}`)?.focus();
    });
    return node;
  }));
  if (focused) byKey(box, focused)?.focus({ preventScroll: true });
}

// View state only: whether each "How to pair" is unfolded, by where it is
// shown and the profile id, so a redraw keeps what the user opened.
const pairingOpen = new Map();

/** "How to pair" steps for one kind of pad, folded away (`open`: unfolded
 * until the user folds it). `place` tells the editor's from a drawer's. */
export function pairing(profileId, platform, open, place = 'editor') {
  const hint = pairingHint(profileId, platform);
  const key = `${place}:${profileId}`;
  const box = element('details', 'pairing');
  box.open = pairingOpen.get(key) ?? Boolean(open);
  box.addEventListener('toggle', () => pairingOpen.set(key, box.open));
  box.append(element('summary', '', hint.title));
  const steps = element('ol');
  for (const step of hint.steps) steps.append(element('li', '', step));
  box.append(steps, note(hint.note));
  return box;
}

/** The one notice above the picture (DESIGN v2.72 C.1): the keys being
 * off or unavailable (with Turn On), else the pinned controller being
 * away, else how to pair the shown pad. */
function notice(profile, settings) {
  const off = profileOff({ profileId: profile.id, off: Boolean(profile.off), unavailable: unavailable(profile.id, settings) });
  if (off) {
    const box = element('div', 'notice-box');
    box.append(element('span', 'notice-text', off.text));
    if (off.button && off.setting) box.append(button(off.button, () => change(off.setting, true), 'small'));
    return box;
  }
  const away = status?.controller?.connected ? null : status?.controller?.pinnedAwayNote;
  if (away && !['keyboard', 'media-keys'].includes(profile.id)) {
    return element('div', 'notice-box', away);
  }
  if (!profile.inUse && showsPairing(profile.id)) return pairing(profile.id, settings.platform, false);
  return null;
}

/** One part or control of a picture: a circle as an ellipse, a rounded
 * rect or a capsule as a rect with rounded corners; `grow` widens it (the
 * focus ring, drawn with a gap around the control). */
function pictureShape(part, className, grow = 0) {
  const x = part.x - grow;
  const y = part.y - grow;
  const width = part.width + grow * 2;
  const height = part.height + grow * 2;
  if (part.shape === 'circle') {
    return svg('ellipse', { cx: x + width / 2, cy: y + height / 2, rx: width / 2, ry: height / 2, class: className });
  }
  const radius = (part.shape === 'capsule' ? Math.min(width, height) / 2 : Math.min(8, Math.min(width, height) / 4)) + (part.shape === 'capsule' ? 0 : grow);
  return svg('rect', { x, y, width, height, rx: radius, ry: radius, class: className });
}

/** The profile drawn as plain shapes (DESIGN v2.54): click, Enter or
 * Space on a control selects it. A control with no action has a dashed
 * border, so "has an action" isn't colour alone (v2.72 B). */
function picture(profile, rows, selected) {
  const { width, height } = profile.picture;
  const box = svg('svg', {
    viewBox: `${-4} ${-4} ${width + 8} ${height + 8}`, class: 'picture', role: 'group',
    'aria-label': `${PROFILE_TABS[profile.id] ?? profile.displayName} controls`,
  });
  for (const part of profile.picture.body) box.append(pictureShape(part, 'picture-body'));
  for (const shape of pictureControls(profile)) {
    const control = rows.find((one) => one.id === shape.controlId);
    if (!control) continue;
    const classes = ['picture-control'];
    if (control.kind === 'none') classes.push('unmapped');
    const node = svg('g', {
      class: classes.join(' '), role: 'button', tabindex: 0,
      'aria-label': `${control.name}: ${actionName(control)}`,
      'aria-pressed': String(shape.controlId === selected),
      'data-key': `pic:${shape.controlId}`, 'data-control': shape.controlId,
    });
    const tip = svg('title');
    tip.textContent = `${control.name} — ${actionName(control)}`;
    const size = Math.min(14, shape.height * 0.6, shape.width / (Math.max(1, [...shape.label].length) * 0.62));
    const label = svg('text', {
      x: shape.x + shape.width / 2, y: shape.y + shape.height / 2, class: 'picture-label',
      'text-anchor': 'middle', 'dominant-baseline': 'central', 'font-size': size.toFixed(1),
    });
    label.textContent = shape.label;
    node.append(tip, pictureShape(shape, 'picture-focus', 3), pictureShape(shape, 'picture-shape'), label);
    const choose = () => { pickedControl = shape.controlId; root.redraw(); };
    node.addEventListener('click', choose);
    node.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        choose();
      }
    });
    box.append(node);
  }
  const frame = element('div', 'picture-frame');
  frame.append(box);
  return frame;
}

/** List mode (DESIGN v2.72 C.4): every control as a row of its glyph and
 * what it does; a row selects the control. */
function list(profile, rows, selected) {
  const glyphs = new Map(pictureControls(profile).map((shape) => [shape.controlId, shape.label]));
  const box = element('ul', 'button-list');
  box.setAttribute('aria-label', `${PROFILE_TABS[profile.id] ?? profile.displayName} controls`);
  for (const control of rows) {
    const item = element('li');
    item.dataset.control = control.id;
    const pickRow = button('', () => { pickedControl = control.id; root.redraw(); }, 'list-row');
    pickRow.dataset.key = `row:${control.id}`;
    pickRow.setAttribute('aria-pressed', String(control.id === selected));
    pickRow.classList.toggle('unmapped', control.kind === 'none');
    const glyph = glyphs.get(control.id);
    if (glyph) pickRow.append(element('span', 'glyph', glyph));
    const words = element('span', 'list-words');
    words.append(element('span', 'list-name', control.name), element('span', 'list-action', actionName(control)));
    pickRow.append(words);
    item.append(pickRow);
    box.append(item);
  }
  return box;
}

/** Which profile the gamepad in the slot uses and why, and the menu that
 * picks one by hand for it (DESIGN v2.61 F), under the picture while that
 * profile is the one shown. */
function padProfile(settings, profile) {
  const menu = settings.padProfile;
  if (!menu || menu.profile !== profile.id) return null;
  const box = selectBox('controller-profile', padProfileRows(menu), menu.picked ?? '', (value) => send({
    type: 'setControllerProfile', device: menu.device, profile: value === '' ? null : value,
  }), { label: 'Profile for this controller' });
  box.title = 'Which profile this controller uses. Automatic picks one from what it reports.';
  const line = element('div', 'pad-profile');
  const head = element('label', 'pad-profile-row');
  head.append(element('span', 'in-use', 'In use'), element('span', 'pad-profile-label', 'Profile for this controller'), box);
  line.append(head);
  const why = padProfileLine(settings.profiles);
  if (why) line.append(note(why));
  return line;
}

/** The picture column (DESIGN v2.72 C.1–C.5). */
function pictureColumn(settings, profile, rows, editor, canPicture) {
  const parts = [notice(profile, settings)];
  parts.push(editor.mode === 'picture' ? picture(profile, rows, editor.selected) : list(profile, rows, editor.selected));
  const hint = element('div', 'picture-hint');
  const words = element('span', 'picture-hint-text', pictureHint({ testMode: testState !== null }));
  const switcher = button(editor.mode === 'picture' || !canPicture ? 'Show as list' : 'Show picture', () => {
    listChosen = !listChosen;
    root.redraw();
  }, 'secondary small');
  switcher.dataset.key = 'mapping-mode';
  switcher.disabled = !canPicture;
  hint.append(words, switcher);
  parts.push(hint, padProfile(settings, profile));
  return parts.filter(Boolean);
}

/** The Send Prompt block: the prompt box, the starters as pills, Send now
 * and its warning (DESIGN v2.72 C.6). The box is never redrawn while typed
 * in, so its tools follow the text in place; test mode turning on or off
 * replays this too (Send now is off then: test mode sends nothing). */
function promptBlock(profile, control, values) {
  const accepts = canAcceptInput(values);
  const block = element('div', 'prompt-editor');
  const label = element('label', 'field-label', 'Prompt');
  const input = element('textarea', 'prompt-text');
  input.rows = 3;
  input.placeholder = 'Prompt text';
  input.value = control.text;
  input.spellcheck = true;
  input.dataset.key = `prompt:${control.id}`;
  input.id = `prompt-text-${control.id}`;
  label.htmlFor = input.id;
  const commit = () => setAction(profile.id, control.id, { kind: 'sendPrompt', text: input.value });
  input.addEventListener('change', commit);
  // One line, as a button press sends it: Enter saves, a pasted line
  // break becomes a space.
  input.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      commit();
    }
  });
  const warning = element('p', 'prompt-warning');
  const starters = element('div', 'starters');
  starters.setAttribute('role', 'group');
  starters.setAttribute('aria-label', 'Start from a prompt');
  const pills = PROMPT_STARTERS.map((text, index) => {
    const pill = button(text, () => {
      input.value = text;
      setAction(profile.id, control.id, { kind: 'sendPrompt', text });
      follow();
    }, 'starter');
    pill.dataset.key = `starter:${control.id}:${index}`;
    return pill;
  });
  starters.append(...pills);
  const sendNow = button('Send now', () => send({ type: 'intent', name: 'sendPrompt', text: input.value }), 'secondary small');
  sendNow.dataset.key = `send:${control.id}`;
  const help = element('span', 'send-help');
  const follow = () => {
    if (/[\r\n]/.test(input.value)) input.value = input.value.replace(/\r?\n|\r/g, ' ');
    const view = promptEditor({ text: input.value, canAcceptInput: accepts });
    sendNow.disabled = !view.canSend || testState !== null;
    sendNow.title = testState ? TEST_MODE_SEND_HELP : view.sendHelp;
    help.textContent = testState ? TEST_MODE_SEND_HELP : view.sendHelp;
    warning.textContent = view.warning ?? '';
    warning.hidden = !view.warning;
    input.classList.toggle('empty', Boolean(view.warning));
    for (const [index, pill] of pills.entries()) {
      pill.setAttribute('aria-pressed', String(PROMPT_STARTERS[index] === input.value.trim()));
    }
  };
  input.addEventListener('input', follow);
  follow();
  const tools = element('div', 'send-row');
  tools.append(help, sendNow);
  block.append(label, input, warning, element('span', 'field-label', 'Or start from one of these'), starters, tools);
  return block;
}

/** The action menu, grouped as the macOS mapping editor groups it. */
function actionMenu(profile, control) {
  const menu = element('select', 'action-select');
  menu.dataset.key = `map:${control.id}`;
  menu.id = `action-${control.id}`;
  for (const [title, rows] of ACTION_GROUPS) {
    const optgroup = element('optgroup');
    optgroup.label = title;
    for (const [kind, label] of rows) {
      const option = element('option', '', label);
      option.value = kind;
      optgroup.append(option);
    }
    menu.append(optgroup);
  }
  menu.value = control.kind;
  menu.addEventListener('change', () => setAction(profile.id, control.id, actionFor(menu.value, { kind: control.kind, text: control.text })));
  return menu;
}

/** The Test buttons switch, what test mode does and the last press's line
 * (DESIGN v2.55). markTestPresses fills them in place. */
function testStrip() {
  const strip = element('div', 'test-strip');
  strip.id = 'test-strip';
  const head = element('label', 'test-head');
  const words = element('span', 'test-words');
  const caption = element('span', 'settings-help');
  caption.id = 'test-caption';
  words.append(element('span', 'test-title', 'Test buttons'), caption);
  const box = switchBox('test-mode', testState !== null, (on) => {
    testAsked = on;
    send({ type: 'setTestMode', on });
  }, { label: 'Test buttons' });
  head.append(words, box);
  const line = element('p', 'test-line');
  line.id = 'test-line';
  line.setAttribute('aria-live', 'polite');
  strip.append(head, line);
  return strip;
}

/** The Selected button card (DESIGN v2.72 C.6). */
function selectedCard(settings, profile, rows, editor) {
  const card = element('section', 'card selected-card');
  card.setAttribute('aria-label', 'Selected button');
  card.append(element('p', 'card-caption', 'Selected button'));
  const control = rows.find((one) => one.id === editor.selected);
  if (control) {
    card.append(element('h2', 'control-name', control.name));
    const menu = actionMenu(profile, control);
    const field = element('div', 'field');
    const label = element('label', 'field-label', 'What it does');
    label.htmlFor = menu.id;
    field.append(label, menu);
    card.append(field);
    if (control.kind === 'sendPrompt') card.append(promptBlock(profile, control, settings.values));
    const help = actionHelp({ kind: control.kind, controlMode: settings.values?.controlMode });
    if (help) card.append(element('p', 'action-help', help));
  } else {
    card.append(element('p', 'action-help', 'Click a button on the picture, or pick one from the list.'));
  }
  card.append(testStrip());
  const foot = element('div', 'card-foot');
  const reset = button('Reset to Defaults', () => send({ type: 'resetMapping', profile: profile.id }), 'link');
  reset.setAttribute('aria-label', `Reset ${PROFILE_TABS[profile.id] ?? profile.displayName} to defaults`);
  foot.append(reset, element('span', 'settings-help', 'Edits apply immediately and save automatically.'));
  card.append(foot);
  return card;
}

/** Quick switches (DESIGN v2.72 D): the same settings as the Voice and
 * Feedback drawers, and where presses go, which opens Where Input Goes. */
function quickSwitches(values) {
  const card = element('section', 'card quick-card');
  card.setAttribute('aria-label', 'Quick switches');
  const line = (label, key) => {
    const node = element('label', 'quick-row');
    node.append(element('span', 'quick-label', label), switchBox(key, values[key], (on) => change(key, on)));
    return node;
  };
  const target = button('', (event) => openSection('input', event.currentTarget), 'quick-row quick-target');
  target.dataset.key = 'presses-go-to';
  const words = element('span', 'quick-words');
  words.append(element('span', 'settings-help', 'Presses go to'), element('span', 'quick-target-label', targetLabel()));
  const more = element('span', 'quick-more', '›');
  more.setAttribute('aria-hidden', 'true');
  target.append(words, more);
  card.append(line("Speak Claude's replies", 'ttsEnabled'), line('Light bar', 'lightEnabled'),
    line('Haptic feedback', 'hapticsEnabled'), target);
  return card;
}

/** Draws the root: the picture column and the aside's two cards. */
function draw() {
  const col = $('picture-col');
  const cards = $('editor-cards');
  if (!current) {
    shown = null;
    col.replaceChildren();
    cards.replaceChildren();
    return;
  }
  const { profile } = choices(current);
  if (!profile) {
    shown = null;
    col.replaceChildren(note('No controller profiles are available.'));
    cards.replaceChildren(quickSwitches(current.values));
    return;
  }
  const rows = mappingRows(profile);
  const editorInput = {
    pictureControlIds: profile.picture ? profile.picture.controls.map((control) => control.controlId) : null,
    controlIds: rows.map((one) => one.id),
    picked: pickedControl,
  };
  const editor = mappingEditor({ ...editorInput, listChosen });
  const canPicture = mappingEditor({ ...editorInput, listChosen: false }).mode === 'picture';
  shown = { profile, activeId: (current.profiles ?? []).find((choice) => choice.inUse)?.id ?? null };
  col.replaceChildren(...pictureColumn(current, profile, rows, editor, canPicture));
  cards.replaceChildren(selectedCard(current, profile, rows, editor), quickSwitches(current.values));
  updateLive();
  markTestPresses();
}

/** The last reported press as `<profile> · <control> — <what it would do>`. */
function testLine(press) {
  const profile = (current?.profiles ?? []).find((choice) => choice.id === press.profile);
  const control = profile?.controls.find((choice) => choice.id === press.control);
  const name = PROFILE_TABS[press.profile] ?? profile?.displayName ?? press.profile;
  return `${name} · ${control?.displayName ?? press.control} — ${testPressLine(testPressInput(press))}`;
}

/** Test mode drawn in place, never by a redraw (a prompt box being typed
 * in is never redrawn): the switch, the hint, the caption and line, and
 * the `pressed` and `owner` classes on the list rows and the picture's
 * controls, inside #editor-root only. */
function markTestPresses() {
  const body = $('editor-root');
  if (!body || !shown) return;
  const { profile, activeId } = shown;
  for (const node of body.querySelectorAll('[data-control]')) {
    const id = node.dataset.control;
    node.classList.toggle('pressed', testState !== null && isTestHeld(profile.id, id, activeId, testState.down));
    node.classList.toggle('owner', Boolean(testState?.owner) && isTestHeld(profile.id, id, activeId, [testState.owner]));
  }
  const box = byKey(body, 'test-mode');
  if (box) box.checked = testState !== null;
  $('test-strip')?.classList.toggle('on', testState !== null);
  const hint = body.querySelector('.picture-hint-text');
  if (hint) hint.textContent = pictureHint({ testMode: testState !== null });
  const caption = $('test-caption');
  if (caption) {
    caption.textContent = testState ? TEST_MODE_BANNER
      : testRefused ? 'Finish the recording first.'
        : 'Press a control to see what it would do. Nothing is sent.';
  }
  const line = $('test-line');
  if (line) {
    line.textContent = testState?.last ? testLine(testState.last) : '';
    line.hidden = !testState?.last;
  }
}

/** Turns test mode off when it is on, or when turning it on is still on
 * its way: a drawer opening, the window losing focus or the page going
 * out of sight (DESIGN v2.72 H.4). */
export function stopTestMode() {
  const wasAsked = testAsked;
  testAsked = false;
  testRefused = false;
  if (testState === null && !wasAsked) return;
  testState = null;
  send({ type: 'setTestMode', on: false });
  markTestPresses();
  replayPrompts();
}

function replayPrompts() {
  const body = $('editor-root');
  if (!body) return;
  for (const input of body.querySelectorAll('[data-key^="prompt:"]')) input.dispatchEvent(new Event('input'));
}

/** Test mode's state from the runtime (`testMode`; null when off or
 * refused), drawn in place. Turning on or off also replays the prompt
 * box's tools, so Send now follows. */
export function showTestMode(test) {
  const was = testState !== null;
  testState = test ?? null;
  testRefused = testAsked && testState === null;
  testAsked = false;
  if (!current) return;
  if (was !== (testState !== null)) replayPrompts();
  markTestPresses();
}

/** The window's status changed: the battery on the chip, where presses go
 * and the light bar's stroke follow, in place. */
export function editorStatus(next, pending) {
  status = next;
  permissionPending = Boolean(pending);
  const label = $('editor-root')?.querySelector('.quick-target-label');
  if (label) label.textContent = targetLabel();
  updateLive();
  renderChips();
}

/** New Settings data: the root redraws (unless something in it is being
 * edited, F.3) and so do the chips. */
export function renderEditor(settings) {
  current = settings;
  root.redraw();
  renderChips();
}

export function initEditor(api) {
  send = api.send;
  change = api.change;
  openSection = api.openSection;
  // Only what draw() replaces blocks it: typing in the project path box,
  // the reply card or the feed in the aside never holds the picture back.
  root = renderRoot($('editor-root'), draw, $('main'), [$('picture-col'), $('editor-cards')]);
}
