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
  const elapsedLabel = (ms) => `${(ms / 1000).toFixed(1)}s`;

  function playerLabel(name, id) {
    return name
      ? `<strong>${esc(name)}</strong> <span class="muted">#${esc(id)}</span>`
      : `<strong>${esc(id)}</strong>`;
  }

  function triviaBlock(summary) {
    if (!summary) return '';
    const scores = summary.scores || [];
    const questions = summary.questions || [];
    const best = scores.length ? scores[0].correct : 0;
    const leaders = scores.filter((score) => score.correct === best);
    const total = summary.totalCorrect || 0;
    const fastest = questions.filter((question) => question.quickest).length;
    const standings = scores.length
      ? scores.map((score) => (
        `<li>${playerLabel(score.playerName, score.playerId)}<span class="trivia-time">${score.correct} correct</span></li>`
      )).join('')
      : '<li class="muted">No players</li>';
    const quickest = questions.length
      ? questions.map((question) => (
        `<li><span class="trivia-question">Q${question.number}. ${esc(question.prompt)}</span>${question.quickest
          ? `<span class="trivia-time">${playerLabel(question.quickest.playerName, question.quickest.playerId)} · ${elapsedLabel(question.quickest.elapsedMs)}</span>`
          : '<span class="trivia-time muted">No correct answers</span>'}</li>`
      )).join('')
      : '<li class="muted">No questions answered</li>';
    return `<div class="label">Trivia summary</div>
      <div class="game-meta muted">
        <div>${fastest} fastest correct answer${fastest === 1 ? '' : 's'}</div>
        <div>${total} correct answer${total === 1 ? '' : 's'} across ${questions.length} question${questions.length === 1 ? '' : 's'}</div>
        <div>${leaders.length ? `Most correct: ${leaders.map((score) => playerLabel(score.playerName, score.playerId)).join(', ')} (${best})` : 'No correct answers'}</div>
      </div>
      <div class="label">Correct answers by player</div>
      <ol class="trivia-standings">${standings}</ol>
      <div class="label">Quickest correct answer per question</div>
      <ol class="trivia-standings">${quickest}</ol>`;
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
    const triviaSummary = isTrivia ? triviaBlock(game.trivia) : '';

    return `<article class="card">
      <h2>Game ${game.number} <span class="muted">${esc(game.id)}</span> <span class="status-pill">${isTrivia ? 'Trivia' : 'Bingo'}</span></h2>
      <div class="game-meta muted">
        <div>${status}</div>
        <div>Started ${fmtTime(game.startedAt)}</div>
        <div>Ended ${fmtTime(game.endedAt)}</div>
        <div>${summary}</div>
      </div>
      ${winnersBlock}
      ${triviaSummary}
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
