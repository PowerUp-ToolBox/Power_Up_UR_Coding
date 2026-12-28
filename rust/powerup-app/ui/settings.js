// Settings (#174, ADR 0019, DESIGN v2.72 G): the five drawers — Devices,
// Voice, Where Input Goes, Feedback and Plugins — and the Settings data
// the always-on button editor needs. It reads the whole state with the
// `settings` command, at start and on every `settingsChanged`, one call in
// flight and at most one trailing (H.3), and sends each change as an
// `updateSettings` command; the rules (which rows, which notes) are
// view.js's. The editor (#editor-root) and the drawer body (#drawer-body)
// are two render roots, each redrawn on its own (F.3). Text is only ever
// set as textContent.
import {
  controllerRows, controllerNote, audioRows, outputNote, voiceRows, withCurrent, MODEL_ROWS, EFFORT_ROWS,
  PERMISSION_ROWS, LOCALE_ROWS, settingValue, modelState, rateLabel, folderName,
  linuxRemote, linuxKeys, linuxMediaKeys, takenKeysNote, pluginGroups, pluginProblem,
  meterFraction, pairingLine, METER_CAPTION,
  remoteTargetRows, remoteWorkspaceRows, readBackRows, profilesFolderView,
  registeredDeviceRows, showsPairController, REGISTERED_DEVICES_NOTE, NO_REGISTERED_DEVICE,
  harnessRows, ACP_HARNESS_NOTE, ACP_CUSTOM_PLACEHOLDER, CONTROL_MODE_CARDS, statusLabel,
  shortcutsRow, shortcutsOn, deviceGroupTitle,
} from './view.js';
import {
  $, element, button, note, row, plainRow, group, switchBox, selectBox, textBox, inline, renderRoot, ownDialog,
} from './dom.js';
import {
  initEditor, renderEditor, editorStatus, showTestMode as editorTestMode, stopTestMode, pairing, lightBarDot,
  cancelRecording, showShortcuts,
} from './editor.js';
import { initDrawer, openDrawer, closeDrawer, shownSection } from './drawer.js';

let tauri = null;
let send = () => {};
let current = null;
let status = null;
let drawerRoot = null;
let inFlight = false;
let trailing = false;
// The input level meter's last event ({level, problem}).
let lastLevel = null;

function change(key, raw) {
  send({ type: 'updateSettings', changes: [{ key, value: settingValue(key, raw) }] });
}

function select(key, rows, value, options = {}) {
  return selectBox(key, rows, value, (picked) => change(key, picked), options);
}

function toggle(key, value, options = {}) {
  return switchBox(key, value, (on) => change(key, on), options);
}

function text(key, value, placeholder) {
  return textBox(key, value, placeholder, (typed) => change(key, typed));
}

async function chooseFolder(title) {
  const picked = await ownDialog(() => tauri.dialog?.open({ directory: true, multiple: false, title }));
  return typeof picked === 'string' && picked ? picked : null;
}

// MARK: Devices

/** The input level meter: a bar updated in place by showInputLevel (no
 * redraw, no style attribute: the CSP allows none), its caption and the
 * reason it can't run. */
