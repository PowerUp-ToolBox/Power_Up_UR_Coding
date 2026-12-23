// The window's pure view rules (#171, DESIGN v2.37): how events change
// what is shown, and the labels it is shown with. No DOM here, so
// `node --test` checks it (ui-tests/). The macOS app's labels are the
// reference (AppStatus.label, the transcript views).

export const BUBBLE_KINDS = ['user', 'assistant', 'tool', 'system', 'error'];

export const STATUS_LABELS = {
  noController: 'No Controller',
  idle: 'Ready',
  listening: 'Listening…',
  thinking: 'Claude is working…',
  speaking: 'Speaking',
};

/** The bubbles the window keeps (the macOS app's limit). */
export const MAX_ENTRIES = 800;

export const IDLE_VOICE = { mode: null, transcribing: false };

export function emptyState() {
  return { entries: [], live: '', status: null, permission: null, voice: IDLE_VOICE, dictated: null };
}

export function fromSnapshot(snapshot) {
  return {
    entries: Array.isArray(snapshot?.entries) ? snapshot.entries.slice(-MAX_ENTRIES) : [],
    live: typeof snapshot?.live === 'string' ? snapshot.live : '',
    status: snapshot?.status ?? null,
    permission: snapshot?.permission ?? null,
    voice: snapshot?.voice ?? IDLE_VOICE,
    dictated: null,
  };
}

/** The state after one `ui-event`; an event of an unknown type changes nothing. */
export function reduce(state, event) {
  switch (event?.type) {
    case 'entry':
      return { ...state, entries: [...state.entries, event.entry].slice(-MAX_ENTRIES) };
    case 'transcript':
      return { ...state, entries: (event.entries ?? []).slice(-MAX_ENTRIES) };
    case 'live':
      return { ...state, live: event.text ?? '' };
    case 'status':
      return { ...state, status: event.status };
    case 'permission':
      return { ...state, permission: event.pending ?? null };
    case 'voice':
      return { ...state, voice: event.voice ?? IDLE_VOICE };
    case 'dictated':
      // The words wait here until the window merges them into the prompt box.
      return { ...state, dictated: event.text ?? '' };
    default:
      return state;
  }
}

export function statusLabel(status) {
  return STATUS_LABELS[status?.status] ?? STATUS_LABELS.noController;
}

/** The kind a bubble is drawn as; an unknown kind is a system note. */
export function bubbleKind(kind) {
  return BUBBLE_KINDS.includes(kind) ? kind : 'system';
}

/** "my-project" for "C:\code\my-project" or "/home/me/my-project". */
export function folderName(path) {
  if (!path) return '';
  const parts = String(path).split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : String(path);
}

/** C's `%.<digits>f`, as the macOS app's String(format:) writes it:
 * the exact binary value rounded, an exact tie to even. (`toFixed` takes
 * the larger of a tie, so 0.03125 would read 0.0313 where printf writes
 * 0.0312.) */
export function printfFixed(value, digits) {
  const rounded = value.toFixed(digits);
  const exact = Math.abs(value).toFixed(100);
  const dot = exact.indexOf('.');
  if (!/^50*$/.test(exact.slice(dot + 1 + digits))) return rounded;
  const kept = digits === 0 ? exact.slice(0, dot) : exact.slice(0, dot + 1 + digits);
  if (Number(kept.slice(-1)) % 2 !== 0) return rounded;
  return (value < 0 || Object.is(value, -0) ? '-' : '') + kept;
}

/** "$0.0123" below a dollar, "$1.00" from a dollar up (ViewLogic.costString). */
export function costString(usd) {
  return `$${printfFixed(usd, usd >= 1 ? 2 : 4)}`;
}

/** "999 tok" below a thousand, "1.2k tok" from a thousand up. */
export function tokenString(tokens) {
  return tokens >= 1000 ? `${printfFixed(tokens / 1000, 1)}k tok` : `${tokens} tok`;
}

