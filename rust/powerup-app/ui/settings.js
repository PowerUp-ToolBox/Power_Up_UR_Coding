// The Settings window (#174, DESIGN v2.40): General, Devices, Voice,
// Feedback and Remote, as the macOS app's tabs group them. It reads the
// whole state with the `settings` command and sends each change as an
// `updateSettings` command; the rules (which rows, which notes) are
// view.js's. Text is only ever set as textContent.
import {
  controllerRows, controllerNote, audioRows, outputNote, voiceRows, withCurrent, MODEL_ROWS, EFFORT_ROWS,
  PERMISSION_ROWS, LOCALE_ROWS, settingValue, modelState, rateLabel, folderName,
  ACTION_GROUPS, PROFILE_TABS, shownProfile, mappingRows, actionFor, pairingHint,
  linuxRemote, linuxKeys, linuxMediaKeys, takenKeysNote, profileStatus, pluginGroups, pluginProblem, shownProfiles,
  meterFraction, pairingLine, METER_CAPTION,
  pictureControls, mappingEditor, promptEditor, PROMPT_STARTERS, canAcceptInput,
  actionName, TEST_MODE_BANNER, TEST_MODE_SEND_HELP, testPressLine, testPressInput, isTestHeld,
  remoteTargetRows, remoteWorkspaceRows, readBackRows, profilesFolderView, showsPairing,
  padProfileLine, padProfileRows, registeredDeviceRows, showsPairController,
  REGISTERED_DEVICES_NOTE, NO_REGISTERED_DEVICE,
  harnessRows, ACP_HARNESS_NOTE, ACP_CUSTOM_PLACEHOLDER,
} from './view.js';

const TABS = [
  ['general', 'General'],
  ['devices', 'Devices'],
  ['plugins', 'Plugins'],
  ['voice', 'Voice'],
  ['buttons', 'Buttons'],
  ['feedback', 'Feedback'],
  ['remote', 'Remote'],
];

let tauri = null;
let send = () => {};
let current = null;
let tab = 'general';
let pickedProfile = null;
// Settings → Buttons' picture (DESIGN v2.54): the control last clicked on
// it, and the Show as list switch. View state only; nothing is saved.
let pickedControl = null;
let listChosen = false;
// The input level meter's last event ({level, problem}), and the timer
// that renews its lease while Settings → Devices is on screen (DESIGN
// v2.53).
let lastLevel = null;
let meterTimer = null;
// Settings → Buttons' test mode (DESIGN v2.55): the runtime's last
// `testMode` state (null when off), whether the switch just asked for it
// (so a refusal can say why), and the profiles the shown editor matches
// held controls against.
let testState = null;
let testAsked = false;
let testRefused = false;
let buttonsView = null;
const METER_RENEW_MS = 1000;
const $ = (id) => document.getElementById(id);

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function change(key, raw) {
  send({ type: 'updateSettings', changes: [{ key, value: settingValue(key, raw) }] });
}

function section(title, ...children) {
  const box = element('section', 'settings-section');
  box.append(element('h3', '', title), ...children.filter(Boolean));
  return box;
}

function note(text, extra = '') {
  return element('p', extra ? `settings-note ${extra}` : 'settings-note', text);
}

function row(label, control, help) {
  const line = element('label', 'settings-row');
  line.append(element('span', 'settings-label', label), control);
  if (!help) return line;
  const wrap = element('div', 'settings-field');
  wrap.append(line, note(help));
  return wrap;
}

function select(key, rows, value, options = {}) {
  const box = element('select');
  for (const choice of rows) {
    const option = element('option', '', choice.label);
    option.value = choice.value;
    if (choice.disabled) option.disabled = true;
    box.append(option);
  }
  box.value = value ?? '';
  box.disabled = Boolean(options.disabled);
  box.dataset.key = key;
  box.addEventListener('change', () => change(key, box.value));
  return box;
}

function toggle(key, value, options = {}) {
  const box = element('input');
  box.type = 'checkbox';
  box.checked = Boolean(value);
  box.disabled = Boolean(options.disabled);
  box.dataset.key = key;
  box.addEventListener('change', () => change(key, box.checked));
  return box;
}

function text(key, value, placeholder) {
  const box = element('input');
  box.type = 'text';
  box.spellcheck = false;
  box.value = value ?? '';
  box.placeholder = placeholder ?? '';
  box.dataset.key = key;
  box.addEventListener('change', () => change(key, box.value));
  return box;
}

function button(label, action, className = 'secondary') {
  const node = element('button', className, label);
  node.type = 'button';
  node.addEventListener('click', action);
  return node;
}