function inputMeter() {
  const box = element('div', 'input-meter');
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

/** Pair a Controller: the line and the button that opens the system's
 * Bluetooth settings, always shown. */
function pairNew(settings) {
  const open = button('Open Bluetooth Settings', () => send({ type: 'openBluetoothSettings' }));
  open.disabled = !settings.canOpenBluetooth;
  return [
    plainRow('Pair a Controller', open, pairingLine()),
    settings.canOpenBluetooth ? null : note('Open your desktop’s Bluetooth settings, or run bluetoothctl.'),
    settings.bluetoothProblem ? note(settings.bluetoothProblem, 'settings-problem') : null,
  ];
}

/** Devices → Registered Devices (DESIGN v2.63 E): each device a script
 * registered, and each trusted one, with its "May start the microphone"
 * switch; Remove takes a trust back from one that isn't connected. */
function registeredDevices(settings) {
  const rows = registeredDeviceRows(settings);
  const items = rows.map((device) => {
    const allow = switchBox(`trust:${device.profileId}`, device.trusted,
      (on) => send({ type: 'setDeviceTrust', profile: device.profileId, trusted: on }),
      { label: `${device.name}: may start the microphone` });
    const switcher = element('label', 'settings-inline');
    switcher.append(element('span', 'settings-help', 'May start the microphone'), allow);
    const controls = inline(switcher,
      device.canRemove ? button('Remove', () => send({ type: 'setDeviceTrust', profile: device.profileId, trusted: false }), 'secondary small') : null);
    return plainRow(device.name, controls, device.detail);
  });
  return group('Registered Devices', note(REGISTERED_DEVICES_NOTE),
    rows.length ? null : note(NO_REGISTERED_DEVICE), ...items);
}

function devices(settings) {
  const { values } = settings;
  const outputs = audioRows(settings.outputs, values.audioOutputUid);
  const output = inline(select('audioOutputUid', outputs, values.audioOutputUid ?? '', { disabled: outputs.length < 2, label: 'Output' }),
    button('Play Test Sound', () => send({ type: 'testSpeaker' })));
  const keys = linuxKeys(settings.linux);
  const media = linuxMediaKeys(settings.linux);
  const keysTaken = takenKeysNote(settings.keysTaken, settings.profiles, 'keyboard');
  const mediaTaken = takenKeysNote(settings.keysTaken, settings.profiles, 'media-keys');
  const speakerNote = outputNote(settings.outputs, values.audioOutputUid);
  const showsSteps = showsPairController(settings.controllers);
  return [
    group('Controller',
      row('Controller', select('controllerDeviceId', controllerRows(settings.controllers), values.controllerDeviceId ?? '', { label: 'Controller' })),
      note(controllerNote(settings.controllers, values.controllerDeviceId)),
      settings.controllerProblem ? note(settings.controllerProblem, 'settings-problem') : null,
      ...pairNew(settings),
      showsSteps ? pairing('dualsense', settings.platform, true, 'devices') : null,
      showsSteps ? pairing('xbox', settings.platform, false, 'devices') : null,
      showsSteps ? pairing('generic-gamepad', settings.platform, false, 'devices') : null),
    group('Microphone and Speaker',
      row('Input', select('audioInputUid', audioRows(settings.inputs, values.audioInputUid), values.audioInputUid ?? '', { label: 'Input' })),
      inputMeter(),
      plainRow('Output', output),
      speakerNote ? note(speakerNote, 'settings-problem') : null,
      settings.speakerProblem ? note(settings.speakerProblem, 'settings-problem') : null,
      note('Dictation listens on the Input microphone and replies speak through the Output speaker. '
        + (settings.outputs.length ? '' : 'On this computer replies use the system’s default speaker.'))),
    registeredDevices(settings),
    group(deviceGroupTitle('keyboard'),
      row('Use F13–F24 keys (pedals and macro pads)', toggle('keyboardKeysEnabled', values.keyboardKeysEnabled, { disabled: keys.disabled })),
      keys.note ? note(keys.note, 'settings-problem') : null,
      keysTaken ? note(keysTaken, 'settings-problem') : null,
      note('Foot pedals and macro pads that send F13–F24 work like controller buttons, beside the controller in use; set what each key does by picking Macro Pad at the top of the window. While this is on, PowerUp takes F13–F24 from every other app, even when its window is in the background.')),
    group(deviceGroupTitle('media-keys'),
      row('Use media keys (play/pause, track and volume)', toggle('mediaKeysEnabled', values.mediaKeysEnabled, { disabled: media.disabled })),
      media.note ? note(media.note, 'settings-problem') : null,
      mediaTaken ? note(mediaTaken, 'settings-problem') : null,
      note('A headset button or a keyboard’s media keys work like controller buttons; set what each does by picking Media Remote at the top of the window. A media key given an action is taken from every other app while this is on, even when PowerUp is in the background. One left at None keeps playing music and changing the volume.')),
    keyboardShortcuts(settings),
  ];
}

/** Devices → Keyboard (DESIGN v2.74 E.5, v2.75): the switch, how many
 * are recorded and held, and Show Shortcuts, which closes the drawer and
 * picks the chip. */
function keyboardShortcuts(settings) {
  const shortcuts = settings.shortcuts ?? { items: [], enabled: true, available: true };
  const view = shortcutsRow({
    recorded: (shortcuts.items ?? []).length,
    on: shortcutsOn(shortcuts),
    enabled: shortcuts.enabled !== false,
    available: shortcuts.available !== false,
  });
  const show = button(view.button, () => {
    closeDrawer();
    showShortcuts();
  }, 'secondary small');
  show.dataset.key = 'show-shortcuts';
  const needs = SHORTCUT_NEEDS[settings.platform] ?? SHORTCUT_NEEDS.linux;
  return group(deviceGroupTitle('shortcuts'),
    row(view.title, toggle('keyboardShortcutsEnabled', settings.values.keyboardShortcutsEnabled, { disabled: view.disabled }), view.text),
    plainRow('Your shortcuts', show, 'Record them and choose what each does by picking Keyboard at the top of the window.'),
    note(`Your own key combinations work like controller buttons, in any app. Each needs ${needs}, so plain typing never sets one off. A shortcut given an action is taken from every other app while this is on; one left at None stays theirs.`));
}

const SHORTCUT_NEEDS = { macos: '⌃, ⌥ or ⌘', windows: 'Ctrl, Alt or Win', linux: 'Ctrl, Alt or Super' };

// MARK: Voice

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
    if (state.canDownload) item.append(button('Download', () => send({ type: 'downloadModel', id: model.id }), 'secondary small'));
    models.append(item);
  }
  return [
    group('Reading Replies Aloud',
      row("Speak Claude's replies", toggle('ttsEnabled', values.ttsEnabled)),
      row('Summarize long replies (uses a fast model)', toggle('speakSummaries', values.speakSummaries)),
      note("When a reply is long, a lightweight model writes a one-to-two-sentence conclusion and PowerUp speaks that instead of the whole reply — the full text stays in the transcript, and Replay Last Reply still reads it in full. Uses your claude login; each summary costs a fraction of a cent. If the summary can't be made, the full reply is spoken as usual."),
      row('Voice', select('ttsVoiceId', voiceRows(settings.voices, values.ttsVoiceId), values.ttsVoiceId ?? '', { label: 'Voice' })),
      row('Speaking rate', inline(rate, rateText)),
      row('Longest spoken reply (characters, 0 for no limit)', limit),
      inline(button('Test Voice', () => send({ type: 'testVoice' })))),
    group('Listening',
      row('Language you speak', select('localeId', withCurrent(LOCALE_ROWS, values.localeId), values.localeId, { label: 'Language you speak' })),
      note('Dictation runs on this computer with whisper.cpp: nothing you say leaves it. It needs whisper-cli next to PowerUp or on your PATH, and one speech model.'),
      settings.models.length ? models : null),
  ];
}

