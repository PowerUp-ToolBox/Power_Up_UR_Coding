// The view rules of ui/view.js (#171), with node's own test runner:
// `node --test "ui-tests/*.test.js"` (no dependencies).
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  emptyState, fromSnapshot, reduce, statusLabel, folderName, printfFixed,
  headerChips, canSend, isSendKey, inlineMarkdown, lastReplyCard, replyCardInput, batteryGauge, replyLink,
  controllerRows, controllerNote, audioRows, outputNote, voiceRows, withCurrent, MODEL_ROWS, settingValue, modelState, rateLabel,
  ACTION_GROUPS, shownProfile, mappingRows, actionFor, pairingHint, linuxRemote, linuxKeys, linuxMediaKeys, takenKeysNote, pluginGroups, pluginProblem, shownProfiles,
  profilesFolderView, showsPairing, padProfileLine, padProfileRows,
  meterFraction, pairingLine, METER_CAPTION,
  PROFILE_TABS, pictureControls, pictureArt, pictureBody, pictureLabel, pictureFocus, mappingEditor, promptEditor, PROMPT_STARTERS,
  actionName, isTestHeld, testPressInput, testPressLine, TEST_MODE_BANNER, TEST_MODE_SEND_HELP,
  remoteTargetRows, remoteWorkspaceRows, workspaceName,
  activityRows, ACTIVITY_EMPTY,
  focusChip, readBackRows, hookStatusLabel, READ_BACK_UNSUPPORTED,
  registeredDeviceRows, showsPairController, REGISTERED_DEVICES_NOTE, NO_REGISTERED_DEVICE,
  harnessRows, ACP_AGENT_NAMES, ACP_HARNESS_NOTE,
  SETTINGS_SECTIONS, CONTROL_MODE_CARDS, PICTURE_HINT, pictureHint, statusLine, deviceChips, profileOff, actionHelp,
  isCloseKey, modeChip, controllerChip, shortcutBar, MAX_SHORTCUTS,
  chordFromEvent, modifierPreview, recorderKeys, shortcutKeycaps, shortcutsState, shortcutsOn, shortcutStatusInput, shortcutStatus,
} from '../ui/view.js';

const entry = (id, kind = 'user', text = id) => ({ id, kind, text, date: 1 });

test('events change the state as the runtime sends them', () => {
  let state = emptyState();
  assert.equal('entries' in state, false, 'the window keeps no transcript (DESIGN v2.59)');
  state = reduce(state, { type: 'live', text: 'Hel' });
  assert.equal(state.live, 'Hel');
  state = reduce(state, { type: 'live', text: '' });
  assert.equal(state.live, '');
  state = reduce(state, { type: 'lastReply', text: 'Hi there.' });
  assert.equal(state.lastReply, 'Hi there.');
  assert.equal(reduce(state, { type: 'lastReply', text: 42 }).lastReply, '', 'a bad payload is no reply');
  assert.equal(reduce(state, { type: 'lastReply' }).lastReply, '');
  state = reduce(state, { type: 'permission', pending: { name: 'Bash', armed: false } });
  assert.equal(state.permission.name, 'Bash');
  state = reduce(state, { type: 'permission', pending: null });
  assert.equal(state.permission, null);
  assert.equal(reduce(state, { type: 'somethingNew' }), state, 'an unknown event changes nothing');
});

test('transcript events are kept by the runtime, not drawn (DESIGN v2.59)', () => {
  const state = reduce(emptyState(), { type: 'lastReply', text: 'Done.' });
  assert.equal(reduce(state, { type: 'entry', entry: entry('a') }), state);
  assert.equal(reduce(state, { type: 'transcript', entries: [entry('b')] }), state);
});

test('the snapshot carries the last reply', () => {
  assert.equal(fromSnapshot({ lastReply: 'Kept.' }).lastReply, 'Kept.');
  assert.equal(fromSnapshot({}).lastReply, '');
  assert.equal(fromSnapshot({ lastReply: null }).lastReply, '');
  assert.equal('entries' in fromSnapshot({ entries: [entry('a')] }), false);
});

test('the Last reply card reads the window state as macOS reads AppState', () => {
  const state = {
    ...emptyState(),
    lastReply: 'All 12 tests pass.',
    live: 'Now fixing',
    status: { status: 'thinking', controlMode: 'builtin', ttsEnabled: true },
  };
  const card = lastReplyCard(replyCardInput(state));
  assert.equal(card.title, 'Replying…');
  assert.equal(card.body, 'Now fixing');
  assert.equal(card.replay.enabled, false);
  const idle = lastReplyCard(replyCardInput({ ...state, status: { ...state.status, status: 'idle' } }));
  assert.equal(idle.body, 'All 12 tests pass.', 'live text shows only while working');
  assert.equal(idle.replay.intent, 'replayLastReply');
  const speaking = lastReplyCard(replyCardInput({ ...state, status: { ...state.status, status: 'speaking' } }));
  assert.deepEqual(speaking.replay, { label: 'Stop', intent: 'stopSpeaking', enabled: true, help: 'Stop reading aloud' });
  const before = replyCardInput(emptyState());
  assert.equal(before.controlMode, 'builtin');
  assert.equal(before.ttsEnabled, true, 'speech counts as on until the status says otherwise');
});

test('labels are the macOS app\'s', () => {
  assert.equal(statusLabel({ status: 'idle' }), 'Ready');
  assert.equal(statusLabel({ status: 'thinking' }), 'Claude is working…');
  assert.equal(statusLabel(null), 'No Controller');
});

test('the header lays out its chips around the status pill', () => {
  const status = {
    projectDir: 'C:\\code\\my-app', model: 'opus', effort: 'max', permissionMode: 'default',
    controlMode: 'builtin', harnessKind: 'claude', acpAgent: 'opencode', remoteTargetKind: 'cmux',
    costUsd: 0.25, reportsCostUsd: true, totalTokens: 0, controller: { connected: false },
  };
  const { lead, trail } = headerChips(status);
  assert.deepEqual(lead.map((c) => c.label), ['my-app', 'Built-in', 'No controller']);
  assert.deepEqual(trail.map((c) => c.label), ['opus', 'ultra', 'default', '$0.2500']);
  const opencode = headerChips({ ...status, reportsCostUsd: false, totalTokens: 0 });
  assert.deepEqual(opencode.trail.map((c) => c.id), ['model', 'effort', 'permission'], 'no cost, no chip');
  assert.equal(folderName('/home/me/项目/'), '项目');
  assert.deepEqual(headerChips(null), { lead: [], trail: [] });
});

test('printfFixed rounds the exact value, a tie to even', () => {
  assert.equal(printfFixed(0.03125, 4), '0.0312');
  assert.equal(printfFixed(1.005, 2), '1.00', '1.005 is just below the tie in binary');
  assert.equal(printfFixed(0.03135, 4), '0.0314', '0.03135 is just above it');
  assert.equal(printfFixed(2.5, 0), '2');
  assert.equal(printfFixed(3.5, 0), '4');
  assert.equal(printfFixed(0.1, 2), '0.10');
  assert.equal(printfFixed(0.99999, 4), '1.0000');
});

test('send needs text and a project folder, or remote mode', () => {
  const status = { projectDir: '/work' };
  assert.equal(canSend('  hi ', status), true);
  assert.equal(canSend('   ', status), false);
  assert.equal(canSend('hi', { projectDir: null }), false);
  assert.equal(canSend('hi', { projectDir: null, controlMode: 'builtin' }), false);
  // Remote mode needs no folder: the text is typed into the target, and
  // L1 never falls through to the empty-box Enter while text is waiting.
  assert.equal(canSend('hi', { projectDir: null, controlMode: 'remote' }), true);
  assert.equal(canSend('  ', { projectDir: null, controlMode: 'remote' }), false);
});

test('Enter sends, but never while an input method composes', () => {
  assert.equal(isSendKey({ key: 'Enter' }), true);
  assert.equal(isSendKey({ key: 'Enter', shiftKey: true }), false);
  assert.equal(isSendKey({ key: 'Enter', isComposing: true }), false, 'IME candidate confirm');
  assert.equal(isSendKey({ key: 'Enter', keyCode: 229 }), false, 'IME on older web views');
});

test('the mic stops any capture, and starts one only where input can go', async () => {
  const { micEnabled, micHelp, voiceBanner, canAcceptInput } = await import('../ui/view.js');
  const project = { projectDir: '/work', controlMode: 'builtin' };
  const idle = { mode: null, transcribing: false };
  assert.equal(micEnabled(project, idle), true);
  assert.equal(micEnabled({ projectDir: null, controlMode: 'builtin' }, idle), false, 'no folder');
  assert.equal(canAcceptInput({ projectDir: null, controlMode: 'remote' }), true, 'remote mode needs no folder');
  assert.equal(micEnabled(project, { mode: null, transcribing: true }), false, 'still transcribing');
  assert.equal(micEnabled({ projectDir: null }, { mode: 'draft', transcribing: false }), true, 'stop always works');
  assert.match(micHelp(idle, project), /Ctrl\+D/);
  assert.equal(micHelp({ mode: 'draft' }, project), 'Listening… your words go to the prompt box. Click again to stop.');
  assert.equal(voiceBanner(idle, project), null, 'hidden when idle');
  assert.equal(voiceBanner({ mode: 'send' }, project), 'Listening… speak now, stop to send.');
  assert.match(voiceBanner({ mode: 'draft' }, { controlMode: 'remote' }), /nothing is sent/);
  assert.match(voiceBanner({ mode: null, transcribing: true }, project), /into text/);
});

