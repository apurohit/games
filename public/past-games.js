(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  let LABELS = {};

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

  function buddyLabel(person) {
    if (!person) return '<span class="muted">—</span>';
    return playerLabel(person.name, person.id);
  }

  function halfPoints(half) {
    return `${(Number(half) || 0) / 2}`;
  }

  const GRADE_LABELS = { correct: 'Correct', partial: 'Partial', wrong: 'Wrong' };

  function gradeLabel(grade) {
    return GRADE_LABELS[grade] || grade;
  }

  function buddyChoiceLabel(choices, index) {
    const text = esc(choices[index] === undefined ? '' : choices[index]);
    return choices.length === 2 ? text : `${'ABCD'[index]}. ${text}`;
  }

  function buddyAnswerLabel(choices, answer) {
    if (!answer) return '<span class="muted">No answer</span>';
    if (answer.choice !== null && answer.choice !== undefined) {
      return buddyChoiceLabel(choices, answer.choice);
    }
    return esc(answer.text || '');
  }

  function buddyBlock(results) {
    if (!results) return '';
    const pairs = results.pairs || [];
    if (!pairs.length) {
      return '<div class="label">Buddy results</div><p class="muted">No pairs played.</p>';
    }
    const rows = pairs.map((pair) => {
      const names = pair.players.map(buddyLabel).join(' &amp; ');
      const points = pair.players
        .map((player, seat) => `${buddyLabel(player)} ${halfPoints(pair.playerPointsHalf[seat])}`)
        .join(' · ');
      const winner = pair.winner ? ' <span class="badge">Winner</span>' : '';
      const questions = pair.questions.length
        ? `<ol>${pair.questions.map((question) => {
          const tag = question.tag ? ` <span class="buddy-tag">${esc(question.tag)}</span>` : '';
          const entries = question.entries.map((entry) => (
            `<li>${buddyLabel(entry.player)} — ${buddyAnswerLabel(question.choices, entry.answer)} ${entry.grade ? `<span class="badge">${esc(gradeLabel(entry.grade))}</span>` : ''}</li>`
          )).join('');
          return `<li><div class="buddy-result-question">Q${question.number}. ${esc(question.prompt)}${tag}</div><ul>${entries}</ul></li>`;
        }).join('')}</ol>`
        : '<p class="muted">No questions were asked.</p>';
      return `<details class="buddy-result" ${pair.winner ? 'open' : ''}>
        <summary>${names} <span class="buddy-result-points">${halfPoints(pair.jointPointsHalf)} pts</span>${winner}</summary>
        <div class="muted">${points}</div>
        ${questions}
      </details>`;
    }).join('');
    return `<div class="label">Buddy results</div><div class="buddy-results">${rows}</div>`;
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
    const isBuddy = game.kind === 'buddy-quiz';
    const winners = Object.entries(game.winners);
    const winnerRows = winners.length
      ? winners.map(([key, winner]) => (
        `<li>${esc(LABELS[key] || key)}: ${playerLabel(winner.playerName, winner.playerId)} <span class="muted">${fmtTime(winner.at)}${winner.responseMs == null ? '' : ` · ${elapsedLabel(winner.responseMs)} response`}</span></li>`
      )).join('')
      : '<li class="muted">No winners.</li>';
    const players = game.players.length
      ? game.players.map((player) => playerLabel(player.name, player.id)).join(', ')
      : '—';
    const status = game.status === 'finished' ? 'Finished' : 'Ended early';
    const summary = isTrivia
      ? `${game.questionCount} questions · ${game.players.length} ${game.players.length === 1 ? 'player' : 'players'}`
      : isBuddy
        ? `${game.questionCount} questions · ${game.buddy ? game.buddy.pairs.length : 0} pairs · ${game.players.length} ${game.players.length === 1 ? 'player' : 'players'}`
        : `${game.calledCount} numbers called · ${game.claims.length} ${game.claims.length === 1 ? 'claim' : 'claims'} · ${game.players.length} ${game.players.length === 1 ? 'player' : 'players'}`;
    const winnersBlock = (isTrivia || isBuddy)
      ? ''
      : `<div class="label">Winners</div>
      <ul class="winners-list">${winnerRows}</ul>`;
    const triviaSummary = isTrivia ? triviaBlock(game.trivia) : '';
    const buddySummary = isBuddy ? buddyBlock(game.buddy) : '';
    const kindLabel = isTrivia ? 'Trivia' : isBuddy ? 'Buddy Quiz' : 'Bingo';

    return `<article class="card">
      <h2>Game ${game.number} <span class="muted">${esc(game.id)}</span> <span class="status-pill">${kindLabel}</span></h2>
      <div class="game-meta muted">
        <div>${status}</div>
        <div>Started ${fmtTime(game.startedAt)}</div>
        <div>Ended ${fmtTime(game.endedAt)}</div>
        <div>${summary}</div>
      </div>
      ${winnersBlock}
      ${triviaSummary}
      ${buddySummary}
      <div class="label">Players</div>
      <p class="muted">${players}</p>
    </article>`;
  }

  async function loadMeta() {
    const response = await fetch('/api/meta');
    if (!response.ok) throw new Error('Could not load category metadata');
    const meta = await response.json();
    LABELS = Object.fromEntries(meta.categories.map(({ key, label }) => [key, label]));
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

  (async () => {
    try {
      await loadMeta();
      await load();
    } catch (error) {
      $('empty').textContent = error.message;
      $('empty').hidden = false;
    }
  })();
})();
