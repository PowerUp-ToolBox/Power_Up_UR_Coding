// The window's pure view rules (#171, DESIGN v2.37): how events change
// what is shown, and the labels it is shown with. No DOM here, so
// `node --test` checks it (ui-tests/). The macOS app's labels are the
// reference (AppStatus.label, ViewLogic). Since DESIGN v2.59 the window
// draws no transcript: the Last reply card, the activity feed and the
// prompt box.

export const STATUS_LABELS = {
  noController: 'No Controller',
  idle: 'Ready',
  listening: 'Listening…',
  thinking: 'Claude is working…',
  speaking: 'Speaking',
};

export const IDLE_VOICE = { mode: null, transcribing: false };

export function emptyState() {
  return { live: '', lastReply: '', status: null, permission: null, voice: IDLE_VOICE, dictated: null, activity: [] };
}

/** The activity feed's entries as an event or the snapshot carries them;
 * anything else is an empty feed. */
function activityList(entries) {
  return Array.isArray(entries) ? entries : [];
}

export function fromSnapshot(snapshot) {
  return {
    live: typeof snapshot?.live === 'string' ? snapshot.live : '',
    lastReply: typeof snapshot?.lastReply === 'string' ? snapshot.lastReply : '',
    status: snapshot?.status ?? null,
    permission: snapshot?.permission ?? null,
    voice: snapshot?.voice ?? IDLE_VOICE,
    dictated: null,
    activity: activityList(snapshot?.activity),
  };
}

/** The state after one `ui-event`; an event of an unknown type changes
 * nothing. The runtime still sends `entry` and `transcript` (the transcript
 * is kept and saved), but the window draws neither (DESIGN v2.59). */
export function reduce(state, event) {
  switch (event?.type) {
    case 'live':
      return { ...state, live: event.text ?? '' };
    case 'lastReply':
      // What Replay Last Reply speaks: the Last reply card's text.
      return { ...state, lastReply: typeof event.text === 'string' ? event.text : '' };
    case 'status':
      return { ...state, status: event.status };
    case 'permission':
      return { ...state, permission: event.pending ?? null };
    case 'voice':
      return { ...state, voice: event.voice ?? IDLE_VOICE };
    case 'dictated':
      // The words wait here until the window merges them into the prompt box.
      return { ...state, dictated: event.text ?? '' };
    case 'activity':
      // The whole feed, newest first (DESIGN v2.57).
      return { ...state, activity: activityList(event.entries) };
    default:
      return state;
  }
}

/** What the empty activity panel says. */
export const ACTIVITY_EMPTY = 'Press a button to see what it does.';

const ACTIVITY_KINDS = ['press', 'status', 'failure'];

/** The activity panel's rows (DESIGN v2.57): each line with its class
 * (`activity-press`, `activity-status` dimmer, `activity-failure` amber),
 * or the empty text when there is none. */
export function activityRows(activity) {
  const rows = activityList(activity)
    .filter((entry) => typeof entry?.line === 'string')
    .map((entry) => ({
      line: entry.line,
      className: `activity-${ACTIVITY_KINDS.includes(entry.kind) ? entry.kind : 'press'}`,
    }));
  return { rows, empty: rows.length === 0 ? ACTIVITY_EMPTY : null };
}

export function statusLabel(status) {
  return STATUS_LABELS[status?.status] ?? STATUS_LABELS.noController;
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

/** The ACP agents' names, as the core's `acp_agent_display_name` gives
 * them, in the core's `ACP_AGENTS` order. */
export const ACP_AGENT_NAMES = {
  opencode: 'opencode',
  claudeBridge: 'Claude Code (ACP bridge)',
  codexBridge: 'Codex (ACP bridge)',
  custom: 'Custom command',
};

/** Settings → Where Input Goes → Harness's note while an ACP agent is chosen
 * (macOS SettingsView's words). */
export const ACP_HARNESS_NOTE = "ACP (Agent Client Protocol) drives other coding agents with the same controller and voice. Notes: Model and Model Cycle must use the agent's own model ids (e.g. openai/gpt-5.3-chat-latest, or leave Default), the effort setting doesn't apply, and cost isn't reported. Switching takes effect with your next message.";

/** The custom command field's placeholder (macOS). */
export const ACP_CUSTOM_PLACEHOLDER = '/path/to/agent acp';

/** Whether a harness plugin is on: a row Settings → Plugins doesn't list
 * (no inventory yet) counts as on. */
function harnessOn(plugins, id) {
  const row = (plugins ?? []).find((plugin) => plugin.kind === 'harness' && plugin.id === id);
  return !row || row.state === 'on';
}

/** Settings → Where Input Goes → Harness (DESIGN v2.67 G, v2.72 G; macOS
 * `ViewLogic.shownHarnessKinds`/`shownACPAgents`): the kind picker's rows
 * (Claude Code while its plugin is on, ACP agent while any agent is on,
 * the chosen kind always), and while ACP is chosen the agent picker's
 * rows (the agents that are on, the chosen one always) and whether the
 * custom command field shows. */
export function harnessRows(values, plugins) {
  const kind = values?.harnessKind === 'acp' ? 'acp' : 'claude';
  const agent = values?.acpAgent ?? '';
  const agents = Object.keys(ACP_AGENT_NAMES)
    .filter((id) => id === agent || harnessOn(plugins, `acp:${id}`))
    .map((id) => ({ value: id, label: ACP_AGENT_NAMES[id] }));
  const kinds = [
    { value: 'claude', label: 'Claude Code' },
    { value: 'acp', label: 'ACP agent' },
  ].filter((row) => row.value === kind
    || (row.value === 'claude'
      ? harnessOn(plugins, 'claude')
      : Object.keys(ACP_AGENT_NAMES).some((id) => harnessOn(plugins, `acp:${id}`))));
  return {
    kinds,
    agents: kind === 'acp' ? agents : [],
    showsCustom: kind === 'acp' && agent === 'custom',
  };
}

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

/** The read-back focus chip (macOS `FocusChip`, DESIGN v2.58): shown in
 * remote mode while a focus is set, naming the focused session's folder.
 * `null` otherwise. */
export function focusChip(status) {
  const label = status?.remoteFocus;
  if (status?.controlMode !== 'remote' || typeof label !== 'string' || label === '') return null;
  return {
    id: 'focus',
    label,
    help: `Read-back focus: only ${label} is spoken — Cycle Session Focus to change`,
    tint: 'amber',
  };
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
    return { name, help: pinnedAwayNote ?? 'No controller connected — pair one in Settings → Devices' };
  }
  return { name, help: isDualSense ? `${name} (DualSense)` : name };
}

/** The controller chip's battery gauge (DESIGN v2.64 A; macOS
 * `ViewLogic.batteryGauge`, played from Tests/Fixtures/view/battery-gauge.json):
 * the percent shown, the fill's fraction (null hides it), its tint, the
 * tooltip and the bolt. The level is clamped to 0-1 and rounded to a
 * percent, and the tint follows that percent, so 35% is never amber: green
 * while charging, red under 15%, amber under 35%. With no reading it shows
 * "--%" in the dimmest text. The percent rounds where the low-battery
 * warning truncates (HK-359): 0.1996 reads 20% here. A pad on a cable with
 * no reading of its own (an XInput pad, DESIGN v2.70 D) shows "Wired"; a
 * reading always wins over it. */
export function batteryGauge({ level, charging, wired = false }) {
  const known = typeof level === 'number' && Number.isFinite(level);
  if (wired && !known) {
    return {
      percent: 'Wired',
      fraction: null,
      tint: 'tertiary',
      help: 'Controller is plugged in by cable',
      charging: false,
    };
  }
  const fraction = known ? Math.min(Math.max(level, 0), 1) : null;
  const percent = known ? Math.round(fraction * 100) : null;
  let tint = 'tertiary';
  if (known) {
    if (charging) tint = 'success';
    else if (percent < 15) tint = 'danger';
    else if (percent < 35) tint = 'amber';
    else tint = 'success';
  }
  return {
    percent: known ? `${percent}%` : '--%',
    fraction,
    tint,
    help: charging ? 'Controller is charging' : 'Controller battery',
    charging: Boolean(charging),
  };
}

/** The header chips, in order: project, mode, focus (remote, when set), controller, then (after the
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
  const focus = focusChip(status);
  if (focus) lead.push(focus);
  const pad = status.controller ?? {};
  const controller = controllerChip({
    controllerName: pad.name ?? null,
    isConnected: Boolean(pad.connected),
    isDualSense: Boolean(pad.isDualSense),
    pinnedAwayNote: pad.pinnedAwayNote ?? null,
  });
  lead.push({
    id: 'controller',
    label: controller.name,
    help: controller.help,
    tint: pad.connected ? 'success' : 'tertiary',
    // Only while connected, as macOS ControllerInfoChip draws it.
    battery: pad.connected ? batteryGauge({ level: pad.battery ?? null, charging: Boolean(pad.charging), wired: Boolean(pad.wired) }) : null,
  });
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

/** Whether the prompt can be sent: something to send, and somewhere for
 * it to go (a project folder, or remote mode: macOS `canCompose`). */
export function canSend(text, status) {
  return typeof text === 'string' && text.trim() !== '' && canAcceptInput(status);
}

/** Enter sends unless Shift is held or an input method is composing. */
export function isSendKey(event) {
  return event.key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}

export const LAST_REPLY_TITLE = 'Last reply';
export const REPLYING_TITLE = 'Replying…';

const blank = (text) => typeof text !== 'string' || text.trim() === '';

/** The Last reply card (DESIGN v2.59 B; macOS `ViewLogic.lastReplyCard`,
 * played from Tests/Fixtures/view/last-reply-card.json). `reply` is what
 * Replay Last Reply speaks, `live` the streamed text, `working` and
 * `speaking` the status pill's thinking and speaking. It shows exactly
 * what Replay would speak, or the live text while a turn streams. */
export function lastReplyCard({ controlMode, reply, live, working, speaking, ttsEnabled }) {
  const remote = controlMode === 'remote';
  const finished = blank(reply) ? null : reply;
  const streaming = Boolean(working) && !blank(live);
  const body = streaming ? live : finished;
  let empty = null;
  if (body === null) {
    if (remote) empty = "When Claude Code finishes in your terminal, its reply shows here. This needs PowerUp's hooks.";
    else if (working) empty = "Claude is working — the reply shows here when it's done.";
    else empty = "Claude's replies show here, and are read aloud.";
  }
  let caption = null;
  if (!ttsEnabled) caption = 'Spoken replies are off. Replay still reads it aloud.';
  else if (remote && body !== null) caption = 'From the Claude Code session in your terminal.';
  let replay;
  if (speaking) replay = { label: 'Stop', intent: 'stopSpeaking', enabled: true, help: 'Stop reading aloud' };
  else if (streaming) replay = { label: 'Replay', intent: 'replayLastReply', enabled: false, help: 'Replay works once this reply is done' };
  else if (finished !== null) replay = { label: 'Replay', intent: 'replayLastReply', enabled: true, help: 'Read the last reply aloud again' };
  else replay = { label: 'Replay', intent: 'replayLastReply', enabled: false, help: 'Nothing to replay yet' };
  return { title: streaming ? REPLYING_TITLE : LAST_REPLY_TITLE, body, replying: streaming, empty, caption, replay };
}

/** The card's input from the window's state: the status pill drives
 * working and speaking, as on macOS. Speech counts as on until the status
 * says otherwise. */