/** The cost chip (issue #12, HK-122): dollars when the harness reports
 * them, tokens when only usage is known, null (hidden) when nothing is —
 * never a misleading $0.00. Played from Tests/Fixtures/view/cost-chip.json. */
export function costChip({ reportsCostUSD, totalCostUSD, totalTokens }) {
  if (reportsCostUSD) {
    return { label: costString(totalCostUSD ?? 0), help: 'Total cost of this session so far (CLI estimate)' };
  }
  if (!(totalTokens > 0)) return null;
  return { label: tokenString(totalTokens), help: "Tokens this session — this harness doesn't report dollar cost" };
}

const ACP_AGENT_NAMES = {
  opencode: 'opencode',
  claudeBridge: 'Claude Code (ACP bridge)',
  codexBridge: 'Codex (ACP bridge)',
  custom: 'Custom command',
};

/** The first chip: the control mode, an ACP agent's name, or the remote
 * target (ViewLogic.modeChip). Its tooltip is its label. */
export function modeChip({ controlMode, harnessKind, acpAgent, remoteTargetKind, cmuxWorkspaceRef, appName }) {
  if (controlMode !== 'remote') {
    const label = harnessKind === 'acp' ? `Built-in · ${ACP_AGENT_NAMES[acpAgent] ?? acpAgent}` : 'Built-in';
    return { label, help: label, tint: 'success' };
  }
  let label;
  if (remoteTargetKind === 'cmux') {
    const ref = cmuxWorkspaceRef ?? '';
    const workspace = ref === '' ? '?' : ref.slice(ref.lastIndexOf(':') + 1);
    label = `Remote · cmux ws ${workspace}`;
  } else if (remoteTargetKind === 'app') {
    label = appName ? `Remote · ${appName}` : 'Remote · app';
  } else {
    label = 'Remote · frontmost';
  }
  return { label, help: label, tint: 'violet' };
}

/** The effort chip: max is shown as ultra. */
export function effortChip({ effort }) {
  const label = effort === 'max' ? 'ultra' : effort;
  return { label, help: `Thinking effort: ${label}`, tint: 'amber' };
}

/** The permission-mode chip: a dash in remote mode, where the mode can't
 * be read back; bypassPermissions is red. */
export function permissionChip({ controlMode, permissionMode }) {
  if (controlMode === 'remote') {
    return { label: '—', tint: 'tertiary', help: "Permission mode isn't visible in Remote Control mode" };
  }
  if (permissionMode === 'bypassPermissions') {
    return { label: permissionMode, tint: 'danger', help: 'Permissions: bypassPermissions — Claude auto-approves everything' };
  }
  return { label: permissionMode, tint: 'violet', help: `Permissions: ${permissionMode}` };
}

/** The controller chip's name and tooltip (HK-047). */
export function controllerChip({ controllerName, isConnected, isDualSense, pinnedAwayNote }) {
  const name = controllerName ? controllerName : isConnected ? 'Controller' : 'No controller';
  if (!isConnected) {
    return { name, help: pinnedAwayNote ?? 'No controller connected — see the pairing steps in the sidebar' };
  }
  return { name, help: isDualSense ? `${name} (DualSense)` : name };
}

/** The header chips, in order: project, mode, controller, then (after the
 * status pill) model, effort, permission mode and cost (when reported). */