test('dictation goes after what is typed, one space between', async () => {
  const { mergeDictation, reduce, emptyState } = await import('../ui/view.js');
  assert.equal(mergeDictation('', 'hello'), 'hello');
  assert.equal(mergeDictation('fix', ' the bug '), 'fix the bug');
  assert.equal(mergeDictation('line one\n', '第二行'), 'line one\n第二行');
  assert.equal(mergeDictation('kept', '   '), 'kept', 'nothing heard leaves the box alone');
  const state = reduce(emptyState(), { type: 'dictated', text: 'words' });
  assert.equal(state.dictated, 'words');
  assert.deepEqual(reduce(state, { type: 'voice', voice: { mode: 'send', transcribing: false } }).voice.mode, 'send');
});

test('shortcuts are the macOS chords with Ctrl', async () => {
  const { shortcutFor, isSendKey } = await import('../ui/view.js');
  const ctrl = (key, extra = {}) => ({ key, ctrlKey: true, ...extra });
  assert.equal(shortcutFor(ctrl('d')), 'dictateToggle');
  assert.equal(shortcutFor(ctrl('D', { shiftKey: true })), 'talkToggle');
  assert.equal(shortcutFor(ctrl('n')), 'newSession');
  assert.equal(shortcutFor(ctrl('Enter')), 'sendDraft');
  assert.equal(shortcutFor(ctrl(',')), 'openSettings');
  assert.equal(shortcutFor(ctrl('d', { altKey: true })), null, 'Alt makes it not ours');
  assert.equal(shortcutFor(ctrl('n', { shiftKey: true })), null);
  assert.equal(shortcutFor({ key: 'd' }), null, 'plain typing');
  assert.equal(shortcutFor(ctrl('c')), null, 'copy passes through');
  assert.equal(isSendKey(ctrl('Enter')), false, 'Ctrl+Enter is the shortcut, not a second send');
});

test('inline Markdown becomes runs, never markup', () => {
  // The cases Apple's parser agrees on are Tests/Fixtures/view/reply-markdown.json;
  // these pin what the run model can't share with it (DESIGN v2.64 D).
  const types = new Set(['text', 'strong', 'em', 'code', 'strike', 'link']);
  for (const sample of ['<script>x</script> **a** [b](javascript:alert(1)) <https://x.y>', '&lt;img src=x&gt;']) {
    for (const run of inlineMarkdown(sample)) {
      assert.ok(types.has(run.type), run.type);
      assert.equal(typeof run.text, 'string');
    }
  }
  // One level: a style inside a style shows as typed in the outer one
  // (Apple nests them; docs/parity.md row 28 records the difference).
  assert.deepEqual(inlineMarkdown('**bold *nested* bold**'), [{ type: 'strong', text: 'bold *nested* bold' }]);
  assert.deepEqual(inlineMarkdown('**[x](https://example.com)**'), [{ type: 'strong', text: '[x](https://example.com)' }]);
  // The href is the destination as written: URL normalizes it on the way out.
  assert.deepEqual(inlineMarkdown('[x](<https://example.com/a b>)'), [
    { type: 'link', text: 'x', href: 'https://example.com/a b' },
  ]);
  assert.equal(replyLink('https://example.com/a b'), 'https://example.com/a%20b');
  // A long reply full of unclosed marks stays quick.
  const started = Date.now();
  inlineMarkdown('**a [b a@b@ '.repeat(2000));
  assert.ok(Date.now() - started < 2000);
});

test('a reply link opens only as a web address, sent as ASCII (DESIGN v2.64 C)', () => {
  assert.equal(replyLink('https://例え.jp/パス'), 'https://xn--r8jz45g.jp/%E3%83%91%E3%82%B9');
  assert.equal(replyLink('HTTPS://Example.COM'), 'https://example.com/', 'the scheme and host lowercased');
  assert.equal(replyLink('http://localhost:8080/x?y=1#z'), 'http://localhost:8080/x?y=1#z');
  for (const refused of ['javascript:alert(1)', 'file:///etc/passwd', 'mailto:a@b.co', 'data:text/html,hi',
    'https://user:pw@example.com/', 'https://@example.com/', 'https://', 'https:///x', 'https:example.com',
    'https://example.com:99999/', '/relative', '#frag', '', null, undefined]) {
    assert.equal(replyLink(refused), null, String(refused));
  }
  // Every opening address is printable ASCII (what the runtime checks again).
  for (const href of ['https://例え.jp/パス', 'https://example.com/"<>`', 'https://example.com/?q=a b']) {
    assert.match(replyLink(href), /^[!-~]+$/, href);
  }
});

test('the controller chip carries its battery only while connected (DESIGN v2.64 A, v2.70 D)', () => {
  const status = { controlMode: 'builtin', model: 'opus', effort: 'max', permissionMode: 'default' };
  const chip = (controller) => headerChips({ ...status, controller }).lead.find((c) => c.id === 'controller');
  assert.deepEqual(chip({ connected: true, name: 'DualSense', battery: 0.57, charging: false }).battery, {
    percent: '57%', fraction: 0.57, tint: 'success', help: 'Controller battery', charging: false,
  });
  assert.deepEqual(chip({ connected: true, name: 'DualSense', battery: 0.05, charging: true }).battery, {
    percent: '5%', fraction: 0.05, tint: 'success', help: 'Controller is charging', charging: true,
  });
  const unreported = chip({ connected: true, name: 'Xbox Controller', battery: null, charging: false }).battery;
  assert.equal(unreported.percent, '--%', 'a pad with no reading');
  assert.equal(unreported.fraction, null, 'no fill');
  // DESIGN v2.70 D: an XInput pad on a cable says so.
  assert.deepEqual(chip({ connected: true, name: 'Xbox Controller', battery: null, charging: false, wired: true }).battery, {
    percent: 'Wired', fraction: null, tint: 'tertiary', help: 'Controller is plugged in by cable', charging: false,
  });
  assert.equal(chip({ connected: true, name: 'Xbox Controller', battery: 0.3, wired: true }).battery.percent, '30%',
    'a reading wins over wired');
  assert.equal(chip({ connected: false, wired: true }).battery, null, 'no gauge without a controller, wired or not');
  assert.equal(chip({ connected: true, name: 'Pad' }).battery.percent, '--%', 'a status from before the field');
  assert.equal(chip({ connected: false, battery: 0.9 }).battery, null, 'no gauge without a controller');
  assert.equal(batteryGauge({ level: Number.NaN, charging: false }).percent, '--%', 'NaN is no reading');
});

test('the Controller picker keeps a pin that is away and marks the slot', () => {
  const controllers = [
    { id: 'dualsense/DualSense', name: 'DualSense', connected: true, active: true },
    { id: 'xbox/Xbox Controller', name: 'Xbox Controller', connected: true, active: false },
  ];
  assert.deepEqual(controllerRows(controllers).map((row) => row.label),
    ['Automatic', 'DualSense — in use', 'Xbox Controller']);
  assert.equal(controllerNote(controllers, null),
    'Automatic uses the most recently connected controller: DualSense. Other controllers are ignored.');
  assert.equal(controllerNote(controllers, 'xbox/Xbox Controller'),
    'Only Xbox Controller responds. Other controllers are ignored.');
  const away = [{ id: 'dualsense/DualSense#2', name: 'DualSense 2', connected: false, active: false }];
  assert.deepEqual(controllerRows(away).map((row) => row.label), ['Automatic', 'DualSense 2 — not connected']);
  assert.match(controllerNote(away, 'dualsense/DualSense#2'), /^DualSense 2 is not connected, so no controller responds until it returns\. Choose Automatic to use another controller\. The keyboard and the mic button still work\.$/);
  assert.equal(controllerNote([], null), 'No controller is connected. The keyboard and the mic button still work.');
});

test('device, voice and choice rows keep what is stored', () => {
  assert.deepEqual(audioRows([{ uid: 'a', name: 'Mic' }], 'gone').map((row) => row.label),
    ['System Default', 'Mic', '(Disconnected device)']);
  assert.deepEqual(voiceRows([{ id: 'v2', name: 'Zira', language: 'en-US' }, { id: 'v1', name: 'David', language: 'en-US' }], null)
    .map((row) => row.value), ['', 'v1', 'v2']);
  assert.equal(withCurrent(MODEL_ROWS, 'claude-x')[0].label, 'claude-x — custom');
  assert.equal(withCurrent(MODEL_ROWS, 'opus'), MODEL_ROWS);
});

test('the Output note shows only for a picked speaker that is not listed', () => {
  const outputs = [{ uid: 'usb', name: 'USB Headset', isDefault: false }];
  assert.equal(outputNote(outputs, null), null, 'System Default');
  assert.equal(outputNote(outputs, 'usb'), null, 'listed: in use');
  assert.equal(outputNote(outputs, 'gone'),
    'Your chosen speaker isn’t connected — replies and the test sound use the system default until it returns.');
  assert.equal(outputNote([], 'gone'), null, 'no list: the default-speaker line says it');
  assert.equal(outputNote(undefined, 'gone'), null);
  assert.deepEqual(audioRows(outputs, 'gone').map((row) => row.label),
    ['System Default', 'USB Headset', '(Disconnected device)'], 'the picker keeps the pick');
});