// MARK: Where Input Goes

/** The two control mode cards (CONTROL_MODE_CARDS): a radio group, the
 * glossary's Built-in and Remote as titles. */
function modeCards(mode) {
  const box = element('div', 'mode-cards');
  box.setAttribute('role', 'radiogroup');
  box.setAttribute('aria-label', 'Control mode');
  box.dataset.key = 'controlMode';
  for (const card of CONTROL_MODE_CARDS) {
    const chosen = (mode === 'remote' ? 'remote' : 'builtin') === card.value;
    const node = element('label', chosen ? 'mode-card selected' : 'mode-card');
    const radio = element('input', 'mode-radio');
    radio.type = 'radio';
    radio.name = 'control-mode';
    radio.value = card.value;
    radio.checked = chosen;
    radio.dataset.key = `controlMode:${card.value}`;
    radio.addEventListener('change', () => { if (radio.checked) change('controlMode', card.value); });
    const words = element('span', 'mode-words');
    words.append(element('span', 'mode-title', card.title), element('span', 'settings-help', card.subtitle));
    node.append(radio, words);
    box.append(node);
  }
  return box;
}

/** Linux: what this desktop allows, the switch to cmux, and the uinput
 * consent (DESIGN v2.46). */
function linuxSection(settings) {
  const view = linuxRemote(settings.linux, settings.values.remoteTargetKind);
  if (!view) return null;
  const parts = [note(view.message, view.unsupported ? 'settings-problem' : '')];
  if (view.offerCmux) {
    parts.push(inline(button('Use cmux', () => send({ type: 'updateSettings', changes: [{ key: 'remoteTargetKind', value: 'cmux' }] }), '')));
  } else if (view.cmuxChosen) {
    parts.push(note('cmux is the target: PowerUp drives it directly, with no typing.'));
  }
  if (view.showUinput) {
    const box = switchBox('uinput', view.uinputOn, (on) => send({ type: 'setUinput', on }));
    parts.push(row('Type through a virtual keyboard (uinput)', box), note(settings.linux.consentText));
  }
  return group('On This Desktop', ...parts);
}