export function headerChips(status) {
  if (!status) return { lead: [], trail: [] };
  const lead = [];
  if (status.projectDir) {
    lead.push({ id: 'project', label: folderName(status.projectDir), help: status.projectDir, tint: 'secondary' });
  }
  lead.push({
    id: 'mode',
    ...modeChip({
      controlMode: status.controlMode,
      harnessKind: status.harnessKind,
      acpAgent: status.acpAgent,
      remoteTargetKind: status.remoteTargetKind,
      cmuxWorkspaceRef: status.remoteWorkspace ?? null,
      appName: status.remoteApp ?? null,
    }),
  });
  const pad = status.controller ?? {};
  const controller = controllerChip({
    controllerName: pad.name ?? null,
    isConnected: Boolean(pad.connected),
    isDualSense: Boolean(pad.isDualSense),
    pinnedAwayNote: pad.pinnedAwayNote ?? null,
  });
  lead.push({ id: 'controller', label: controller.name, help: controller.help, tint: pad.connected ? 'success' : 'tertiary' });
  const model = status.model || 'default';
  const trail = [
    { id: 'model', label: model, help: `Model: ${model}`, tint: 'secondary' },
    { id: 'effort', ...effortChip({ effort: status.effort }) },
    { id: 'permission', ...permissionChip({ controlMode: status.controlMode, permissionMode: status.permissionMode }) },
  ];
  const cost = costChip({
    reportsCostUSD: Boolean(status.reportsCostUsd),
    totalCostUSD: status.costUsd ?? 0,
    totalTokens: status.totalTokens ?? 0,
  });
  if (cost) trail.push({ id: 'cost', ...cost, tint: 'secondary' });
  return { lead, trail };
}

/** The permission banner's line, button and legend (ViewLogic's banner
 * rules, HK-099). Played from Tests/Fixtures/view/permission-banner.json. */
export function permissionBanner({ name, detail, isDestructive, armed }) {
  const what = detail ? `${name} — ${detail}` : name;
  let text = `The agent wants to: ${what}`;
  if (isDestructive) text = armed ? `DESTRUCTIVE: ${what} — press ✕ again to confirm` : `DESTRUCTIVE: ${what}`;
  return {
    text,
    allow: armed ? 'Confirm' : 'Allow',
    legend: armed ? '✕ confirm  ·  ○ deny' : '✕ allow  ·  ○ deny',
  };
}

/** Somewhere for input to go: a project folder, or remote mode (macOS `canAcceptInput`). */
export function canAcceptInput(status) {
  return Boolean(status?.projectDir) || status?.controlMode === 'remote';
}

/** The mic button: it always stops a running capture; it starts one only
 * when input has somewhere to go and the last one is no longer being
 * transcribed. */
export function micEnabled(status, voice) {
  if (voice?.mode) return true;
  return canAcceptInput(status) && !voice?.transcribing;
}

/** The mic button's tooltip (macOS `MicButton.helpText`, with Ctrl for ⌘). */
export function micHelp(voice, status) {
  const remote = status?.controlMode === 'remote';
  if (voice?.mode === 'draft') {
    return remote
      ? 'Listening… your words will be typed into the remote session. Click again to stop.'
      : 'Listening… your words go to the prompt box. Click again to stop.';
  }
  if (voice?.mode === 'send') return 'Listening… click again to stop.';
  if (voice?.transcribing) return 'Turning what you said into text…';
  const target = remote ? 'the remote session' : 'the prompt box';
  return `Click to dictate into ${target} (Ctrl+D) — no controller needed`;
}

/** The push-to-talk banner above the prompt box, or null when hidden. */
export function voiceBanner(voice, status) {
  if (voice?.mode === 'draft') {
    return status?.controlMode === 'remote'
      ? 'Listening… stop to type the text into the remote session (nothing is sent).'
      : 'Listening… stop to drop the text in the prompt box.';
  }
  if (voice?.mode === 'send') return 'Listening… speak now, stop to send.';
  if (voice?.transcribing) return 'Turning what you said into text…';
  return null;
}

/** The prompt box after dictation: the words go after what is already
 * typed, with one space between (macOS `beginDraftCapture`). */
export function mergeDictation(draft, heard) {
  const words = (heard ?? '').trim();
  if (!words) return draft ?? '';
  if (!draft) return words;
  return /[ \n]$/.test(draft) ? draft + words : `${draft} ${words}`;
}

/** The empty transcript's hint (macOS `emptyTranscriptPrompt`, no pad mapped). */
export function emptyTranscriptPrompt() {
  return 'Click the mic (or press Ctrl+D) to dictate, or type a message below — no controller needed.';
}

