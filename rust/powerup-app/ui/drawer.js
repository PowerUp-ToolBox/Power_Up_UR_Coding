// The settings drawers (ADR 0019, DESIGN v2.72 E and F): the footer nav,
// and one right-hand panel over a scrim that shows a section. It is a
// modal dialog: everything behind it is inert, Tab stays inside it,
// Escape (not while an input method composes), Done and the scrim close
// it, and focus goes back to what opened it. While it is open the
// permission banner moves into its head, ids and text unchanged, so an
// approval is never hidden behind the scrim. The input meter's lease
// runs while Devices is open and the page is visible (H.1).
import { SETTINGS_SECTIONS, isCloseKey } from './view.js';
import { $, button, byKey } from './dom.js';

const METER_RENEW_MS = 1000;
const FOCUSABLE = 'button, input, select, textarea, summary, [href], [tabindex]:not([tabindex="-1"])';

let hooks = { send: () => {}, draw: () => {}, opened: () => {} };
let openId = null;
let lastSection = SETTINGS_SECTIONS[0].id;
let opener = null;
let openerKey = null;
let meterTimer = null;

/** The section open now, or null. */
export function shownSection() {
  return openId;
}

/** The input level meter runs while Devices is on screen: its lease is
 * renewed every second, and ended at once when the drawer, the section or
 * the page goes away (DESIGN v2.53, v2.72 H.1). */
function syncMeter() {
  const wanted = openId === 'devices' && document.visibilityState !== 'hidden';
  if (wanted && meterTimer === null) {
    hooks.send({ type: 'meterInput', on: true });
    meterTimer = setInterval(() => hooks.send({ type: 'meterInput', on: true }), METER_RENEW_MS);
  } else if (!wanted && meterTimer !== null) {
    clearInterval(meterTimer);
    meterTimer = null;
    hooks.send({ type: 'meterInput', on: false });
  }
}

/** The permission banner sits in the drawer head while a drawer is open,
 * and back above the main area when it closes (F.4). */
function placePermission(inDrawer) {
  const banner = $('permission');
  if (!banner) return;
  if (inDrawer) $('drawer-head').append(banner);
  else $('banners').prepend(banner);
}

function markFooter() {
  for (const entry of $('more-settings').querySelectorAll('[data-section]')) {
    if (entry.dataset.section === openId) entry.setAttribute('aria-current', 'page');
    else entry.removeAttribute('aria-current');
  }
}

/**
 * Opens a section (`null`: the last one used, Devices the first time).
 * The section already open, or Ctrl+, while one is, only moves focus to
 * the title (F.1). Opening ends test mode and, for Where Input Goes,
 * refreshes the remote status (the `opened` hook).
 */
export function openDrawer(id, from) {
  const section = SETTINGS_SECTIONS.find((one) => one.id === (id ?? lastSection)) ?? SETTINGS_SECTIONS[0];
  if (openId === section.id) {
    $('drawer-title').focus();
    return;
  }
  const wasOpen = openId !== null;
  if (!wasOpen) {
    const active = from ?? document.activeElement;
    opener = active && active !== document.body ? active : null;
    openerKey = opener?.dataset?.key ?? null;
  }
  openId = section.id;
  lastSection = section.id;
  const drawer = $('drawer');
  drawer.dataset.section = section.id;
  $('drawer-title').textContent = section.title;
  $('drawer-intro').textContent = section.intro;
  drawer.hidden = false;
  if (!wasOpen) {
    $('app').inert = true;
    placePermission(true);
  }
  markFooter();
  hooks.opened(section.id);
  hooks.draw();
  $('drawer-body').scrollTop = 0;
  $('drawer-title').focus();
  syncMeter();
}

/** Closes the drawer; focus goes back to the control that opened it, or
 * to the prompt box when that is gone (F.2). The field being edited is
 * saved first. */
export function closeDrawer() {
  if (openId === null) return;
  // A text or number box saves on `change`, which only its blur fires:
  // blurred while it is still in the document, so Escape never drops an
  // edit (removing a focused box fires neither).
  const active = document.activeElement;
  if (active && $('drawer').contains(active)) active.blur();
  openId = null;
  const drawer = $('drawer');
  drawer.hidden = true;
  delete drawer.dataset.section;
  $('app').inert = false;
  placePermission(false);
  markFooter();
  $('drawer-body').replaceChildren();
  syncMeter();
  let back = opener?.isConnected ? opener : null;
  if (!back && openerKey) back = byKey($('app'), openerKey);
  opener = null;
  openerKey = null;
  (back ?? $('prompt')).focus();
}

/** Tab and Shift+Tab stay inside the panel, the banner included. */
function trapFocus(event) {
  const panel = $('drawer-panel');
  const list = [...panel.querySelectorAll(FOCUSABLE)]
    .filter((node) => !node.disabled && node.getClientRects().length > 0);
  if (list.length === 0) {
    event.preventDefault();
    $('drawer-title').focus();
    return;
  }
  const index = list.indexOf(document.activeElement);
  const inside = panel.contains(document.activeElement);
  if (event.shiftKey && index <= 0) {
    event.preventDefault();
    list[list.length - 1].focus();
  } else if (!event.shiftKey && (index === list.length - 1 || !inside)) {
    event.preventDefault();
    list[0].focus();
  }
}

export function initDrawer(options) {
  hooks = { ...hooks, ...options };
  const nav = $('more-settings');
  for (const section of SETTINGS_SECTIONS) {
    const entry = button(section.title, (event) => openDrawer(section.id, event.currentTarget), 'footer-entry');
    entry.dataset.section = section.id;
    entry.dataset.key = `section:${section.id}`;
    nav.append(entry);
  }
  $('drawer-close').addEventListener('click', closeDrawer);
  $('drawer-scrim').addEventListener('click', closeDrawer);
  document.addEventListener('keydown', (event) => {
    if (openId === null) return;
    if (isCloseKey(event)) {
      event.preventDefault();
      closeDrawer();
    } else if (event.key === 'Tab' && !event.altKey && !event.ctrlKey && !event.metaKey) {
      trapFocus(event);
    }
  });
  document.addEventListener('visibilitychange', syncMeter);
}