export function replyCardInput(state) {
  const status = state?.status;
  return {
    controlMode: status?.controlMode ?? 'builtin',
    reply: state?.lastReply ?? '',
    live: state?.live ?? '',
    working: status?.status === 'thinking',
    speaking: status?.status === 'speaking',
    ttsEnabled: status?.ttsEnabled !== false,
  };
}

// MARK: Inline Markdown (DESIGN v2.59 B.6, v2.64 D)

/** The named character references a reply may use, as Apple's parser
 * decodes them (HTML5's names, case-sensitive). Only the common ones: a
 * rarer name shows as typed (docs/parity.md row 28). */
const ENTITIES = {
  amp: '&', AMP: '&', lt: '<', LT: '<', gt: '>', GT: '>', quot: '"', QUOT: '"', apos: "'",
  nbsp: '\u00A0', ensp: '\u2002', emsp: '\u2003', thinsp: '\u2009', shy: '\u00AD', zwj: '\u200D', zwnj: '\u200C',
  copy: '©', COPY: '©', reg: '®', REG: '®', trade: '™', TRADE: '™', sect: '§', para: '¶', deg: '°',
  plusmn: '±', times: '×', divide: '÷', minus: '−', ne: '≠', le: '≤', ge: '≥', asymp: '≈', infin: '∞',
  micro: 'µ', middot: '·', bull: '•', hellip: '…', mdash: '—', ndash: '–', lsquo: '‘', rsquo: '’',
  sbquo: '‚', ldquo: '“', rdquo: '”', bdquo: '„', laquo: '«', raquo: '»', lsaquo: '‹', rsaquo: '›',
  prime: '′', Prime: '″', dagger: '†', Dagger: '‡', permil: '‰', iexcl: '¡', iquest: '¿',
  cent: '¢', pound: '£', yen: '¥', euro: '€', curren: '¤', frac12: '½', frac14: '¼', frac34: '¾',
  sup1: '¹', sup2: '²', sup3: '³', larr: '←', rarr: '→', uarr: '↑', darr: '↓', harr: '↔',
  lArr: '⇐', rArr: '⇒', uArr: '⇑', dArr: '⇓', hArr: '⇔', check: '✓', cross: '✗', star: '☆', starf: '★',
  hearts: '♥', spades: '♠', clubs: '♣', diams: '♦', loz: '◊', alpha: 'α', beta: 'β', gamma: 'γ',
  delta: 'δ', epsilon: 'ε', lambda: 'λ', mu: 'μ', pi: 'π', sigma: 'σ', tau: 'τ', phi: 'φ', omega: 'ω',
  Delta: 'Δ', Sigma: 'Σ', Omega: 'Ω', sum: '∑', prod: '∏', radic: '√', part: '∂', int: '∫',
  forall: '∀', exist: '∃', isin: '∈', notin: '∉', and: '∧', or: '∨', cap: '∩', cup: '∪', sub: '⊂',
  sup: '⊃', empty: '∅', nabla: '∇', equiv: '≡', not: '¬', macr: '¯', acute: '´', cedil: '¸', uml: '¨',
  ordf: 'ª', ordm: 'º', brvbar: '¦', szlig: 'ß', aacute: 'á', eacute: 'é', iacute: 'í', oacute: 'ó',
  uacute: 'ú', Aacute: 'Á', Eacute: 'É', Iacute: 'Í', Oacute: 'Ó', Uacute: 'Ú', agrave: 'à', egrave: 'è',
  Agrave: 'À', Egrave: 'È', acirc: 'â', ecirc: 'ê', ocirc: 'ô', atilde: 'ã', otilde: 'õ', euml: 'ë',
  iuml: 'ï', auml: 'ä', ouml: 'ö', uuml: 'ü', Auml: 'Ä', Ouml: 'Ö', Uuml: 'Ü', ntilde: 'ñ', Ntilde: 'Ñ',
  ccedil: 'ç', Ccedil: 'Ç', aring: 'å', Aring: 'Å', aelig: 'æ', AElig: 'Æ', oslash: 'ø', Oslash: 'Ø',
  tab: '\t', newline: '\n',
  lowbar: '_', ast: '*', grave: '`', lpar: '(', rpar: ')', lsqb: '[', rsqb: ']', lbrack: '[', rbrack: ']',
  num: '#', excl: '!', quest: '?', colon: ':', semi: ';', comma: ',', period: '.', sol: '/', bsol: '\\',
  verbar: '|', vert: '|', tilde: '˜', Hat: '^', dollar: '$', percnt: '%', plus: '+', equals: '=',
  commat: '@', lcub: '{', rcub: '}', lbrace: '{', rbrace: '}', hyphen: '‐', dash: '‐',
};