test('settings values are sent as the config stores them', () => {
  assert.equal(settingValue('controllerDeviceId', ''), null);
  assert.equal(settingValue('ttsVoiceId', 'v1'), 'v1');
  assert.deepEqual(settingValue('modelCycle', ' sonnet, opus ,, haiku'), ['sonnet', 'opus', 'haiku']);
  assert.equal(settingValue('ttsRate', '0.55'), 0.55);
  assert.equal(settingValue('maxSpokenChars', '-4'), 0);
  assert.equal(settingValue('effort', 'max'), 'max');
  assert.equal(settingValue('speakSummaries', true), true, 'a toggle sends its boolean');
  assert.equal(settingValue('speakSummaries', false), false);
});

test('a model row says whether it is there, coming or can be fetched', () => {
  const model = { id: 'small', bytes: 488_000_000, installed: false };
  assert.deepEqual(modelState(model, null), { kind: 'missing', label: '488 MB download', canDownload: true });
  assert.equal(modelState(model, { id: 'small', done: 244, total: 488 }).label, 'Downloading… 50%');
  assert.equal(modelState({ ...model, id: 'base' }, { id: 'small', done: 0, total: 0 }).canDownload, false, 'one download at a time');
  assert.equal(modelState({ ...model, installed: true }, null).label, 'Installed — 488 MB');
  assert.equal(rateLabel(0.5), 'Normal');
});

test('the Buttons editor shows the slot profile and keeps a prompt text', () => {
  const profiles = [
    { id: 'dualsense', displayName: 'DualSense', inUse: false, controls: [{ id: 'cross', displayName: 'Cross' }, { id: 'square', displayName: 'Square' }], mapping: { cross: { kind: 'approve' }, square: { kind: 'sendPrompt', text: 'Continue' } } },
    { id: 'xbox', displayName: 'Xbox', inUse: true, controls: [{ id: 'a', displayName: 'A' }], mapping: {} },
  ];
  assert.equal(shownProfile(profiles, null).id, 'xbox', 'the slot controller’s profile');
  assert.equal(shownProfile(profiles, 'dualsense').id, 'dualsense', 'a picked tab wins');
  assert.equal(shownProfile([], null), null);
  assert.deepEqual(mappingRows(profiles[0]), [
    { id: 'cross', name: 'Cross', kind: 'approve', text: '' },
    { id: 'square', name: 'Square', kind: 'sendPrompt', text: 'Continue' },
  ]);
  assert.equal(mappingRows(profiles[1])[0].kind, 'none', 'unbound reads as None');
  assert.deepEqual(actionFor('sendPrompt', { kind: 'sendPrompt', text: 'Continue' }), { kind: 'sendPrompt', text: 'Continue' });
  assert.deepEqual(actionFor('sendPrompt', { kind: 'approve' }), { kind: 'sendPrompt', text: 'Continue' }, 'no earlier text starts from Continue, as on macOS');
  assert.deepEqual(actionFor('approve', { kind: 'sendPrompt', text: 'x' }), { kind: 'approve' });
  const kinds = ACTION_GROUPS.flatMap(([, rows]) => rows.map(([kind]) => kind));
  assert.equal(new Set(kinds).size, 19, 'every action the config stores, once');
});

test('pairing steps fit the pad and the system', () => {
  assert.match(pairingHint('dualsense', 'windows').steps[1], /Bluetooth & devices/);
  assert.match(pairingHint('xbox', 'linux').steps[1], /bluetoothctl/);
  assert.match(pairingHint('xbox', 'windows').note, /Windows overlay/);
  assert.match(pairingHint('something-new', 'windows').note, /any controller Windows recognizes/);
  assert.equal(pairingHint('xbox', 'windows').title, 'How to pair an Xbox controller');
  assert.equal(pairingHint('generic-gamepad', 'linux').title, 'How to pair another gamepad');
});

test('the parity table’s CJK test string passes through whole', () => {
  // docs/parity.md, "Text and input": every character, nothing cut.
  const sample = '你好，世界：测试中文输入法。繁體中文：測試。日本語の入力をテストします。한국어 입력 테스트. Emoji 👍🏽 and Latin: déjà vu.';
  assert.equal(inlineMarkdown(sample).map((run) => run.text).join(''), sample);
  assert.equal(canSend(sample, { projectDir: '/p' }), true);
  assert.equal(isSendKey({ key: 'Enter', isComposing: true }), false, 'Enter picks the candidate');
});

test('Linux: unsupported typing offers cmux once, and uinput behind its switch', () => {
  assert.equal(linuxRemote(null, 'cmux'), null, 'off Linux');
  const sway = { typing: 'unsupported', keys: 'unavailable', preferCmux: false, offerUinput: true, uinputConsented: false, message: 'm' };
  assert.deepEqual(linuxRemote(sway, 'frontmost'), {
    message: 'm', unsupported: true, offerCmux: true, cmuxChosen: false, showUinput: true, uinputOn: false,
  });
  assert.equal(linuxRemote(sway, 'cmux').offerCmux, false, 'already cmux: no switch');
  const gnome = { typing: 'portal', keys: 'portal', preferCmux: false, offerUinput: false, uinputConsented: false, message: 'g' };
  assert.equal(linuxRemote(gnome, 'frontmost').offerCmux, false, 'typing works: no push to cmux');
  assert.equal(linuxRemote({ ...gnome, preferCmux: true }, 'frontmost').offerCmux, true, 'cmux installed: offered');
  assert.deepEqual(linuxKeys(sway), { disabled: true, note: linuxKeys(sway).note });
  assert.match(linuxKeys(sway).note, /can’t be used here/);
  assert.match(linuxKeys(gnome).note, /confirm the keys/);
  assert.deepEqual(linuxKeys(null), { disabled: false, note: '' });
});

test('Media keys: unavailable on Wayland and with no display, said on both Settings screens', () => {
  const sway = { sessionType: 'wayland', keys: 'unavailable', mediaKeys: 'unavailable' };
  const gnomePortal = { sessionType: 'wayland', keys: 'portal', mediaKeys: 'unavailable' };
  const x11 = { sessionType: 'x11', keys: 'x11Grabs', mediaKeys: 'x11Grabs' };
  assert.equal(linuxMediaKeys(sway).disabled, true);
  assert.match(linuxMediaKeys(sway).note, /can’t be used here/);
  assert.equal(linuxMediaKeys(gnomePortal).disabled, true, 'the portal can’t take only the mapped keys');
  assert.deepEqual(linuxMediaKeys(x11), { disabled: false, note: '' });
  assert.deepEqual(linuxMediaKeys(null), { disabled: false, note: '' }, 'Windows');
  assert.equal(PROFILE_TABS['media-keys'], 'Media Remote');
});

test('the taken-keys note names the keys the desktop keeps, for one profile', () => {
  const profiles = [
    { id: 'keyboard', controls: [{ id: 'f13', displayName: 'F13' }] },
    { id: 'media-keys', controls: [{ id: 'play-pause', displayName: 'Play/Pause' }, { id: 'mute', displayName: 'Mute' }, { id: 'volume-up', displayName: 'Volume Up' }] },
  ];
  assert.equal(takenKeysNote([], profiles, 'media-keys'), '');
  assert.equal(takenKeysNote(undefined, profiles, 'media-keys'), '');
  assert.equal(takenKeysNote(['keyboard/f13'], profiles, 'media-keys'), '', 'another profile’s key');
  assert.match(takenKeysNote(['media-keys/play-pause'], profiles, 'media-keys'), /^Your desktop or another app keeps Play\/Pause, so PowerUp can’t take it\./);
  assert.match(takenKeysNote(['media-keys/play-pause', 'media-keys/mute', 'media-keys/volume-up'], profiles, 'media-keys'), /keeps Play\/Pause, Mute and Volume Up, so PowerUp can’t take them/);
  assert.match(takenKeysNote(['keyboard/f13'], profiles, 'keyboard'), /keeps F13/);
  assert.match(takenKeysNote(['media-keys/next-track'], [], 'media-keys'), /keeps next-track/, 'an unknown control shows its id');
});

test('Plugins: groups, problems, and off profiles leaving the button editor', () => {
  const plugins = [
    { kind: 'profile', id: 'dualsense', state: 'on' },
    { kind: 'profile', id: 'xbox', state: 'off' },
    { kind: 'profile', id: 'media-keys', state: 'unavailable', problem: 'this desktop doesn\'t let apps take the media keys.' },
    { kind: 'harness', id: 'claude', state: 'on' },
    { kind: 'harness', id: 'acp:opencode', state: 'on' },
  ];
  assert.deepEqual(pluginGroups(plugins).map(([title, rows]) => [title, rows.length]), [['Profiles', 3], ['Harnesses', 2]]);
  assert.deepEqual(pluginGroups([{ kind: 'harness', id: 'claude', state: 'on' }]).map(([title]) => title), ['Harnesses']);
  assert.equal(pluginProblem(plugins[2]), 'Unavailable here: this desktop doesn\'t let apps take the media keys.', 'Wayland (v2.62 C)');
  assert.equal(pluginProblem(plugins[4]), '', 'an ACP harness can be switched here (v2.67, superseding v2.52)');
  assert.equal(pluginProblem({ state: 'failed', problem: 'bad JSON' }), 'Didn’t load: bad JSON');
  assert.equal(pluginProblem(plugins[1]), '', 'off can be switched back on');
  const profiles = [{ id: 'dualsense' }, { id: 'xbox' }, { id: 'keyboard' }];
  assert.deepEqual(shownProfiles(profiles, plugins, null).map((p) => p.id), ['dualsense', 'keyboard']);
  assert.deepEqual(shownProfiles(profiles, plugins, 'xbox').map((p) => p.id), ['dualsense', 'xbox', 'keyboard'], 'picked stays');
  assert.deepEqual(shownProfiles([{ id: 'xbox', inUse: true }], plugins, null).map((p) => p.id), ['xbox'], 'in use stays');
});

