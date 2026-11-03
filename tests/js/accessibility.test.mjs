import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';

const read = (path) => fs.readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');

const index = read('public/index.html');
const admin = read('public/admin.html');
const appJs = read('public/app.js');
const adminJs = read('public/admin.js');
const css = read('public/style.css');

function assertUniqueIds(html, name) {
  const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((match) => match[1]);
  assert.equal(new Set(ids).size, ids.length, `${name} contains duplicate IDs`);
}

test('player and admin documents use unique IDs', () => {
  assertUniqueIds(index, 'index.html');
  assertUniqueIds(admin, 'admin.html');
});

test('live regions exist for calls, winners, claims, banners and toasts', () => {
  for (const id of ['game-banner', 'last-call', 'winners', 'my-claims', 'toast']) {
    assert.match(index, new RegExp(`id="${id}"[^>]*aria-live="polite"`), `${id} in index.html`);
  }
  for (const id of ['game-banner', 'last-call', 'claims', 'winners', 'active-players', 'toast']) {
    assert.match(admin, new RegExp(`id="${id}"[^>]*aria-live="polite"`), `${id} in admin.html`);
  }
});

test('timers are not live announcements', () => {
  assert.match(index, /id="trivia-timer"[^>]*aria-live="off"/);
  assert.match(admin, /id="trivia-timer-admin"[^>]*aria-live="off"/);
});

test('game password uses an accessible dialog, not window.prompt', () => {
  assert.match(admin, /<dialog id="password-dialog"[^>]*aria-labelledby="password-dialog-title"/);
  assert.match(admin, /<label for="password-dialog-input">/);
  assert.match(admin, /id="password-dialog-cancel"/);
  assert.doesNotMatch(appJs, /window\.prompt/);
  assert.doesNotMatch(adminJs, /window\.prompt/);
  assert.match(css, /dialog::backdrop/);
});

test('live-region rendering avoids gratuitous DOM replacement', () => {
  assert.match(appJs, /const setText =/);
  assert.match(appJs, /const setHtml =/);
  assert.match(adminJs, /const setText =/);
  assert.match(adminJs, /const setHtml =/);
});