function general(settings) {
  const { values } = settings;
  const harness = harnessRows(values, settings.plugins);
  const choose = async () => {
    const picked = await tauri.dialog?.open({ directory: true, multiple: false, title: 'Choose the project folder' });
    if (typeof picked === 'string' && picked) send({ type: 'adoptProject', path: picked });
  };
  const project = element('div', 'settings-inline');
  const pathBox = element('input');
  pathBox.type = 'text';
  pathBox.spellcheck = false;
  pathBox.value = values.projectDir ?? '';
  pathBox.placeholder = "The folder's full path";
  const use = () => {
    const folder = pathBox.value.trim();
    if (folder) send({ type: 'adoptProject', path: folder });
  };
  pathBox.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.isComposing) use();
  });
  project.append(pathBox, button('Choose…', choose), button('Use This Folder', use, ''));
  const recents = (values.recentProjectDirs ?? []).filter((dir) => dir !== values.projectDir);
  const recentList = element('ul', 'settings-recents');
  for (const dir of recents) {
    const item = element('li');
    const name = element('span', 'recent-name', folderName(dir));
    name.title = dir;
    item.append(name, element('span', 'recent-path', dir), button('Switch', () => send({ type: 'adoptProject', path: dir })));
    recentList.append(item);
  }
  const permission = PERMISSION_ROWS.find((option) => option.value === values.permissionMode);
  return [
    section('Project', project, recents.length ? recentList : null),
    section('Harness',
      row('Harness', select('harnessKind', harness.kinds, values.harnessKind)),
      harness.agents.length ? row('Agent', select('acpAgent', harness.agents, values.acpAgent)) : null,
      harness.showsCustom
        ? row('Custom command', text('acpCustomCommand', values.acpCustomCommand, ACP_CUSTOM_PLACEHOLDER))
        : null,
      harness.agents.length ? note(ACP_HARNESS_NOTE) : null),
    section('Model', row('Model', select('model', withCurrent(MODEL_ROWS, values.model), values.model))),
    section('Effort', row('Effort', select('effort', withCurrent(EFFORT_ROWS, values.effort), values.effort),
      values.effort === 'max'
        ? 'Ultra runs Claude Code at maximum effort and asks it to orchestrate dynamic multi-agent workflows on substantial tasks. Expect deeper, slower, costlier turns.'
        : null)),
    section('Model Cycle', row('Aliases the Cycle Model button steps through',
      text('modelCycle', (values.modelCycle ?? []).join(', '), 'sonnet, opus, haiku, fable'))),
    section('Permission Mode', row('Permission mode',
      select('permissionMode', withCurrent(PERMISSION_ROWS, values.permissionMode), values.permissionMode),
      permission?.help)),
    section('Claude Binary', row('Override path (optional)', text('claudePath', values.claudePath, 'Found on PATH when empty'))),
    section('Session', button('New Session', () => send({ type: 'intent', name: 'newSession' }))),
  ];
}

/** The input level meter: a bar updated in place by showInputLevel (no
 * redraw, no style attribute: the CSP allows none), its caption and the
 * reason it can't run. */
function inputMeter() {
  const box = element('div', 'settings-field input-meter');
  const bar = element('progress');
  bar.id = 'input-meter';
  bar.max = 1;
  bar.value = meterFraction(lastLevel?.level ?? 0);
  bar.setAttribute('aria-label', 'Input level');
  const problem = note(lastLevel?.problem ?? '', 'settings-problem');
  problem.id = 'input-meter-problem';
  problem.hidden = !lastLevel?.problem;
  box.append(bar, note(METER_CAPTION), problem);
  return box;
}

/** The always-shown Pair a new controller row: one line and the button
 * that opens the system's Bluetooth settings. */
function pairNew(settings) {
  const open = button('Open Bluetooth Settings', () => send({ type: 'openBluetoothSettings' }));
  open.disabled = !settings.canOpenBluetooth;
  // A div, not row()'s label: clicking the words must not press the button.
  const line = element('div', 'settings-row');
  line.append(element('span', 'settings-label', 'Pair a new controller'), open);
  const box = element('div', 'settings-field');
  box.append(line,
    note(pairingLine()),
    settings.canOpenBluetooth ? null : note('Open your desktop’s Bluetooth settings, or run bluetoothctl.'),
    settings.bluetoothProblem ? note(settings.bluetoothProblem, 'settings-problem') : null);
  return box;
}