test('the profiles folder header: path, Show Folder where it works, the last problem (DESIGN v2.60)', () => {
  assert.deepEqual(profilesFolderView({
    profilesFolder: 'C:\\Users\\me\\AppData\\Roaming\\PowerUp\\Profiles', canShowProfilesFolder: true, profilesFolderProblem: null,
  }), { path: 'C:\\Users\\me\\AppData\\Roaming\\PowerUp\\Profiles', canShow: true, problem: null });
  assert.deepEqual(profilesFolderView({
    profilesFolder: '/home/me/.config/PowerUp/Profiles', canShowProfilesFolder: false,
    profilesFolderProblem: 'Couldn’t open the profiles folder: no file manager',
  }), { path: '/home/me/.config/PowerUp/Profiles', canShow: false, problem: 'Couldn’t open the profiles folder: no file manager' });
  assert.deepEqual(profilesFolderView({ profilesFolder: null, canShowProfilesFolder: true }),
    { path: null, canShow: false, problem: null }, 'no folder: no header and no Show Folder');
  assert.deepEqual(profilesFolderView(undefined), { path: null, canShow: false, problem: null });
});

test('pairing steps only for the gamepad built-ins (DESIGN v2.60)', () => {
  for (const id of ['dualsense', 'xbox', 'generic-gamepad']) assert.equal(showsPairing(id), true, id);
  for (const id of ['keyboard', 'media-keys', 'pedal']) assert.equal(showsPairing(id), false, id);
});

test('an off file profile leaves the button editor unless it is picked (DESIGN v2.60)', () => {
  const plugins = [
    { kind: 'profile', id: 'dualsense', state: 'on' },
    { kind: 'profile', id: 'pedal', state: 'off' },
    { kind: 'profile', id: 'broken.json', state: 'failed', problem: 'bad JSON' },
  ];
  const profiles = [{ id: 'dualsense', source: 'builtIn' }, { id: 'pedal', source: 'file' }];
  assert.deepEqual(shownProfiles(profiles, plugins, null).map((p) => p.id), ['dualsense']);
  assert.deepEqual(shownProfiles(profiles, plugins, 'pedal').map((p) => p.id), ['dualsense', 'pedal'], 'picked stays');
  assert.deepEqual(shownProfiles(profiles, [{ kind: 'profile', id: 'pedal', state: 'on' }], null).map((p) => p.id),
    ['dualsense', 'pedal'], 'on again: back');
});

test('the input meter bar is empty for anything that is not a level (DESIGN v2.53)', () => {
  assert.equal(meterFraction(Number.NaN), 0);
  assert.equal(meterFraction(-0.5), 0);
  assert.equal(meterFraction(undefined), 0);
  assert.equal(meterFraction(null), 0);
  assert.equal(meterFraction(Infinity), 1, 'a clipped level is a full bar');
});

test('the pairing line and the meter caption say what they do', () => {
  assert.match(pairingLine(), /Bluetooth settings/);
  assert.match(pairingLine(), /PS and Create/);
  assert.match(METER_CAPTION, /nothing is recorded or kept/);
});

test('the button editor’s picture shows only the profile’s own controls (DESIGN v2.54, v2.73)', () => {
  const shape = (controlId) => ({ controlId, hit: { geometry: { kind: 'circle', cx: 5, cy: 5, r: 5 } }, label: controlId });
  const profile = {
    id: 'keyboard',
    controls: [{ id: 'f13' }, { id: 'f14' }],
    picture: { width: 100, height: 50, body: [], controls: [shape('f13'), shape('f14'), shape('f21')] },
  };
  assert.deepEqual(pictureControls(profile).map((c) => c.controlId), ['f13', 'f14'], 'drawn ∩ shown, in drawing order');
  assert.deepEqual(pictureControls({ ...profile, picture: null }), []);
  assert.deepEqual(pictureControls(null), []);
  const editor = mappingEditor({ pictureControlIds: null, controlIds: ['f13'], picked: null, listChosen: false });
  assert.equal(editor.mode, 'list', 'a profile with picture: null reads as the list');
  assert.equal(PROFILE_TABS['media-keys'], 'Media Remote', 'the Media Remote tab is named (v2.62 D, v2.75)');
  assert.equal(PROMPT_STARTERS.length, 5);
  assert.equal(promptEditor({ text: undefined, canAcceptInput: true }).canSend, false, 'no text is empty');
});


test('picture art is drawn in its roles as classes (DESIGN v2.73 C)', () => {
  const base = {
    fill: null, stroke: null, strokeWidth: 0, opacity: 1, fillOpacity: 1, strokeOpacity: 1, dash: [],
    roundCaps: false, roundJoins: false, tag: null, controlId: null,
  };
  const path = pictureArt({
    ...base, geometry: { kind: 'path', d: 'M 0 0 L 1 1 Z' }, fill: 'shellLight', stroke: 'line', strokeWidth: 1.2,
    strokeOpacity: 0.55, dash: [4, 3], roundCaps: true,
  });
  assert.equal(path.tag, 'path');
  assert.deepEqual(path.attributes, {
    d: 'M 0 0 L 1 1 Z', 'stroke-width': 1.2, 'stroke-opacity': 0.55, 'stroke-dasharray': '4 3',
    'stroke-linecap': 'round', class: 'pic-fill-shell-light pic-stroke-line',
  });
  const ring = pictureArt({ ...base, geometry: { kind: 'circle', cx: 1, cy: 2, r: 3 }, stroke: 'keyStroke', strokeWidth: 1, opacity: 0.6 }, 'picture-shape');
  assert.deepEqual(ring, {
    tag: 'circle',
    attributes: { cx: 1, cy: 2, r: 3, fill: 'none', 'stroke-width': 1, opacity: 0.6, class: 'picture-shape pic-stroke-key-stroke' },
  }, 'no fill is fill="none", never SVG’s black; the opacity only when it isn’t 1');
  const plate = pictureArt({ ...base, geometry: { kind: 'rect', x: 1, y: 2, width: 3, height: 4, rx: 2 }, fill: 'well', tag: 'deck' });
  assert.equal(plate.tag, 'rect');
  assert.equal(plate.attributes.ry, 2, 'round corners both ways');
  const light = pictureArt({ ...base, geometry: { kind: 'ellipse', cx: 0, cy: 0, rx: 2, ry: 1 }, fill: 'accent', tag: 'lightbar' });
  assert.equal(light.tag, 'ellipse');
  assert.equal(light.attributes.class, 'pic-fill-accent pic-lightbar', 'CSS recolours the light bar');
});

test('a keycap is drawn only with its key, and labels and rings sit on the control', () => {
  const picture = { body: [{ controlId: null }, { controlId: 'f13' }, { controlId: 'f21' }] };
  assert.deepEqual(pictureBody(picture, ['f13']), [{ controlId: null }, { controlId: 'f13' }]);
  assert.deepEqual(pictureBody(null, []), []);
  const control = {
    labelX: 10, labelY: 20, labelSize: 8.5, labelOpacity: 1,
    hit: { geometry: { kind: 'path', d: 'M 0 0 Z' } }, bounds: { x: 4, y: 5, width: 20, height: 10 },
  };
  assert.deepEqual(pictureLabel(control), {
    x: 10, y: 20, class: 'picture-label', 'text-anchor': 'middle', 'dominant-baseline': 'central', 'font-size': 8.5,
  });
  assert.equal(pictureLabel({ ...control, labelOpacity: 0.75 }).opacity, 0.75);
  assert.deepEqual(pictureFocus(control), {
    tag: 'rect', attributes: { x: 1, y: 2, width: 26, height: 16, rx: 8, class: 'picture-focus' },
  });
  assert.deepEqual(pictureFocus({ ...control, hit: { geometry: { kind: 'circle', cx: 3, cy: 4, r: 5 } } }), {
    tag: 'circle', attributes: { cx: 3, cy: 4, r: 8, class: 'picture-focus' },
  }, 'a 3-unit gap around a round control');
});
test('test mode lights a key on its own profile and a pad only on the slot’s (DESIGN v2.55)', () => {
  const down = ['keyboard/f13', 'r2'];
  assert.equal(isTestHeld('keyboard', 'f13', 'dualsense', down), true, 'a key matches its hold id');
  assert.equal(isTestHeld('keyboard', 'f14', 'dualsense', down), false);
  assert.equal(isTestHeld('media-keys', 'f13', null, down), false, "another key profile's id is not this one's");
  assert.equal(isTestHeld('dualsense', 'r2', 'dualsense', down), true);
  assert.equal(isTestHeld('xbox', 'r2', 'dualsense', down), false, "the Xbox tab doesn't light for the DualSense");
  assert.equal(isTestHeld('dualsense', 'f13', 'dualsense', down), false, "a pad never matches a key's hold id");
  assert.equal(isTestHeld('dualsense', 'r2', 'dualsense', undefined), false);
  // A shortcut's hold id is shortcuts/<control> (DESIGN v2.74 C).
  assert.equal(isTestHeld('shortcuts', 'shortcut-1', 'dualsense', ['shortcuts/shortcut-1']), true);
  assert.equal(isTestHeld('shortcuts', 'shortcut-2', 'dualsense', ['shortcuts/shortcut-1']), false);
  assert.equal(isTestHeld('shortcuts', 'shortcut-1', 'dualsense', ['shortcut-1']), false, 'a raw id is a pad control, never a shortcut');
});

