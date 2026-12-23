// The view rules of ui/view.js (#171), with node's own test runner:
// `node --test "ui-tests/*.test.js"` (no dependencies).
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  emptyState, fromSnapshot, reduce, statusLabel, bubbleKind, folderName, printfFixed,
  headerChips, canSend, isSendKey, inlineMarkdown, toolParts, timeString, MAX_ENTRIES, BUBBLE_KINDS,
} from '../ui/view.js';

const entry = (id, kind = 'user', text = id) => ({ id, kind, text, date: 1 });

test('events change the state as the runtime sends them', () => {
  let state = emptyState();
  state = reduce(state, { type: 'entry', entry: entry('a') });
  state = reduce(state, { type: 'live', text: 'Hel' });
  assert.equal(state.entries.length, 1);
  assert.equal(state.live, 'Hel');
  state = reduce(state, { type: 'live', text: '' });
  assert.equal(state.live, '');
  state = reduce(state, { type: 'transcript', entries: [entry('b'), entry('c')] });
  assert.deepEqual(state.entries.map((e) => e.id), ['b', 'c']);
  state = reduce(state, { type: 'permission', pending: { name: 'Bash', armed: false } });
  assert.equal(state.permission.name, 'Bash');
  state = reduce(state, { type: 'permission', pending: null });
  assert.equal(state.permission, null);
  assert.equal(reduce(state, { type: 'somethingNew' }), state, 'an unknown event changes nothing');
});

test('the window keeps the newest bubbles only', () => {
  let state = fromSnapshot({ entries: Array.from({ length: MAX_ENTRIES }, (_, i) => entry(`e${i}`)) });
  state = reduce(state, { type: 'entry', entry: entry('newest') });
  assert.equal(state.entries.length, MAX_ENTRIES);
  assert.equal(state.entries.at(-1).id, 'newest');
  assert.equal(state.entries[0].id, 'e1');
});

test('labels are the macOS app\'s', () => {
  assert.equal(statusLabel({ status: 'idle' }), 'Ready');
  assert.equal(statusLabel({ status: 'thinking' }), 'Claude is working…');
  assert.equal(statusLabel(null), 'No Controller');
  assert.deepEqual(BUBBLE_KINDS, ['user', 'assistant', 'tool', 'system', 'error']);
  assert.equal(bubbleKind('tool'), 'tool');
  assert.equal(bubbleKind('fromTheFuture'), 'system');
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

test('send needs text and a project folder', () => {
  const status = { projectDir: '/work' };
  assert.equal(canSend('  hi ', status), true);
  assert.equal(canSend('   ', status), false);
  assert.equal(canSend('hi', { projectDir: null }), false);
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
  assert.deepEqual(inlineMarkdown('Run **npm test** then `git push`.'), [
    { type: 'text', text: 'Run ' }, { type: 'strong', text: 'npm test' },
    { type: 'text', text: ' then ' }, { type: 'code', text: 'git push' }, { type: 'text', text: '.' },
  ]);
  assert.deepEqual(inlineMarkdown('<b>hi</b> & snake_case_name'), [{ type: 'text', text: '<b>hi</b> & snake_case_name' }]);
  assert.deepEqual(inlineMarkdown('*a* _b_ ~~c~~'), [
    { type: 'em', text: 'a' }, { type: 'text', text: ' ' }, { type: 'em', text: 'b' },
    { type: 'text', text: ' ' }, { type: 'strike', text: 'c' },
  ]);
  assert.deepEqual(inlineMarkdown('see [the docs](https://example.com/x)'), [
    { type: 'text', text: 'see ' }, { type: 'link', text: 'the docs', href: 'https://example.com/x' },
  ]);
  assert.deepEqual(inlineMarkdown('2 * 3 * 4 and \\*not em\\*'), [{ type: 'text', text: '2 * 3 * 4 and *not em*' }]);
  assert.deepEqual(inlineMarkdown('line one\n\n  - kept'), [{ type: 'text', text: 'line one\n\n  - kept' }]);
  assert.deepEqual(inlineMarkdown('``a ` b``'), [{ type: 'code', text: 'a ` b' }]);
  assert.deepEqual(inlineMarkdown(''), []);
});

test('a tool line splits into its name and detail', () => {
  assert.deepEqual(toolParts('Edit — src/main.py'), { name: 'Edit', detail: 'src/main.py' });
  assert.deepEqual(toolParts('Bash: npm test'), { name: 'Bash', detail: 'npm test' });
  assert.deepEqual(toolParts('TodoWrite'), { name: 'TodoWrite', detail: null });
  assert.equal(timeString(0).length, 5);
});