function devices(settings) {
  const { values } = settings;
  const outputs = audioRows(settings.outputs, values.audioOutputUid);
  const output = element('div', 'settings-inline');
  output.append(select('audioOutputUid', outputs, values.audioOutputUid ?? '', { disabled: outputs.length < 2 }),
    button('Play Test Sound', () => send({ type: 'testSpeaker' })));
  return [
    section('Devices',
      row('Controller', select('controllerDeviceId', controllerRows(settings.controllers), values.controllerDeviceId ?? '')),
      note(controllerNote(settings.controllers, values.controllerDeviceId)),
      settings.controllerProblem ? note(settings.controllerProblem, 'settings-problem') : null,
      pairNew(settings),
      row('Input', select('audioInputUid', audioRows(settings.inputs, values.audioInputUid), values.audioInputUid ?? '')),
      inputMeter(),
      row('Output', output),
      outputNote(settings.outputs, values.audioOutputUid) ? note(outputNote(settings.outputs, values.audioOutputUid), 'settings-problem') : null,
      settings.speakerProblem ? note(settings.speakerProblem, 'settings-problem') : null,
      note('Dictation listens on the Input microphone and replies speak through the Output speaker. '
        + (settings.outputs.length ? '' : 'On this computer replies use the system’s default speaker.'))),
    registeredDevices(settings),
    section('Pedals and Macro Keys',
      row('Use F13–F24 keys (pedals and macro pads)', toggle('keyboardKeysEnabled', values.keyboardKeysEnabled, { disabled: linuxKeys(settings.linux).disabled })),
      linuxKeys(settings.linux).note ? note(linuxKeys(settings.linux).note, 'settings-problem') : null,
      takenKeysNote(settings.keysTaken, settings.profiles, 'keyboard') ? note(takenKeysNote(settings.keysTaken, settings.profiles, 'keyboard'), 'settings-problem') : null,
      note('Foot pedals and macro pads that send F13–F24 work like controller buttons, beside the controller in use; set what each key does in Buttons → Keys. While this is on, PowerUp takes F13–F24 from every other app, even when its window is in the background.')),
    section('Media Keys',
      row('Use media keys (play/pause, track and volume)', toggle('mediaKeysEnabled', values.mediaKeysEnabled, { disabled: linuxMediaKeys(settings.linux).disabled })),
      linuxMediaKeys(settings.linux).note ? note(linuxMediaKeys(settings.linux).note, 'settings-problem') : null,
      takenKeysNote(settings.keysTaken, settings.profiles, 'media-keys') ? note(takenKeysNote(settings.keysTaken, settings.profiles, 'media-keys'), 'settings-problem') : null,
      note('A headset button or a keyboard’s media keys work like controller buttons; set what each does in Buttons → Media Keys. A media key given an action is taken from every other app while this is on, even when PowerUp is in the background. One left at None keeps playing music and changing the volume.')),
    !showsPairController(settings.controllers)
      ? null
      : section('Pair a Controller', pairing('dualsense', settings.platform, true),
        pairing('xbox', settings.platform, false),
        pairing('generic-gamepad', settings.platform, false)),
  ].filter(Boolean);
}

/** Settings → Devices → Registered Devices (DESIGN v2.63 E): each device a
 * script registered, and each trusted one, with its "May start the
 * microphone" switch; Remove takes a trust back from one that isn't
 * connected. */
function registeredDevices(settings) {
  const rows = registeredDeviceRows(settings);
  const items = rows.map((device) => {
    const line = element('div', 'settings-row');
    const label = element('div');
    label.append(element('div', '', device.name), element('div', 'settings-note', device.detail));
    const allow = element('input');
    allow.type = 'checkbox';
    allow.checked = device.trusted;
    allow.dataset.key = `trust:${device.profileId}`;
    allow.addEventListener('change', () => send({ type: 'setDeviceTrust', profile: device.profileId, trusted: allow.checked }));
    const switcher = element('label', 'settings-inline');
    switcher.append(allow, element('span', '', 'May start the microphone'));
    const controls = element('div', 'settings-inline');
    controls.append(switcher);
    if (device.canRemove) {
      controls.append(button('Remove', () => send({ type: 'setDeviceTrust', profile: device.profileId, trusted: false })));
    }
    line.append(label, controls);
    return line;
  });
  return section('Registered Devices', note(REGISTERED_DEVICES_NOTE),
    rows.length ? null : note(NO_REGISTERED_DEVICE), ...items);
}

function voice(settings) {
  const { values } = settings;
  const rate = element('input');
  rate.type = 'range';
  rate.min = '0.3';
  rate.max = '0.7';
  rate.step = '0.05';
  rate.value = String(values.ttsRate);
  rate.dataset.key = 'ttsRate';
  const rateText = element('span', 'settings-value', rateLabel(values.ttsRate));
  rate.addEventListener('input', () => { rateText.textContent = rateLabel(Number(rate.value)); });
  rate.addEventListener('change', () => change('ttsRate', rate.value));
  const rateBox = element('div', 'settings-inline');
  rateBox.append(rate, rateText);
  const limit = element('input');
  limit.type = 'number';
  limit.min = '0';
  limit.step = '100';
  limit.value = String(values.maxSpokenChars);
  limit.dataset.key = 'maxSpokenChars';
  limit.addEventListener('change', () => change('maxSpokenChars', limit.value));
  const models = element('ul', 'settings-models');
  for (const model of settings.models) {
    const state = modelState(model, settings.download);
    const item = element('li');
    item.append(element('span', 'model-name', model.id), element('span', `model-state ${state.kind}`, state.label));
    if (state.kind === 'downloading') {
      const bar = element('progress');
      bar.max = 100;
      bar.value = state.percent;
      item.append(bar);
    }
    if (state.canDownload) item.append(button('Download', () => send({ type: 'downloadModel', id: model.id })));
    models.append(item);
  }
  return [
    section('Text to Speech',
      row("Speak Claude's replies", toggle('ttsEnabled', values.ttsEnabled)),
      row('Summarize long replies (uses a fast model)', toggle('speakSummaries', values.speakSummaries)),
      note("When a reply is long, a lightweight model writes a one-to-two-sentence conclusion and PowerUp speaks that instead of the whole reply — the full text stays in the transcript, and Replay Last Reply still reads it in full. Uses your claude login; each summary costs a fraction of a cent. If the summary can't be made, the full reply is spoken as usual."),
      row('Voice', select('ttsVoiceId', voiceRows(settings.voices, values.ttsVoiceId), values.ttsVoiceId ?? '')),
      row('Speaking rate', rateBox),
      row('Longest spoken reply (characters, 0 for no limit)', limit),
      button('Test Voice', () => send({ type: 'testVoice' }))),
    section('Speech Recognition',
      row('Language you speak', select('localeId', withCurrent(LOCALE_ROWS, values.localeId), values.localeId)),
      note('Dictation runs on this computer with whisper.cpp: nothing you say leaves it. It needs whisper-cli next to PowerUp or on your PATH, and one speech model.'),
      models),
  ];
}