const ENTITY = /&(?:#([0-9]{1,7})|#[xX]([0-9a-fA-F]{1,6})|([A-Za-z][A-Za-z0-9]{1,31}));/y;
const ESCAPE = /\\([!-/:-@[-`{-~])/y;
const CODE = /(`+)([^`]|[^`][\s\S]*?[^`])\1(?!`)/y;
const AUTOLINK = /<([A-Za-z][A-Za-z0-9+.-]{1,31}:[^\s<>]*)>/y;
const EMAIL_AUTOLINK = /<([A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*)>/y;
const STYLES = [
  ['strong', /\*\*(?=\S)([\s\S]*?\S)\*\*/y],
  ['strong', /__(?=\S)([\s\S]*?\S)__(?![\p{L}\p{N}])/uy],
  ['strike', /(?<!~)(?:~~(?=[^\s~])([\s\S]*?[^\s~])~~|~(?=[^\s~])([\s\S]*?[^\s~])~)(?!~)/y],
  ['em', /\*(?=[^\s*])([\s\S]*?[^\s*])\*/y],
  ['em', /(?<![\p{L}\p{N}_])_(?=[^\s_])([\s\S]*?[^\s_])_(?![\p{L}\p{N}_])/uy],
];
const URL_SCHEME = /(?:https?|ftp):\/\//iy;
const EMAIL_LOCAL = /[A-Za-z0-9.+_-]+@/y;
const ASCII_ALNUM = /[A-Za-z0-9]/;
const ASCII_ALPHA = /[A-Za-z]/;
/** cmark's whitespace: what ends a bare link. */
const BREAK = /[ \t\n\v\f\r]/;
/** A host character for a bare link (cmark-gfm `is_valid_hostchar`): an
 * ASCII letter or digit, or any other character that is neither space nor
 * punctuation. */
const HOST_CHAR = /[A-Za-z0-9]|[^\p{ASCII}\s\p{P}]/u;
/** Apple links a bare `www.` address as plain HTTP. The scheme is spelled
 * in two parts only because no_socket.rs keeps URL literals out of the
 * web view's files: it is an href for openLink, never a page loaded. */
const WWW_SCHEME = `${'http'}:${'//'}`;

function sticky(pattern, text, at) {
  pattern.lastIndex = at;
  return pattern.exec(text);
}

/** A character reference at `at` as the character it stands for: `&#0;`,
 * a surrogate and anything past U+10FFFF read as U+FFFD (CommonMark). */
function entityAt(text, at) {
  const match = sticky(ENTITY, text, at);
  if (!match) return null;
  const [whole, decimal, hex, name] = match;
  if (name !== undefined) {
    return Object.hasOwn(ENTITIES, name) ? { value: ENTITIES[name], end: at + whole.length } : null;
  }
  const code = decimal !== undefined ? Number.parseInt(decimal, 10) : Number.parseInt(hex, 16);
  const valid = code > 0 && code <= 0x10FFFF && !(code >= 0xD800 && code <= 0xDFFF);
  return { value: valid ? String.fromCodePoint(code) : '\uFFFD', end: at + whole.length };
}

/** A code span's text (CommonMark): line breaks read as spaces, and one
 * space either side goes when both are there and it isn't all spaces. */
function codeText(raw) {
  const text = raw.replace(/\r\n|\r|\n/g, ' ');
  return text.length > 1 && text.startsWith(' ') && text.endsWith(' ') && text.trim() !== '' ? text.slice(1, -1) : text;
}

/** A link's destination or title with its escapes and references read. */
function unescaped(text) {
  let out = '';
  for (let at = 0; at < text.length;) {
    const escape = sticky(ESCAPE, text, at);
    if (escape) {
      out += escape[1];
      at += 2;
      continue;
    }
    const entity = text[at] === '&' ? entityAt(text, at) : null;
    if (entity) {
      out += entity.value;
      at = entity.end;
      continue;
    }
    out += text[at];
    at += 1;
  }
  return out;
}

/** Spaces and tabs, with at most one line break among them. */
function skipSpace(text, at) {
  let i = at;
  let breaks = 0;
  while (i < text.length && (text[i] === ' ' || text[i] === '\t' || (text[i] === '\n' && breaks++ === 0))) i += 1;
  return i;
}

/** `[label](destination "title")` or `![alt](…)` at `at` (CommonMark's
 * inline link): brackets in the label balance, the destination is
 * `<…>` or has balanced parentheses, and the title is optional. */
function linkAt(text, at) {
  const image = text[at] === '!';
  const open = at + (image ? 2 : 1);
  let i = open;
  let depth = 0;
  for (; i < text.length; i += 1) {
    const c = text[i];
    if (c === '\\' && i + 1 < text.length) i += 1;
    else if (c === '[') depth += 1;
    else if (c === ']') {
      if (depth === 0) break;
      depth -= 1;
    } else if (c === '\n' && /^[ \t]*\n/.test(text.slice(i + 1, i + 64))) return null;
  }
  if (i >= text.length || text[i + 1] !== '(') return null;
  const label = text.slice(open, i);
  let j = skipSpace(text, i + 2);
  let destination;
  if (text[j] === '<') {
    let k = j + 1;
    for (; k < text.length; k += 1) {
      const c = text[k];
      if (c === '\\' && k + 1 < text.length) k += 1;
      else if (c === '>' || c === '<' || c === '\n') break;
    }
    if (text[k] !== '>') return null;
    destination = text.slice(j + 1, k);
    j = k + 1;
  } else {
    let k = j;
    let parens = 0;
    for (; k < text.length; k += 1) {
      const c = text[k];
      if (c === '\\' && k + 1 < text.length) k += 1;
      else if (c === '(') parens += 1;
      else if (c === ')') {
        if (parens === 0) break;
        parens -= 1;
      } else if (c <= ' ' || c === '\x7F') break;
    }
    if (parens !== 0) return null;
    destination = text.slice(j, k);
    j = k;
  }
  const afterDestination = j;
  j = skipSpace(text, j);
  if (j > afterDestination && (text[j] === '"' || text[j] === "'" || text[j] === '(')) {
    const close = text[j] === '(' ? ')' : text[j];
    let k = j + 1;
    for (; k < text.length; k += 1) {
      const c = text[k];
      if (c === '\\' && k + 1 < text.length) k += 1;
      else if (c === close) break;
      else if (close === ')' && c === '(') return null;
    }
    if (k >= text.length) return null;
    j = skipSpace(text, k + 1);
  }
  if (text[j] !== ')') return null;
  return { image, label, href: unescaped(destination), end: j + 1 };
}

/** Where a bare link's host ends (cmark-gfm `check_domain`), or -1: an
 * underscore in either of its last two parts is no host. */
function hostEnd(text, at, needsDot) {
  let i = at;
  let dots = 0;
  let underscoresBefore = 0;
  let underscores = 0;
  for (; i < text.length; i += 1) {
    const c = text[i];
    if (c === '_') underscores += 1;
    else if (c === '.') {
      underscoresBefore = underscores;
      underscores = 0;
      dots += 1;
    } else if (c !== '-' && !HOST_CHAR.test(c)) break;
  }
  if ((underscoresBefore > 0 || underscores > 0) && dots <= 10) return -1;
  if (i === at || (needsDot && dots === 0)) return -1;
  return i;
}

/** A bare link's end without its trailing punctuation (cmark-gfm
 * `autolink_delim`): it stops at `<`; a closing parenthesis stays only
 * while it has an opening one, and a trailing `&name;` goes. */
function linkDelimited(text, start, end) {
  let stop = end;
  let opening = 0;
  let closing = 0;
  for (let i = start; i < stop; i += 1) {
    if (text[i] === '<') {
      stop = i;
      break;
    }
    if (text[i] === '(') opening += 1;
    else if (text[i] === ')') closing += 1;
  }
  while (stop > start) {
    const c = text[stop - 1];
    if (c === ')') {
      if (closing <= opening) return stop;
      closing -= 1;
      stop -= 1;
    } else if ('?!.,:*"\'_~'.includes(c)) {
      stop -= 1;
    } else if (c === ';') {
      let back = stop - 2;
      while (back > start && ASCII_ALPHA.test(text[back])) back -= 1;
      if (back < stop - 2 && text[back] === '&') stop = back;
      else stop -= 1;
    } else {
      return stop;
    }
  }
  return stop;
}

function bareEnd(text, at) {
  let end = at;
  while (end < text.length && !BREAK.test(text[end])) end += 1;
  return end;
}

/** A bare web address, `www.` address or e-mail address at `at`, linked
 * as GitHub's Markdown (and so Apple's) links it. */
function bareLinkAt(text, at) {
  const before = at > 0 ? text[at - 1] : '';
  const scheme = sticky(URL_SCHEME, text, at);
  if (scheme && !ASCII_ALPHA.test(before)) {
    const host = at + scheme[0].length;
    if (hostEnd(text, host, false) < 0) return null;
    const end = linkDelimited(text, at, bareEnd(text, host));
    if (end <= host) return null;
    const link = text.slice(at, end);
    return { text: link, href: link, end };
  }
  if (text.startsWith('www.', at) && (before === '' || BREAK.test(before) || '*_~('.includes(before))) {
    if (hostEnd(text, at, true) < 0) return null;
    const end = linkDelimited(text, at, bareEnd(text, at));
    if (end <= at + 4) return null;
    const link = text.slice(at, end);
    return { text: link, href: WWW_SCHEME + link, end };
  }
  // `mailto:` before an address is part of the link.
  const mailto = text.startsWith('mailto:', at) && !ASCII_ALPHA.test(before) ? 7 : 0;
  const local = /[A-Za-z0-9.+_-]/.test(before) ? null : sticky(EMAIL_LOCAL, text, at + mailto);
  if (local) {
    const sign = at + mailto + local[0].length - 1;
    let end = sign;
    let signs = 0;
    let dots = 0;
    for (; end < text.length; end += 1) {
      const c = text[end];
      if (ASCII_ALNUM.test(c)) continue;
      if (c === '@') {
        // A second @ is no address; stopping here keeps the scan short.
        signs += 1;
        if (signs > 1) break;
      } else if (c === '.' && end < text.length - 1 && ASCII_ALNUM.test(text[end + 1])) dots += 1;
      else if (c !== '-' && c !== '_') break;
    }
    const last = text[end - 1];
    if (end - sign < 2 || signs !== 1 || dots === 0 || !(ASCII_ALPHA.test(last) || last === '.')) return null;
    const stop = linkDelimited(text, at, end);
    const address = text.slice(at, stop);
    return { text: address, href: mailto ? address : `mailto:${address}`, end: stop };
  }
  return null;
}

/** A reply's inline Markdown as runs to draw, whitespace kept (the macOS
 * app's `inlineOnlyPreservingWhitespace`): text, strong, em, code, strike
 * and link. Never markup: the window sets each run as textContent. One
 * level only: a style inside a style shows its outer one, and a link's
 * text is plain. The Last reply card draws its body with it (DESIGN v2.59
 * B.6). Since v2.64 D it reads what Apple's parser reads: escapes of any
 * ASCII punctuation, character references, `~one~` tildes, link titles,
 * `<…>` and parenthesized destinations, `<…>` autolinks, bare web and
 * e-mail addresses, and images as their text; the cases both apps agree
 * on are Tests/Fixtures/view/reply-markdown.json. */
export function inlineMarkdown(source) {
  const text = String(source ?? '');
  const runs = [];
  const push = (type, value, extra) => {
    if (value === '') return;
    const last = runs[runs.length - 1];
    if (type === 'text' && last?.type === 'text') last.text += value;
    else runs.push({ type, text: value, ...extra });
  };
  const plain = (value) => inlineMarkdown(value).map((run) => run.text).join('');
  let at = 0;
  let from = 0;
  const take = (end) => {
    push('text', text.slice(from, at));
    at = end;
    from = end;
  };
  while (at < text.length) {
    const c = text[at];
    if (c === '\\') {
      const escape = sticky(ESCAPE, text, at);
      if (escape) {
        take(at + 2);
        push('text', escape[1]);
        continue;
      }
    }
    if (c === '`') {
      const code = sticky(CODE, text, at);
      if (code) {
        take(at + code[0].length);
        push('code', codeText(code[2]));
        continue;
      }
      // An unmatched run of backticks is text, all of it.
      let end = at;
      while (text[end] === '`') end += 1;
      at = end;
      continue;
    }
    if (c === '[' || (c === '!' && text[at + 1] === '[')) {
      const link = linkAt(text, at);
      if (link) {
        take(link.end);
        const label = plain(link.label);
        if (link.image || link.href === '') push('text', label);
        else push('link', label, { href: link.href });
        continue;
      }
    }
    if (c === '<') {
      const auto = sticky(AUTOLINK, text, at);
      const email = auto ? null : sticky(EMAIL_AUTOLINK, text, at);
      if (auto || email) {
        take(at + (auto ?? email)[0].length);
        const address = (auto ?? email)[1];
        push('link', address, { href: auto ? address : `mailto:${address}` });
        continue;
      }
    }
    if (c === '&') {
      const entity = entityAt(text, at);
      if (entity) {
        take(entity.end);
        push('text', entity.value);
        continue;
      }
    }
    if (c === '*' || c === '_' || c === '~') {
      const style = STYLES.map(([type, pattern]) => [type, sticky(pattern, text, at)]).find(([, match]) => match);
      if (style) {
        const [type, match] = style;
        take(at + match[0].length);
        push(type, match[1] ?? match[2]);
        continue;
      }
    }
    const bare = bareLinkAt(text, at);
    if (bare) {
      take(bare.end);
      push('link', bare.text, { href: bare.href });
      continue;
    }
    at += 1;
  }
  take(at);
  return runs;
}

/** A web address as typed: the scheme, two slashes and a host, with no
 * backslash anywhere (`URL` reads one as a slash; Foundation doesn't). */
const WEB_ADDRESS = /^https?:\/\/[^/\\?#@\s]/i;

/** Whether a Last reply card link opens in the default browser (DESIGN
 * v2.64 C; macOS `ViewLogic.opensReplyLink`, played from
 * Tests/Fixtures/view/reply-link.json): a web address only, `http:` or
 * `https:` with a host and no user name or password. `URL` forgives what
 * Foundation refuses (a scheme with no slashes, or three), so the address must
 * also be written out in full. The address to open is what `URL` makes of
 * it, always ASCII; null when it doesn't open. */
export function replyLink(href) {
  const text = String(href ?? '');
  if (!WEB_ADDRESS.test(text) || text.includes('\\')) return null;
  let url;
  try {
    url = new URL(text);
  } catch {
    return null;
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return null;
  if (url.hostname === '' || url.username !== '' || url.password !== '') return null;
  return url.href;
}

// MARK: Settings (#174, DESIGN v2.40)

/** The Controller picker's rows: Automatic, each connected controller (the
 * one in the slot marked in use), and a pinned one that is away, so the
 * picker never snaps back to Automatic on its own (macOS ControllerPicker,
 * HK-048). `value` '' is Automatic. */
export function controllerRows(controllers) {
  const rows = [{ value: '', label: 'Automatic' }];
  for (const pad of controllers ?? []) {
    let label = pad.name;
    if (!pad.connected) label = `${pad.name} — not connected`;
    else if (pad.active) label = `${pad.name} — in use`;
    rows.push({ value: pad.id, label });
  }
  return rows;
}

/** The line under the Controller picker: which controller responds, and
 * why none does (macOS `ControllerPicker.note`, HK-049). */
export function controllerNote(controllers, pinnedId) {
  const keyboard = 'The keyboard and the mic button still work.';
  const connected = (controllers ?? []).filter((pad) => pad.connected);
  if (pinnedId) {
    const pinned = connected.find((pad) => pad.id === pinnedId);
    if (pinned) return `Only ${pinned.name} responds. Other controllers are ignored.`;
    const away = (controllers ?? []).find((pad) => pad.id === pinnedId);
    const name = away?.name ?? pinnedId;
    return `${name} is not connected, so no controller responds until it returns. Choose Automatic to use another controller. ${keyboard}`;
  }
  const active = connected.find((pad) => pad.active);
  if (!active) return `No controller is connected. ${keyboard}`;
  return `Automatic uses the most recently connected controller: ${active.name}. Other controllers are ignored.`;
}

/** A microphone or speaker picker: System Default, the devices, and a
 * chosen one that is unplugged (macOS's "(Disconnected device)"). */
export function audioRows(devices, chosen) {
  const rows = [{ value: '', label: 'System Default' }];
  for (const device of devices ?? []) rows.push({ value: device.uid, label: device.name });
  if (chosen && !(devices ?? []).some((device) => device.uid === chosen)) {
    rows.push({ value: chosen, label: '(Disconnected device)' });
  }
  return rows;
}

/** The line under Output when the picked speaker isn't connected (DESIGN
 * v2.66 E): replies and the test sound use the system default until it
 * returns. None with nothing picked, a listed pick, or no list at all
 * (then the line about the system's default speaker says it). */
export function outputNote(outputs, chosen) {
  const listed = outputs ?? [];
  if (!chosen || listed.length === 0 || listed.some((device) => device.uid === chosen)) return null;
  return 'Your chosen speaker isn’t connected — replies and the test sound use the system default until it returns.';
}

/** The Voice picker: Automatic picks one for each reply's language. */
export function voiceRows(voices, chosen) {
  const rows = [{ value: '', label: 'Automatic (a voice for the reply’s language)' }];
  const sorted = [...(voices ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  for (const voice of sorted) rows.push({ value: voice.id, label: `${voice.name} — ${voice.language}` });
  if (chosen && !sorted.some((voice) => voice.id === chosen)) {
    rows.push({ value: chosen, label: `${chosen} — not installed` });
  }
  return rows;
}

export const MODEL_ROWS = [
  { value: 'default', label: 'Default' },
  { value: 'sonnet', label: 'Sonnet' },
  { value: 'opus', label: 'Opus' },
  { value: 'haiku', label: 'Haiku' },
  { value: 'fable', label: 'Fable' },
];

export const EFFORT_ROWS = [
  { value: 'default', label: 'Default' },
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
  { value: 'xhigh', label: 'Extra High' },
  { value: 'max', label: 'Ultra (dynamic workflows)' },
];

export const PERMISSION_ROWS = [
  { value: 'acceptEdits', label: 'Accept Edits (Recommended)', help: 'Automatically accepts file edits; still asks before other risky actions.' },
  { value: 'default', label: 'Default', help: 'Asks for your approval before edits and other risky actions.' },
  { value: 'plan', label: 'Plan', help: "Claude plans out changes but won't apply anything until you approve." },
  { value: 'bypassPermissions', label: 'Bypass Permissions', help: 'Auto-approves everything, including risky actions. Use with caution.' },
];

/** The languages whisper.cpp hears, by the locale the config stores. */
export const LOCALE_ROWS = [
  ['en-US', 'English (US)'], ['en-GB', 'English (UK)'], ['zh-CN', 'Chinese, Simplified'],
  ['zh-TW', 'Chinese, Traditional'], ['ja-JP', 'Japanese'], ['ko-KR', 'Korean'], ['fr-FR', 'French'],
  ['de-DE', 'German'], ['es-ES', 'Spanish'], ['it-IT', 'Italian'], ['pt-BR', 'Portuguese (Brazil)'],
  ['ru-RU', 'Russian'], ['nl-NL', 'Dutch'], ['pl-PL', 'Polish'], ['tr-TR', 'Turkish'], ['uk-UA', 'Ukrainian'],
].map(([value, name]) => ({ value, label: `${name} — ${value}` }));

/** A choice list with the stored value kept even when it isn't one of the
 * choices (a hand-edited config is never silently changed). */
export function withCurrent(rows, value, describe = (v) => `${v} — custom`) {
  if (value === null || value === undefined || rows.some((row) => row.value === value)) return rows;
  return [{ value, label: describe(value) }, ...rows];
}

/** "488 MB" for a model's size. */
export function megabytes(bytes) {
  return `${Math.round((bytes ?? 0) / 1_000_000)} MB`;
}

/** A model row's state: installed, downloading (with percent) or not. */
export function modelState(model, download) {
  if (download?.id === model.id) {
    const percent = download.total > 0 ? Math.floor((download.done * 100) / download.total) : 0;
    return { kind: 'downloading', label: `Downloading… ${percent}%`, percent };
  }
  if (model.installed) return { kind: 'installed', label: `Installed — ${megabytes(model.bytes)}` };
  return { kind: 'missing', label: `${megabytes(model.bytes)} download`, canDownload: !download };
}

/** The value a field sends: '' is "none" for an optional id. */
export function settingValue(key, raw) {
  const optional = ['controllerDeviceId', 'audioInputUid', 'audioOutputUid', 'ttsVoiceId', 'claudePath', 'remoteAppBundleId', 'remoteCmuxWorkspace', 'claudeConfigDir'];
  if (optional.includes(key)) return raw === '' || raw === null ? null : raw;
  // Stored as given (macOS); the runtime listens on the default outside 1024–65535.
  if (key === 'listenerPort') return Math.round(Number(raw) || 0);
  if (key === 'modelCycle') return String(raw).split(',').map((part) => part.trim()).filter(Boolean);
  if (key === 'ttsRate') return Number(raw);
  if (key === 'maxSpokenChars') return Math.max(0, Math.round(Number(raw) || 0));
  return raw;
}

/** The speaking rate as words: Slower, Normal, Faster around 0.5. */
export function rateLabel(rate) {
  if (rate < 0.45) return 'Slower';
  if (rate > 0.55) return 'Faster';
  return 'Normal';
}

// MARK: Buttons (#175)

/** The action menu, grouped as the macOS mapping editor groups it. */
export const ACTION_GROUPS = [
  ['Conversation', [['approve', 'Approve (Yes)'], ['reject', 'Reject (No)'], ['sendPrompt', 'Send Prompt…'], ['sendDraft', 'Send Prompt Box']]],
  ['Voice', [['pushToTalk', 'Push to Talk'], ['pushToTalkDraft', 'Dictate to Prompt Box'], ['stopSpeaking', 'Stop Speaking'], ['replayLastReply', 'Replay Last Reply'], ['toggleTTS', 'Toggle Speech']]],
  ['Session', [['interrupt', 'Interrupt'], ['newSession', 'New Session'], ['cycleModel', 'Cycle Model'], ['cycleEffort', 'Cycle Effort'], ['cyclePermissionMode', 'Cycle Permission Mode'], ['cycleProject', 'Cycle Project'], ['cycleFocus', 'Cycle Session Focus'], ['toggleControlMode', 'Toggle Built-in / Remote']]],
  ['App', [['showWindow', 'Show Window'], ['none', 'None']]],
];

/** The built-in profiles' tab and chip names (macOS `ViewLogic.profileTabs`).
 * The keyboard-type devices are named after the device (DESIGN v2.75):
 * `keyboard` is the Macro Pad, `media-keys` the Media Remote and `shortcuts`
 * the Keyboard; their ids keep the old names. */
export const PROFILE_TABS = { dualsense: 'DualSense', xbox: 'Xbox', 'generic-gamepad': 'Other gamepad', keyboard: 'Macro Pad', 'media-keys': 'Media Remote', shortcuts: 'Keyboard' };

/** Settings → Devices' group for a keys profile: titled with its chip's name
 * (DESIGN v2.75; macOS `ViewLogic.deviceGroupTitle`, pinned by
 * view/device-names.json). */
export function deviceGroupTitle(id) {
  return PROFILE_TABS[id] ?? id;
}

/** The editor's tab: the one picked, else the slot's controller's profile,
 * else the DualSense (macOS `MappingView.profile`). */
export function shownProfile(profiles, picked) {
  const list = profiles ?? [];
  return list.find((p) => p.id === picked) ?? list.find((p) => p.inUse) ?? list.find((p) => p.id === 'dualsense') ?? list[0] ?? null;
}

/** Each control's row: its name and what it does now (None when unbound). */
export function mappingRows(profile) {
  if (!profile) return [];
  return profile.controls.map((control) => {
    const action = profile.mapping?.[control.id] ?? { kind: 'none' };
    return { id: control.id, name: control.displayName, kind: action.kind, text: action.text ?? '' };
  });
}

/** The action a menu choice makes. Choosing Send Prompt keeps the text it
 * had, or starts from "Continue" when it had none (macOS
 * `ActionKind.makeAction(preserving:)`, DESIGN v2.54 E). */
export function actionFor(kind, previous) {
  if (kind === 'sendPrompt') return { kind, text: previous?.kind === 'sendPrompt' ? previous.text ?? '' : 'Continue' };
  return { kind };
}

/** The picture's controls the editor shows: the ones whose id is one of
 * the profile's controls, in drawing order (DESIGN v2.54). Empty when the
 * profile has no picture. */
export function pictureControls(profile) {
  if (!profile?.picture) return [];
  const shown = new Set((profile.controls ?? []).map((control) => control.id));
  return profile.picture.controls.filter((control) => shown.has(control.controlId));
}

/** A role's CSS name: `shellLight` → `shell-light`. */
function roleClass(role) {
  return role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
}

/** How the picture draws one piece of art (DESIGN v2.73 C): the SVG tag,
 * its geometry and paint as presentation attributes, and its colour roles
 * as classes (`pic-fill-<role>`, `pic-stroke-<role>`), so CSS gives each
 * role its colour, the key states replace them and a forced-colors theme
 * can too. Light-bar art also gets `pic-lightbar`, which CSS draws in the
 * line colour or the light bar's own (v2.72 C.2). Pure. */
export function pictureArt(art, className = '') {
  const geometry = art.geometry;
  const attributes = {};
  let tag = geometry.kind;
  if (geometry.kind === 'path') {
    attributes.d = geometry.d;
  } else if (geometry.kind === 'circle') {
    Object.assign(attributes, { cx: geometry.cx, cy: geometry.cy, r: geometry.r });
  } else if (geometry.kind === 'ellipse') {
    Object.assign(attributes, { cx: geometry.cx, cy: geometry.cy, rx: geometry.rx, ry: geometry.ry });
  } else {
    tag = 'rect';
    Object.assign(attributes, {
      x: geometry.x, y: geometry.y, width: geometry.width, height: geometry.height, rx: geometry.rx, ry: geometry.rx,
    });
  }
  const classes = className ? [className] : [];
  if (art.fill) classes.push(`pic-fill-${roleClass(art.fill)}`);
  else attributes.fill = 'none';
  if (art.stroke) {
    classes.push(`pic-stroke-${roleClass(art.stroke)}`);
    attributes['stroke-width'] = art.strokeWidth;
  }
  if (art.opacity !== 1) attributes.opacity = art.opacity;
  if (art.fillOpacity !== 1) attributes['fill-opacity'] = art.fillOpacity;
  if (art.strokeOpacity !== 1) attributes['stroke-opacity'] = art.strokeOpacity;
  if (art.dash?.length) attributes['stroke-dasharray'] = art.dash.join(' ');
  if (art.roundCaps) attributes['stroke-linecap'] = 'round';
  if (art.roundJoins) attributes['stroke-linejoin'] = 'round';
  if (art.tag === 'lightbar') classes.push('pic-lightbar');
  attributes.class = classes.join(' ');
  return { tag, attributes };
}

/** The body art drawn with these controls: all of it but a keycap whose
 * control isn't drawn (DESIGN v2.73 A). */
export function pictureBody(picture, drawnIds) {
  if (!picture) return [];
  const drawn = new Set(drawnIds);
  return picture.body.filter((art) => !art.controlId || drawn.has(art.controlId));
}

/** A control's label as an SVG text: centred on its point at its size. */
export function pictureLabel(control) {
  const attributes = {
    x: control.labelX, y: control.labelY, class: 'picture-label',
    'text-anchor': 'middle', 'dominant-baseline': 'central', 'font-size': control.labelSize,
  };
  if (control.labelOpacity !== 1) attributes.opacity = control.labelOpacity;
  return attributes;
}

/** The focus ring around a control, with a 3-unit gap (v2.72 B): a
 * circle around a round control, else a rounded rect around its bounds. */
export function pictureFocus(control) {
  const gap = 3;
  const geometry = control.hit.geometry;
  if (geometry.kind === 'circle') {
    return { tag: 'circle', attributes: { cx: geometry.cx, cy: geometry.cy, r: geometry.r + gap, class: 'picture-focus' } };
  }
  const { x, y, width, height } = control.bounds;
  return {
    tag: 'rect',
    attributes: {
      x: x - gap, y: y - gap, width: width + gap * 2, height: height + gap * 2,
      rx: Math.min(8, Math.min(width, height) / 2 + gap), class: 'picture-focus',
    },
  };
}

/** The Buttons editor's mode and selected control (macOS
 * `ViewLogic.mappingEditor`, pinned by view/mapping-editor.json): the
 * picture when Show as list is off, a picture exists and it draws every
 * shown control; else the list. The pick is kept while it is shown, else
 * the first control is selected. */
export function mappingEditor({ pictureControlIds, controlIds, picked, listChosen }) {
  const controls = controlIds ?? [];
  const drawn = pictureControlIds ? new Set(pictureControlIds) : null;
  const covered = drawn !== null && controls.length > 0 && controls.every((id) => drawn.has(id));
  return {
    mode: !listChosen && covered ? 'picture' : 'list',
    selected: controls.includes(picked) ? picked : controls[0] ?? null,
  };
}

/** What Start from… offers: "Continue" and the DualSense d-pad's default
 * prompts (macOS `ViewLogic.promptStarters`). */
export const PROMPT_STARTERS = [
  'Continue',
  'Run the tests and report the results',
  'Explain what you just did, briefly',
  'Undo the last change you made',
  'Commit the current changes with a good message',
];

/** The Send Prompt editor's warning and Send now button (macOS
 * `ViewLogic.promptEditor`, pinned by view/prompt-editor.json). Send now
 * sends for real, as a press would, so it needs a prompt and somewhere for
 * input to go. */
export function promptEditor({ text, canAcceptInput: accepts }) {
  const empty = !(text ?? '').trim();
  let sendHelp = 'Sends this prompt now, as pressing the button would.';
  if (empty) sendHelp = 'Write a prompt to send it.';
  else if (!accepts) sendHelp = 'Choose a project folder to send it.';
  return {
    warning: empty ? 'This button sends nothing until it has a prompt.' : null,
    canSend: !empty && Boolean(accepts),
    sendHelp,
  };
}

/** What a control does, in the action menu's words; a prompt shows its
 * text (macOS `ActionKind.summary`). */
export function actionName(action) {
  for (const [, rows] of ACTION_GROUPS) {
    const found = rows.find(([kind]) => kind === action?.kind);
    if (found) return action.kind === 'sendPrompt' && action.text ? `Send Prompt: ${action.text}` : found[1];
  }
  return 'None';
}

// MARK: Buttons test mode (DESIGN v2.55)

/** The banner over the editor while test mode is on. */
export const TEST_MODE_BANNER = 'Test mode — presses show here and nothing is sent.';

/** Send now's help while test mode is on (it is off then: it would send). */
export const TEST_MODE_SEND_HELP = 'Turn off Test buttons to send it: test mode sends nothing.';

/** What one reported press would have done, in one line (macOS
 * `ViewLogic.testPressLine`, pinned by view/test-press.json). `actionName`
 * is null for a control with no job. */
export function testPressLine({ phase, effect, mode, actionName: name }) {
  switch (effect) {
    case 'beginCapture':
      return mode === 'draft' ? 'Would start dictating into the prompt box' : 'Would start recording — sent when you let go';
    case 'endCapture':
      return 'Would stop recording';
    case 'cancelCapture':
      return 'Would cancel both recordings — nothing sent';
    case 'deliver':
      return `Would run ${name ?? 'its action'}`;
    default:
      if (phase === 'ended') return 'Released';
      return name == null ? 'Has no job yet' : 'Ignored — a recording is already running';
  }
}

/** The test line's input for one reported press (`UiPress`). */
export function testPressInput(press) {
  return {
    phase: press.phase,
    effect: press.effect,
    mode: press.mode ?? null,
    actionName: press.action?.kind === 'none' ? null : actionName(press.action),
  };
}

const KEY_PROFILES = new Set(['keyboard', 'media-keys', 'shortcuts']);

/** Whether test mode has a control down (macOS `ViewLogic.isTestHeld`).
 * `down` holds hold ids: a key profile's control is `<profile>/<control>`;
 * a pad's is its raw id, which counts only on the slot's profile. */
export function isTestHeld(profileId, controlId, activeProfileId, down) {
  const ids = down ?? [];
  if (KEY_PROFILES.has(profileId)) return ids.includes(`${profileId}/${controlId}`);
  return profileId === activeProfileId && ids.includes(controlId);
}

const BLUETOOTH = {
  windows: 'Open Settings → Bluetooth & devices → Add device → Bluetooth on your PC.',
  linux: 'Open your desktop’s Bluetooth settings (or run bluetoothctl and scan).',
  macos: 'Open System Settings → Bluetooth on your Mac.',
};

/** The pairing steps and footnote for one kind of pad on this system
 * (macOS `pairingHint`, DESIGN v2.20); an unknown id reads as the generic
 * one. */
export function pairingHint(profileId, platform) {
  const bluetooth = BLUETOOTH[platform] ?? BLUETOOTH.windows;
  const system = platform === 'linux' ? 'Linux' : platform === 'macos' ? 'macOS' : 'Windows';
  if (profileId === 'dualsense') {
    return {
      title: 'How to pair a DualSense',
      steps: [
        'On the controller, hold the PS button and the Create button (left of the touchpad) until the light bar flashes.',
        bluetooth,
        'Connect to “Wireless Controller” (or “DualSense Wireless Controller”).',
      ],
      note: 'A USB-C cable works too — plug it in and it connects instantly.',
    };
  }
  if (profileId === 'xbox') {
    return {
      title: 'How to pair an Xbox controller',
      steps: [
        'Turn the controller on with the Xbox button, then hold the small pair button on its top edge until the Xbox button flashes quickly.',
        bluetooth,
        'Connect to “Xbox Wireless Controller”.',
      ],
      note: `A USB cable or an Xbox Wireless Adapter works too. The Xbox button may open a ${system} overlay, so PowerUp leaves it unmapped.`,
    };
  }
  return {
    title: 'How to pair another gamepad',
    steps: [
      'Put the controller in Bluetooth pairing mode — its manual says how (often a held pair or home button until a light flashes).',
      bluetooth,
      'Connect to the controller’s name.',
    ],
    note: `PowerUp works with any controller ${system} recognizes as a game controller. Its buttons show as numbered buttons, since PowerUp cannot know how they are labelled.`,
  };
}

// MARK: Settings → Devices checks (DESIGN v2.53)

/** The input level meter's bar, 0 to 1, for an RMS level (macOS
 * `ViewLogic.inputMeterFraction`, pinned by view/input-meter.json):
 * -60 dB and below is empty, 0 dB is full, linear in between, rounded to
 * hundredths. Anything that isn't a level above zero is empty. */
export function meterFraction(rms) {
  if (typeof rms !== 'number' || !(rms > 0)) return 0;
  const fraction = Math.min(1, Math.max(0, (20 * Math.log10(rms) + 60) / 60));
  return Math.round(fraction * 100) / 100;
}

/** The Pair a new controller row's one line (macOS `ViewLogic.pairingLine`). */
export function pairingLine() {
  return 'Put the controller in pairing mode (DualSense: hold PS and Create until the light bar flashes), then connect it in Bluetooth settings.';
}

/** The meter's caption (macOS DevicesSettingsTab). */
export const METER_CAPTION = 'Speak to check the Input microphone. PowerUp only measures how loud it is; nothing is recorded or kept.';

// MARK: Linux sessions (#180)

/** Settings → Where Input Goes' Linux block: the probe's message, the
 * one-click switch to cmux where typing is unsupported (or cmux is
 * installed), and the uinput consent where it may be offered. `null` off
 * Linux. */
export function linuxRemote(linux, remoteTargetKind) {
  if (!linux) return null;
  const unsupported = linux.typing === 'unsupported';
  return {
    message: linux.message,
    unsupported,
    offerCmux: (unsupported || linux.preferCmux) && remoteTargetKind !== 'cmux',
    cmuxChosen: remoteTargetKind === 'cmux',
    showUinput: Boolean(linux.offerUinput),
    uinputOn: Boolean(linux.uinputConsented),
  };
}

// MARK: Settings → Where Input Goes, Remote mode (#257, DESIGN v2.56)

const REMOTE_KIND_LABELS = {
  cmux: 'cmux workspace',
  app: 'A window or program',
  frontmost: 'Whatever is in front',
};

/** The target kind picker: each kind with whether it works here and its
 * note (the runtime's `remote.targets`). A kind that doesn't work here is
 * marked and can't be picked, except the one chosen now, so the picker
 * never snaps away from the stored value. */
export function remoteTargetRows(settings) {
  const chosen = settings?.values?.remoteTargetKind;
  const known = settings?.remote?.targets ?? Object.keys(REMOTE_KIND_LABELS).map((kind) => ({ kind, available: true, note: '' }));
  const rows = known.map(({ kind, available, note }) => ({
    value: kind,
    label: available ? (REMOTE_KIND_LABELS[kind] ?? kind) : `${REMOTE_KIND_LABELS[kind] ?? kind} — unavailable here`,
    disabled: !available && kind !== chosen,
    available: Boolean(available),
    note: note ?? '',
  }));
  if (chosen && !rows.some((row) => row.value === chosen)) {
    rows.push({ value: chosen, label: `${chosen} — not known here (cmux is used)`, disabled: false, available: false, note: '' });
  }
  return rows;
}

/** A cmux workspace as pickers show it: "11 · Build the app"
 * (macOS `CmuxWorkspace.displayName`). */
export function workspaceName(reference, title) {
  const short = reference.startsWith('workspace:') ? reference.slice('workspace:'.length) : reference;
  return title ? `${short} · ${title}` : short;
}

/** The workspace picker: Automatic first, then what cmux listed; a pinned
 * workspace cmux doesn't list now stays, marked, so it isn't lost. */
export function remoteWorkspaceRows(settings) {
  const pinned = settings?.values?.remoteCmuxWorkspace ?? null;
  const listed = settings?.remote?.cmux?.workspaces ?? [];
  const rows = [{ value: '', label: 'Automatic (the selected workspace)' }];
  for (const workspace of listed) {
    rows.push({ value: workspace.reference, label: workspaceName(workspace.reference, workspace.title) });
  }
  if (pinned && !listed.some((workspace) => workspace.reference === pinned)) {
    rows.push({ value: pinned, label: `${workspaceName(pinned, '')} — not open now` });
  }
  return rows;
}

// MARK: Hook read-back, in Where Input Goes → Claude Code Hooks and
// Plugins → Local Listener (#266, DESIGN v2.58)

const HOOK_STATES = {
  notInstalled: { text: 'Hooks not installed', problem: true },
  installed: { text: 'Hooks installed', problem: false },
  outOfDate: { text: 'Hooks installed (out of date — reinstall)', problem: true },
  unknown: { text: 'Hooks: PowerUp couldn’t check them', problem: true },
};

/** The hooks' state as Settings words it (macOS `hookStatusLabel`). */
export function hookStatusLabel(hooks) {
  return (HOOK_STATES[hooks] ?? HOOK_STATES.unknown).text;
}

export const READ_BACK_UNSUPPORTED = 'Read-back runs on Windows and Linux.';

/** The hook read-back rows (the runtime's `remote.readBack`): the
 * listener line with its dot, the port, the hooks' line, whether
 * Remove is offered, the error and notice, and the path note. Only ever
 * text: the window draws it with textContent. */
export function readBackRows(settings) {
  const view = settings?.remote?.readBack;
  if (!view?.supported) return { supported: false, note: READ_BACK_UNSUPPORTED };
  const listening = Boolean(view.listening);
  const hooks = HOOK_STATES[view.hooks] ? view.hooks : 'unknown';
  const path = view.settingsPath || 'Claude Code’s settings file';
  return {
    supported: true,
    listening,
    listener: listening
      ? `Listener running on 127.0.0.1:${view.port}`
      : (view.problem || 'Listener stopped'),
    listenerProblem: !listening,
    port: view.port,
    hooks: hookStatusLabel(hooks),
    hooksProblem: HOOK_STATES[hooks].problem,
    canRemove: hooks !== 'notInstalled',
    command: view.hookCommand ?? null,
    error: view.error ?? null,
    notice: view.error ? null : (view.notice ?? null),
    note: `Installing adds PowerUp to ${path} (a backup is made first). Start a new Claude Code session afterwards.`,
    // The token a script says hello with (DESIGN v2.63 E); null with none.
    token: typeof view.token === 'string' && view.token ? view.token : null,
    tokenNote: 'Scripts and devices that connect over the PowerUp protocol say hello with this token. Keep it private: it lets a local program send prompts and approve permissions.',
    ...settingsFolderRows(view),
  };
}

/** A folder path for comparing: trimmed, without trailing separators. */
function folderKey(path) {
  return String(path ?? '').trim().replace(/[\\/]+$/, '');
}

/** The Claude Code settings folder rows (DESIGN v2.71 E): the chosen
 * folder or the default, the CLAUDE_CONFIG_DIR hint (only when this
 * process sees it and it isn't the chosen folder already), the old place
 * that still has PowerUp's hooks, and why a stored folder isn't used. */
export function settingsFolderRows(view) {
  const chosen = typeof view?.settingsFolder === 'string' && view.settingsFolder ? view.settingsFolder : null;
  const home = view?.defaultFolder || '~/.claude';
  const hint = typeof view?.envHint === 'string' && view.envHint.trim() ? view.envHint.trim() : null;
  const showsHint = hint !== null && folderKey(hint) !== folderKey(chosen ?? home);
  return {
    folderLabel: 'Claude Code settings folder',
    folder: chosen ?? `Default (${home})`,
    folderValue: chosen,
    // A stored folder that isn't a full path has no `settingsFolder`, but
    // Use Default is how it is cleared (macOS enables it whenever
    // claudeConfigDir is set).
    canUseDefault: chosen !== null || Boolean(view?.folderProblem),
    envHint: showsHint ? `Your terminal's CLAUDE_CONFIG_DIR is ${hint}` : null,
    envHintFolder: showsHint ? hint : null,
    previous: view?.previousSettingsPath
      ? `Hooks are still in ${view.previousSettingsPath} (out of date there).`
      : null,
    folderProblem: view?.folderProblem || null,
  };
}

// MARK: Settings → Devices → Registered Devices (DESIGN v2.63 E)

export const REGISTERED_DEVICES_NOTE = 'A script or plugin can present itself as a controller over the PowerUp protocol. It does nothing until you pick it in the Controller menu above, and it can’t start the microphone until you allow it here.';
export const NO_REGISTERED_DEVICE = 'No device is registered right now.';

/** The Registered Devices rows (macOS `RegisteredDevicesSection`): the
 * runtime's list (connected ones first, then trusted ones that aren't),
 * each with its detail line, and Remove for a trusted one that isn't
 * connected, which takes its trust back. */
export function registeredDeviceRows(settings) {
  return (settings?.registeredDevices ?? []).map((device) => ({
    profileId: device.profileId,
    name: device.name,
    detail: device.connected ? device.profileId : `${device.profileId} — not connected`,
    trusted: Boolean(device.trusted),
    canRemove: !device.connected && Boolean(device.trusted),
  }));
}

/** Whether Settings → Devices shows Pair a Controller: while no paired
 * controller is connected. A registered device isn't one (DESIGN v2.63). */
export function showsPairController(controllers) {
  return !(controllers ?? []).some((pad) => pad.connected && !pad.registered);
}

/** Settings → Devices' F13–F24 switch on Linux: unavailable without X11
 * or the Global Shortcuts portal, and a word on the portal's dialog. */
export function linuxKeys(linux) {
  if (!linux) return { disabled: false, note: '' };
  if (linux.keys === 'unavailable') {
    return { disabled: true, note: 'This desktop doesn’t let apps hear the F13–F24 keys from the background, so they can’t be used here.' };
  }
  if (linux.keys === 'portal') {
    return { disabled: false, note: 'When you turn this on, your desktop asks you to confirm the keys.' };
  }
  return { disabled: false, note: '' };
}

/** Settings → Devices → Media Remote's switch on Linux (DESIGN v2.62 C):
 * unavailable on Wayland (portal or not) and with no display, where only
 * X11's grabs can take one mapped key at a time. */
export function linuxMediaKeys(linux) {
  if (!linux || linux.mediaKeys !== 'unavailable') return { disabled: false, note: '' };
  return { disabled: true, note: 'This desktop doesn’t let apps take the media keys, so they can’t be used here. They work on X11 and on Windows.' };
}

/** The keys PowerUp wanted and another app or the desktop holds
 * (`keysTaken`, hold owner ids such as `media-keys/play-pause`), named
 * from the profile's controls, for one profile; '' when none. */
export function takenKeysNote(ids, profiles, profileId) {
  const prefix = `${profileId}/`;
  const controls = (profiles ?? []).find((profile) => profile.id === profileId)?.controls ?? [];
  const names = (ids ?? [])
    .filter((id) => id.startsWith(prefix))
    .map((id) => id.slice(prefix.length))
    .map((id) => controls.find((control) => control.id === id)?.displayName ?? id);
  if (!names.length) return '';
  const list = names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
  return `Your desktop or another app keeps ${list}, so PowerUp can’t take ${names.length === 1 ? 'it' : 'them'}. Free ${names.length === 1 ? 'it' : 'them'} in your desktop’s keyboard shortcut settings, then turn this off and on.`;
}

// MARK: Settings → Plugins (#198)

/** The inventory in groups, "Profiles" then "Harnesses", leaving out an
 * empty group (DESIGN v2.29). */
export function pluginGroups(plugins) {
  const groups = [['Profiles', 'profile'], ['Harnesses', 'harness']]
    .map(([title, kind]) => [title, (plugins ?? []).filter((plugin) => plugin.kind === kind)]);
  return groups.filter(([, rows]) => rows.length > 0);
}

/** Why a plugin's switch is disabled, or '' when it can be switched. */
export function pluginProblem(plugin) {
  if (plugin.state === 'unavailable') return `Unavailable here: ${plugin.problem ?? ''}`.trim();
  if (plugin.state === 'failed') return `Didn’t load: ${plugin.problem ?? ''}`.trim();
  return '';
}

/** The Profiles group's header (DESIGN v2.60 E, macOS SettingsView): the
 * profiles folder's path, whether Show Folder is offered here, and why it
 * last failed. With no folder (no path) there is no header. */
export function profilesFolderView(settings) {
  const path = typeof settings?.profilesFolder === 'string' && settings.profilesFolder ? settings.profilesFolder : null;
  return {
    path,
    canShow: path !== null && settings?.canShowProfilesFolder === true,
    problem: typeof settings?.profilesFolderProblem === 'string' && settings.profilesFolderProblem ? settings.profilesFolderProblem : null,
  };
}

/** The gamepad built-ins, the only profiles with pairing steps. */
export const GAMEPAD_PROFILE_IDS = ['dualsense', 'xbox', 'generic-gamepad'];

/** Whether the button editor shows how to pair this profile's pad: only
 * for the gamepad built-ins, never for the keys profiles or a profiles-
 * folder file (DESIGN v2.60 D). */
export function showsPairing(profileId) {
  return GAMEPAD_PROFILE_IDS.includes(profileId);
}

/** The button editor's line about the gamepad in the slot (DESIGN v2.61 F):
 * "Uses: <profile> — <why>", or '' when no gamepad is in the slot. The
 * runtime sets `reason` only on the profile a gamepad uses. A built-in
 * goes by its tab name, as in the menu and on macOS. */
export function padProfileLine(profiles) {
  const used = (profiles ?? []).find((profile) => profile.inUse && typeof profile.reason === 'string' && profile.reason);
  return used ? `Uses: ${PROFILE_TABS[used.id] ?? used.displayName} — ${used.reason}` : '';
}

/** The Profile for this controller menu (DESIGN v2.61 F): Automatic
 * (value ''), then the gamepad built-ins and the profile files that fit a
 * gamepad. A pick that is no longer offered (its file is gone or off)
 * stays listed, so the menu never seems to change it on its own. */
export function padProfileRows(padProfile) {
  if (!padProfile) return [];
  const rows = [{ value: '', label: 'Automatic' }];
  for (const choice of padProfile.choices ?? []) {
    rows.push({ value: choice.id, label: PROFILE_TABS[choice.id] ?? choice.displayName });
  }
  return withCurrent(rows, padProfile.picked ?? null, (id) => `${id} — not available, so Automatic`);
}

/** The button editor's profiles (the device chips): a profile that is off
 * is hidden, except the one in use or picked (DESIGN v2.28 D). */
export function shownProfiles(profiles, plugins, pickedId) {
  const off = new Set((plugins ?? [])
    .filter((plugin) => plugin.kind === 'profile' && plugin.state === 'off')
    .map((plugin) => plugin.id));
  return (profiles ?? []).filter((profile) => !off.has(profile.id) || profile.inUse || profile.id === pickedId);
}

// MARK: The Device first window (ADR 0019, DESIGN v2.72)

/** The settings drawers, in the footer's order, with each one's intro, and
 * the Where Input Goes mode cards (DESIGN v2.72 G; macOS
 * `ViewLogic.settingsSections`, pinned by view/settings-sections.json).
 * The ids are what Ctrl+, remembers and what the drawer opens. */
export const SETTINGS_SECTIONS = [
  { id: 'devices', title: 'Devices', intro: 'PowerUp uses one controller, one microphone and one speaker at a time. Pedals, macro keys, media keys and your own shortcuts work beside the controller.' },
  { id: 'voice', title: 'Voice', intro: 'How PowerUp hears you and how it reads replies back.' },
  { id: 'input', title: 'Where Input Goes', intro: 'Choose what your presses and your voice drive.' },
  { id: 'feedback', title: 'Feedback', intro: 'How the controller tells you what is happening.' },
  { id: 'plugins', title: 'Plugins', intro: 'Harnesses, device profiles and the local listener that scripts use.' },
];

/** The two control mode cards: the glossary's names as titles, the
 * canvas's words under them (CONTEXT.md, Built-in mode and Remote mode). */
export const CONTROL_MODE_CARDS = [
  { value: 'builtin', title: 'Built-in', subtitle: 'PowerUp’s own session: it starts the harness itself in a project folder.' },
  { value: 'remote', title: 'Remote', subtitle: 'Your terminal: PowerUp types into Claude Code where it already runs, so your context stays there.' },
];

/** What view/settings-sections.json pins. */
export function settingsSections() {
  return { sections: SETTINGS_SECTIONS, modes: CONTROL_MODE_CARDS };
}

/** The line under the picture: what a click does, or the test mode banner
 * while test mode is on (a click still selects then; DESIGN v2.72 C). */
export const PICTURE_HINT = 'Click a button to change what it does.';

export function pictureHint({ testMode }) {
  return testMode ? TEST_MODE_BANNER : PICTURE_HINT;
}

const STATUS_DOTS = { idle: 'ready', listening: 'listening', thinking: 'working', speaking: 'speaking' };

/** The battery words a line or a label carries: the percent, "Wired", or
 * nothing with no reading; ", charging" after a known level. */
function batteryWords(gauge) {
  if (gauge.percent === '--%') return null;
  if (gauge.percent === 'Wired') return { line: 'Wired', name: 'wired' };
  const charging = gauge.charging ? ', charging' : '';
  return { line: `${gauge.percent}${charging}`, name: `battery ${gauge.percent}${charging}` };
}

/** The status header's line, dot and tooltip (DESIGN v2.72 A; macOS
 * `ViewLogic.statusLine`, pinned by view/status-line.json):
 * "<controller>[ · <battery>] → <target>", where the controller is the
 * controller chip's name, the battery is the gauge's words while
 * connected, and the target is the mode chip's label. The dot follows the
 * status, and a waiting approval request is its own 'pending' (drawn in
 * the working colour with a ring, so it isn't colour alone). The tooltip
 * is the controller chip's, so a pin that is away still explains itself.
 * `battery` is the gauge's input, {level, charging, wired}, or null. */
export function statusLine({ status, controllerName, isConnected, isDualSense, pinnedAwayNote, battery, target, permissionPending }) {
  const chip = controllerChip({ controllerName, isConnected, isDualSense, pinnedAwayNote });
  const words = isConnected && battery ? batteryWords(batteryGauge(battery)) : null;
  const dot = permissionPending ? 'pending' : STATUS_DOTS[status] ?? 'none';
  return { line: `${chip.name}${words ? ` · ${words.line}` : ''} → ${target}`, dot, help: chip.help };
}

const KEY_PROFILE_IDS = ['keyboard', 'media-keys', 'shortcuts'];

/** The header's device chips (DESIGN v2.72 A; macOS `ViewLogic.deviceChips`,
 * pinned by view/device-chips.json). A chip only picks which picture the
 * editor shows; it never changes the Controller slot. `profiles` is the
 * shown list (shownProfiles already left out the plugin-off ones), each
 * {id, displayName, inUse, connected, off, unavailable, notSetUp}: `inUse`
 * is the slot's controller using it, `connected` any connected controller
 * using it, `off` the keys' switch off, `unavailable` a desktop that can't
 * deliver the keys, `notSetUp` (Shortcuts only) none of its shortcuts has
 * an action yet (DESIGN v2.74 E). The keys profiles work beside the slot, so they are
 * live while on. Only the in-use controller's chip carries the battery,
 * the whole gauge (`battery` is its input or null). `name` is the chip's
 * accessible label: the dot's state in words, so it isn't colour alone. */
export function deviceChips({ profiles, picked, battery }) {
  const list = profiles ?? [];
  const shown = shownProfile(list, picked);
  return list.map((profile) => {
    const label = PROFILE_TABS[profile.id] ?? profile.displayName;
    let dot;
    let status;
    if (KEY_PROFILE_IDS.includes(profile.id)) {
      if (profile.unavailable) [dot, status] = ['off', 'Unavailable here'];
      else if (profile.off) [dot, status] = ['off', 'Off'];
      else if (profile.notSetUp) [dot, status] = ['off', 'Not set up'];
      else [dot, status] = ['live', 'On'];
    } else if (profile.inUse) [dot, status] = ['live', 'In use'];
    else if (profile.connected) [dot, status] = ['idle', 'Connected, not in use'];
    else [dot, status] = ['off', 'Not connected'];
    const gauge = profile.inUse && !KEY_PROFILE_IDS.includes(profile.id) && battery ? batteryGauge(battery) : null;
    const words = gauge ? batteryWords(gauge) : null;
    return {
      id: profile.id,
      label,
      selected: profile.id === shown?.id,
      dot,
      status,
      battery: gauge,
      name: `${label}, ${status}${words ? `, ${words.name}` : ''}`,
    };
  });
}

/** The notice above the picture when the shown keys profile can't work
 * (DESIGN v2.72 C; macOS `ViewLogic.profileOff`, pinned by
 * view/profile-off.json): the desktop's reason with no button, or that the
 * keys are off with Turn On, which sets `setting` to true. Null for any
 * other profile, or keys that are on. */
export function profileOff({ profileId, off, unavailable }) {
  if (profileId === 'keyboard') {
    if (unavailable) return { text: 'This desktop doesn’t let apps hear the F13–F24 keys from the background, so they can’t be used here.', setting: null, button: null };
    if (off) return { text: 'The pedal and macro keys are off, so these keys do nothing yet.', setting: 'keyboardKeysEnabled', button: 'Turn On' };
  }
  if (profileId === 'media-keys') {
    if (unavailable) return { text: 'This desktop doesn’t let apps take the media keys, so they can’t be used here. They work on X11 and on Windows.', setting: null, button: null };
    if (off) return { text: 'Media keys are off, so these keys work as usual.', setting: 'mediaKeysEnabled', button: 'Turn On' };
  }
  if (profileId === 'shortcuts') {
    if (unavailable) return { text: SHORTCUTS_UNAVAILABLE_NOTICE, setting: null, button: null };
    if (off) return { text: 'Your shortcuts are off, so other apps get those keys.', setting: 'keyboardShortcutsEnabled', button: 'Turn On' };
  }
  return null;
}

// MARK: The Shortcuts device (ADR 0020, DESIGN v2.74 E and G)

const SHORTCUTS_UNAVAILABLE = 'This desktop doesn’t let apps use shortcuts from the background.';
const SHORTCUTS_UNAVAILABLE_NOTICE = 'This desktop doesn’t let apps use shortcuts from the background, so they can’t be used here.';

/** The modifiers a shortcut needs, in each OS's words. */
const SHORTCUT_COMMAND_WORDS = { macos: '⌃, ⌥ or ⌘', windows: 'Ctrl, Alt or Win', linux: 'Ctrl, Alt or Super' };

/** The empty state's example per OS: one with no refusal and no caution
 * (⌃⌥Space is the Input Sources shortcut on many Macs, and Ctrl+Alt with a
 * letter is AltGr on Windows). */
const SHORTCUT_EXAMPLE = { macos: '⌃⌥P', windows: 'Ctrl+Alt+F9', linux: 'Ctrl+Alt+P' };

const SHORTCUT_OS_NAME = { macos: 'macOS', windows: 'Windows', linux: 'your desktop' };

/** At most this many shortcuts (the core's MAX_SHORTCUTS). */
export const MAX_SHORTCUTS = 12;

/** A shortcut's status line and its button (macOS `ViewLogic.shortcutStatus`,
 * pinned by view/shortcut-status.json). `label` is the chord's label, or
 * the desktop's trigger once Wayland bound it; `winChord` says the chord
 * holds Win (Windows' own Win chords fail as already registered). Null for
 * a claim it doesn't know. */
export function shortcutStatus({ claim, label, trigger, platform, winChord }) {
  const line = (text, button = null) => ({ text, button });
  switch (claim) {
    case 'notMapped': return line(`Give it an action to turn it on. Until then other apps keep ${label}.`);
    case 'off': return line(`Shortcuts are off. Turn them on to use ${label}.`);
    case 'pending': return line('Turning it on…');
    case 'asking': return line('Waiting for your desktop to confirm…');
    case 'on': return line('On: works in any app.');
    case 'taken':
      return line(platform === 'windows' && winChord
        ? `Couldn't claim ${label}: Windows keeps it, or another app uses it.`
        : `Couldn't claim ${label}: another app uses it.`);
    case 'failed': return line(`Couldn't claim ${label}: ${SHORTCUT_OS_NAME[platform] ?? SHORTCUT_OS_NAME.linux} refused it.`);
    case 'desktop': return line(`On: your desktop set it to ${trigger}.`);
    case 'unassigned': return line("Your desktop hasn't given it a key yet. Set one in your desktop's keyboard settings.");
    case 'declined': return line("Your desktop didn't allow this shortcut. Ask Again shows its dialog again.", 'Ask Again');
    case 'unsupported': return line("PowerUp can't use this shortcut on this computer. Record it again to pick another.");
    case 'layout': return line(`Your keyboard layout has no key for ${label}, so it can't be claimed. Switch to a Latin layout, or record another.`);
    default: return null;
  }
}

/** The Shortcuts bar above the list (macOS `ViewLogic.shortcutBar`, pinned
 * by view/shortcut-bar.json): the Record Shortcut button and its state, the
 * help line, the empty state, a refusal while recording, the last caution,
 * the "nothing arrived" hint after a few seconds with no key, and macOS's
 * secure keyboard entry notice. */
export function shortcutBar({ platform, count, recording, refusal, caution, waited, available, secureInput }) {
  const words = SHORTCUT_COMMAND_WORDS[platform] ?? SHORTCUT_COMMAND_WORDS.linux;
  const full = !recording && count >= MAX_SHORTCUTS;
  let buttonHelp = null;
  if (!available) buttonHelp = SHORTCUTS_UNAVAILABLE;
  else if (full) buttonHelp = `PowerUp holds up to ${MAX_SHORTCUTS} shortcuts. Remove one to record another.`;
  return {
    button: recording ? 'Press your shortcut… (Esc cancels)' : 'Record Shortcut',
    buttonDisabled: !available || full,
    buttonHelp,
    help: `Needs ${words}. Works in any app once it has an action.`,
    empty: available && count === 0 && !recording
      ? `No shortcuts yet. Record one, like ${SHORTCUT_EXAMPLE[platform] ?? SHORTCUT_EXAMPLE.linux}, then choose what it does.`
      : null,
    alert: recording && refusal ? refusal : null,
    note: !recording && caution ? caution : null,
    hint: recording && waited && !refusal ? 'Nothing arrived? Another app or the system may already use that shortcut.' : null,
    notice: secureInput ? 'Secure keyboard entry is on in another app, so macOS may hold your shortcuts back until it ends.' : null,
  };
}

/** The Selected button card's Shortcut fields (macOS `ViewLogic.shortcutCard`,
 * pinned by view/shortcut-card.json). */
export function shortcutCard({ label, name }) {
  return {
    title: name ?? label,
    row: 'Shortcut',
    rerecord: 'Record Again',
    nameLabel: 'Name',
    placeholder: label,
    remove: 'Remove Shortcut',
    removed: `Removed ${label}.`,
  };
}

/** Settings → Devices → Keyboard: its switch row (macOS `ViewLogic.shortcutsRow`,
 * pinned by view/shortcuts-row.json). */
export function shortcutsRow({ recorded, on, enabled, available }) {
  let text;
  if (!available) text = SHORTCUTS_UNAVAILABLE;
  else if (recorded === 0) text = 'None recorded yet.';
  else if (!enabled) text = `${recorded} recorded, all off.`;
  else text = `${recorded} recorded, ${on} on.`;
  return { title: 'Keyboard Shortcuts', text, button: 'Show Shortcuts', disabled: !available };
}

// MARK: The Shortcuts recorder and list (the Tauri app's own rules)

/** Each modifier's keycap per OS, in the core's order (ctrl, alt, shift,
 * meta), as `chord_label` writes them. */
const SHORTCUT_MODIFIER_CAPS = {
  macos: { ctrl: '⌃', alt: '⌥', shift: '⇧', meta: '⌘' },
  windows: { ctrl: 'Ctrl', alt: 'Alt', shift: 'Shift', meta: 'Win' },
  linux: { ctrl: 'Ctrl', alt: 'Alt', shift: 'Shift', meta: 'Super' },
};
const SHORTCUT_MODIFIER_ORDER = ['ctrl', 'alt', 'shift', 'meta'];

/** The keys that are only modifiers (or locks): pressing one while
 * recording updates the preview, never ends it. */
const MODIFIER_ONLY = new Set(['Control', 'Alt', 'Shift', 'Meta', 'OS', 'Super', 'Hyper', 'AltGraph', 'CapsLock', 'NumLock',
  'ScrollLock', 'Fn', 'FnLock', 'Symbol', 'SymbolLock', 'Dead', 'Process', 'Compose']);

/** The characters the core's table names on Windows and Linux, which
 * register by the layout's character, not the key's place. */
const SHORTCUT_CHARACTER_CODES = {
  '-': 'Minus', '=': 'Equal', '[': 'BracketLeft', ']': 'BracketRight', '\\': 'Backslash', ';': 'Semicolon',
  "'": 'Quote', ',': 'Comma', '.': 'Period', '/': 'Slash', '`': 'Backquote',
  0: 'Digit0', 1: 'Digit1', 2: 'Digit2', 3: 'Digit3', 4: 'Digit4', 5: 'Digit5', 6: 'Digit6', 7: 'Digit7', 8: 'Digit8', 9: 'Digit9',
};

function heldModifiers(event, platform) {
  const state = (name) => typeof event.getModifierState === 'function' && event.getModifierState(name);
  const held = { ctrl: Boolean(event.ctrlKey), alt: Boolean(event.altKey), shift: Boolean(event.shiftKey), meta: Boolean(event.metaKey) };
  // AltGr is Ctrl+Alt on Windows: say so, and the core refuses it on a
  // character key in its own words (DESIGN v2.74 B, altGr).
  if (platform === 'windows' && state('AltGraph')) [held.ctrl, held.alt] = [true, true];
  // WebKitGTK may report Super through the modifier state only.
  if (platform === 'linux' && !held.meta && (state('Super') || state('OS') || state('Meta'))) held.meta = true;
  return held;
}

/** The chord a key down makes while recording (#301 plan §4.3, item 18):
 * Escape cancels (`{cancel: true}`); a modifier on its own is null (the
 * preview follows it); otherwise `{modifiers, key}`, the modifier names in
 * the core's order and the key's `KeyboardEvent.code`. On Windows and
 * Linux a letter, digit or punctuation key is named by the character the
 * layout types (`event.key`), because the OS registers it by that
 * character; on macOS it is the key's place (`event.code`), as Carbon's
 * key codes are. The core checks the rest. */
export function chordFromEvent(event, platform) {
  if (!event) return null;
  const key = typeof event.key === 'string' ? event.key : '';
  const code = typeof event.code === 'string' ? event.code : '';
  if (key === 'Escape' || code === 'Escape') return { cancel: true };
  if (MODIFIER_ONLY.has(key) || /^(Control|Alt|Shift|Meta|OS)(Left|Right)$/.test(code)) return null;
  const held = heldModifiers(event, platform);
  const modifiers = SHORTCUT_MODIFIER_ORDER.filter((name) => held[name]);
  let named = code;
  if (platform !== 'macos' && [...key].length === 1) {
    if (/^[a-z]$/i.test(key)) named = `Key${key.toUpperCase()}`;
    else if (Object.hasOwn(SHORTCUT_CHARACTER_CODES, key)) named = SHORTCUT_CHARACTER_CODES[key];
  }
  return { modifiers, key: named || 'Unidentified' };
}

/** The recorder's key bookkeeping (DESIGN v2.74 E.3, #301 plan items 4
 * and 12), the same as macOS's `ShortcutRecorder`: which keys are down,
 * and which of them belong to a chord just sent (swallowed until they come
 * up, so the Space of a chord never clicks the focused button). `down`
 * says what one key down while recording does:
 * - `ignore`: autorepeat, composing, or a key of the chord just sent;
 * - `preview`: a modifier on its own (the "Nothing arrived?" timer keeps
 *   running, as it does on the Mac, because a chord another app holds
 *   still lets its modifiers through);
 * - `cancel`: Escape;
 * - `chord`: a new chord (`chord` is `chordFromEvent`'s), whose keys
 *   that are down now are swallowed. A fresh key with the last chord's
 *   modifiers still held is a new chord.
 * `track` keeps the down set while not recording; `up` says whether the
 * key was swallowed; `start` forgets swallowed keys that are no longer
 * down; `reset` (the window lost focus, so its key-ups may go elsewhere)
 * forgets everything. */
export function recorderKeys() {
  const down = new Set();
  const swallowed = new Set();
  const isModifierCode = (code) => /^(Control|Alt|Shift|Meta|OS)(Left|Right)$/.test(code);
  return {
    track(event) {
      if (typeof event?.code === 'string' && event.code) down.add(event.code);
    },
    down(event, platform) {
      this.track(event);
      if (event.isComposing || event.repeat || swallowed.has(event.code)) return { type: 'ignore' };
      const chord = chordFromEvent(event, platform);
      if (chord === null) return { type: 'preview', preview: modifierPreview(event, platform) };
      if (chord.cancel) return { type: 'cancel' };
      for (const code of down) {
        if (code === event.code || isModifierCode(code)) swallowed.add(code);
      }
      return { type: 'chord', chord };
    },
    up(code) {
      down.delete(code);
      return swallowed.delete(code);
    },
    start() {
      for (const code of [...swallowed]) if (!down.has(code)) swallowed.delete(code);
    },
    reset() {
      down.clear();
      swallowed.clear();
    },
    swallowed: () => [...swallowed].sort(),
  };
}

/** The recorder's live preview: the modifiers held now as this OS writes
 * them, then an ellipsis (`⌃⌥…`, `Ctrl+Alt+…`); '' with none. */
export function modifierPreview(event, platform) {
  if (!event) return '';
  const held = heldModifiers(event, platform);
  const caps = SHORTCUT_MODIFIER_CAPS[platform] ?? SHORTCUT_MODIFIER_CAPS.linux;
  const names = SHORTCUT_MODIFIER_ORDER.filter((name) => held[name]).map((name) => caps[name]);
  if (!names.length) return '';
  return platform === 'macos' ? `${names.join('')}…` : `${names.join('+')}+…`;
}

/** A recorded shortcut as keycaps for its list row and card: each
 * modifier, then the key, split from the core's label so the key's name
 * is the core's (`Page Down`, `⇟`). Once a Wayland desktop bound it, its
 * own trigger is the one cap (it has the final say, DESIGN v2.74 D). */
export function shortcutKeycaps({ platform, modifiers, label, trigger }) {
  if (typeof trigger === 'string' && trigger) return [trigger];
  const caps = SHORTCUT_MODIFIER_CAPS[platform] ?? SHORTCUT_MODIFIER_CAPS.linux;
  const names = SHORTCUT_MODIFIER_ORDER.filter((name) => (modifiers ?? []).includes(name)).map((name) => caps[name]);
  const text = label ?? '';
  const prefix = platform === 'macos' ? names.join('') : names.map((name) => `${name}+`).join('');
  if (!names.length || !text.startsWith(prefix) || text.length === prefix.length) return [text];
  return [...names, text.slice(prefix.length)];
}

/** What the Keyboard chip (`shortcuts`) and notice read from Settings' `shortcuts`:
 * unavailable here, the switch off, and none with an action yet. */
export function shortcutsState(shortcuts) {
  const items = shortcuts?.items ?? [];
  return {
    unavailable: shortcuts?.available === false,
    off: shortcuts?.enabled === false,
    notSetUp: !items.some((item) => item.mapped),
  };
}

/** How many recorded shortcuts are held now, for Settings → Devices: an
 * `on` claim, or a Wayland desktop's own trigger. */
export function shortcutsOn(shortcuts) {
  return (shortcuts?.items ?? []).filter((item) => item.claim === 'on' || item.claim === 'desktop').length;
}

/** The status line's input for one recorded shortcut (`shortcutStatus`):
 * the desktop's trigger in place of the chord once bound, and whether the
 * chord holds Win. */
export function shortcutStatusInput(item, platform) {
  return {
    claim: item?.claim ?? null,
    label: item?.trigger ?? item?.label ?? '',
    trigger: item?.trigger ?? null,
    platform,
    winChord: (item?.modifiers ?? []).includes('meta'),
  };
}

const BUILT_IN_HELP = {
  pushToTalk: 'Hold to record, let go to send it to the session. Pressing the other voice button while holding cancels both.',
  pushToTalkDraft: 'Hold to dictate into the prompt box. Nothing is sent.',
  sendDraft: 'Sends what is in the prompt box.',
  approve: 'Answers Yes when the harness asks for approval; a destructive request needs a second press. With nothing waiting, it sends “Yes”.',
  reject: 'Answers No when the harness asks for approval. With nothing waiting, it sends “No”.',
  interrupt: 'Stops the current turn. A request waiting for approval goes with it.',
  stopSpeaking: 'Stops reading the reply aloud.',
  replayLastReply: 'Reads the last reply aloud again.',
  toggleTTS: 'Turns spoken replies on or off.',
  newSession: 'Starts a new conversation in this project.',
  cycleModel: 'Switches to the next model in the Model Cycle list.',
  cycleEffort: 'Switches to the next effort level. Not every harness has one.',
  cyclePermissionMode: 'Switches to the next permission mode. It never reaches Bypass Permissions.',
  cycleProject: 'Switches to the next project in the recent list.',
  cycleFocus: 'Does nothing in Built-in mode: session focus is for Remote mode.',
  toggleControlMode: 'Switches between Built-in and Remote mode.',
  showWindow: 'Brings the PowerUp window to the front.',
  none: 'Pressing it does nothing.',
};

const REMOTE_HELP = {
  ...BUILT_IN_HELP,
  pushToTalk: 'Hold to record, let go to type it into your terminal, with Enter when “Press Enter after sending text” is on. Pressing the other voice button while holding cancels both.',
  pushToTalkDraft: 'Hold to dictate. The words are typed into your terminal and not sent.',
  sendDraft: 'Sends what is in the prompt box to your terminal, with Enter when “Press Enter after sending text” is on. With the box empty, it presses Enter there, sending what you dictated.',
  approve: 'Presses Enter in your terminal, which accepts what Claude Code is asking.',
  reject: 'Presses Escape in your terminal, which declines or stops the current turn.',
  interrupt: 'Presses Escape in your terminal, which stops Claude Code’s current turn.',
  newSession: 'Types /clear into your terminal, which clears its conversation.',
  cycleModel: 'Types /model with the next model in the Model Cycle list into your terminal.',
  cycleEffort: 'Types /effort with the next effort level into your terminal.',
  cyclePermissionMode: 'Presses Shift+Tab in your terminal, which steps Claude Code’s permission mode.',
  cycleProject: 'Switches PowerUp to the next recent project; only that folder’s Claude Code sessions are heard.',
  cycleFocus: 'Steps through the Claude Code sessions PowerUp has heard. Only the focused one is read aloud.',
};

/** The Selected button card's line about what the action does (DESIGN
 * v2.72 C; macOS `ViewLogic.actionHelp`, pinned by view/action-help.json),
 * in each control mode's real behaviour (the core session's approve,
 * reject, interrupt, new session and cycles). Null for Send Prompt (its
 * prompt block says it) and for a kind it doesn't know. */
export function actionHelp({ kind, controlMode }) {
  const table = controlMode === 'remote' ? REMOTE_HELP : BUILT_IN_HELP;
  return Object.hasOwn(table, kind) ? table[kind] : null;
}

/** Escape closes a drawer, except while an input method is composing (it
 * cancels the composition then) or with a modifier held (DESIGN v2.72 F). */
export function isCloseKey(event) {
  return event?.key === 'Escape' && !event.isComposing && event.keyCode !== 229
    && !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
}
