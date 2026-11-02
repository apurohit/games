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
  const LABELS = Object.fromEntries(CATEGORIES.map((category) => [category.key, category.label]));

  const esc = (value) => String(value).replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[ch]));

  const fmtTime = (ms) => new Date(ms).toLocaleString();

  function playerLabel(name, id) {
    return name
      ? `<strong>${esc(name)}</strong> <span class="muted">#${esc(id)}</span>`
      : `<strong>${esc(id)}</strong>`;
  }

  function renderGame(game) {
    const isTrivia = game.kind === 'trivia';
    const winners = Object.entries(game.winners);
    const winnerRows = winners.length
      ? winners.map(([key, winner]) => (
        `<li>${esc(LABELS[key] || key)}: ${playerLabel(winner.playerName, winner.playerId)} <span class="muted">${fmtTime(winner.at)}</span></li>`
      )).join('')
      : '<li class="muted">No winners.</li>';
    const players = game.players.length
      ? game.players.map((player) => playerLabel(player.name, player.id)).join(', ')
      : '—';
    const status = game.status === 'finished' ? 'Finished' : 'Ended early';
    const summary = isTrivia
      ? `${game.questionCount} questions · ${game.players.length} ${game.players.length === 1 ? 'player' : 'players'}`
      : `${game.calledCount} numbers called · ${game.claims.length} ${game.claims.length === 1 ? 'claim' : 'claims'} · ${game.players.length} ${game.players.length === 1 ? 'player' : 'players'}`;
    const winnersBlock = isTrivia
      ? ''
      : `<div class="label">Winners</div>
      <ul class="winners-list">${winnerRows}</ul>`;

    return `<article class="card">
      <h2>Game ${game.number} <span class="muted">${esc(game.id)}</span> <span class="status-pill">${isTrivia ? 'Trivia' : 'Bingo'}</span></h2>
      <div class="game-meta muted">
        <div>${status}</div>
        <div>Started ${fmtTime(game.startedAt)}</div>
        <div>Ended ${fmtTime(game.endedAt)}</div>
        <div>${summary}</div>
      </div>
      ${winnersBlock}
      <div class="label">Players</div>
      <p class="muted">${players}</p>
    </article>`;
  }

  async function load() {
    const response = await fetch('/api/admin/past-games');
    if (response.status === 401) {
      location.href = '/admin';
      return;
    }
    if (!response.ok) {
      $('empty').textContent = 'Could not load past games.';
      $('empty').hidden = false;
      return;
    }
    const games = await response.json();
    $('empty').hidden = games.length > 0;
    $('games').innerHTML = games.map(renderGame).join('');
  }

  load();
})();