function sendTo(settings) {
  const { values } = settings;
  const kind = values.remoteTargetKind;
  const kinds = remoteTargetRows(settings);
  const chosen = kinds.find((one) => one.value === kind);
  const rows = [row('Target kind', select('remoteTargetKind', kinds, kind, { label: 'Target kind' }))];
  if (chosen?.note) rows.push(note(chosen.note, chosen.available ? '' : 'settings-problem'));
  if (kind === 'app') {
    rows.push(row('Window or program name', text('remoteAppBundleId', values.remoteAppBundleId, 'WindowsTerminal'),
      'The program name is safest (WindowsTerminal, wezterm-gui, gnome-terminal, konsole). Part of a window title works too, but a short word may match the wrong window.'));
  }
  if (kind === 'cmux') {
    rows.push(
      row('Workspace', select('remoteCmuxWorkspace', remoteWorkspaceRows(settings), values.remoteCmuxWorkspace ?? '', { label: 'Workspace' })),
      inline(button('Check cmux again', () => send({ type: 'refreshRemote' }))));
  }
  rows.push(row('Press Enter after sending text', toggle('remoteAutoSubmit', values.remoteAutoSubmit),
    'Off: your words are typed and wait for Enter there (✕, L1, or the key).'));
  return group('Send To', ...rows);
}

/** The Claude Code settings folder (DESIGN v2.71): the folder, Choose…
 * (the system dialog) and a typed path (GTK's dialog hides dot-folders,
 * where Claude's settings usually live), Use Default, the CLAUDE_CONFIG_DIR
 * hint with Use It, and the old place with Remove From Old Folder. Moving
 * the folder never edits a settings file. */
function settingsFolderRows(view) {
  const choose = async () => {
    const picked = await chooseFolder('Choose the Claude Code settings folder');
    if (picked) change('claudeConfigDir', picked);
  };
  const pathBox = textBox('claudeConfigDir', view.folderValue ?? '', view.folder);
  const use = () => {
    const folder = pathBox.value.trim();
    if (folder) change('claudeConfigDir', folder);
  };
  pathBox.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.isComposing) use();
  });
  const useDefault = button('Use Default', () => change('claudeConfigDir', null));
  useDefault.disabled = !view.canUseDefault;
  const parts = [
    plainRow(view.folderLabel, inline(button('Choose…', choose), useDefault), view.folder),
    inline(pathBox, button('Use This Folder', use, '')),
  ];
  if (view.folderProblem) parts.push(note(view.folderProblem, 'settings-problem'));
  if (view.envHint) {
    parts.push(plainRow(view.envHint, button('Use It', () => change('claudeConfigDir', view.envHintFolder))));
  }
  if (view.previous) {
    const old = plainRow(view.previous, button('Remove From Old Folder', () => send({ type: 'removeOldHooks' })));
    old.classList.add('settings-problem');
    parts.push(old);
  }
  return parts;
}

