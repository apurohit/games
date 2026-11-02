(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const CATEGORIES = [
    { key: 'jaldi5', label: 'Quick 5 (Jaldi 5)' },
    { key: 'row1', label: 'Row 1' },
    { key: 'row2', label: 'Row 2' },
    { key: 'row3', label: 'Row 3' },
    { key: 'row4', label: 'Row 4' },
    { key: 'row5', label: 'Row 5' },
    { key: 'col1', label: 'Column B' },
    { key: 'col2', label: 'Column I' },
    { key: 'col3', label: 'Column N' },
    { key: 'col4', label: 'Column G' },
    { key: 'col5', label: 'Column O' },
    { key: 'diagdown', label: 'Diagonal ↘' },
    { key: 'diagup', label: 'Diagonal ↗' },
    { key: 'fullhouse', label: 'Full House' },
  ];
  const GROUPS = [
    { letter: 'B', lo: 1 },
    { letter: 'I', lo: 16 },
    { letter: 'N', lo: 31 },
    { letter: 'G', lo: 46 },
    { letter: 'O', lo: 61 },
  ];
  const LABELS = Object.fromEntries(CATEGORIES.map((category) => [category.key, category.label]));
  const TERMINAL_STATUSES = new Set(['finished', 'aborted']);

  let state = null;
  let pollTimer = null;
  let lastSpoken = null;
  let toastTimer = null;

  const esc = (value) => String(value).replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[ch]));

  async function api(path, options = {}) {
    const response = await fetch(path, {
      headers: { 'content-type': 'application/json' },
      ...options,
    });
    let data = {};
    try {
      data = await response.json();
    } catch (_) {
      // Non-JSON error page; use the status text below.
    }
    if (!response.ok) {
      const error = new Error(data.error || response.statusText || 'Request failed');
      error.status = response.status;
      throw error;
    }
    return data;
  }

  function toast(message) {
    const element = $('toast');
    element.textContent = message;
    element.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { element.hidden = true; }, 3500);
  }

  function speak(text) {
    if (!('speechSynthesis' in window)) return;
    try {
      window.speechSynthesis.cancel();
      window.speechSynthesis.speak(new SpeechSynthesisUtterance(text));
    } catch (_) {
      // Speech is a nicety; rendering still works without it.
    }
  }

  function fmtTime(ms) {
    return new Date(ms).toLocaleTimeString();
  }

  function calledSet() {
    return new Set(state.game.called.map((call) => call.n));
  }

  function ticketQualifies(ticket, category) {
    const marked = new Set(ticket.daubs.map(([r, c]) => `${r},${c}`));
    marked.add('2,2');
    const has = (r, c) => marked.has(`${r},${c}`);
    const rowComplete = (row) => [0, 1, 2, 3, 4].every((c) => has(row, c));
    const columnComplete = (column) => [0, 1, 2, 3, 4].every((r) => has(r, column));

    if (category === 'jaldi5') return marked.size >= 5;
    if (category === 'fullhouse') return marked.size === 25;
    if (category === 'diagdown') return [0, 1, 2, 3, 4].every((i) => has(i, i));
    if (category === 'diagup') return [0, 1, 2, 3, 4].every((i) => has(i, 4 - i));

    const row = /^row([1-5])$/.exec(category);
    if (row) return rowComplete(Number(row[1]) - 1);

    const column = /^col([1-5])$/.exec(category);
    if (column) return columnComplete(Number(column[1]) - 1);

    return false;
  }

  function showLogin() {
    $('login-view').hidden = false;
    $('game-view').hidden = true;
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function showGame() {
    $('login-view').hidden = true;
    $('game-view').hidden = false;
  }

  function renderBoard() {
    const called = calledSet();
    const last = state.game.lastCall;
    $('called-board').innerHTML = GROUPS.map((group) => {
      let cells = '';
      for (let n = group.lo; n < group.lo + 15; n += 1) {
        const classes = ['board-number'];
        if (called.has(n)) classes.push('called');
        if (last && last.n === n) classes.push('last');
        cells += `<div class="${classes.join(' ')}">${n}</div>`;
      }
      return `<div class="board-col"><div class="board-letter">${group.letter}</div>${cells}</div>`;
    }).join('');
  }

  function renderTickets() {
    const called = calledSet();
    $('tickets').innerHTML = state.me.tickets.map((ticket) => {
      const cells = [];
      for (let r = 0; r < 5; r += 1) {
        for (let c = 0; c < 5; c += 1) {
          const number = ticket.grid[r][c];
          let className = 'idle';
          let text = number === null ? 'FREE' : String(number);
          let disabled = true;
          if (number === null) {
            className = 'free';
          } else if (ticket.daubs.some(([dr, dc]) => dr === r && dc === c)) {
            className = 'marked';
          } else if (called.has(number)) {
            className = 'available';
            disabled = false;
          }
          cells.push(`<button type="button" class="cell ${className}" data-ticket="${esc(ticket.id)}" data-row="${r}" data-col="${c}" data-n="${number === null ? '' : number}" ${disabled ? 'disabled' : ''}>${text}</button>`);
        }
      }
      return `<article class="ticket"><div class="ticket-head">${GROUPS.map((group) => `<span>${group.letter}</span>`).join('')}</div><div class="ticket-grid">${cells.join('')}</div><div class="ticket-id">${esc(ticket.id)}</div></article>`;
    }).join('');
  }

  function renderClaims() {
    const pending = new Set(
      state.me.claims.filter((claim) => claim.status === 'pending').map((claim) => claim.category),
    );
    const enabled = CATEGORIES.filter((category) => state.settings.categories[category.key]);
    const available = enabled.filter((category) => !state.winners[category.key]);

    if (enabled.length === 0) {
      $('claim-buttons').innerHTML = '<span class="muted">No prizes are enabled right now.</span>';
    } else if (available.length === 0) {
      $('claim-buttons').innerHTML = '<span class="muted">All prizes have been claimed.</span>';
    } else {
      $('claim-buttons').innerHTML = available.map((category) => {
        const waiting = pending.has(category.key);
        const qualifies = state.me.tickets.some((ticket) => ticketQualifies(ticket, category.key));
        const disabled = waiting || !qualifies;
        return `<button type="button" data-category="${category.key}" ${disabled ? 'disabled' : ''}>Claim ${esc(category.label)}</button>`;
      }).join('');
    }

    const statusText = {
      pending: 'Waiting for admin',
      winner: 'Confirmed winner',
      rejected: 'Not accepted',
    };
    $('my-claims').innerHTML = state.me.claims.length
      ? state.me.claims.map((claim) => {
        const reason = claim.reason ? ` <span class="muted">(${esc(claim.reason)})</span>` : '';
        return `<li><strong>${esc(LABELS[claim.category] || claim.category)}</strong> — ${statusText[claim.status] || claim.status}${reason}</li>`;
      }).join('')
      : '<li class="muted">No claims yet.</li>';
  }

  function renderWins() {
    const won = CATEGORIES.filter((category) => {
      const winner = state.winners[category.key];
      return winner && winner.playerId === state.me.id;
    });
    $('won-card').hidden = won.length === 0;
    $('my-wins').innerHTML = won.map((category) => `<li>${esc(category.label)}</li>`).join('');
  }

  function renderWinners() {
    $('winners').innerHTML = CATEGORIES.map((category) => {
      const winner = state.winners[category.key];
      const disabled = !state.settings.categories[category.key];
      const suffix = disabled ? ' <span class="muted">(disabled)</span>' : '';
      const value = winner ? `<strong>${esc(winner.playerName || winner.playerId)}</strong>` : '<span class="muted">—</span>';
      const when = winner ? ` <span class="muted">${fmtTime(winner.at)}</span>` : '';
      return `<li>${esc(LABELS[category.key])}${suffix}: ${value}${when}</li>`;
    }).join('');
  }

  function renderBanner() {
    const banner = $('game-banner');
    if (!TERMINAL_STATUSES.has(state.game.status)) {
      banner.hidden = true;
      return;
    }
    const parts = CATEGORIES
      .filter((category) => state.settings.categories[category.key] && state.winners[category.key])
      .map((category) => {
        const winner = state.winners[category.key];
        return `${LABELS[category.key]}: ${winner.playerName || winner.playerId}`;
      });
    const label = state.game.status === 'aborted' ? 'Game aborted' : 'Game over';
    banner.textContent = parts.length ? `${label} — ${parts.join(', ')}` : label;
    banner.hidden = false;
  }

  function render() {
    if (!state) return;
    const name = state.me.name;
    $('player-id').textContent = name || state.me.id;
    $('player-tag').textContent = name ? `#${state.me.id}` : '';
    $('game-number').textContent = state.game.number;
    $('game-id').textContent = `· ${state.game.id}`;
    $('game-status').hidden = !state.game.started;
    $('game-status').textContent = state.game.status;
    $('game-status').className = `status-pill ${state.game.status}`;
    renderBanner();

    $('waiting').hidden = state.game.started;
    $('game-content').hidden = !state.game.started;
    if (!state.game.started) return;

    $('called-count').textContent = state.game.calledCount;
    const last = state.game.lastCall;
    $('last-call').textContent = last ? `${last.letter} ${last.n}` : '—';
    $('last-call').classList.toggle('no-call', !last);
    renderBoard();
    renderTickets();
    renderClaims();
    renderWins();
    renderWinners();
  }

  function applyState(next) {
    const firstLoad = state === null;
    const gameChanged = state !== null && state.game.id !== next.game.id;
    state = next;
    showGame();
    render();

    const key = `${next.game.id}:${next.game.calledCount}`;
    if (!firstLoad && !gameChanged && lastSpoken !== key && next.game.lastCall) {
      speak(`${next.game.lastCall.letter} ${next.game.lastCall.n}`);
    }
    lastSpoken = key;
  }

  async function refresh() {
    try {
      applyState(await api('/api/state'));
    } catch (error) {
      if (error.status === 401) {
        showLogin();
      } else {
        toast(error.message);
      }
    }
  }

  function startPolling() {
    if (!pollTimer) pollTimer = setInterval(refresh, 2000);
  }

  $('login-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const errorElement = $('login-error');
    errorElement.hidden = true;
    try {
      await api('/api/player/login', {
        method: 'POST',
        body: JSON.stringify({
          password: $('password').value,
          username: $('username').value,
        }),
      });
      await refresh();
      startPolling();
      $('password').value = '';
      $('username').value = '';
    } catch (error) {
      errorElement.textContent = error.message;
      errorElement.hidden = false;
    }
  });

  $('logout').addEventListener('click', async () => {
    try {
      await api('/api/player/logout', { method: 'POST' });
    } catch (_) {
      // Reload regardless; the cookie may already be gone.
    }
    location.reload();
  });

  $('tickets').addEventListener('click', async (event) => {
    const button = event.target.closest('button.available');
    if (!button || !state) return;
    button.disabled = true;
    try {
      applyState(await api('/api/daub', {
        method: 'POST',
        body: JSON.stringify({
          ticketId: button.dataset.ticket,
          row: Number(button.dataset.row),
          col: Number(button.dataset.col),
        }),
      }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  });

  $('claim-buttons').addEventListener('click', async (event) => {
    const button = event.target.closest('button[data-category]');
    if (!button || button.disabled || !state) return;
    button.disabled = true;
    try {
      applyState(await api('/api/claim', {
        method: 'POST',
        body: JSON.stringify({ category: button.dataset.category }),
      }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  });

  (async () => {
    try {
      applyState(await api('/api/state'));
      startPolling();
    } catch (error) {
      showLogin();
      if (error.status !== 401) toast(error.message);
    }
  })();
})();
