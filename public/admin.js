(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const setText = (element, value) => {
    if (element.textContent !== value) element.textContent = value;
  };
  const setHtml = (element, value) => {
    if (element.innerHTML !== value) element.innerHTML = value;
  };
  let CATEGORIES = [];
  let GROUPS = [];
  let LABELS = {};

  let state = null;
  let selectedId = null;
  let selectionEpoch = 0;
  let liveSource = null;
  let fallbackTimer = null;
  let refreshTimer = null;
  let stateEpoch = 0;
  let lastSpoken = null;
  let toastTimer = null;
  let catDirty = false;
  let triviaDirty = false;
  let triviaTogglesKey = '';
  let triviaTimer = null;
  let audioEnabled = false;
  let passwordGameId = null;
  try {
    selectedId = localStorage.getItem('games.selectedGame');
  } catch (_) {
    // Storage may be unavailable; the server picks the first game.
  }
  try {
    audioEnabled = localStorage.getItem('games.callAudio') === 'true';
  } catch (_) {
    // Storage may be unavailable; audio stays off.
  }

  const esc = (value) => String(value).replace(/[&<>"']/g, (ch) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[ch]));

  function playerLabel(name, id) {
    return name
      ? `<strong>${esc(name)}</strong> <span class="muted">#${esc(id)}</span>`
      : `<strong>${esc(id)}</strong>`;
  }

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

  async function loadMeta() {
    const meta = await api('/api/meta');
    CATEGORIES = meta.categories.map(({ key, label }) => ({ key, label }));
    GROUPS = meta.columns.map(({ letter, lo }) => ({ letter, lo }));
    LABELS = Object.fromEntries(CATEGORIES.map(({ key, label }) => [key, label]));
  }

  function toast(message) {
    const element = $('toast');
    element.textContent = message;
    element.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { element.hidden = true; }, 3500);
  }

  function openPasswordDialog(gameId) {
    passwordGameId = gameId;
    const dialog = $('password-dialog');
    const input = $('password-dialog-input');
    $('password-dialog-error').hidden = true;
    input.value = '';
    dialog.showModal();
    input.focus();
  }

  function speak(text) {
    if (!audioEnabled || !('speechSynthesis' in window)) return;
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

  function showLogin() {
    stopLiveUpdates();
    $('admin-login').hidden = false;
    $('admin-app').hidden = true;
  }

  function showApp() {
    $('admin-login').hidden = true;
    $('admin-app').hidden = false;
  }

  function gamePath(suffix = '') {
    return `/api/admin/games/${encodeURIComponent(state.selectedId)}${suffix}`;
  }

  function renderGames() {
    const games = state.games || [];
    if (games.length === 0) {
      $('games-list').innerHTML = '<li class="muted">No games yet. Create one to open a lobby.</li>';
      return;
    }
    $('games-list').innerHTML = games.map((game) => {
      const selected = game.id === state.selectedId;
      const status = game.started ? game.status : 'lobby';
      const kind = game.kind === 'trivia' ? 'Trivia' : 'Bingo';
      const progress = game.kind === 'trivia'
        ? `Q ${game.currentQuestion}/${game.questionCount}`
        : `${game.calledCount} called`;
      const password = !game.hasPassword && game.status !== 'finished'
        ? ' <span class="badge">password not set</span>'
        : '';
      const select = selected
        ? '<span class="badge">Selected</span>'
        : `<button type="button" class="small" data-select="${esc(game.id)}">Select</button>`;
      const passwordButton = game.status === 'finished'
        ? ''
        : `<button type="button" class="small ghost" data-password="${esc(game.id)}">${game.hasPassword ? 'Change password' : 'Set password'}</button>`;
      const players = `${game.players} player${game.players === 1 ? '' : 's'}`;
      return `<li><strong>Game ${game.number}</strong> <span class="muted">${esc(game.id)}</span> <span class="status-pill">${esc(status)}</span> <span class="muted">${kind} · ${players} · ${progress}</span>${password} ${select} ${passwordButton} <button type="button" class="small danger" data-close="${esc(game.id)}">Close</button></li>`;
    }).join('');
  }

  function renderBoard() {
    const called = new Set(state.game.called.map((call) => call.n));
    const last = state.game.lastCall;
    $('board').innerHTML = GROUPS.map((group) => {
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

  let togglesBuilt = false;

  function renderCategories() {
    if (!togglesBuilt) {
      $('cat-toggles').innerHTML = CATEGORIES.map((category) => (
        `<label><input id="cat-${category.key}" type="checkbox"> ${esc(category.label)}</label>`
      )).join('');
      togglesBuilt = true;
    }
    if (catDirty) return;
    for (const category of CATEGORIES) {
      $(`cat-${category.key}`).checked = state.settings.categories[category.key];
    }
  }

  function renderClaims() {
    if (state.claims.length === 0) {
      setHtml($('claims'), '<p class="muted">No claims yet.</p>');
      return;
    }

    setHtml($('claims'), state.claims.map((claim) => {
      const winner = state.winners[claim.category];
      let action = '';
      if (claim.status === 'pending' && !winner) {
        action = `<button type="button" class="small" data-claim="${esc(claim.id)}">Mark as first caller</button>`;
      } else if (claim.status === 'winner') {
        action = `<button type="button" class="small ghost" data-clear="${esc(claim.category)}">Clear winner</button>`;
      }
      const badge = state.fastestClaims[claim.category] === claim.id
        ? '<span class="badge">Fastest</span>'
        : '';
      const reason = claim.reason ? `<span class="muted">${esc(claim.reason)}</span>` : '';
      const response = claim.responseMs == null ? '' : ` · ${elapsedLabel(claim.responseMs)} response`;
      return `<div class="claim-row"><span class="muted">${fmtTime(claim.at)}${response}</span>${playerLabel(claim.playerName, claim.playerId)}<span>${esc(LABELS[claim.category] || claim.category)}</span><span class="status ${claim.status}">${claim.status}</span>${badge}${reason}${action}</div>`;
    }).join(''));
  }

  function renderWinners() {
    setHtml($('winners'), CATEGORIES
      .filter((category) => state.settings.categories[category.key])
      .map((category) => {
        const winner = state.winners[category.key];
        if (!winner) {
          return `<li>${esc(LABELS[category.key])}: <span class="muted">—</span></li>`;
        }
        return `<li>${esc(LABELS[category.key])}: ${playerLabel(winner.playerName, winner.playerId)} <span class="muted">${esc(winner.claimId)} · ${fmtTime(winner.at)}${winner.responseMs == null ? '' : ` · ${elapsedLabel(winner.responseMs)} response`}</span></li>`;
      }).join(''));
  }

  function renderHistory() {
    const called = [...state.game.called].reverse();
    $('history').innerHTML = called.length
      ? called.map((call) => `<li><strong>${call.letter} ${call.n}</strong> <span class="muted">${fmtTime(call.at)}</span></li>`).join('')
      : '<li class="muted">No numbers called yet.</li>';
  }

  function renderPlayers() {
    const players = state.game.players;
    const canLogout = !state.game.started;
    $('active-player-count').textContent = players.length;
    $('logout-all-players').hidden = !canLogout || players.length === 0;
    setHtml($('active-players'), players.length
      ? players.map((player) => {
        const logout = canLogout
          ? ` <button type="button" class="small ghost" data-logout="${esc(player.id)}">Force logout</button>`
          : '';
        const tickets = state.game.kind === 'trivia'
          ? ''
          : ` <span class="muted">${player.tickets} ticket${player.tickets === 1 ? '' : 's'}</span>`;
        return `<li>${playerLabel(player.name, player.id)}${tickets}${logout}</li>`;
      }).join('')
      : '<li class="muted">No players yet.</li>');
  }

  function renderBanner() {
    const banner = $('game-banner');
    if (state.game.status !== 'finished') {
      banner.hidden = true;
      return;
    }
    const parts = CATEGORIES
      .filter((category) => state.settings.categories[category.key] && state.winners[category.key])
      .map((category) => {
        const winner = state.winners[category.key];
        return `<li>${esc(LABELS[category.key])}: ${esc(winner.playerName || winner.playerId)}</li>`;
      });
    setHtml(
      banner,
      parts.length
        ? `<strong>Game over</strong><ul class="banner-list">${parts.join('')}</ul>`
        : 'Game over',
    );
    banner.hidden = false;
  }

  function stopTriviaTimer() {
    if (triviaTimer) {
      clearInterval(triviaTimer);
      triviaTimer = null;
    }
  }

  function startCountdown(elementId, endsAt, active) {
    const element = $(elementId);
    stopTriviaTimer();
    if (!active || !endsAt) {
      element.hidden = true;
      return;
    }
    element.hidden = false;
    const tick = () => {
      const left = Math.max(0, Math.ceil((endsAt - Date.now()) / 1000));
      element.textContent = `${left}s`;
      if (left === 0) {
        stopTriviaTimer();
        refresh();
      }
    };
    tick();
    triviaTimer = setInterval(tick, 250);
  }

  function triviaFormConfig() {
    const categories = [...$('trivia-cat-toggles').querySelectorAll('input[type=checkbox]')]
      .filter((input) => input.checked)
      .map((input) => input.value);
    const difficulties = [...$('trivia-difficulty-toggles').querySelectorAll('input[type=checkbox]')]
      .filter((input) => input.checked)
      .map((input) => input.value);
    return {
      categories,
      difficulties,
      questionCount: Number($('trivia-question-count').value),
      timed: $('trivia-timed').checked,
      seconds: Number($('trivia-seconds').value),
    };
  }

  function difficultyLabel(value) {
    return value ? value.charAt(0).toUpperCase() + value.slice(1) : '';
  }

  function selectedDifficulties() {
    return [...$('trivia-difficulty-toggles').querySelectorAll('input[type=checkbox]')]
      .filter((input) => input.checked)
      .map((input) => input.value);
  }

  function updateCategoryCounts() {
    const counts = state.triviaCategoryCounts || [];
    const selected = selectedDifficulties();
    for (const element of $('trivia-cat-toggles').querySelectorAll('.trivia-count')) {
      const entry = counts.find((item) => item.name === element.dataset.category);
      let total = 0;
      let remaining = 0;
      for (const row of entry ? entry.difficulties : []) {
        if (selected.includes(row.difficulty)) {
          total += row.total;
          remaining += row.remaining;
        }
      }
      element.textContent = entry ? `(${remaining}/${total})` : '';
    }
  }

  function renderTriviaSetup(trivia) {
    if (!trivia) return;
    const categories = state.triviaCategories || [];
    const difficulties = state.triviaDifficulties || [];
    const key = `${categories.join('|')}|${difficulties.join('|')}`;
    if (key !== triviaTogglesKey) {
      $('trivia-cat-toggles').innerHTML = categories.map((name) => (
        `<label><input type="checkbox" value="${esc(name)}"><span class="trivia-count" data-category="${esc(name)}"></span><span class="trivia-name">${esc(name)}</span></label>`
      )).join('');
      $('trivia-difficulty-toggles').innerHTML = difficulties.map((name) => (
        `<label><input type="checkbox" value="${esc(name)}"> ${esc(difficultyLabel(name))}</label>`
      )).join('');
      triviaTogglesKey = key;
      triviaDirty = false;
    }
    if (!triviaDirty) {
      for (const input of $('trivia-cat-toggles').querySelectorAll('input[type=checkbox]')) {
        input.checked = trivia.config.categories.includes(input.value);
      }
      for (const input of $('trivia-difficulty-toggles').querySelectorAll('input[type=checkbox]')) {
        input.checked = trivia.config.difficulties.includes(input.value);
      }
      $('trivia-question-count').value = trivia.config.questionCount;
      $('trivia-timed').checked = trivia.config.timed;
      $('trivia-seconds').value = trivia.config.seconds;
    }
    updateCategoryCounts();
  }

  function elapsedLabel(ms) {
    return `${(ms / 1000).toFixed(1)}s`;
  }

  function correctAnswerList(answers) {
    if (!answers.length) return '<div class="muted">No correct answers</div>';
    return `<ol class="trivia-correct-list">${answers.map((answer) => (
      `<li>${playerLabel(answer.playerName, answer.playerId)}<span class="trivia-time">${elapsedLabel(answer.elapsedMs)}</span></li>`
    )).join('')}</ol>`;
  }

  function renderTriviaSummary(summary) {
    const card = $('trivia-summary-card');
    if (!summary) {
      card.hidden = true;
      return;
    }
    const scores = summary.scores || [];
    const best = scores.length ? scores[0].correct : 0;
    const leaders = scores.filter((score) => score.correct === best);
    const total = summary.totalCorrect || 0;
    const fastest = summary.questions.filter((question) => question.quickest).length;
    setText($('trivia-summary-fastest'),
      `${fastest} fastest correct answer${fastest === 1 ? '' : 's'}`);
    setText($('trivia-summary-total'),
      `${total} correct answer${total === 1 ? '' : 's'} across ${summary.questions.length} question${summary.questions.length === 1 ? '' : 's'}`);
    setHtml($('trivia-summary-top'), leaders.length
      ? `Most correct: ${leaders.map((score) => playerLabel(score.playerName, score.playerId)).join(', ')} (${best})`
      : 'No correct answers');
    setHtml($('trivia-standings'), scores.length
      ? scores.map((score) => (
        `<li>${playerLabel(score.playerName, score.playerId)}<span class="trivia-time">${score.correct} correct</span></li>`
      )).join('')
      : '<li class="muted">No players</li>');
    setHtml($('trivia-quickest-list'), summary.questions.map((question) => (
      `<li><span class="trivia-question">Q${question.number}. ${esc(question.prompt)}</span>${question.quickest
        ? `<span class="trivia-time">${playerLabel(question.quickest.playerName, question.quickest.playerId)} · ${elapsedLabel(question.quickest.elapsedMs)}</span>`
        : '<span class="trivia-time muted">No correct answers</span>'}</li>`
    )).join(''));
    card.hidden = false;
  }

  function isTrueFalse(question) {
    return Array.isArray(question.choices) && question.choices.length === 2;
  }

  function renderTriviaConsole(trivia) {
    if (!trivia) return;
    const question = trivia.question;
    const result = trivia.result;
    const revealed = trivia.phase === 'revealed' || trivia.phase === 'done';
    if (!question) {
      $('trivia-console').hidden = true;
      stopTriviaTimer();
      return;
    }
    $('trivia-console').hidden = false;
    $('trivia-progress').textContent = `${question.number}/${question.total}`;
    $('trivia-category').textContent = question.difficulty
      ? `${question.category} · ${difficultyLabel(question.difficulty)}`
      : question.category;
    setText($('trivia-prompt'), question.prompt);
    $('trivia-answer-count').textContent =
      `${question.answerCount} of ${trivia.playerCount} players answered`;
    startCountdown('trivia-timer-admin', question.endsAt, trivia.phase === 'answering');

    if (revealed && result) {
      setHtml($('trivia-distribution'), result.counts.map((count, index) => {
        const letter = isTrueFalse(question)
          ? ''
          : `<span class="choice-letter">${'ABCD'[index]}</span>`;
        return `<div class="choice ${index === result.correct ? 'correct' : ''}">${letter}${esc(question.choices[index])}<span class="count">${count}</span></div>`;
      }).join(''));
      const answers = result.correctAnswers || [];
      setHtml($('trivia-quickest'),
        `<div class="muted">${answers.length} correct answer${answers.length === 1 ? '' : 's'} · fastest first</div>${correctAnswerList(answers)}`);
    } else {
      setHtml($('trivia-distribution'), '');
      setHtml($('trivia-quickest'), '');
    }

    $('reveal-question').disabled = trivia.phase !== 'answering';
    $('next-question').disabled = trivia.phase !== 'revealed';
    $('next-question').textContent =
      question.number === question.total ? 'Finish game' : 'Next question';
  }

  function render() {
    if (!state) return;
    renderGames();
    const game = state.game;
    if (!game) {
      $('game-panel').hidden = true;
      $('game-banner').hidden = true;
      $('trivia-summary-card').hidden = true;
      $('trivia-maintenance-card').hidden = true;
      return;
    }
    $('game-panel').hidden = false;
    const started = Boolean(game.started);
    const terminal = game.status === 'finished';
    $('admin-game-number').textContent = game.number;
    $('admin-game-id').textContent = `· ${game.id}`;
    $('admin-status').textContent = started ? game.status : 'lobby';
    $('admin-status').className = `status-pill ${started ? game.status : 'active'}`;
    $('admin-player-count').textContent = game.players.length;
    renderBanner();

    if (game.kind === 'trivia') {
      $('call-panel').hidden = true;
      $('categories-card').hidden = true;
      $('admin-game-content').hidden = true;
      $('history-card').hidden = true;
      $('trivia-config-card').hidden = started;
      $('trivia-maintenance-card').hidden = false;
      $('trivia-console').hidden = !started;
      renderPlayers();
      if (started) {
        renderTriviaConsole(game.trivia);
        renderTriviaSummary(game.trivia && game.trivia.summary);
      } else {
        stopTriviaTimer();
        renderTriviaSetup(game.trivia);
        renderTriviaSummary(null);
      }
      return;
    }

    $('trivia-config-card').hidden = true;
    $('trivia-maintenance-card').hidden = true;
    $('trivia-console').hidden = true;
    $('trivia-summary-card').hidden = true;
    stopTriviaTimer();
    $('start-controls').hidden = started;
    $('call-controls').hidden = !started;
    $('call-panel').hidden = started && terminal;
    $('categories-card').hidden = started;
    $('admin-game-content').hidden = !started;
    $('history-card').hidden = !started;
    $('last-call').hidden = !started;
    renderPlayers();
    if (!started) {
      renderCategories();
      return;
    }
    const last = game.lastCall;
    setText($('last-call'), last ? `${last.letter} ${last.n}` : '—');
    $('last-call').classList.toggle('no-call', !last);
    $('call-next').disabled = terminal || state.remaining === 0;
    $('undo-call').disabled = game.calledCount === 0;
    renderBoard();
    renderClaims();
    renderWinners();
    renderHistory();
  }

  function selectGame(id) {
    selectedId = id || null;
    selectionEpoch += 1;
  }

  function applyState(next) {
    stateEpoch += 1;
    const firstLoad = state === null;
    const gameChanged = state !== null && state.selectedId !== next.selectedId;
    state = next;
    if (next.selectedId !== selectedId) selectionEpoch += 1;
    selectedId = next.selectedId || null;
    try {
      if (selectedId) {
        localStorage.setItem('games.selectedGame', selectedId);
      } else {
        localStorage.removeItem('games.selectedGame');
      }
    } catch (_) {
      // Storage may be unavailable; selection still works for this session.
    }
    if (gameChanged) {
      catDirty = false;
      triviaDirty = false;
    }
    showApp();
    render();

    const key = `${next.selectedId}:${next.game ? next.game.calledCount : 0}`;
    if (!firstLoad && !gameChanged && lastSpoken !== key && next.game && next.game.lastCall) {
      speak(`${next.game.lastCall.letter} ${next.game.lastCall.n}`);
    }
    lastSpoken = key;
  }

  async function refresh() {
    const query = selectedId ? `?game=${encodeURIComponent(selectedId)}` : '';
    const epoch = selectionEpoch;
    const request = ++stateEpoch;
    try {
      const next = await api(`/api/admin/state${query}`);
      if (epoch !== selectionEpoch || request !== stateEpoch) return;
      applyState(next);
    } catch (error) {
      if (error.status === 401) {
        showLogin();
      } else {
        toast(error.message);
      }
    }
  }

  function stopLiveUpdates() {
    if (liveSource) {
      liveSource.close();
      liveSource = null;
    }
    if (fallbackTimer) {
      clearInterval(fallbackTimer);
      fallbackTimer = null;
    }
    if (refreshTimer) {
      clearTimeout(refreshTimer);
      refreshTimer = null;
    }
  }

  function startFallbackPolling() {
    if (!fallbackTimer) fallbackTimer = setInterval(refresh, 2000);
  }

  function scheduleRefresh() {
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      refresh();
    }, 50);
  }

  function startLiveUpdates() {
    stopLiveUpdates();
    if (!('EventSource' in window)) {
      startFallbackPolling();
      return;
    }
    liveSource = new window.EventSource('/api/events');
    liveSource.addEventListener('state', scheduleRefresh);
    liveSource.addEventListener('open', () => {
      if (fallbackTimer) {
        clearInterval(fallbackTimer);
        fallbackTimer = null;
      }
    });
    liveSource.addEventListener('error', startFallbackPolling);
  }

  async function post(suffix) {
    try {
      applyState(await api(gamePath(suffix), { method: 'POST' }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  }

  $('admin-login-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const errorElement = $('admin-login-error');
    errorElement.hidden = true;
    try {
      await api('/api/admin/login', {
        method: 'POST',
        body: JSON.stringify({ password: $('admin-password').value }),
      });
      await refresh();
      startLiveUpdates();
      $('admin-password').value = '';
    } catch (error) {
      errorElement.textContent = error.message;
      errorElement.hidden = false;
    }
  });

  $('admin-logout').addEventListener('click', async () => {
    try {
      await api('/api/admin/logout', { method: 'POST' });
    } catch (_) {
      // Reload regardless.
    }
    location.reload();
  });

  $('call-next').addEventListener('click', () => post('/call'));
  $('undo-call').addEventListener('click', () => post('/undo-call'));
  $('reveal-question').addEventListener('click', () => post('/reveal'));
  $('next-question').addEventListener('click', () => post('/next-question'));

  $('clear-trivia-cache').addEventListener('click', async () => {
    if (!window.confirm('Clear the same-day question cache? Questions already asked today may be picked again.')) {
      return;
    }
    const button = $('clear-trivia-cache');
    button.disabled = true;
    try {
      const game = state && state.selectedId ? `?game=${encodeURIComponent(state.selectedId)}` : '';
      applyState(await api(`/api/admin/trivia/clear-cache${game}`, { method: 'POST' }));
      toast('Question cache cleared');
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      button.disabled = false;
    }
  });

  $('rebuild-trivia-db').addEventListener('click', async () => {
    if (!window.confirm('Rebuild the trivia SQLite database from the JSON seed? The existing database is overwritten.')) {
      return;
    }
    const button = $('rebuild-trivia-db');
    button.disabled = true;
    try {
      applyState(await api(gamePath('/trivia/rebuild-db'), { method: 'POST' }));
      toast('Trivia database rebuilt');
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      button.disabled = false;
    }
  });

  for (const id of ['trivia-question-count', 'trivia-timed', 'trivia-seconds']) {
    $(id).addEventListener('input', () => { triviaDirty = true; });
    $(id).addEventListener('change', () => { triviaDirty = true; });
  }
  $('trivia-cat-toggles').addEventListener('change', () => { triviaDirty = true; });
  $('trivia-difficulty-toggles').addEventListener('change', () => {
    triviaDirty = true;
    updateCategoryCounts();
  });

  function setAllCategories(checked) {
    for (const input of $('trivia-cat-toggles').querySelectorAll('input[type=checkbox]')) {
      input.checked = checked;
    }
    triviaDirty = true;
  }

  $('trivia-cat-select-all').addEventListener('click', () => setAllCategories(true));
  $('trivia-cat-deselect-all').addEventListener('click', () => setAllCategories(false));

  $('save-trivia-config').addEventListener('click', async () => {
    try {
      const next = await api(gamePath('/trivia'), {
        method: 'POST',
        body: JSON.stringify(triviaFormConfig()),
      });
      triviaDirty = false;
      applyState(next);
    } catch (error) {
      toast(error.message);
    }
  });

  $('start-trivia-game').addEventListener('click', async () => {
    $('start-trivia-game').disabled = true;
    try {
      await api(gamePath('/trivia'), {
        method: 'POST',
        body: JSON.stringify(triviaFormConfig()),
      });
      const next = await api(gamePath('/start'), { method: 'POST' });
      triviaDirty = false;
      applyState(next);
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      $('start-trivia-game').disabled = false;
    }
  });

  $('call-audio').checked = audioEnabled;
  $('call-audio').addEventListener('change', (event) => {
    audioEnabled = event.target.checked;
    try {
      localStorage.setItem('games.callAudio', String(audioEnabled));
    } catch (_) {
      // Storage may be unavailable; the toggle still works for this session.
    }
    if (!audioEnabled && 'speechSynthesis' in window) {
      window.speechSynthesis.cancel();
    }
  });

  $('cat-toggles').addEventListener('change', () => {
    catDirty = true;
  });

  function setAllPrizeCategories(checked) {
    for (const input of $('cat-toggles').querySelectorAll('input[type=checkbox]')) {
      input.checked = checked;
    }
    catDirty = true;
  }

  $('cat-select-all').addEventListener('click', () => setAllPrizeCategories(true));
  $('cat-deselect-all').addEventListener('click', () => setAllPrizeCategories(false));

  $('start-game').addEventListener('click', async () => {
    const categories = {};
    for (const category of CATEGORIES) {
      categories[category.key] = $(`cat-${category.key}`).checked;
    }
    if (!Object.values(categories).some(Boolean)) {
      toast('At least one category must be enabled');
      return;
    }
    $('start-game').disabled = true;
    try {
      await api(gamePath('/categories'), {
        method: 'POST',
        body: JSON.stringify(categories),
      });
      const next = await api(gamePath('/start'), { method: 'POST' });
      catDirty = false;
      applyState(next);
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      $('start-game').disabled = false;
    }
  });

  $('save-categories').addEventListener('click', async () => {
    const categories = {};
    for (const category of CATEGORIES) {
      categories[category.key] = $(`cat-${category.key}`).checked;
    }
    if (!Object.values(categories).some(Boolean)) {
      toast('At least one category must be enabled');
      return;
    }
    try {
      const next = await api(gamePath('/categories'), {
        method: 'POST',
        body: JSON.stringify(categories),
      });
      catDirty = false;
      applyState(next);
    } catch (error) {
      toast(error.message);
    }
  });

  $('active-players').addEventListener('click', (event) => {
    const button = event.target.closest('button[data-logout]');
    if (button) {
      post(`/players/${encodeURIComponent(button.dataset.logout)}/logout`);
    }
  });

  $('logout-all-players').addEventListener('click', () => post('/players/logout-all'));

  $('claims').addEventListener('click', (event) => {
    const confirmButton = event.target.closest('button[data-claim]');
    if (confirmButton) {
      post(`/claims/${encodeURIComponent(confirmButton.dataset.claim)}/winner`);
      return;
    }
    const clearButton = event.target.closest('button[data-clear]');
    if (clearButton) {
      post(`/winners/${encodeURIComponent(clearButton.dataset.clear)}/clear`);
    }
  });

  $('games-list').addEventListener('click', (event) => {
    const selectButton = event.target.closest('button[data-select]');
    if (selectButton) {
      selectGame(selectButton.dataset.select);
      refresh();
      return;
    }

    const passwordButton = event.target.closest('button[data-password]');
    if (passwordButton) {
      openPasswordDialog(passwordButton.dataset.password);
      return;
    }

    const closeButton = event.target.closest('button[data-close]');
    if (closeButton) {
      if (!window.confirm('Close this game? A started game is archived first.')) return;
      const gameId = closeButton.dataset.close;
      api(`/api/admin/games/${encodeURIComponent(gameId)}/close`, { method: 'POST' })
        .then(() => {
          if (selectedId === gameId) selectGame(null);
          refresh();
        })
        .catch((error) => {
          toast(error.message);
          refresh();
        });
    }
  });

  $('create-game-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const input = $('new-game-password');
    const button = $('create-game-form').querySelector('button');
    button.disabled = true;
    try {
      const next = await api('/api/admin/games', {
        method: 'POST',
        body: JSON.stringify({ password: input.value, kind: $('new-game-kind').value }),
      });
      input.value = '';
      catDirty = false;
      applyState(next);
    } catch (error) {
      toast(error.message);
    } finally {
      button.disabled = false;
    }
  });

  $('password-dialog-cancel').addEventListener('click', () => $('password-dialog').close());
  $('password-dialog').addEventListener('close', () => { passwordGameId = null; });
  $('password-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    if (!passwordGameId) return;
    const errorElement = $('password-dialog-error');
    errorElement.hidden = true;
    try {
      await api(`/api/admin/games/${encodeURIComponent(passwordGameId)}/password`, {
        method: 'POST',
        body: JSON.stringify({ password: $('password-dialog-input').value }),
      });
      $('password-dialog').close();
      await refresh();
    } catch (error) {
      errorElement.textContent = error.message;
      errorElement.hidden = false;
    }
  });

  (async () => {
    try {
      await loadMeta();
      await refresh();
      startLiveUpdates();
    } catch (error) {
      showLogin();
      toast(error.message);
    }
  })();
})();