/** "How to pair" steps for one kind of pad, folded away. */
function pairing(profileId, platform, open) {
  const hint = pairingHint(profileId, platform);
  const box = element('details', 'pairing');
  box.open = Boolean(open);
  box.append(element('summary', '', hint.title));
  const steps = element('ol');
  for (const step of hint.steps) steps.append(element('li', '', step));
  box.append(steps, note(hint.note));
  return box;
}

/** The Profiles group's header (DESIGN v2.60 E): the folder's path, Show
 * Folder where the system can open it, Rescan, and why Show Folder last
 * failed. */
function profilesFolder(settings) {
  const view = profilesFolderView(settings);
  if (!view.path) return [];
  const line = element('div', 'settings-inline profiles-folder');
  const path = element('span', 'profiles-path', view.path);
  path.title = view.path;
  line.append(path);
  if (view.canShow) {
    const show = button('Show Folder', () => send({ type: 'showProfilesFolder' }));
    show.dataset.key = 'show-profiles-folder';
    line.append(show);
  }
  const rescan = button('Rescan', () => send({ type: 'rescanProfiles' }));
  rescan.dataset.key = 'rescan-profiles';
  line.append(rescan);
  return [line, view.problem ? note(view.problem, 'settings-problem') : null];
}

/** Settings → Plugins (DESIGN v2.51): the core's inventory, grouped, each
 * with its source and a switch that writes `disabledPlugins`. The Profiles
 * group starts with the profiles folder (DESIGN v2.60). */
function plugins(settings) {
  const parts = [note('What PowerUp can drive and talk to on this computer. Turn one off to hide it from the pickers; a device in use keeps working. This is not a store: nothing is downloaded.')];
  for (const [title, rows] of pluginGroups(settings.plugins)) {
    const items = rows.map((plugin) => {
      const box = element('input');
      box.type = 'checkbox';
      box.checked = plugin.state === 'on';
      box.dataset.key = `plugin:${plugin.key}`;
      const problem = pluginProblem(plugin);
      box.disabled = Boolean(problem);
      box.addEventListener('change', () => send({ type: 'setPlugin', key: plugin.key, enabled: box.checked }));
      const line = element('label', 'settings-row');
      const label = element('span', 'settings-label');
      label.append(element('div', '', plugin.displayName), element('div', 'settings-note', plugin.source));
      if (problem) label.append(element('div', 'settings-note settings-problem', problem));
      line.append(label, box);
      return line;
    });
    parts.push(section(title, ...(title === 'Profiles' ? profilesFolder(settings) : []), ...items));
  }
  return parts;
}

/** An SVG element. The root is a copy of index.html's
 * `#picture-template` svg, and its children take that root's namespace,
 * so no namespace URL is written here (and nothing is parsed from a
 * string). */
function svg(tag, attributes = {}) {
  const root = $('picture-template').content.firstElementChild;
  const node = tag === 'svg' ? root.cloneNode(false) : document.createElementNS(root.namespaceURI, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, String(value));
  return node;
}

/** One part or control of a picture: a circle as an ellipse, a rounded
 * rect or a capsule as a rect with rounded corners. */
function pictureShape(part, className) {
  const { x, y, width, height } = part;
  if (part.shape === 'circle') {
    return svg('ellipse', { cx: x + width / 2, cy: y + height / 2, rx: width / 2, ry: height / 2, class: className });
  }
  const radius = part.shape === 'capsule' ? Math.min(width, height) / 2 : Math.min(8, Math.min(width, height) / 4);
  return svg('rect', { x, y, width, height, rx: radius, ry: radius, class: className });
}

/** The profile drawn as plain shapes: click, Enter or Space on a control
 * selects it (DESIGN v2.54). Text is set only through textContent, and no
 * style attribute is used (the CSP has style-src 'self'). */
function picture(profile, rows, selected) {
  const { width, height } = profile.picture;
  const box = svg('svg', {
    viewBox: `0 0 ${width} ${height}`, class: 'picture', role: 'group',
    'aria-label': `${PROFILE_TABS[profile.id] ?? profile.displayName} controls`,
  });
  for (const part of profile.picture.body) box.append(pictureShape(part, 'picture-body'));
  for (const shape of pictureControls(profile)) {
    const control = rows.find((row) => row.id === shape.controlId);
    if (!control) continue;
    const group = svg('g', {
      class: 'picture-control', role: 'button', tabindex: 0,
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
    group.append(tip, pictureShape(shape, 'picture-shape'), label);
    const pick = () => { pickedControl = shape.controlId; render(); };
    group.addEventListener('click', pick);
    group.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        pick();
      }
    });
    box.append(group);
  }
  return box;
}

/** One control's action menu and, for Send Prompt, its prompt box,
 * starters, Send now and warning. The list rows and the picture's detail
 * pane share it, so both send the same `setAction` messages. */