test('the Keyboard chip sits after the Media Remote and the bar caps the list at twelve (DESIGN v2.74, v2.75)', () => {
  assert.deepEqual(Object.keys(PROFILE_TABS).slice(-3), ['keyboard', 'media-keys', 'shortcuts']);
  assert.equal(PROFILE_TABS.shortcuts, 'Keyboard', 'the `shortcuts` chip is the Keyboard');
  assert.equal(PROFILE_TABS.keyboard, 'Macro Pad', 'the F13–F24 chip (`keyboard`) is the Macro Pad');
  assert.equal(MAX_SHORTCUTS, 12);
  const at = (count) => shortcutBar({ platform: 'windows', count, recording: false, refusal: null, caution: null, waited: false, available: true, secureInput: false });
  assert.equal(at(11).buttonDisabled, false);
  assert.equal(at(12).buttonDisabled, true);
  assert.equal(shortcutBar({ platform: 'beos', count: 0, recording: false, refusal: null, caution: null, waited: false, available: true, secureInput: false }).help,
    'Needs Ctrl, Alt or Super. Works in any app once it has an action.', 'an unknown platform reads as Linux, as the core does');
});

test('test mode names the action in the menu’s words and says nothing is sent', () => {
  assert.equal(actionName({ kind: 'approve' }), 'Approve (Yes)');
  assert.equal(actionName({ kind: 'sendPrompt', text: 'Continue' }), 'Send Prompt: Continue');
  assert.equal(actionName({ kind: 'sendPrompt', text: '' }), 'Send Prompt…');
  assert.equal(actionName({ kind: 'nope' }), 'None');
  assert.equal(actionName(undefined), 'None');
  const press = { phase: 'began', effect: 'ignore', mode: null, action: { kind: 'none' } };
  assert.equal(testPressLine(testPressInput(press)), 'Has no job yet', 'an unmapped control has no name');
  const talk = { phase: 'began', effect: 'beginCapture', mode: 'draft', action: { kind: 'pushToTalkDraft' } };
  assert.equal(testPressLine(testPressInput(talk)), 'Would start dictating into the prompt box');
  assert.equal(testPressLine({ phase: 'began', effect: 'deliver', mode: null, actionName: null }), 'Would run its action');
  assert.match(TEST_MODE_BANNER, /nothing is sent/);
  assert.match(TEST_MODE_SEND_HELP, /Test buttons/);
});


test('Where Input Goes marks the kinds that don’t work here but keeps the chosen one (DESIGN v2.56)', () => {
  const remote = {
    targets: [
      { kind: 'cmux', available: false, note: 'Couldn’t find the cmux CLI' },
      { kind: 'app', available: false, note: 'Wayland lets no app bring another’s window forward.' },
      { kind: 'frontmost', available: true, note: 'Types into whatever window is in front.' },
    ],
    cmux: { checked: true, available: false, workspaces: [], detail: 'Couldn’t find the cmux CLI' },
  };
  const rows = remoteTargetRows({ values: { remoteTargetKind: 'cmux' }, remote });
  assert.deepEqual(rows.map((row) => [row.value, row.disabled, row.available]), [
    ['cmux', false, false], ['app', true, false], ['frontmost', false, true],
  ]);
  assert.match(rows[0].label, /unavailable here/);
  assert.equal(rows[2].label, 'Whatever is in front');
  assert.equal(rows[1].note, remote.targets[1].note);
  const unknown = remoteTargetRows({ values: { remoteTargetKind: 'tmux' }, remote });
  assert.equal(unknown.at(-1).value, 'tmux', 'a hand-edited kind stays shown');
  assert.equal(remoteTargetRows({ values: { remoteTargetKind: 'app' } }).every((row) => !row.disabled), true,
    'no availability yet: nothing is refused');
});

test('the cmux workspace picker keeps a pinned workspace that is away', () => {
  const listed = [
    { reference: 'workspace:11', title: 'Build the app', selected: true },
    { reference: 'workspace:7', title: '', selected: false },
  ];
  const settings = (pinned) => ({ values: { remoteCmuxWorkspace: pinned }, remote: { cmux: { workspaces: listed } } });
  assert.deepEqual(remoteWorkspaceRows(settings(null)).map((row) => [row.value, row.label]), [
    ['', 'Automatic (the selected workspace)'], ['workspace:11', '11 · Build the app'], ['workspace:7', '7'],
  ]);
  assert.deepEqual(remoteWorkspaceRows(settings('workspace:3')).at(-1), { value: 'workspace:3', label: '3 — not open now' });
  assert.equal(remoteWorkspaceRows(settings('workspace:7')).length, 3, 'a listed pin is not repeated');
  assert.equal(workspaceName('3F2504E0-4F89-11D3-9A0C-0305E82C3301', 'Docs'), '3F2504E0-4F89-11D3-9A0C-0305E82C3301 · Docs');
  assert.equal(settingValue('remoteAppBundleId', ''), null);
  assert.equal(settingValue('remoteCmuxWorkspace', ''), null);
  assert.equal(settingValue('remoteAppBundleId', 'wezterm-gui'), 'wezterm-gui');
});

test('the activity feed comes whole, from an event or the snapshot (DESIGN v2.57)', () => {
  const press = { kind: 'press', control: 'R2 Trigger', action: 'Talk', result: 'heard nothing', line: 'R2 Trigger · Talk → heard nothing' };
  const failure = { kind: 'failure', control: 'Remote Control', action: 'cmux ws 11', result: 'No cmux.', line: 'Remote Control · cmux ws 11 → No cmux.' };
  assert.deepEqual(emptyState().activity, []);
  let state = reduce(emptyState(), { type: 'activity', entries: [press] });
  assert.deepEqual(state.activity, [press]);
  state = reduce(state, { type: 'activity', entries: [failure, press] });
  assert.deepEqual(state.activity, [failure, press], 'the event replaces the list');
  assert.deepEqual(reduce(state, { type: 'activity', entries: 'nope' }).activity, [], 'a bad payload is an empty feed');
  assert.deepEqual(reduce(state, { type: 'activity' }).activity, []);
  assert.deepEqual(fromSnapshot({ activity: [press] }).activity, [press]);
  assert.deepEqual(fromSnapshot({}).activity, []);
  assert.deepEqual(fromSnapshot(null).activity, []);
});

test('activity rows carry their kind as a class, or the empty text', () => {
  const status = { kind: 'status', line: 'Claude Code · app → finished' };
  assert.deepEqual(activityRows([status, { kind: 'odd', line: 'x' }, { kind: 'failure', line: 'y' }, { kind: 'press' }]), {
    rows: [
      { line: 'Claude Code · app → finished', className: 'activity-status' },
      { line: 'x', className: 'activity-press' },
      { line: 'y', className: 'activity-failure' },
    ],
    empty: null,
  });
  assert.deepEqual(activityRows([]), { rows: [], empty: ACTIVITY_EMPTY });
  assert.deepEqual(activityRows(undefined), { rows: [], empty: ACTIVITY_EMPTY });
  assert.equal(ACTIVITY_EMPTY, 'Press a button to see what it does.');
});

test('the focus chip shows only in remote mode with a focus (DESIGN v2.58)', () => {
  const status = { controlMode: 'remote', remoteFocus: 'api', controller: {} };
  assert.deepEqual(focusChip(status), {
    id: 'focus', label: 'api', tint: 'amber',
    help: 'Read-back focus: only api is spoken — Cycle Session Focus to change',
  });
  assert.equal(focusChip({ ...status, remoteFocus: null }), null);
  assert.equal(focusChip({ ...status, remoteFocus: '' }), null);
  assert.equal(focusChip({ ...status, controlMode: 'builtin' }), null);
  assert.equal(focusChip(null), null);
  const { lead } = headerChips({ ...status, remoteTargetKind: 'cmux', remoteWorkspace: 'workspace:3' });
  assert.deepEqual(lead.map((chip) => chip.id), ['mode', 'focus', 'controller'], 'after the mode chip, as on macOS');
  assert.equal(fromSnapshot({ status }).status.remoteFocus, 'api');
});