/** The listener's dot and line (DESIGN v2.58). */
function listenerLine(view) {
  const line = element('div', 'settings-inline listener-line');
  const dot = element('span', view.listening ? 'dot good' : 'dot bad');
  dot.setAttribute('aria-hidden', 'true');
  line.append(dot, element('span', view.listenerProblem ? 'settings-problem' : '', view.listener));
  return line;
}

/** Where Input Goes → Claude Code Hooks (DESIGN v2.58, v2.71, v2.72 G):
 * the listener's state with the way to its settings, the folder, the
 * hooks' state, and the buttons that are the only way PowerUp edits
 * Claude Code's settings file. */
function hooksGroup(settings) {
  const view = readBackRows(settings);
  if (!view.supported) return group('Claude Code Hooks', note(view.note));
  const listener = listenerLine(view);
  const more = button('Local Listener ›', (event) => openDrawer('plugins', event.currentTarget), 'link');
  more.dataset.key = 'to-local-listener';
  listener.append(more);
  const remove = button('Remove Hooks', () => send({ type: 'removeHooks' }));
  remove.disabled = !view.canRemove;
  const hooksLine = plainRow(view.hooks, inline(button('Install Claude Code Hooks', () => send({ type: 'installHooks' }), ''), remove));
  // Out of date, not installed or unknown: drawn as a problem.
  if (view.hooksProblem) hooksLine.querySelector('.settings-label')?.classList.add('settings-problem');
  return group('Claude Code Hooks',
    listener,
    ...settingsFolderRows(view),
    hooksLine,
    view.error ? note(view.error, 'settings-problem') : null,
    view.notice ? note(view.notice) : null,
    note(view.note),
    view.command ? note(`Each hook runs: ${view.command}`, 'mono-note') : null);
}

function projectGroup(values) {
  const choose = async () => {
    const picked = await chooseFolder('Choose the project folder');
    if (picked) send({ type: 'adoptProject', path: picked });
  };
  const pathBox = textBox('project-path-box', values.projectDir ?? '', "The folder's full path");
  const use = () => {
    const folder = pathBox.value.trim();
    if (folder) send({ type: 'adoptProject', path: folder });
  };
  pathBox.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.isComposing) use();
  });
  const recents = (values.recentProjectDirs ?? []).filter((dir) => dir !== values.projectDir);
  const recentList = element('ul', 'settings-recents');
  for (const dir of recents) {
    const item = element('li');
    const name = element('span', 'recent-name', folderName(dir));
    name.title = dir;
    item.append(name, element('span', 'recent-path', dir), button('Switch', () => send({ type: 'adoptProject', path: dir }), 'secondary small'));
    recentList.append(item);
  }
  return group('Project', inline(pathBox, button('Choose…', choose), button('Use This Folder', use, '')),
    recents.length ? recentList : null);
}

function builtIn(settings) {
  const { values } = settings;
  const harness = harnessRows(values, settings.plugins);
  const permission = PERMISSION_ROWS.find((option) => option.value === values.permissionMode);
  return [
    group('Harness',
      row('Harness', select('harnessKind', harness.kinds, values.harnessKind, { label: 'Harness' })),
      harness.agents.length ? row('Agent', select('acpAgent', harness.agents, values.acpAgent, { label: 'Agent' })) : null,
      harness.showsCustom
        ? row('Custom command', text('acpCustomCommand', values.acpCustomCommand, ACP_CUSTOM_PLACEHOLDER))
        : null,
      harness.agents.length ? note(ACP_HARNESS_NOTE) : null),
    projectGroup(values),
    group('Starting Settings',
      row('Model', select('model', withCurrent(MODEL_ROWS, values.model), values.model, { label: 'Model' })),
      row('Effort', select('effort', withCurrent(EFFORT_ROWS, values.effort), values.effort, { label: 'Effort' }),
        values.effort === 'max'
          ? 'Ultra runs Claude Code at maximum effort and asks it to orchestrate dynamic multi-agent workflows on substantial tasks. Expect deeper, slower, costlier turns.'
          : null),
      row('Aliases the Cycle Model button steps through',
        text('modelCycle', (values.modelCycle ?? []).join(', '), 'sonnet, opus, haiku, fable')),
      row('Permission mode',
        select('permissionMode', withCurrent(PERMISSION_ROWS, values.permissionMode), values.permissionMode, { label: 'Permission mode' }),
        permission?.help),
      row('Claude binary override path (optional)', text('claudePath', values.claudePath, 'Found on PATH when empty'))),
    group('Session', inline(button('New Session', () => send({ type: 'intent', name: 'newSession' })))),
  ];
}

