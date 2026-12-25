// The shared view tables (Tests/Fixtures/view/, DESIGN v2.39, v2.72): the macOS
// app's ViewLogic plays them in Tests/PowerUpTests/ViewFixtureTests.swift
// and view.js plays them here, so both UIs say the same thing.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  costChip, permissionBanner, effortChip, permissionChip, modeChip, controllerChip, meterFraction,
  mappingEditor, promptEditor, PROMPT_STARTERS, testPressLine, lastReplyCard, batteryGauge, replyLink,
  inlineMarkdown, statusLine, deviceChips, profileOff, actionHelp, settingsSections, pictureHint,
  shortcutStatus, shortcutBar, shortcutCard, shortcutsRow, PROFILE_TABS, deviceGroupTitle,
} from '../ui/view.js';

const folder = fileURLToPath(new URL('../../../Tests/Fixtures/view/', import.meta.url));

const rules = {
  'cost-chip.json': costChip,
  'permission-banner.json': permissionBanner,
  'effort-chip.json': effortChip,
  'permission-chip.json': permissionChip,
  'mode-chip.json': (input) => {
    const { label, tint, help } = modeChip(input);
    assert.equal(help, label, "the mode chip's tooltip is its label");
    return { label, tint };
  },
  'controller-chip.json': controllerChip,
  'input-meter.json': (input) => meterFraction(input.rms),
  'mapping-editor.json': (input) => mappingEditor(input),
  'prompt-editor.json': (input) => ({ ...promptEditor(input), starters: PROMPT_STARTERS }),
  'test-press.json': (input) => testPressLine(input),
  'last-reply-card.json': (input) => lastReplyCard(input),
  'battery-gauge.json': (input) => batteryGauge(input),
  'reply-link.json': (input) => ({ opens: replyLink(input.href) !== null }),
  'reply-markdown.json': (input) => inlineMarkdown(input.text),
  // The Device first window (DESIGN v2.72).
  'status-line.json': (input) => statusLine(input),
  'device-chips.json': (input) => deviceChips(input),
  'profile-off.json': (input) => profileOff(input),
  'action-help.json': (input) => actionHelp(input),
  'settings-sections.json': () => settingsSections(),
  'picture-hint.json': (input) => pictureHint(input),
  // The Shortcuts device (DESIGN v2.74).
  'shortcut-status.json': (input) => shortcutStatus(input),
  'shortcut-bar.json': (input) => shortcutBar(input),
  'shortcut-card.json': (input) => shortcutCard(input),
  'shortcuts-row.json': (input) => shortcutsRow(input),
  // The keyboard-type devices' names (DESIGN v2.75).
  'device-names.json': (input) => ({ chip: PROFILE_TABS[input.id] ?? input.displayName, group: deviceGroupTitle(input.id) }),
};

test('every view table has a rule here', () => {
  const files = readdirSync(folder).filter((name) => name.endsWith('.json')).sort();
  assert.deepEqual(files, Object.keys(rules).sort());
});

for (const [file, rule] of Object.entries(rules)) {
  const table = JSON.parse(readFileSync(folder + file, 'utf8'));
  test(file, () => {
    assert.ok(table.cases.length > 0);
    for (const { name, input, expected, reason } of table.cases) {
      assert.deepEqual(rule(input), expected, `${file} "${name}" — guards: ${reason}`);
    }
  });
}