test('Where Input Goes → Claude Code Hooks follows the runtime (DESIGN v2.58, v2.72 G)', () => {
  const readBack = {
    supported: true, listening: true, problem: null, port: 48738, hooks: 'notInstalled',
    settingsPath: '/home/me/.claude/settings.json', hookCommand: '"/opt/PowerUp/powerup" hook-relay',
    error: null, notice: null,
  };
  const rows = (change) => readBackRows({ remote: { readBack: { ...readBack, ...change } } });
  const fresh = rows({});
  assert.equal(fresh.listener, 'Listener running on 127.0.0.1:48738');
  assert.equal(fresh.listenerProblem, false);
  assert.equal(fresh.hooks, 'Hooks not installed');
  assert.equal(fresh.hooksProblem, true);
  assert.equal(fresh.canRemove, false, 'nothing to remove');
  assert.equal(fresh.note, 'Installing adds PowerUp to /home/me/.claude/settings.json (a backup is made first). Start a new Claude Code session afterwards.');
  assert.equal(fresh.command, '"/opt/PowerUp/powerup" hook-relay');

  const installed = rows({ hooks: 'installed', notice: 'Claude Code hooks installed.' });
  assert.deepEqual([installed.hooks, installed.hooksProblem, installed.canRemove, installed.notice],
    ['Hooks installed', false, true, 'Claude Code hooks installed.']);
  const stale = rows({ hooks: 'outOfDate' });
  assert.deepEqual([stale.hooks, stale.hooksProblem, stale.canRemove],
    ['Hooks installed (out of date — reinstall)', true, true]);
  const unknown = rows({ hooks: 'unknown', error: 'Move PowerUp somewhere without one.', notice: 'old' });
  assert.equal(unknown.hooks, 'Hooks: PowerUp couldn’t check them');
  assert.equal(unknown.canRemove, true, 'Remove is still offered');
  assert.equal(unknown.error, 'Move PowerUp somewhere without one.');
  assert.equal(unknown.notice, null, 'an error hides the last notice');
  assert.equal(hookStatusLabel('somethingNew'), 'Hooks: PowerUp couldn’t check them');

  const taken = rows({ listening: false, problem: 'Port 48738 is already in use — pick a different port in Settings → Plugins → Local Listener.' });
  assert.equal(taken.listener, 'Port 48738 is already in use — pick a different port in Settings → Plugins → Local Listener.');
  assert.equal(taken.listenerProblem, true);
  assert.equal(rows({ listening: false }).listener, 'Listener stopped');

  assert.equal(fresh.token, null, 'no token, no row');
  const withToken = rows({ token: 'T0KEN' });
  assert.equal(withToken.token, 'T0KEN');
  assert.match(withToken.tokenNote, /say hello with this token/);
  assert.equal(rows({ token: '' }).token, null);
  assert.deepEqual(readBackRows({ remote: { readBack: { supported: false } } }), { supported: false, note: READ_BACK_UNSUPPORTED });
  assert.deepEqual(readBackRows({}), { supported: false, note: READ_BACK_UNSUPPORTED });
  assert.equal(settingValue('listenerPort', '5151'), 5151);
  assert.equal(settingValue('listenerPort', 'x'), 0);
});

test('the Claude Code settings folder rows (DESIGN v2.71)', () => {
  const readBack = {
    supported: true, listening: true, problem: null, port: 48738, hooks: 'notInstalled',
    settingsPath: '/home/me/.claude/settings.json', hookCommand: null, error: null, notice: null,
    settingsFolder: null, defaultFolder: '/home/me/.claude', envHint: null,
    previousSettingsPath: null, folderProblem: null,
  };
  const rows = (change) => readBackRows({ remote: { readBack: { ...readBack, ...change } } });
  const home = rows({});
  assert.equal(home.folderLabel, 'Claude Code settings folder');
  assert.equal(home.folder, 'Default (/home/me/.claude)');
  assert.equal(home.folderValue, null);
  assert.equal(home.canUseDefault, false, 'already the default');
  assert.equal(home.envHint, null, 'no hint without CLAUDE_CONFIG_DIR');
  assert.equal(home.previous, null);
  assert.equal(home.folderProblem, null);
  assert.equal(rows({ defaultFolder: null }).folder, 'Default (~/.claude)');

  const work = rows({ settingsFolder: '/home/me/.claude-work', settingsPath: '/home/me/.claude-work/settings.json' });
  assert.equal(work.folder, '/home/me/.claude-work');
  assert.equal(work.folderValue, '/home/me/.claude-work');
  assert.equal(work.canUseDefault, true);
  assert.equal(work.note, 'Installing adds PowerUp to /home/me/.claude-work/settings.json (a backup is made first). Start a new Claude Code session afterwards.',
    'the note names the chosen file');

  const hinted = rows({ envHint: '/home/me/.claude-work' });
  assert.equal(hinted.envHint, "Your terminal's CLAUDE_CONFIG_DIR is /home/me/.claude-work");
  assert.equal(hinted.envHintFolder, '/home/me/.claude-work');
  assert.equal(rows({ settingsFolder: '/home/me/.claude-work', envHint: '/home/me/.claude-work/' }).envHint, null,
    'no hint once it is the chosen folder');
  assert.equal(rows({ envHint: '/home/me/.claude' }).envHint, null, 'nor when it is the default in use');
  assert.equal(rows({ envHint: '  ' }).envHint, null);
  assert.equal(rows({ settingsFolder: 'C:\\Users\\me\\.claude-work', envHint: 'C:\\Users\\me\\.claude-work\\' }).envHint, null,
    'a trailing backslash is the same folder');

  assert.equal(rows({ previousSettingsPath: '/home/me/.claude/settings.json' }).previous,
    'Hooks are still in /home/me/.claude/settings.json (out of date there).');
  const problem = 'The Claude Code settings folder "work" isn\'t a full path, so PowerUp uses the default. Choose the folder again.';
  assert.equal(rows({ folderProblem: problem }).folderProblem, problem);
  assert.equal(rows({ folderProblem: problem }).canUseDefault, true,
    'Use Default clears a stored folder that is not a full path');

  assert.equal(settingValue('claudeConfigDir', ''), null);
  assert.equal(settingValue('claudeConfigDir', null), null);
  assert.equal(settingValue('claudeConfigDir', '/home/me/.claude-work'), '/home/me/.claude-work');
});

test('the button editor says which profile the gamepad uses and why (DESIGN v2.61)', () => {
  const profiles = [
    { id: 'generic-gamepad', displayName: 'Gamepad', inUse: false, reason: null },
    { id: 'acme-pad', displayName: 'Acme Pad', inUse: true, reason: 'Matched acme.json by name "8BitDo*"' },
  ];
  assert.equal(padProfileLine(profiles), 'Uses: Acme Pad — Matched acme.json by name "8BitDo*"');
  assert.equal(padProfileLine([{ id: 'xbox', displayName: 'Xbox Controller', inUse: true, reason: 'Picked by hand' }]),
    'Uses: Xbox — Picked by hand', 'a built-in goes by its tab name');
  assert.equal(padProfileLine([{ id: 'generic-gamepad', displayName: 'Gamepad', inUse: true, reason: 'Built in for this kind of controller' }]),
    'Uses: Other gamepad — Built in for this kind of controller', 'as the menu names it');
  assert.equal(padProfileLine([{ id: 'keyboard', inUse: true, reason: null }]), '', 'no reason, no line');
  assert.equal(padProfileLine([]), '');
  assert.equal(padProfileLine(undefined), '');
});

test('the Profile for this controller menu offers Automatic, then the choices (DESIGN v2.61)', () => {
  const menu = {
    device: 'Gamepad/8BitDo Pro 2', profile: 'acme-pad', picked: null,
    choices: [
      { id: 'dualsense', displayName: 'DualSense' }, { id: 'xbox', displayName: 'Xbox Controller' },
      { id: 'generic-gamepad', displayName: 'Gamepad' }, { id: 'acme-pad', displayName: 'Acme Pad' },
    ],
  };
  assert.deepEqual(padProfileRows(menu).map((row) => row.value), ['', 'dualsense', 'xbox', 'generic-gamepad', 'acme-pad']);
  assert.equal(padProfileRows(menu)[0].label, 'Automatic');
  assert.equal(padProfileRows(menu)[4].label, 'Acme Pad', 'a file by its own name');
  assert.equal(padProfileRows(menu)[3].label, 'Other gamepad', 'a built-in by its tab name');
  const gone = padProfileRows({ ...menu, picked: 'old-pad' });
  assert.deepEqual(gone[0], { value: 'old-pad', label: 'old-pad — not available, so Automatic' }, 'a stale pick stays listed');
  assert.deepEqual(padProfileRows(null), []);
});

test('Settings → Devices → Registered Devices (DESIGN v2.63 E)', () => {
  const rows = registeredDeviceRows({
    registeredDevices: [
      { profileId: 'fake-pedal', name: 'Fake Pedal', connected: true, trusted: false },
      { profileId: 'old-pedal', name: 'Old Pedal', connected: false, trusted: true },
    ],
  });
  assert.deepEqual(rows, [
    { profileId: 'fake-pedal', name: 'Fake Pedal', detail: 'fake-pedal', trusted: false, canRemove: false },
    { profileId: 'old-pedal', name: 'Old Pedal', detail: 'old-pedal — not connected', trusted: true, canRemove: true },
  ]);
  assert.deepEqual(registeredDeviceRows({ registeredDevices: [] }), []);
  assert.deepEqual(registeredDeviceRows({}), []);
  assert.equal(NO_REGISTERED_DEVICE, 'No device is registered right now.');
  assert.match(REGISTERED_DEVICES_NOTE, /does nothing until you pick it in the Controller menu above/);

  // Pair a Controller shows while only a script's device is connected.
  const pedal = { id: 'Registered/fake-pedal', name: 'Fake Pedal', connected: true, active: false, registered: true };
  const pad = { id: 'dualsense/DualSense', name: 'DualSense', connected: true, active: true, registered: false };
  assert.equal(showsPairController([pedal]), true);
  assert.equal(showsPairController([pedal, pad]), false);
  assert.equal(showsPairController([{ ...pad, connected: false }]), true);
  assert.equal(showsPairController(undefined), true);
  assert.deepEqual(controllerRows([pedal]).map((row) => row.label), ['Automatic', 'Fake Pedal']);
});