function actionEditor(profile, control, values) {
  const menu = element('select');
  menu.dataset.key = `map:${control.id}`;
  menu.setAttribute('aria-label', `${control.name} action`);
  for (const [group, rows] of ACTION_GROUPS) {
    const optgroup = element('optgroup');
    optgroup.label = group;
    for (const [kind, label] of rows) {
      const option = element('option', '', label);
      option.value = kind;
      optgroup.append(option);
    }
    menu.append(optgroup);
  }
  menu.value = control.kind;
  const setAction = (action) => send({ type: 'setAction', profile: profile.id, control: control.id, action });
  menu.addEventListener('change', () => setAction(actionFor(menu.value, { kind: control.kind, text: control.text })));
  if (control.kind !== 'sendPrompt') return { menu, prompt: null };

  const accepts = canAcceptInput(values);
  const prompt = element('div', 'prompt-editor');
  const input = element('input');
  input.type = 'text';
  input.placeholder = 'Prompt text';
  input.value = control.text;
  input.dataset.key = `prompt:${control.id}`;
  input.addEventListener('change', () => setAction({ kind: 'sendPrompt', text: input.value }));
  const starters = element('select');
  starters.dataset.key = `starter:${control.id}`;
  starters.setAttribute('aria-label', 'Start from a prompt');
  const first = element('option', '', 'Start from…');
  first.value = '';
  starters.append(first, ...PROMPT_STARTERS.map((text) => {
    const option = element('option', '', text);
    option.value = text;
    return option;
  }));
  starters.addEventListener('change', () => {
    if (starters.value) setAction({ kind: 'sendPrompt', text: starters.value });
  });
  const sendNow = button('Send now', () => send({ type: 'intent', name: 'sendPrompt', text: input.value }), 'secondary');
  sendNow.dataset.key = `send:${control.id}`;
  const warning = note('', 'prompt-warning');
  // The box is never redrawn while typed in, so its tools follow the text
  // in place; test mode turning on or off replays this too (it says
  // nothing is sent, so Send now is off).
  const follow = () => {
    const view = promptEditor({ text: input.value, canAcceptInput: accepts });
    sendNow.disabled = !view.canSend || testState !== null;
    sendNow.title = testState ? TEST_MODE_SEND_HELP : view.sendHelp;
    warning.textContent = view.warning ?? '';
    warning.hidden = !view.warning;
  };
  input.addEventListener('input', follow);
  follow();
  const tools = element('div', 'settings-inline prompt-tools');
  tools.append(starters, sendNow);
  prompt.append(input, tools, warning);
  return { menu, prompt };
}

function buttons(settings) {
  const choices = shownProfiles(settings.profiles, settings.plugins, pickedProfile);
  const profile = shownProfile(choices, pickedProfile);
  if (!profile) return [note('No controller profiles are available.')];
  const tabs = element('div', 'segmented');
  tabs.setAttribute('role', 'tablist');
  for (const choice of choices) {
    const node = button(PROFILE_TABS[choice.id] ?? choice.displayName, () => {
      pickedProfile = choice.id;
      pickedControl = null;
      render();
    }, choice.id === profile.id ? 'segment selected' : 'segment');
    node.setAttribute('aria-selected', String(choice.id === profile.id));
    tabs.append(node);
  }
  const rows = mappingRows(profile);
  const editorInput = {
    pictureControlIds: profile.picture ? profile.picture.controls.map((control) => control.controlId) : null,
    controlIds: rows.map((row) => row.id),
    picked: pickedControl,
  };
  const editor = mappingEditor({ ...editorInput, listChosen });
  const canPicture = mappingEditor({ ...editorInput, listChosen: false }).mode === 'picture';
  const head = element('div', 'settings-inline');
  head.append(tabs);
  const status = profileStatus(profile, settings.linux);
  if (status) head.append(element('span', status.startsWith('Unavailable') ? 'settings-value settings-problem' : 'settings-value', status));
  const switcher = button(editor.mode === 'picture' || !canPicture ? 'Show as list' : 'Show picture', () => {
    listChosen = !listChosen;
    render();
  }, 'secondary');
  switcher.dataset.key = 'mapping-mode';
  switcher.disabled = !canPicture;
  head.append(switcher);
  buttonsView = { profile, activeId: choices.find((choice) => choice.inUse)?.id ?? null };

  let body;
  if (editor.mode === 'picture') {
    body = element('div', 'mapping-picture');
    const selected = rows.find((row) => row.id === editor.selected);
    const pane = element('div', 'picture-detail');
    if (selected) {
      const { menu, prompt } = actionEditor(profile, selected, settings.values);
      pane.append(element('h4', '', selected.name), menu);
      if (prompt) pane.append(prompt);
    }
    body.append(picture(profile, rows, editor.selected), pane);
  } else {
    body = element('ul', 'mapping');
    for (const control of rows) {
      const item = element('li');
      item.dataset.control = control.id;
      const { menu, prompt } = actionEditor(profile, control, settings.values);
      const line = element('div', 'mapping-line');
      line.append(element('span', 'mapping-name', control.name), menu);
      item.append(line);
      if (prompt) item.append(prompt);
      body.append(item);
    }
  }
  const foot = element('div', 'settings-inline mapping-foot');
  foot.append(note('Edits apply immediately and save automatically.'),
    button('Reset to Defaults', () => send({ type: 'resetMapping', profile: profile.id }), 'secondary danger'));
  return [
    section('Buttons', head, padProfile(settings), testStrip(),
      !profile.inUse && showsPairing(profile.id) ? pairing(profile.id, settings.platform, false) : null),
    section(`${PROFILE_TABS[profile.id] ?? profile.displayName} controls`, body, foot),
  ];
}