function whereInputGoes(settings) {
  const remote = settings.values.controlMode === 'remote';
  return [
    group('Control Mode', modeCards(settings.values.controlMode),
      note('Remote Control types your words and button presses into a Claude Code session you run yourself, in cmux or a terminal window. Whatever is in front gets the keys, so keep that session focused.')),
    ...(remote ? [linuxSection(settings), sendTo(settings), hooksGroup(settings)] : builtIn(settings)),
  ].filter(Boolean);
}

// MARK: Feedback

function feedback(settings) {
  const { values } = settings;
  const dot = lightBarDot();
  let now = null;
  if (dot) {
    now = element('div', 'light-now');
    const swatch = element('span', 'light-swatch');
    swatch.dataset.live = dot;
    swatch.setAttribute('aria-hidden', 'true');
    now.append(swatch, element('span', 'light-now-text', `Light bar now: ${statusLabel(status)}`));
  }
  return [
    now && group('Light Bar Now', now),
    group('Controller Feedback',
      row('Haptic feedback', toggle('hapticsEnabled', values.hapticsEnabled)),
      row('Light bar', toggle('lightEnabled', values.lightEnabled)),
      note('Only the controller in the Controller slot rumbles and lights up; any other one stays dark.')),
  ].filter(Boolean);
}

// MARK: Plugins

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
    const show = button('Show Folder', () => send({ type: 'showProfilesFolder' }), 'secondary small');
    show.dataset.key = 'show-profiles-folder';
    line.append(show);
  }
  const rescan = button('Rescan', () => send({ type: 'rescanProfiles' }), 'secondary small');
  rescan.dataset.key = 'rescan-profiles';
  line.append(rescan);
  return [line, view.problem ? note(view.problem, 'settings-problem') : null];
}

/** The listener token, read-only and selectable, with Copy (DESIGN v2.63
 * E). Where the clipboard is refused (some WebKitGTK builds), Copy
 * selects the token so it can be copied by hand. */
function tokenRow(view) {
  const field = element('input', 'mono');
  field.type = 'text';
  field.readOnly = true;
  field.spellcheck = false;
  field.value = view.token;
  field.dataset.key = 'listenerToken';
  field.setAttribute('aria-label', 'Token');
  field.addEventListener('focus', () => field.select());
  const copy = button('Copy', () => {
    field.select();
    const clipboard = globalThis.navigator?.clipboard;
    if (clipboard?.writeText) clipboard.writeText(view.token).catch(() => field.select());
  });
  return [plainRow('Token', inline(field, copy)), note(view.tokenNote)];
}

/** Plugins → Local Listener (DESIGN v2.58, v2.72 G): the listener, its
 * port and the token scripts say hello with. */
function listenerGroup(settings) {
  const view = readBackRows(settings);
  if (!view.supported) return group('Local Listener', note(view.note));
  const port = element('input');
  port.type = 'number';
  port.min = '1024';
  port.max = '65535';
  port.value = String(view.port);
  port.dataset.key = 'listenerPort';
  port.setAttribute('aria-label', 'Port');
  port.addEventListener('change', () => change('listenerPort', port.value));
  return group('Local Listener',
    listenerLine(view),
    row('Port', port, '1024–65535. Hooks already installed follow a new port; Claude Code’s settings file is left alone.'),
    ...(view.token ? tokenRow(view) : []));
}