test('Where Input Goes → Harness: the kinds and agents that are on, the chosen ones always (v2.67 G)', () => {
  const on = (id) => ({ kind: 'harness', id, state: 'on' });
  const off = (id) => ({ kind: 'harness', id, state: 'off' });
  const all = [on('claude'), on('acp:opencode'), on('acp:claudeBridge'), on('acp:codexBridge'), on('acp:custom')];
  const claude = harnessRows({ harnessKind: 'claude', acpAgent: 'opencode' }, all);
  assert.deepEqual(claude.kinds.map((row) => row.value), ['claude', 'acp']);
  assert.ok(claude.kinds.every((row) => !row.disabled), 'ACP is no longer "coming to this app"');
  assert.deepEqual(claude.agents, [], 'no agent picker while Claude Code is chosen');
  assert.equal(claude.showsCustom, false);

  const acp = harnessRows({ harnessKind: 'acp', acpAgent: 'opencode' }, all);
  assert.deepEqual(acp.agents.map((row) => [row.value, row.label]), [
    ['opencode', 'opencode'],
    ['claudeBridge', 'Claude Code (ACP bridge)'],
    ['codexBridge', 'Codex (ACP bridge)'],
    ['custom', 'Custom command'],
  ]);
  assert.equal(acp.showsCustom, false, 'the command field only for custom');
  assert.equal(harnessRows({ harnessKind: 'acp', acpAgent: 'custom' }, all).showsCustom, true);

  const some = [off('claude'), off('acp:opencode'), on('acp:codexBridge'), off('acp:claudeBridge'), off('acp:custom')];
  const picked = harnessRows({ harnessKind: 'acp', acpAgent: 'opencode' }, some);
  assert.deepEqual(picked.kinds.map((row) => row.value), ['acp'], 'Claude Code off and not chosen');
  assert.deepEqual(picked.agents.map((row) => row.value), ['opencode', 'codexBridge'], 'an agent that is off stays while chosen');
  const none = [on('claude'), off('acp:opencode'), off('acp:claudeBridge'), off('acp:codexBridge'), off('acp:custom')];
  assert.deepEqual(harnessRows({ harnessKind: 'claude', acpAgent: 'opencode' }, none).kinds.map((row) => row.value), ['claude'], 'no agent on: no ACP kind');
  assert.deepEqual(harnessRows({ harnessKind: 'claude', acpAgent: 'opencode' }, undefined).kinds.map((row) => row.value), ['claude', 'acp'], 'no inventory yet: everything');
  assert.equal(Object.keys(ACP_AGENT_NAMES).length, 4);
  assert.match(ACP_HARNESS_NOTE, /cost isn't reported/);
});

// MARK: The Device first window (ADR 0019, DESIGN v2.72)

test('the drawers are the footer\'s five, with no Buttons or General (DESIGN v2.72 F)', () => {
  assert.deepEqual(SETTINGS_SECTIONS.map((section) => section.id), ['devices', 'voice', 'input', 'feedback', 'plugins']);
  assert.deepEqual(SETTINGS_SECTIONS.map((section) => section.title), ['Devices', 'Voice', 'Where Input Goes', 'Feedback', 'Plugins']);
  assert.deepEqual(CONTROL_MODE_CARDS.map((card) => card.title), ['Built-in', 'Remote'], 'the glossary keeps the mode names');
  for (const section of SETTINGS_SECTIONS) assert.ok(!/\bagent\b/i.test(section.intro), `${section.id}: Harness, not a bare agent`);
});

test('the picture hint follows test mode', () => {
  assert.equal(pictureHint({ testMode: false }), PICTURE_HINT);
  assert.equal(pictureHint({ testMode: true }), 'Test mode — presses show here and nothing is sent.');
});

test('the status line reads the header chips\' rules, so the two never disagree', () => {
  const status = { controlMode: 'remote', remoteTargetKind: 'cmux', remoteWorkspace: 'workspace:7', harnessKind: 'claude', acpAgent: 'opencode' };
  const target = modeChip({
    controlMode: status.controlMode, harnessKind: status.harnessKind, acpAgent: status.acpAgent,
    remoteTargetKind: status.remoteTargetKind, cmuxWorkspaceRef: status.remoteWorkspace, appName: null,
  }).label;
  const pad = { controllerName: 'DualSense Wireless Controller', isConnected: true, isDualSense: true, pinnedAwayNote: null };
  const view = statusLine({ status: 'idle', ...pad, battery: { level: 0.35, charging: false }, target, permissionPending: false });
  assert.equal(view.line, 'DualSense Wireless Controller · 35% → Remote · cmux ws 7');
  assert.equal(view.help, controllerChip(pad).help);
  assert.equal(statusLine({ status: 'idle', ...pad, battery: { level: 0.35, charging: false }, target, permissionPending: true }).dot, 'pending');
  const empty = statusLine({ status: 'noController', controllerName: null, isConnected: false, isDualSense: false, pinnedAwayNote: null, battery: null, target: '中文', permissionPending: false });
  assert.equal(empty.line, 'No controller → 中文');
});

test('device chips leave the slot alone and say each state in words', () => {
  const profiles = [
    { id: 'dualsense', displayName: 'DualSense', inUse: true, connected: true, off: false, unavailable: false },
    { id: 'keyboard', displayName: 'Macro Pad', inUse: false, connected: false, off: true, unavailable: false },
  ];
  const chips = deviceChips({ profiles, picked: 'keyboard', battery: { level: 0.9, charging: false } });
  assert.deepEqual(chips.map((chip) => chip.selected), [false, true], 'the pick selects the keys picture');
  assert.equal(chips[0].battery.percent, '90%', 'the in-use chip keeps the battery whatever is picked');
  assert.equal(chips[1].battery, null);
  assert.equal(chips[1].name, 'Macro Pad, Off');
  assert.deepEqual(deviceChips({ profiles: undefined, picked: null, battery: null }), []);
});

test('the profile notice is only for the keys profiles', () => {
  assert.equal(profileOff({ profileId: 'keyboard', off: true, unavailable: false }).setting, 'keyboardKeysEnabled');
  assert.equal(profileOff({ profileId: 'media-keys', off: true, unavailable: false }).button, 'Turn On');
  assert.equal(profileOff({ profileId: 'media-keys', off: true, unavailable: true }).button, null);
  assert.equal(profileOff({ profileId: 'generic-gamepad', off: true, unavailable: false }), null);
});

test('every action kind has its help in both modes, Send Prompt excepted (DESIGN v2.72 C)', () => {
  for (const [, rows] of ACTION_GROUPS) {
    for (const [kind] of rows) {
      for (const controlMode of ['builtin', 'remote']) {
        const help = actionHelp({ kind, controlMode });
        if (kind === 'sendPrompt') assert.equal(help, null);
        else assert.ok(typeof help === 'string' && help.endsWith('.'), `${kind} in ${controlMode}`);
        if (help) assert.ok(!help.includes('Takes effect right away'), 'no generic line');
      }
    }
  }
  assert.equal(actionHelp({ kind: 'toString', controlMode: 'builtin' }), null, 'only its own keys');
});

test('Escape closes a drawer, never mid-composition (DESIGN v2.72 F)', () => {
  assert.equal(isCloseKey({ key: 'Escape' }), true);
  assert.equal(isCloseKey({ key: 'Escape', isComposing: true }), false);
  assert.equal(isCloseKey({ key: 'Escape', keyCode: 229 }), false);
  assert.equal(isCloseKey({ key: 'Escape', metaKey: true }), false);
  assert.equal(isCloseKey({ key: 'Enter' }), false);
  assert.equal(isCloseKey(null), false);
});

// MARK: The Shortcuts recorder and list (#301)

const keyDown = (key, code, held = {}, states = {}) => ({
  key, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...held,
  getModifierState: (name) => Boolean(states[name]),
});

test('the recorder names a chord as the core reads it (#301 plan §4.3, item 18)', () => {
  const ctrlAlt = { ctrlKey: true, altKey: true };
  assert.deepEqual(chordFromEvent(keyDown('p', 'KeyP', ctrlAlt), 'windows'), { modifiers: ['ctrl', 'alt'], key: 'KeyP' });
  assert.deepEqual(chordFromEvent(keyDown('P', 'KeyP', { ...ctrlAlt, shiftKey: true }), 'linux'),
    { modifiers: ['ctrl', 'alt', 'shift'], key: 'KeyP' }, "Shift's capital is the same letter");
  // On a French AZERTY layout the A key sits where US has Q: Windows and
  // X11 register the letter the layout types.
  assert.deepEqual(chordFromEvent(keyDown('a', 'KeyQ', ctrlAlt), 'windows').key, 'KeyA');
  assert.deepEqual(chordFromEvent(keyDown('a', 'KeyQ', ctrlAlt), 'linux').key, 'KeyA');
  // macOS registers the key's place (Carbon's key codes), and ⌥ changes
  // the character anyway.
  assert.deepEqual(chordFromEvent(keyDown('π', 'KeyP', { ctrlKey: true, altKey: true }), 'macos'), { modifiers: ['ctrl', 'alt'], key: 'KeyP' });
  assert.deepEqual(chordFromEvent(keyDown('a', 'KeyQ', { metaKey: true }), 'macos').key, 'KeyQ');
  // Digits and punctuation by the layout's character when it is one of
  // the table's; a shifted one falls back to the key's place.
  assert.equal(chordFromEvent(keyDown('1', 'Digit1', { ctrlKey: true }), 'windows').key, 'Digit1');
  assert.equal(chordFromEvent(keyDown('!', 'Digit1', { ctrlKey: true, shiftKey: true }), 'windows').key, 'Digit1');
  assert.equal(chordFromEvent(keyDown('-', 'Slash', { ctrlKey: true }), 'linux').key, 'Minus', 'German: - is where US has /');
  assert.equal(chordFromEvent(keyDown(' ', 'Space', ctrlAlt), 'windows').key, 'Space');
  assert.equal(chordFromEvent(keyDown('F5', 'F5', { metaKey: true }), 'linux').key, 'F5');
  // A modifier on its own, a lock or a dead key is no chord yet.
  for (const [key, code] of [['Control', 'ControlLeft'], ['Alt', 'AltRight'], ['Shift', 'ShiftLeft'], ['Meta', 'MetaLeft'],
    ['AltGraph', 'AltRight'], ['CapsLock', 'CapsLock'], ['Dead', 'Quote'], ['OS', 'OSLeft']]) {
    assert.equal(chordFromEvent(keyDown(key, code, { ctrlKey: true }), 'windows'), null, key);
  }
  assert.deepEqual(chordFromEvent(keyDown('Escape', 'Escape', { ctrlKey: true }), 'macos'), { cancel: true }, 'Escape cancels, with a modifier too');
  assert.deepEqual(chordFromEvent(keyDown('a', 'KeyA'), 'windows'), { modifiers: [], key: 'KeyA' }, 'the core refuses plain typing in its own words');
  assert.equal(chordFromEvent(keyDown('', '', { ctrlKey: true }), 'windows').key, 'Unidentified');
  assert.equal(chordFromEvent(null, 'windows'), null);
});

test('AltGr reads as Ctrl+Alt on Windows, and Super through the modifier state on Linux', () => {
  assert.deepEqual(chordFromEvent(keyDown('@', 'KeyQ', {}, { AltGraph: true }), 'windows'),
    { modifiers: ['ctrl', 'alt'], key: 'KeyQ' }, 'so the core refuses it as AltGr');
  assert.deepEqual(chordFromEvent(keyDown('p', 'KeyP', { ctrlKey: true }, { Super: true }), 'linux'),
    { modifiers: ['ctrl', 'meta'], key: 'KeyP' });
  assert.deepEqual(chordFromEvent(keyDown('p', 'KeyP', { ctrlKey: true }, { Super: true }), 'windows').modifiers, ['ctrl'],
    'only Linux reads Super from the state');
});

test('the recorder swallows only the keys of the chord it sent, and a fresh key is a new chord', () => {
  const keys = recorderKeys();
  const ctrl = { ctrlKey: true };
  // A modifier on its own previews and leaves the timer running.
  assert.deepEqual(keys.down(keyDown('Control', 'ControlLeft', ctrl), 'windows'), { type: 'preview', preview: 'Ctrl+…' });
  // ⌃C is sent (the core refuses it); only the keys down are swallowed.
  assert.equal(keys.down(keyDown('c', 'KeyC', ctrl), 'windows').type, 'chord');
  assert.deepEqual(keys.swallowed(), ['ControlLeft', 'KeyC']);
  assert.equal(keys.down({ ...keyDown('c', 'KeyC', ctrl), repeat: true }, 'windows').type, 'ignore', 'autorepeat');
  assert.equal(keys.up('KeyC'), true, 'C comes up swallowed');
  // ⌃ still held, J pressed: a new chord, recorded.
  assert.deepEqual(keys.down(keyDown('j', 'KeyJ', ctrl), 'windows'), { type: 'chord', chord: { modifiers: ['ctrl'], key: 'KeyJ' } });
  assert.equal(keys.up('KeyJ'), true);
  assert.equal(keys.up('ControlLeft'), true);
  // Never-pressed modifiers aren't swallowed: Shift's first press previews.
  assert.equal(keys.down(keyDown('Shift', 'ShiftLeft', { shiftKey: true }), 'windows').type, 'preview');
  assert.equal(keys.up('ShiftLeft'), false);
  // A key whose key-up went to another window: start forgets it once
  // it's no longer down, and a blur forgets everything.
  keys.down(keyDown('p', 'KeyP', ctrl), 'macos');
  keys.reset();
  assert.deepEqual(keys.swallowed(), []);
  keys.track(keyDown('Control', 'ControlLeft', ctrl));
  keys.down(keyDown('q', 'KeyQ', ctrl), 'linux');
  keys.up('KeyQ');
  keys.start();
  assert.deepEqual(keys.swallowed(), ['ControlLeft'], 'still down, so still swallowed');
  keys.up('ControlLeft');
  assert.deepEqual(keys.down(keyDown('Escape', 'Escape'), 'linux'), { type: 'cancel' });
});

test('a modifier down then 3 s quiet shows the Nothing arrived hint', () => {
  const keys = recorderKeys();
  const step = keys.down(keyDown('Alt', 'AltLeft', { ctrlKey: true, altKey: true }), 'windows');
  assert.equal(step.type, 'preview', 'the timer is left running, so waited becomes true after 3 s');
  const bar = shortcutBar({ platform: 'windows', count: 2, recording: true, refusal: null, caution: null, waited: true, available: true, secureInput: false });
  assert.equal(bar.hint, 'Nothing arrived? Another app or the system may already use that shortcut.');
});

test('the recorder previews the modifiers held, in each OS’s words', () => {
  assert.equal(modifierPreview(keyDown('Control', 'ControlLeft', { ctrlKey: true, altKey: true }), 'macos'), '⌃⌥…');
  assert.equal(modifierPreview(keyDown('Alt', 'AltLeft', { ctrlKey: true, altKey: true }), 'windows'), 'Ctrl+Alt+…');
  assert.equal(modifierPreview(keyDown('Meta', 'MetaLeft', { shiftKey: true, metaKey: true }), 'linux'), 'Shift+Super+…');
  assert.equal(modifierPreview(keyDown('Shift', 'ShiftLeft'), 'windows'), '', 'none held');
  assert.equal(modifierPreview(null, 'windows'), '');
});

test('a recorded shortcut is drawn as keycaps split from the core’s label', () => {
  assert.deepEqual(shortcutKeycaps({ platform: 'macos', modifiers: ['ctrl', 'alt'], label: '⌃⌥P' }), ['⌃', '⌥', 'P']);
  assert.deepEqual(shortcutKeycaps({ platform: 'windows', modifiers: ['ctrl', 'shift', 'meta'], label: 'Ctrl+Shift+Win+Page Down' }),
    ['Ctrl', 'Shift', 'Win', 'Page Down']);
  assert.deepEqual(shortcutKeycaps({ platform: 'linux', modifiers: ['meta', 'alt'], label: 'Alt+Super+=' }), ['Alt', 'Super', '=']);
  assert.deepEqual(shortcutKeycaps({ platform: 'macos', modifiers: ['meta'], label: '⌃⌥P' }), ['⌃⌥P'],
    'a label the modifiers don’t start is one cap');
  assert.deepEqual(shortcutKeycaps({ platform: 'linux', modifiers: ['ctrl', 'alt'], label: 'Ctrl+Alt+P', trigger: 'Ctrl+Alt+O' }), ['Ctrl+Alt+O'],
    'the desktop’s own trigger once Wayland bound it');
});

test('the Keyboard chip, the Settings count and the card read Settings’ shortcuts', () => {
  const item = (claim, mapped, extra = {}) => ({ id: claim, label: 'Ctrl+Alt+P', modifiers: ['ctrl', 'alt'], claim, mapped, trigger: null, ...extra });
  assert.deepEqual(shortcutsState({ available: true, enabled: true, items: [] }), { unavailable: false, off: false, notSetUp: true });
  assert.deepEqual(shortcutsState({ available: false, enabled: false, items: [item('on', true)] }), { unavailable: true, off: true, notSetUp: false });
  assert.deepEqual(shortcutsState(undefined), { unavailable: false, off: false, notSetUp: true });
  assert.equal(shortcutsOn({ items: [item('on', true), item('desktop', true), item('taken', true), item('notMapped', false)] }), 2);
  const taken = shortcutStatusInput(item('taken', true, { modifiers: ['meta', 'ctrl'] }), 'windows');
  assert.equal(shortcutStatus(taken).text, "Couldn't claim Ctrl+Alt+P: Windows keeps it, or another app uses it.");
  const bound = shortcutStatusInput(item('desktop', true, { trigger: 'Ctrl+Alt+O' }), 'linux');
  assert.equal(bound.label, 'Ctrl+Alt+O', 'the desktop has the final say');
  assert.equal(shortcutStatus(bound).text, 'On: your desktop set it to Ctrl+Alt+O.');
});