/** Which profile the gamepad in the slot uses and why, and the menu that
 * picks one by hand for that controller (DESIGN v2.61 F); nothing with
 * no gamepad in the slot. */
function padProfile(settings) {
  const menu = settings.padProfile;
  if (!menu) return null;
  const box = element('select');
  for (const choice of padProfileRows(menu)) {
    const option = element('option', '', choice.label);
    option.value = choice.value;
    box.append(option);
  }
  box.value = menu.picked ?? '';
  box.dataset.key = 'controller-profile';
  box.addEventListener('change', () => send({
    type: 'setControllerProfile', device: menu.device, profile: box.value === '' ? null : box.value,
  }));
  const wrap = element('div', 'settings-field');
  wrap.append(row('Profile for this controller', box), note(padProfileLine(settings.profiles)));
  return wrap;
}

/** The Test buttons switch, what test mode does and the last press's line
 * (DESIGN v2.55). markTestPresses fills them in place. */
function testStrip() {
  const box = element('input');
  box.type = 'checkbox';
  box.dataset.key = 'test-mode';
  box.checked = testState !== null;
  box.addEventListener('change', () => {
    testAsked = box.checked;
    send({ type: 'setTestMode', on: box.checked });
  });
  const strip = element('div', 'test-strip');
  strip.id = 'test-strip';
  const label = element('label', 'settings-inline');
  label.append(box, element('span', 'settings-label', 'Test buttons'));
  const words = element('div');
  const caption = note('');
  caption.id = 'test-caption';
  const line = element('p', 'test-line');
  line.id = 'test-line';
  line.setAttribute('aria-live', 'polite');
  words.append(caption, line);
  strip.append(label, words);
  return strip;
}

/** The last reported press as `<profile> · <control> — <what it would do>`. */
function testLine(press) {
  const profile = (current?.profiles ?? []).find((choice) => choice.id === press.profile);
  const control = profile?.controls.find((choice) => choice.id === press.control);
  const name = PROFILE_TABS[press.profile] ?? profile?.displayName ?? press.profile;
  return `${name} · ${control?.displayName ?? press.control} — ${testPressLine(testPressInput(press))}`;
}

/** Test mode drawn in place, never by a redraw (render() keeps away from
 * a prompt box being typed in): the switch, the caption and line, and the
 * `pressed` and `owner` classes on the list rows and the picture's
 * controls. */
function markTestPresses() {
  const body = $('settings-body');
  if (!body || tab !== 'buttons' || !buttonsView) return;
  const { profile, activeId } = buttonsView;
  for (const node of body.querySelectorAll('[data-control]')) {
    const id = node.dataset.control;
    node.classList.toggle('pressed', testState !== null && isTestHeld(profile.id, id, activeId, testState.down));
    node.classList.toggle('owner', Boolean(testState?.owner) && isTestHeld(profile.id, id, activeId, [testState.owner]));
  }
  const box = body.querySelector('[data-key="test-mode"]');
  if (box) box.checked = testState !== null;
  $('test-strip')?.classList.toggle('on', testState !== null);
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
 * its way (its reply would land on another tab): leaving Buttons, closing
 * Settings or the page going out of sight. */
function stopTestMode() {
  const wasAsked = testAsked;
  testAsked = false;
  testRefused = false;
  if (testState === null && !wasAsked) return;
  testState = null;
  send({ type: 'setTestMode', on: false });
}

function feedback(values) {
  return [
    section('Controller Feedback',
      row('Haptic feedback', toggle('hapticsEnabled', values.hapticsEnabled)),
      row('Light bar', toggle('lightEnabled', values.lightEnabled)),
      note('Only the controller in the Controller slot rumbles and lights up; any other one stays dark.')),
  ];
}

/** Settings → Remote → Read-back (DESIGN v2.58): the listener, its port,
 * Claude Code's hooks and the buttons that are the only way PowerUp
 * edits Claude Code's settings file. */
function readBackSection(settings) {
  const view = readBackRows(settings);
  if (!view.supported) return section('Read-back', note(view.note));
  const listener = element('div', 'settings-inline');
  const dot = element('span', view.listening ? 'dot good' : 'dot bad');
  dot.setAttribute('aria-hidden', 'true');
  listener.append(dot, element('span', view.listenerProblem ? 'settings-problem' : '', view.listener));
  const port = element('input');
  port.type = 'number';
  port.min = '1024';
  port.max = '65535';
  port.value = String(view.port);
  port.dataset.key = 'listenerPort';
  port.addEventListener('change', () => change('listenerPort', port.value));
  const hooks = element('div', 'settings-inline');
  hooks.append(element('span', view.hooksProblem ? 'settings-problem' : '', view.hooks));
  const remove = button('Remove Hooks', () => send({ type: 'removeHooks' }));
  remove.disabled = !view.canRemove;
  hooks.append(button('Install Claude Code Hooks', () => send({ type: 'installHooks' }), 'primary'), remove);
  return section('Read-back',
    listener,
    row('Port', port, '1024–65535. Hooks already installed follow a new port; Claude Code’s settings file is left alone.'),
    ...settingsFolderSection(view),
    hooks,
    view.error ? note(view.error, 'settings-problem') : null,
    view.notice ? note(view.notice) : null,
    note(view.note),
    view.command ? note(`Each hook runs: ${view.command}`) : null,
    view.token ? tokenRow(view) : null);
}

/** The Claude Code settings folder (DESIGN v2.71): the folder, Choose…
 * (the system dialog) and a typed path (GTK's dialog hides dot-folders,
 * where Claude's settings usually live), Use Default, the CLAUDE_CONFIG_DIR
 * hint with Use It, and the old place with Remove From Old Folder. Moving
 * the folder never edits a settings file. */
function settingsFolderSection(view) {
  const choose = async () => {
    const picked = await tauri.dialog?.open({ directory: true, multiple: false, title: 'Choose the Claude Code settings folder' });
    if (typeof picked === 'string' && picked) change('claudeConfigDir', picked);
  };
  const line = element('div', 'settings-inline');
  const pathBox = element('input');
  pathBox.type = 'text';
  pathBox.spellcheck = false;
  pathBox.value = view.folderValue ?? '';
  pathBox.placeholder = view.folder;
  pathBox.dataset.key = 'claudeConfigDir';
  const use = () => {
    const folder = pathBox.value.trim();
    if (folder) change('claudeConfigDir', folder);
  };
  pathBox.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.isComposing) use();
  });
  const useDefault = button('Use Default', () => change('claudeConfigDir', null));
  useDefault.disabled = !view.canUseDefault;
  line.append(pathBox, button('Choose…', choose), button('Use This Folder', use, ''), useDefault);
  const parts = [row(view.folderLabel, line, view.folder)];
  if (view.folderProblem) parts.push(note(view.folderProblem, 'settings-problem'));
  if (view.envHint) {
    const hint = element('div', 'settings-inline');
    hint.append(element('span', 'settings-note', view.envHint),
      button('Use It', () => change('claudeConfigDir', view.envHintFolder)));
    parts.push(hint);
  }
  if (view.previous) {
    const old = element('div', 'settings-inline');
    old.append(element('span', 'settings-problem', view.previous),
      button('Remove From Old Folder', () => send({ type: 'removeOldHooks' })));
    parts.push(old);
  }
  return parts;
}

