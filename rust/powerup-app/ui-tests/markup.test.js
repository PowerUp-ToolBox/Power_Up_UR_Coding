// Markup guards for the Device first window (ADR 0019, DESIGN v2.72 J):
// there are no DOM tests, so these read the files as text. Every id the
// scripts look up exists in index.html (or is one they create), the ids
// other code and the docs rely on are kept, nothing writes markup or an
// inline style (the CSP has style-src 'self'), and the dialog, radiogroup
// and live-region roles are in place.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const ui = fileURLToPath(new URL('../ui/', import.meta.url));
const html = readFileSync(`${ui}index.html`, 'utf8');
const scripts = Object.fromEntries(readdirSync(ui)
  .filter((name) => name.endsWith('.js'))
  .map((name) => [name, readFileSync(`${ui}${name}`, 'utf8')]));
const css = readFileSync(`${ui}style.css`, 'utf8');

const htmlIds = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((match) => match[1]));

/** The opening tag of the element with this id. */
function tag(id) {
  const match = html.match(new RegExp(`<[a-z]+[^>]*\\sid="${id}"[^>]*>`));
  assert.ok(match, `#${id} is in index.html`);
  return match[0];
}

// Ids the scripts create inside a render root and then find by id.
const CREATED = new Set(['input-meter', 'input-meter-problem', 'test-strip', 'test-caption', 'test-line']);

test('every id a script looks up is in index.html or one the scripts create', () => {
  for (const [name, source] of Object.entries(scripts)) {
    for (const match of source.matchAll(/(?:\$|getElementById)\('([^']+)'\)/g)) {
      const id = match[1];
      assert.ok(htmlIds.has(id) || CREATED.has(id), `${name} looks up #${id}`);
    }
  }
  for (const id of CREATED) {
    assert.ok(Object.values(scripts).some((source) => source.includes(`.id = '${id}'`)), `#${id} is created`);
  }
});

test('the ids other code, tests and the guides rely on are kept', () => {
  const kept = [
    'permission', 'permission-icon', 'permission-text', 'permission-legend', 'permission-deny', 'permission-allow',
    'project-bar', 'project-path', 'project-choose', 'project-use',
    'reply', 'reply-title', 'reply-action', 'reply-body', 'reply-empty', 'reply-caption',
    'activity', 'activity-title', 'activity-count', 'activity-empty', 'activity-entries',
    'notice', 'voice-banner', 'voice-banner-text', 'mic', 'prompt', 'interrupt', 'new-session', 'send',
    'picture-template',
    // The Device first places (DESIGN v2.72 A, F).
    'app', 'status-dot', 'status-word', 'status-line', 'device-chips', 'session-strip', 'banners', 'main',
    'editor-root', 'picture-col', 'editor-cards', 'more-settings',
    'drawer', 'drawer-scrim', 'drawer-panel', 'drawer-head', 'drawer-title', 'drawer-intro', 'drawer-close', 'drawer-body',
  ];
  for (const id of kept) assert.ok(htmlIds.has(id), `#${id} is kept`);
  for (const id of ['open-settings', 'settings', 'settings-tabs', 'settings-body', 'status-pill', 'chips-lead', 'chips-trail']) {
    assert.ok(!htmlIds.has(id), `#${id} is gone with the old Settings sheet and header`);
  }
});

