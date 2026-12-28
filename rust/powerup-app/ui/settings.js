// The Settings window (#174, DESIGN v2.40): General, Devices, Voice,
// Feedback and Remote, as the macOS app's tabs group them. It reads the
// whole state with the `settings` command and sends each change as an
// `updateSettings` command; the rules (which rows, which notes) are
// view.js's. Text is only ever set as textContent.
import {
  controllerRows, controllerNote, audioRows, voiceRows, withCurrent, MODEL_ROWS, EFFORT_ROWS,
  PERMISSION_ROWS, LOCALE_ROWS, settingValue, modelState, rateLabel, folderName,
  ACTION_GROUPS, PROFILE_TABS, shownProfile, mappingRows, actionFor, pairingHint,
  linuxRemote, linuxKeys, profileStatus, pluginGroups, pluginProblem, shownProfiles,
  meterFraction, pairingLine, METER_CAPTION,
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
// The input level meter's last event ({level, problem}), and the timer
// that renews its lease while Settings → Devices is on screen (DESIGN
// v2.53).
let lastLevel = null;
let meterTimer = null;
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

function general(values) {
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
      row('Harness', select('harnessKind', [
        { value: 'claude', label: 'Claude Code' },
        { value: 'acp', label: 'ACP agent (coming to this app)', disabled: true },
      ], values.harnessKind)),
      values.harnessKind === 'acp'
        ? note("ACP agents aren't in this version of the app yet. Choose Claude Code to start a session.")
        : null),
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
      settings.speakerProblem ? note(settings.speakerProblem, 'settings-problem') : null,
      note('Dictation listens on the Input microphone and replies speak through the Output speaker. '
        + (settings.outputs.length ? '' : 'On this computer replies use the system’s default speaker.'))),
    section('Pedals and Macro Keys',
      row('Use F13–F24 keys (pedals and macro pads)', toggle('keyboardKeysEnabled', values.keyboardKeysEnabled, { disabled: linuxKeys(settings.linux).disabled })),
      linuxKeys(settings.linux).note ? note(linuxKeys(settings.linux).note, 'settings-problem') : null,
      note('Foot pedals and macro pads that send F13–F24 work like controller buttons, beside the controller in use; set what each key does in Buttons → Keys. While this is on, PowerUp takes F13–F24 from every other app, even when its window is in the background.')),
    settings.controllers.some((pad) => pad.connected)
      ? null
      : section('Pair a Controller', pairing('dualsense', settings.platform, true),
        pairing('xbox', settings.platform, false),
        pairing('generic-gamepad', settings.platform, false)),
  ].filter(Boolean);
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

/** Settings → Plugins (DESIGN v2.51): the core's inventory, grouped, each
 * with its source and a switch that writes `disabledPlugins`. */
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
    parts.push(section(title, ...items));
  }
  return parts;
}

function buttons(settings) {
  const choices = shownProfiles(settings.profiles, settings.plugins, pickedProfile);
  const profile = shownProfile(choices, pickedProfile);
  if (!profile) return [note('No controller profiles are available.')];
  const tabs = element('div', 'segmented');
  tabs.setAttribute('role', 'tablist');
  for (const choice of choices) {
    const node = button(PROFILE_TABS[choice.id] ?? choice.displayName, () => { pickedProfile = choice.id; render(); },
      choice.id === profile.id ? 'segment selected' : 'segment');
    node.setAttribute('aria-selected', String(choice.id === profile.id));
    tabs.append(node);
  }
  const head = element('div', 'settings-inline');
  head.append(tabs);
  const status = profileStatus(profile, settings.linux);
  if (status) head.append(element('span', status.startsWith('Unavailable') ? 'settings-value settings-problem' : 'settings-value', status));
  const list = element('ul', 'mapping');
  for (const control of mappingRows(profile)) {
    const item = element('li');
    const menu = element('select');
    menu.dataset.key = `map:${control.id}`;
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
    const line = element('div', 'mapping-line');
    line.append(element('span', 'mapping-name', control.name), menu);
    item.append(line);
    if (control.kind === 'sendPrompt') {
      const prompt = element('input');
      prompt.type = 'text';
      prompt.placeholder = 'Prompt text';
      prompt.value = control.text;
      prompt.dataset.key = `prompt:${control.id}`;
      prompt.addEventListener('change', () => setAction({ kind: 'sendPrompt', text: prompt.value }));
      item.append(prompt);
    }
    list.append(item);
  }
  const foot = element('div', 'settings-inline mapping-foot');
  foot.append(note('Edits apply immediately and save automatically.'),
    button('Reset to Defaults', () => send({ type: 'resetMapping', profile: profile.id }), 'secondary danger'));
  return [
    section('Buttons', head, profile.inUse || profile.id === 'keyboard' ? null : pairing(profile.id, settings.platform, false)),
    section(`${PROFILE_TABS[profile.id] ?? profile.displayName} controls`, list, foot),
  ];
}

function feedback(values) {
  return [
    section('Controller Feedback',
      row('Haptic feedback', toggle('hapticsEnabled', values.hapticsEnabled)),
      row('Light bar', toggle('lightEnabled', values.lightEnabled)),
      note('Only the controller in the Controller slot rumbles and lights up; any other one stays dark.')),
  ];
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
  return [
    linuxSection(settings),
    section('Control Mode',
      row('Control mode', select('controlMode', [
        { value: 'builtin', label: 'Built-in (PowerUp runs Claude Code)' },
        { value: 'remote', label: 'Remote Control (coming to this app)', disabled: true },
      ], values.controlMode)),
      note('Remote Control types your words into another app’s Claude Code session. It comes to Windows and Linux in a later step; until then PowerUp runs the session itself.')),
    section('Target',
      row('Target kind', select('remoteTargetKind', [
        { value: 'cmux', label: 'cmux workspace' },
        { value: 'app', label: 'An app' },
        { value: 'frontmost', label: 'Whatever is in front' },
      ], values.remoteTargetKind, { disabled: true })),
      row('Press Enter after sending text', toggle('remoteAutoSubmit', values.remoteAutoSubmit, { disabled: true }))),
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
    general: () => general(current.values),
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
  tab = next;
  render();
  syncMeter();
}

/** Settings was closed: whatever runs only while it shows stops. */
function onSettingsHidden() {
  syncMeter();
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
}