/** The listener token, read-only and selectable, with Copy (DESIGN v2.63
 * E). Where the clipboard is refused (some WebKitGTK builds), Copy
 * selects the token so it can be copied by hand. */
function tokenRow(view) {
  const field = element('input');
  field.type = 'text';
  field.readOnly = true;
  field.spellcheck = false;
  field.value = view.token;
  field.dataset.key = 'listenerToken';
  field.addEventListener('focus', () => field.select());
  const copy = button('Copy', () => {
    field.select();
    const clipboard = globalThis.navigator?.clipboard;
    if (clipboard?.writeText) clipboard.writeText(view.token).catch(() => field.select());
  });
  const line = element('div', 'settings-inline');
  line.append(field, copy);
  return row('Token', line, view.tokenNote);
}

/** Linux: what this desktop allows, the switch to cmux, and the uinput
 * consent (DESIGN v2.46). */
function linuxSection(settings) {
  const view = linuxRemote(settings.linux, settings.values.remoteTargetKind);
  if (!view) return null;
  const parts = [note(view.message, view.unsupported ? 'settings-problem' : '')];
  if (view.offerCmux) {
    parts.push(button('Use cmux', () => send({ type: 'updateSettings', changes: [{ key: 'remoteTargetKind', value: 'cmux' }] }), 'primary'));
  } else if (view.cmuxChosen) {
    parts.push(note('cmux is the target: PowerUp drives it directly, with no typing.'));
  }
  if (view.showUinput) {
    const box = element('input');
    box.type = 'checkbox';
    box.checked = view.uinputOn;
    box.dataset.key = 'uinput';
    box.addEventListener('change', () => send({ type: 'setUinput', on: box.checked }));
    parts.push(row('Type through a virtual keyboard (uinput)', box), note(settings.linux.consentText));
  }
  return section('On This Desktop', ...parts);
}

function remote(settings) {
  const { values } = settings;
  const kind = values.remoteTargetKind;
  const kinds = remoteTargetRows(settings);
  const chosen = kinds.find((row) => row.value === kind);
  const target = [row('Target kind', select('remoteTargetKind', kinds, kind))];
  if (chosen?.note) target.push(note(chosen.note, chosen.available ? '' : 'settings-problem'));
  if (kind === 'app') {
    target.push(row('Window or program name', text('remoteAppBundleId', values.remoteAppBundleId, 'WindowsTerminal'),
      'The program name is safest (WindowsTerminal, wezterm-gui, gnome-terminal, konsole). Part of a window title works too, but a short word may match the wrong window.'));
  }
  if (kind === 'cmux') {
    target.push(
      row('Workspace', select('remoteCmuxWorkspace', remoteWorkspaceRows(settings), values.remoteCmuxWorkspace ?? '')),
      button('Check cmux again', () => send({ type: 'refreshRemote' })));
  }
  target.push(row('Press Enter after sending text', toggle('remoteAutoSubmit', values.remoteAutoSubmit),
    'Off: your words are typed and wait for Enter there (✕, L1, or the key).'));
  return [
    linuxSection(settings),
    section('Control Mode',
      row('Control mode', select('controlMode', [
        { value: 'builtin', label: 'Built-in (PowerUp runs Claude Code)' },
        { value: 'remote', label: 'Remote Control (types into another app’s session)' },
      ], values.controlMode)),
      note('Remote Control types your words and button presses into a Claude Code session you run yourself, in cmux or a terminal window. Whatever is in front gets the keys, so keep that session focused.')),
    section('Target', ...target),
    readBackSection(settings),
  ].filter(Boolean);
}