/** The in-window shortcuts: macOS's chords with Ctrl for ⌘ (AppState
 * `keyboardCommand`). Alt or the Windows/Super key make a chord not ours,
 * so text-editing combinations pass through. */
export function shortcutFor(event) {
  if (!event?.ctrlKey || event.altKey || event.metaKey) return null;
  const key = (event.key ?? '').toLowerCase();
  if (key === 'd') return event.shiftKey ? 'talkToggle' : 'dictateToggle';
  if (event.shiftKey) return null;
  if (key === 'n') return 'newSession';
  if (key === ',') return 'openSettings';
  if (key === 'enter') return 'sendDraft';
  return null;
}

/** Whether the prompt can be sent: something to send, and a folder to work in. */
export function canSend(text, status) {
  return typeof text === 'string' && text.trim() !== '' && Boolean(status?.projectDir);
}

/** Enter sends unless Shift is held or an input method is composing. */
export function isSendKey(event) {
  return event.key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}

/** A tool line's name and detail ("Edit — src/main.py"), split at the
 * first of " — ", " - ", ": " (macOS `ToolRow`). */
export function toolParts(text) {
  for (const separator of [' — ', ' - ', ': ']) {
    const at = text.indexOf(separator);
    if (at >= 0) {
      const detail = text.slice(at + separator.length);
      return { name: text.slice(0, at), detail: detail === '' ? null : detail };
    }
  }
  return { name: text, detail: null };
}

/** "HH:mm" in local time, as the bubbles show it (Theme.timeString). */
export function timeString(seconds) {
  const date = new Date(seconds * 1000);
  const pad = (n) => String(n).padStart(2, '0');
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

const INLINE = new RegExp(
  [
    '\\\\([\\\\`*_{}\\[\\]()#+\\-.!~])', // 1: an escaped character
    '(`+)([^`]|[^`][\\s\\S]*?[^`])\\2(?!`)', // 2, 3: code
    '\\*\\*(?=\\S)([\\s\\S]*?\\S)\\*\\*', // 4: strong
    '__(?=\\S)([\\s\\S]*?\\S)__(?![\\p{L}\\p{N}])', // 5: strong
    '~~(?=\\S)([\\s\\S]*?\\S)~~', // 6: strikethrough
    '\\*(?=[^\\s*])([\\s\\S]*?[^\\s*])\\*', // 7: emphasis
    '(?<![\\p{L}\\p{N}_])_(?=[^\\s_])([\\s\\S]*?[^\\s_])_(?![\\p{L}\\p{N}_])', // 8: emphasis
    '\\[([^\\]\\n]+)\\]\\(([^()\\s]+)\\)', // 9, 10: a link
  ].join('|'),
  'gu',
);

/** A reply's inline Markdown as runs to draw, whitespace kept (the macOS
 * app's `inlineOnlyPreservingWhitespace`): text, strong, em, code, strike
 * and link. Never markup: the window sets each run as textContent. One
 * level only; a run's own Markdown is shown as typed. */
export function inlineMarkdown(source) {
  const text = String(source ?? '');
  const runs = [];
  const push = (type, value, extra) => {
    if (value === '') return;
    const last = runs[runs.length - 1];
    if (type === 'text' && last?.type === 'text') last.text += value;
    else runs.push({ type, text: value, ...extra });
  };
  let at = 0;
  for (const match of text.matchAll(INLINE)) {
    push('text', text.slice(at, match.index));
    const [, escaped, , code, strong1, strong2, strike, em1, em2, label, href] = match;
    if (escaped !== undefined) push('text', escaped);
    else if (code !== undefined) push('code', code);
    else if (strong1 !== undefined || strong2 !== undefined) push('strong', strong1 ?? strong2);
    else if (strike !== undefined) push('strike', strike);
    else if (em1 !== undefined || em2 !== undefined) push('em', em1 ?? em2);
    else push('link', label, { href });
    at = match.index + match[0].length;
  }
  push('text', text.slice(at));
  return runs;
}