/** Plugins (DESIGN v2.51, v2.72 G): the core's inventory, grouped, each
 * with its source and a switch that writes `disabledPlugins`; the
 * Profiles group starts with the profiles folder (v2.60), then the Local
 * Listener. */
function plugins(settings) {
  const parts = [note('What PowerUp can drive and talk to on this computer. Turn one off to hide it from the pickers; a device in use keeps working. This is not a store: nothing is downloaded.', 'drawer-note')];
  for (const [title, rows] of pluginGroups(settings.plugins)) {
    const items = rows.map((plugin) => {
      const problem = pluginProblem(plugin);
      const box = switchBox(`plugin:${plugin.key}`, plugin.state === 'on',
        (on) => send({ type: 'setPlugin', key: plugin.key, enabled: on }),
        { disabled: Boolean(problem), label: plugin.displayName });
      const line = row(plugin.displayName, box, plugin.source);
      if (problem) line.querySelector('.settings-words')?.append(element('span', 'settings-help settings-problem', problem));
      return line;
    });
    parts.push(group(title, ...(title === 'Profiles' ? profilesFolder(settings) : []), ...items));
  }
  parts.push(listenerGroup(settings));
  return parts;
}

const SECTIONS = { devices, voice, input: whereInputGoes, feedback, plugins };

/** Draws the drawer body: the open section, or nothing. */
function drawDrawer() {
  const id = shownSection();
  const body = $('drawer-body');
  if (!id || !current) {
    body.replaceChildren();
    return;
  }
  body.replaceChildren(...SECTIONS[id](current));
}

function renderAll() {
  renderEditor(current);
  if (shownSection()) drawerRoot.redraw();
}

/** Reads Settings again: one call in flight, at most one trailing (H.3). */
export async function refreshSettings() {
  if (inFlight) {
    trailing = true;
    return;
  }
  inFlight = true;
  try {
    current = await tauri.core.invoke('settings');
    renderAll();
  } catch (error) {
    console.error(error);
  } finally {
    inFlight = false;
    if (trailing) {
      trailing = false;
      refreshSettings();
    }
  }
}

/** Whether a drawer is open (the window behind it is inert). */
export function settingsOpen() {
  return shownSection() !== null;
}

/** Opens a drawer (null: the last section used). */
export function openSettings(section = null, opener = null) {
  openDrawer(section, opener);
}

/** The window's status: the editor follows it, and so does the Feedback
 * drawer's Light bar now card. */
export function showStatus(next) {
  status = next;
  editorStatus(next);
  if (shownSection() === 'feedback') drawerRoot.redraw();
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

/** Test mode's state from the runtime, drawn in place in the editor. */
export function showTestMode(test) {
  editorTestMode(test);
}

export { stopTestMode };
export {
  cancelRecording, isRecording, recorderBlurred, recorderKeyDown, recorderKeyUp, shortcutRecorded, shortcutRefused,
} from './editor.js';

/** A download's progress, drawn without a round trip. */
export function showDownload(download) {
  if (!current) return;
  current = { ...current, download };
  if (shownSection() === 'voice') drawerRoot.redraw();
}

export function initSettings(api, sender) {
  tauri = api;
  send = sender;
  initEditor({ send, change, openSection: openSettings });
  drawerRoot = renderRoot($('drawer-body'), drawDrawer);
  initDrawer({
    send,
    draw: () => drawerRoot.redraw(),
    opened: (id) => {
      // Opening a drawer ends test mode (DESIGN v2.72 H.4) and recording
      // a shortcut (v2.74 E.6); Where Input Goes is a visit, so cmux is
      // checked again (v2.56 F).
      stopTestMode();
      cancelRecording();
      if (id === 'input') send({ type: 'refreshRemote' });
    },
  });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') {
      stopTestMode();
      cancelRecording();
    }
  });
  refreshSettings();
}