function render() {
  if (!current) return;
  const tabs = $('settings-tabs');
  tabs.replaceChildren(...TABS.map(([id, title]) => {
    const node = button(title, () => switchTab(id), id === tab ? 'tab selected' : 'tab');
    node.setAttribute('role', 'tab');
    node.setAttribute('aria-selected', String(id === tab));
    return node;
  }));
  const panes = {
    general: () => general(current),
    devices: () => devices(current),
    plugins: () => plugins(current),
    voice: () => voice(current),
    buttons: () => buttons(current),
    feedback: () => feedback(current.values),
    remote: () => remote(current),
  };
  const body = $('settings-body');
  // A field being typed in is never redrawn under the cursor; the next
  // refresh after it loses focus shows the stored value.
  const focused = body.contains(document.activeElement) ? document.activeElement : null;
  if (focused?.matches('input[type=text], input[type=number]')) return;
  const scroll = body.scrollTop;
  body.replaceChildren(...panes[tab]());
  body.scrollTop = scroll;
  const key = focused?.dataset?.key;
  if (key) body.querySelector(`[data-key="${key}"]`)?.focus();
  markTestPresses();
}

export async function refreshSettings() {
  if ($('settings').hidden) return;
  try {
    current = await tauri.core.invoke('settings');
    render();
  } catch (error) {
    console.error(error);
  }
}

/** Shows another tab. Whatever runs only while a tab is on screen (the
 * input level meter) follows here; later tabs hook in the same way. */
function switchTab(next) {
  if (tab === 'buttons' && next !== 'buttons') stopTestMode();
  if (next === 'remote' && tab !== 'remote') send({ type: 'refreshRemote' });
  tab = next;
  render();
  syncMeter();
}

/** Settings was closed: whatever runs only while it shows stops. */
function onSettingsHidden() {
  syncMeter();
  stopTestMode();
}

/** The input level meter runs while Settings → Devices is on screen: its
 * lease is renewed every second, and ended at once when the tab, the
 * window or the page goes away (DESIGN v2.53). */
function syncMeter() {
  const wanted = !$('settings').hidden && tab === 'devices' && document.visibilityState !== 'hidden';
  if (wanted && meterTimer === null) {
    send({ type: 'meterInput', on: true });
    meterTimer = setInterval(() => send({ type: 'meterInput', on: true }), METER_RENEW_MS);
  } else if (!wanted && meterTimer !== null) {
    clearInterval(meterTimer);
    meterTimer = null;
    send({ type: 'meterInput', on: false });
  }
}

export function openSettings() {
  // Settings opening on the Remote tab is a visit too: cmux is checked.
  if (tab === 'remote') send({ type: 'refreshRemote' });
  $('settings').hidden = false;
  refreshSettings().then(() => {
    $('settings-tabs').querySelector('.selected')?.focus();
    syncMeter();
  });
}

export function closeSettings() {
  $('settings').hidden = true;
  onSettingsHidden();
  $('prompt').focus();
}

/** The meter's level, drawn in place: the bar's value and its problem
 * line, never a redraw (an open picker stays open). */
export function showInputLevel(event) {
  lastLevel = { level: event?.level ?? null, problem: event?.problem ?? null };
  const bar = $('input-meter');
  if (bar) bar.value = meterFraction(lastLevel.level ?? 0);
  const problem = $('input-meter-problem');
  if (problem) {
    problem.textContent = lastLevel.problem ?? '';
    problem.hidden = !lastLevel.problem;
  }
}

/** Test mode's state from the runtime (`testMode`; null when off or
 * refused), drawn in place. Turning on or off also replays each prompt
 * box's tools, so Send now follows. */
export function showTestMode(test) {
  const was = testState !== null;
  testState = test ?? null;
  testRefused = testAsked && testState === null;
  testAsked = false;
  if (!current || $('settings').hidden || tab !== 'buttons') return;
  if (was !== (testState !== null)) {
    for (const input of $('settings-body').querySelectorAll('[data-key^="prompt:"]')) {
      input.dispatchEvent(new Event('input'));
    }
  }
  markTestPresses();
}

export function isSettingsOpen() {
  return !$('settings').hidden;
}

/** A download's progress, drawn without a round trip. */
export function showDownload(download) {
  if (!current) return;
  current = { ...current, download };
  if (tab === 'voice') render();
}

export function initSettings(api, sender) {
  tauri = api;
  send = sender;
  $('open-settings').addEventListener('click', openSettings);
  $('settings-close').addEventListener('click', closeSettings);
  $('settings').addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      closeSettings();
    }
  });
  document.addEventListener('visibilitychange', syncMeter);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') stopTestMode();
  });
}