test('no file writes markup or an inline style', () => {
  for (const [name, source] of Object.entries({ ...scripts, 'index.html': html })) {
    for (const word of ['innerHTML', 'outerHTML', 'insertAdjacentHTML', 'document.write', 'cssText']) {
      assert.ok(!source.includes(word), `${name} uses ${word}`);
    }
    assert.doesNotMatch(source, /\sstyle\s*=\s*["']/, `${name} has a style attribute`);
    assert.doesNotMatch(source, /setAttribute\(\s*['"]style['"]/, `${name} sets a style attribute`);
  }
});

test('no file loads anything from the network: system fonts only', () => {
  assert.doesNotMatch(css, /@import|@font-face|url\(/i, 'the stylesheet loads a resource');
  assert.doesNotMatch(html, /<(?:img|iframe|object|embed|audio|video)\b/i, 'index.html loads a resource');
  assert.doesNotMatch(html, /<link(?![^>]*href="style\.css")[^>]*>/, 'the only link is the stylesheet');
  assert.ok(!/\bInter\b/.test(css), 'no Inter (the canvas font)');
});

test('the drawer is a modal dialog named by its title, and starts hidden', () => {
  const panel = tag('drawer-panel');
  assert.match(panel, /role="dialog"/);
  assert.match(panel, /aria-modal="true"/);
  assert.match(panel, /aria-labelledby="drawer-title"/);
  assert.match(tag('drawer'), /\shidden[\s>]/);
  assert.match(tag('drawer-title'), /tabindex="-1"/);
  assert.match(tag('drawer-close'), /type="button"/);
  // The banner moves into the head and back, ids unchanged (F.4).
  assert.match(scripts['drawer.js'], /\$\('drawer-head'\)\.append\(banner\)/);
  assert.match(scripts['drawer.js'], /\$\('banners'\)\.prepend\(banner\)/);
  assert.match(scripts['drawer.js'], /\.inert = true/);
  assert.match(scripts['drawer.js'], /isCloseKey\(event\)/);
});

test('the device chips are a radiogroup of radios, and the footer nav is named Settings', () => {
  const chips = tag('device-chips');
  assert.match(chips, /role="radiogroup"/);
  assert.match(chips, /aria-label="Device"/);
  assert.match(scripts['editor.js'], /setAttribute\('role', 'radio'\)/);
  assert.match(scripts['editor.js'], /setAttribute\('aria-checked'/);
  const nav = tag('more-settings');
  assert.match(nav, /^<nav/);
  assert.match(nav, /aria-label="Settings"/);
  assert.match(html, /<span class="footer-label"[^>]*>Settings<\/span>/, 'a visible "Settings" label');
  assert.match(scripts['drawer.js'], /'aria-current', 'page'/);
});

test('the live regions and the permission banner keep their roles', () => {
  assert.match(tag('status-word'), /role="status"/);
  assert.match(tag('status-word'), /aria-live="polite"/);
  assert.match(tag('permission'), /role="alertdialog"/);
  assert.match(tag('notice'), /role="status"/);
  assert.match(tag('reply'), /aria-live="polite"/);
  assert.match(tag('activity-entries'), /aria-live="polite"/);
  assert.match(tag('voice-banner'), /role="status"/);
});

test('the stylesheet colours come from the --pu- tokens, with a focus ring that has a gap', () => {
  const rules = css.slice(css.indexOf('* { box-sizing'));
  const colours = [...rules.matchAll(/#[0-9a-fA-F]{3,8}\b/g)].map((match) => match[0]);
  assert.deepEqual(colours, [], 'no hex colour outside :root');
  assert.match(css, /outline: 2px solid var\(--pu-accent-text\); outline-offset: 2px;/);
  assert.match(css, /stroke-dasharray: 4 3/, 'a control with no action has a dashed border');
  assert.match(css, /prefers-reduced-motion: reduce/);
  for (const [token, value] of [['control-border', '#6B717A'], ['key-border', '#7A808A'], ['warn-border', '#9A7428'], ['dot-idle', '#80868B']]) {
    assert.match(css, new RegExp(`--pu-${token}: ${value};`), `--pu-${token} is ${value} (v2.72 B contrast)`);
  }
});

test('closing the drawer blurs the field being edited before its body is emptied', () => {
  const source = scripts['drawer.js'];
  const close = source.slice(source.indexOf('export function closeDrawer()'));
  const blur = close.indexOf('active.blur()');
  assert.ok(blur > 0, 'closeDrawer blurs the focused element');
  assert.ok(blur < close.indexOf("$('drawer-body').replaceChildren()"), 'before the body is emptied');
  assert.match(close, /\$\('drawer'\)\.contains\(active\)/, 'only an element inside the drawer');
});

test('a render root holds its redraw while a pointer is down, and a changed select stays released', () => {
  const source = scripts['dom.js'];
  const rootSource = source.slice(source.indexOf('export function renderRoot('));
  assert.match(rootSource, /addEventListener\('pointerdown'/);
  assert.match(rootSource, /'pointerup', 'pointercancel'/);
  assert.match(rootSource, /editing \|\| pointerDown/, 'a press holds the redraw');
  assert.match(rootSource, /released = carry \? back : null/, 'the redrawn select stays released');
  assert.match(rootSource, /addEventListener\('keydown'/, 'a key on the select ends its release');
  // The editor blocks only for what its draw() replaces.
  assert.match(scripts['editor.js'], /renderRoot\(\$\('editor-root'\), draw, \$\('main'\), \[\$\('picture-col'\), \$\('editor-cards'\)\]\)/);
  // The project path box keeps its focus across a redraw.
  assert.match(scripts['settings.js'], /textBox\('project-path-box'/);
});

test('the session strip and the status line are rebuilt only when they change', () => {
  const source = scripts['app.js'];
  assert.match(source, /if \(key === drawnStrip\) return;/);
  assert.match(source, /if \(lineKey !== drawnLine\)/);
  assert.match(source, /dataset\.key = 'project-chip'/);
});

test('the prompt bar and the footer nav are one bottom group', () => {
  const bottom = html.slice(html.indexOf('<div class="bottom">'));
  assert.ok(bottom.indexOf('class="composer"') > 0);
  assert.ok(bottom.indexOf('id="more-settings"') > bottom.indexOf('class="composer"'));
  assert.match(css, /\.bottom \{ position: sticky; bottom: 0;/);
});

test('High Contrast keeps the hand-drawn states apart, and no colour needs color-mix', () => {
  const forced = css.slice(css.indexOf('@media (forced-colors: active)'));
  assert.ok(forced.length > 0 && css.includes('@media (forced-colors: active)'), 'a forced-colors block');
  for (const rule of [
    /input\.switch:checked \{ background: Highlight;/,
    /input\.switch::after \{ background: ButtonText; \}/,
    /\.device-chip\.selected, \.list-row\[aria-pressed=true\], button\.footer-entry\[aria-current=page\]/,
    /\.dot, \.status-dot, \.chip-dot/,
  ]) assert.match(forced, rule);
  assert.ok(!css.includes('color-mix('), 'color-mix has no fallback on older WebKitGTK');
  assert.match(css, /--pu-accent-hover: #2962CF;/, 'the primary hover keeps white text at 4.5:1 or more');
  assert.doesNotMatch(css, /\.list-row\[aria-pressed=true\][^{]*\{[^}]*--pu-card-border/, 'the selected row is not a 1.4:1 fill');
});

test('a picture label dims only on a plain mapped control, and is a click target', () => {
  // pictureLabel writes the art's label opacity as a presentation
  // attribute; CSS beats it, so each key state sets it back to 1
  // (DESIGN v2.73 C.3: text-strong on the accent, text-2 with no action).
  for (const state of ['\\.unmapped', '\\[aria-pressed=true\\]', '\\.pressed']) {
    assert.match(css, new RegExp(`\\.picture-control${state} \\.picture-label \\{ opacity: 1; \\}`), `${state} label at full strength`);
  }
  const label = css.match(/\.picture-label \{[^}]*\}/);
  assert.ok(label, 'a .picture-label rule');
  assert.doesNotMatch(label[0], /pointer-events: none/, 'Create and Options sit beside their shapes, so their words select them');
});

test('PowerUp\'s own folder pickers don\'t end test mode, and the chords wait for the drawer', () => {
  for (const name of ['app.js', 'settings.js']) {
    for (const match of scripts[name].matchAll(/tauri\.dialog\?\.open\(/g)) {
      const before = scripts[name].slice(Math.max(0, match.index - 20), match.index);
      assert.match(before, /ownDialog\(\(\) => $/, `${name} opens its dialog through ownDialog`);
    }
  }
  assert.match(scripts['app.js'], /if \(!ownDialogOpen\(\)\) recheck\(\);/);
  assert.match(scripts['app.js'], /\(shortcut === 'newSession' \|\| shortcut === 'sendDraft'\) && settingsOpen\(\)/);
});

test('the shortcut recorder takes the window’s keys first, and the runtime’s answers reach it (#301)', () => {
  const app = scripts['app.js'];
  assert.match(app, /window\.addEventListener\('keydown', \(event\) => recorderKeyDown\(event\), true\)/, 'capture phase on the window');
  assert.match(app, /window\.addEventListener\('keyup', \(event\) => recorderKeyUp\(event\), true\)/);
  assert.ok(app.indexOf("recorderKeyDown(event), true") < app.indexOf('const shortcut = shortcutFor(event)'),
    'before the window’s own chords');
  for (const type of ['shortcutRecorded', 'shortcutRefused']) assert.match(app, new RegExp(`payload\\?\\.type === '${type}'`));
  const editor = scripts['editor.js'];
  assert.match(editor, /event\.preventDefault\(\);\s*event\.stopPropagation\(\);\s*const step = keys\.down\(event, current\.platform\);\s*if \(step\.type === 'ignore'\) return true;/,
    'autorepeat and a sent chord’s keys are swallowed (recorderKeys)');
  // A modifier on its own leaves the "Nothing arrived?" timer running: a
  // chord another app holds still lets its modifiers reach the window.
  const preview = editor.match(/if \(step\.type === 'preview'\) \{[^}]*\}/);
  assert.ok(preview, 'a preview branch');
  assert.doesNotMatch(preview[0], /stopWaiting|startWaiting/, 'the timer keeps running');
  assert.match(editor, /keys\.start\(\);\s*startWaiting\(\);/, 'recording forgets keys no longer down');
  assert.match(scripts['app.js'], /stopTestMode\(\);\s*recorderBlurred\(\);/, 'losing focus forgets every key');
  assert.match(editor, /box\.setAttribute\('role', 'img'\);\s*box\.setAttribute\('aria-label'/, 'the keycaps are a named image');
  assert.match(editor, /const status = recording === null \? shortcutStatus\(/, 'no claim line while recording');
  assert.ok(editor.indexOf("'link destructive shortcut-remove'") < editor.indexOf('card.append(testStrip())'),
    'Remove Shortcut sits above Test buttons, as on macOS');
  assert.match(editor, /alert\.setAttribute\('role', 'alert'\)/, 'a refusal is announced');
  assert.match(scripts['settings.js'], /stopTestMode\(\);\s*cancelRecording\(\);/, 'a drawer ends recording');
  assert.match(css, /\.keycap \{/);
});
