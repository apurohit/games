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
  const HINT_DURATION_MS = 5000;

  let state = null;
  let liveSource = null;
  let fallbackTimer = null;
  let refreshTimer = null;
  let stateEpoch = 0;
  let toastTimer = null;
  let hintNumbers = null;
  let hintTimer = null;
  let triviaTimer = null;

  const difficultyLabel = (value) => (value ? value.charAt(0).toUpperCase() + value.slice(1) : '');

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

  function fmtTime(ms) {
    return new Date(ms).toLocaleTimeString();
  }

  function calledSet() {
    return new Set(state.game.called.map((call) => call.n));
  }

  function restorePlayerName() {
    try {
      const savedName = localStorage.getItem('games.playerName');
      if (savedName) $('username').value = savedName;
    } catch (_) {
      // Storage may be unavailable; start with an empty name.
    }
  }

  function showLogin() {
    stopLiveUpdates();
    $('login-view').hidden = false;
    $('game-view').hidden = true;
    restorePlayerName();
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
    const maxTickets = state.me.maxTickets || 1;
    const canAdd = !state.game.started && state.me.tickets.length < maxTickets;
    const count = state.me.tickets.length;
    const toolbar = maxTickets > 1
      ? `<div class="tickets-toolbar"><span class="muted">${count} of ${maxTickets} cards</span>${canAdd
        ? '<button id="add-ticket" type="button" class="small">Add card</button>'
        : ''}</div>`
      : '';
    const html = toolbar + state.me.tickets.map((ticket) => {
      const cells = [];
      for (let r = 0; r < 5; r += 1) {
        for (let c = 0; c < 5; c += 1) {
          const number = ticket.grid[r][c];
          let className = 'idle';
          const text = number === null ? 'FREE' : String(number);
          let disabled = false;
          if (number === null) {
            className = 'free';
            disabled = true;
          } else if (ticket.daubs.some(([dr, dc]) => dr === r && dc === c)) {
            className = 'marked';
            disabled = true;
          } else if (called.has(number) && hintNumbers && hintNumbers.has(number)) {
            className = 'hint';
          }
          cells.push(`<button type="button" class="cell ${className}" data-ticket="${esc(ticket.id)}" data-row="${r}" data-col="${c}" data-n="${number === null ? '' : number}" ${disabled ? 'disabled' : ''}>${text}</button>`);
        }
      }
      return `<article class="ticket"><div class="ticket-head">${GROUPS.map((group) => `<span>${group.letter}</span>`).join('')}</div><div class="ticket-grid">${cells.join('')}</div><div class="ticket-id">${esc(ticket.id)}</div></article>`;
    }).join('');
    setHtml($('tickets'), html);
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
      const button = (category) => {
        const waiting = pending.has(category.key);
        const qualifies = state.me.claimable.includes(category.key);
        const disabled = waiting || !qualifies;
        return `<button type="button" data-category="${category.key}" ${disabled ? 'disabled' : ''}>Claim ${esc(category.label)}</button>`;
      };
      const groups = [
        ['jaldi5'],
        ['row1', 'row2', 'row3', 'row4', 'row5'],
        ['col1', 'col2', 'col3', 'col4', 'col5'],
        ['diagdown', 'diagup', 'fullhouse'],
      ];
      $('claim-buttons').innerHTML = groups
        .map((keys) => available
          .filter((category) => keys.includes(category.key))
          .map(button)
          .join(' '))
        .filter(Boolean)
        .join(' <br> ');
    }

    const statusText = {
      pending: 'Waiting for admin',
      winner: 'Confirmed winner',
      rejected: 'Not accepted',
    };
    setHtml($('my-claims'), state.me.claims.length
      ? state.me.claims.map((claim) => {
        const reason = claim.reason ? ` <span class="muted">(${esc(claim.reason)})</span>` : '';
        return `<li><strong>${esc(LABELS[claim.category] || claim.category)}</strong> — ${statusText[claim.status] || claim.status}${reason}</li>`;
      }).join('')
      : '<li class="muted">No claims yet.</li>');
  }

  function renderWins() {
    const won = CATEGORIES.filter((category) => {
      if (!state.settings.categories[category.key]) return false;
      const winner = state.winners[category.key];
      return winner && winner.playerId === state.me.id;
    });
    $('won-card').hidden = won.length === 0;
    setHtml($('my-wins'), won.map((category) => `<li>${esc(category.label)}</li>`).join(''));
  }

  function renderWinners() {
    setHtml($('winners'), CATEGORIES
      .filter((category) => state.settings.categories[category.key])
      .map((category) => {
        const winner = state.winners[category.key];
        const value = winner ? `<strong>${esc(winner.playerName || winner.playerId)}</strong>` : '<span class="muted">—</span>';
        const when = winner ? ` <span class="muted">${fmtTime(winner.at)}</span>` : '';
        return `<li>${esc(category.label)}: ${value}${when}</li>`;
      }).join(''));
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

  function updateTriviaTimer(endsAt) {
    const element = $('trivia-timer');
    stopTriviaTimer();
    if (!endsAt) {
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

  function triviaPlayerLabel(answer) {
    return answer.playerName
      ? `<strong>${esc(answer.playerName)}</strong> <span class="muted">#${esc(answer.playerId)}</span>`
      : `<strong>#${esc(answer.playerId)}</strong>`;
  }

  function elapsedLabel(ms) {
    return `${(ms / 1000).toFixed(1)}s`;
  }

  function correctAnswerList(answers) {
    if (!answers.length) return '<div class="muted">No correct answers</div>';
    return `<ol class="trivia-correct-list">${answers.map((answer) => (
      `<li>${triviaPlayerLabel(answer)}<span class="trivia-time">${elapsedLabel(answer.elapsedMs)}</span></li>`
    )).join('')}</ol>`;
  }

  function isTrueFalse(question) {
    return Array.isArray(question.choices) && question.choices.length === 2;
  }

  function choiceLabel(question, index) {
    const text = esc(question.choices[index]);
    return isTrueFalse(question) ? text : `${'ABCD'[index]}. ${text}`;
  }

  function renderTriviaSummary(summary) {
    const element = $('trivia-summary');
    if (!summary) {
      element.hidden = true;
      return;
    }
    const questions = summary.questions || [];
    const scores = summary.scores || [];
    const mine = scores.find((score) => score.playerId === state.me.id);
    const correct = mine ? mine.correct : 0;
    const fastest = questions.filter((question) => question.quickest).length;
    $('trivia-summary-fastest').textContent =
      `${fastest} fastest correct answer${fastest === 1 ? '' : 's'}`;
    $('trivia-summary-total').textContent =
      `You answered ${correct} of ${questions.length} correctly.`;
    $('trivia-answers').innerHTML = questions.map((question) => {
      const answered = question.myChoice !== null && question.myChoice !== undefined;
      const isCorrect = answered && question.myChoice === question.correct;
      let answer = '<span class="muted">No answer</span>';
      if (answered) {
        const status = isCorrect
          ? '<span class="trivia-answer-correct">Correct</span>'
          : '<span class="trivia-answer-wrong">Incorrect</span>';
        answer = `${choiceLabel(question, question.myChoice)} ${status}`;
      }
      const correction = isCorrect
        ? ''
        : `<div class="muted">Correct answer: ${choiceLabel(question, question.correct)}</div>`;
      const quickest = question.quickest
        ? `${triviaPlayerLabel(question.quickest)} · ${elapsedLabel(question.quickest.elapsedMs)}`
        : '<span class="muted">No correct answers</span>';
      return `<li><div class="trivia-question">Q${question.number}. ${esc(question.prompt)}</div><div>Your answer: ${answer}</div>${correction}<div class="trivia-time">Fastest: ${quickest}</div></li>`;
    }).join('');
    element.hidden = false;
  }

  function renderTrivia() {
    const trivia = state.trivia;
    const card = $('trivia-card');
    if (!trivia || !trivia.question) {
      card.hidden = true;
      $('trivia-summary').hidden = true;
      stopTriviaTimer();
      return;
    }
    card.hidden = false;
    const question = trivia.question;
    const choices = question.choices || [];
    const result = trivia.result;
    const revealed = trivia.phase === 'revealed' || trivia.phase === 'done';
    const locked = trivia.myChoice !== null || trivia.phase !== 'answering';

    $('trivia-category').textContent = question.difficulty
      ? `${question.category} · ${difficultyLabel(question.difficulty)}`
      : question.category;
    $('trivia-progress').textContent = `${question.number} of ${question.total}`;
    setText($('trivia-prompt'), question.prompt);
    updateTriviaTimer(trivia.phase === 'answering' ? question.endsAt : null);

    setHtml($('trivia-choices'), choices.map((choice, index) => {
      const classes = ['choice'];
      if (trivia.myChoice === index) classes.push('selected');
      if (revealed && result) {
        if (result.correct === index) classes.push('correct');
        else if (trivia.myChoice === index) classes.push('wrong');
      }
      const disabled = locked ? 'disabled' : '';
      const letter = isTrueFalse(question)
        ? ''
        : `<span class="choice-letter">${'ABCD'[index]}</span>`;
      return `<button type="button" class="${classes.join(' ')}" data-choice="${index}" ${disabled}>${letter}<span class="choice-text">${esc(choice)}</span></button>`;
    }).join(''));

    const resultElement = $('trivia-result');
    if (revealed && result) {
      const answers = result.correctAnswers || [];
      const counts = result.counts.map((count, index) => {
        const mark = index === result.correct ? '<strong>' : '';
        const close = index === result.correct ? '</strong>' : '';
        const label = isTrueFalse(question) ? esc(question.choices[index]) : 'ABCD'[index];
        return `${mark}${label} ${count}${close}`;
      }).join(' · ');
      const own = result.myCorrect === null
        ? ''
        : `<div>${result.myCorrect ? 'Your answer was correct.' : 'Your answer was wrong.'}</div>`;
      setHtml(resultElement, `<div>${counts}</div>${own}<div class="muted">${answers.length} correct answer${answers.length === 1 ? '' : 's'} · fastest first</div>${correctAnswerList(answers)}`);
      resultElement.hidden = false;
    } else {
      resultElement.hidden = true;
      resultElement.innerHTML = '';
    }

    $('trivia-waiting').hidden = trivia.phase !== 'revealed';
    renderTriviaSummary(trivia.summary);
  }

  function buddyLabel(person) {
    if (!person) return '<span class="muted">—</span>';
    return person.name
      ? `<strong>${esc(person.name)}</strong> <span class="muted">#${esc(person.id)}</span>`
      : `<strong>#${esc(person.id)}</strong>`;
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
    if (!answer) return '<span class="muted">No answer yet</span>';
    if (answer.choice !== null && answer.choice !== undefined) {
      return buddyChoiceLabel(choices, answer.choice);
    }
    return esc(answer.text || '');
  }

  function buddyResultsHtml(results) {
    if (!results || !results.pairs || !results.pairs.length) {
      return '<p class="muted">No pairs played.</p>';
    }
    return results.pairs.map((pair, index) => {
      const names = pair.players.map(buddyLabel).join(' &amp; ');
      const points = pair.players
        .map((player, seat) => `${buddyLabel(player)} ${halfPoints(pair.playerPointsHalf[seat])}`)
        .join(' · ');
      const winner = pair.winner ? ' <span class="badge">Winner</span>' : '';
      const questions = pair.questions.length
        ? `<ol>${pair.questions.map((question) => {
          const tag = question.tag ? ` <span class="buddy-tag">${esc(question.tag)}</span>` : '';
          const entries = question.entries.map((entry) => (
            `<li>${buddyLabel(entry.player)} — ${entry.answer
              ? buddyAnswerLabel(question.choices, entry.answer)
              : '<span class="muted">No answer</span>'} ${entry.grade ? `<span class="badge">${esc(gradeLabel(entry.grade))}</span>` : ''}</li>`
          )).join('');
          return `<li><div class="buddy-result-question">Q${question.number}. ${esc(question.prompt)}${tag}</div><ul>${entries}</ul></li>`;
        }).join('')}</ol>`
        : '<p class="muted">No questions were asked.</p>';
      return `<details class="buddy-result" ${pair.winner ? 'open' : ''}>
        <summary><strong>${index + 1}.</strong> ${names} <span class="buddy-result-points">${halfPoints(pair.jointPointsHalf)} pts</span>${winner}</summary>
        <div class="muted">${points}</div>
        ${questions}
      </details>`;
    }).join('');
  }

  function renderBuddyLobby(buddy) {
    let status;
    if (buddy.buddy) {
      status = `You and ${buddyLabel(buddy.buddy)} are paired.`;
    } else if (buddy.selected) {
      status = `You picked ${buddyLabel(buddy.selected)}. Waiting for them to pick you back.`;
    } else {
      status = 'Pick a buddy. You are paired when they pick you too.';
    }
    if (buddy.incoming && buddy.incoming.length) {
      status += ` Picked you: ${buddy.incoming.map(buddyLabel).join(', ')}.`;
    }
    setHtml($('buddy-lobby-status'), status);

    const html = buddy.candidates.length
      ? buddy.candidates.map((candidate) => {
        const classes = ['buddy-candidate'];
        if (candidate.selectedByMe) classes.push('selected');
        const badges = [
          candidate.selectedByMe ? '<span class="badge">Your pick</span>' : '',
          candidate.pickedMe ? '<span class="badge">Picked you</span>' : '',
        ].filter(Boolean).join(' ');
        return `<button type="button" class="${classes.join(' ')}" data-buddy-id="${esc(candidate.id)}">${buddyLabel(candidate)} ${badges}</button>`;
      }).join('')
      : '<p class="muted">No other players have joined yet.</p>';
    setHtml($('buddy-candidates'), html);
    $('buddy-clear').hidden = !buddy.selected;
  }

  function renderBuddyWaiting(buddy) {
    let text;
    if (!buddy.buddy && !buddy.pairPhase) {
      text = 'You are not in a buddy pair for this game.';
    } else if (buddy.pairPhase === 'done') {
      text = 'Your pair has finished; waiting for the remaining pairs.';
    } else if (buddy.waitingFor && buddy.waitingFor.length) {
      text = `Waiting for ${buddy.waitingFor.map(buddyLabel).join(' and ')}'s turn.`;
    } else {
      text = 'Waiting for the admin to pick the next pair.';
    }
    setHtml($('buddy-waiting-text'), text);
  }

  function renderBuddyTurn(buddy) {
    const turn = buddy.turn;
    if (!turn) {
      $('buddy-card').hidden = true;
      $('buddy-waiting').hidden = false;
      setHtml($('buddy-waiting-text'), 'Waiting for the admin to pick the next pair.');
      return;
    }
    $('buddy-card').hidden = false;
    $('buddy-progress').textContent = `Question ${turn.number} of ${turn.total}`;
    $('buddy-tag').textContent = turn.tag || 'Generic';
    setHtml($('buddy-partner'), buddyLabel(buddy.buddy));
    setText($('buddy-prompt'), turn.prompt);

    const mine = turn.entries.find((entry) => entry.player.id === state.me.id);
    const answered = Boolean(mine && mine.answer);
    if (turn.choices && turn.choices.length) {
      setHtml($('buddy-choices'), turn.choices.map((choice, index) => {
        const classes = ['choice'];
        if (answered && mine.answer.choice === index) classes.push('selected');
        const letter = turn.choices.length === 2
          ? ''
          : `<span class="choice-letter">${'ABCD'[index]}</span>`;
        const disabled = answered ? 'disabled' : '';
        return `<button type="button" class="${classes.join(' ')}" data-buddy-choice="${index}" ${disabled}>${letter}<span class="choice-text">${esc(choice)}</span></button>`;
      }).join(''));
      $('buddy-text-form').hidden = true;
    } else {
      setHtml($('buddy-choices'), '');
      $('buddy-text-form').hidden = answered;
    }

    setHtml($('buddy-answers'), `<div class="buddy-entries">${turn.entries.map((entry) => {
      const grade = entry.grade ? `<span class="badge">${esc(gradeLabel(entry.grade))}</span>` : '';
      let answer;
      if (entry.answer) {
        answer = buddyAnswerLabel(turn.choices, entry.answer);
      } else if (entry.player.id !== state.me.id && turn.bothAnswered && !turn.bothGraded) {
        answer = '<span class="muted">Hidden until graded</span>';
      } else {
        answer = '<span class="muted">No answer yet</span>';
      }
      return `<div class="buddy-entry">${buddyLabel(entry.player)}<span class="buddy-answer">${answer}</span>${grade}</div>`;
    }).join('')}</div>`);

    if (turn.bothGraded) {
      setHtml($('buddy-score'), `<div class="label">Score</div><div>${turn.entries.map((entry, seat) => (
        `${buddyLabel(entry.player)} ${halfPoints(turn.playerPointsHalf[seat])}`
      )).join(' · ')} · <strong>Joint ${halfPoints(turn.jointPointsHalf)}</strong></div>`);
    } else {
      setHtml($('buddy-score'), '');
    }
  }

  function renderBuddy() {
    const buddy = state.buddy;
    if (!buddy) return;
    if (buddy.phase === 'lobby') {
      $('buddy-lobby').hidden = false;
      renderBuddyLobby(buddy);
      return;
    }
    if (buddy.phase === 'playing') {
      renderBuddyTurn(buddy);
      return;
    }
    if (buddy.phase === 'done') {
      $('buddy-results').hidden = false;
      $('buddy-results-title').textContent = 'Final results';
      setHtml($('buddy-results-list'), buddyResultsHtml(buddy.results));
      return;
    }
    $('buddy-waiting').hidden = false;
    renderBuddyWaiting(buddy);
  }

  function showGameKind() {
    const kind = state.kind;
    $('game-kind').hidden = false;
    $('game-kind').textContent = kind === 'trivia'
      ? 'Trivia'
      : kind === 'buddy-quiz' ? 'Buddy Quiz' : 'Bingo';
    const bingo = kind === 'bingo';
    for (const id of ['tickets', 'hint', 'claim-card', 'call-panel', 'numbers-card', 'winners-card']) {
      $(id).hidden = !bingo;
    }
    if (!bingo) {
      $('won-card').hidden = true;
    }
    $('trivia-card').hidden = kind !== 'trivia';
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
    showGameKind();

    $('hint').disabled = !state.game.started;
    $('hint').classList.toggle('active', hintNumbers !== null);

    for (const id of ['buddy-lobby', 'buddy-waiting', 'buddy-card', 'buddy-results']) {
      $(id).hidden = true;
    }

    if (state.kind === 'buddy-quiz') {
      $('waiting').hidden = true;
      $('game-content').hidden = true;
      $('trivia-card').hidden = true;
      stopTriviaTimer();
      renderBuddy();
      return;
    }

    $('waiting').hidden = state.game.started;
    $('game-content').hidden = !state.game.started;

    if (state.kind === 'trivia') {
      if (state.game.started) {
        renderTrivia();
      } else {
        $('trivia-card').hidden = true;
        stopTriviaTimer();
      }
      return;
    }

    $('trivia-card').hidden = true;
    stopTriviaTimer();
    if (!state.game.started) {
      renderTickets();
      return;
    }

    $('called-count').textContent = state.game.calledCount;
    const last = state.game.lastCall;
    setText($('last-call'), last ? `${last.letter} ${last.n}` : '—');
    $('last-call').classList.toggle('no-call', !last);
    renderBoard();
    renderTickets();
    renderClaims();
    renderWins();
    renderWinners();
  }

  function applyState(next) {
    stateEpoch += 1;
    state = next;
    showGame();
    render();
  }

  async function refresh() {
    const request = ++stateEpoch;
    try {
      const next = await api('/api/state');
      if (request !== stateEpoch) return;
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

  $('login-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const errorElement = $('login-error');
    errorElement.hidden = true;
    const username = $('username').value.trim();
    try {
      await api('/api/player/login', {
        method: 'POST',
        body: JSON.stringify({
          password: $('password').value,
          username,
        }),
      });
      if (username) {
        try {
          localStorage.setItem('games.playerName', username);
        } catch (_) {
          // Storage may be unavailable; the login still works.
        }
      }
      await refresh();
      startLiveUpdates();
      $('password').value = '';
    } catch (error) {
      errorElement.textContent = error.message;
      errorElement.hidden = false;
    }
  });

  $('hint').addEventListener('click', () => {
    if (!state || !state.game.started) return;
    hintNumbers = new Set(state.game.called.map((call) => call.n));
    clearTimeout(hintTimer);
    hintTimer = setTimeout(() => {
      hintNumbers = null;
      hintTimer = null;
      if (state) render();
    }, HINT_DURATION_MS);
    render();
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
    const button = event.target.closest('button.cell');
    if (!button || button.disabled || !state) return;
    const number = button.dataset.n ? Number(button.dataset.n) : null;
    if (number === null || !calledSet().has(number)) {
      button.classList.remove('denied');
      void button.offsetWidth;
      button.classList.add('denied');
      setTimeout(() => button.classList.remove('denied'), 600);
      toast(`Number ${number} has not been called yet`);
      return;
    }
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

  $('tickets').addEventListener('click', async (event) => {
    const button = event.target.closest('#add-ticket');
    if (!button || button.disabled) return;
    button.disabled = true;
    try {
      applyState(await api('/api/tickets', { method: 'POST' }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  });

  $('trivia-choices').addEventListener('click', async (event) => {
    const button = event.target.closest('button[data-choice]');
    if (!button || button.disabled || !state || !state.trivia || !state.trivia.question) return;
    button.disabled = true;
    try {
      applyState(await api('/api/trivia/answer', {
        method: 'POST',
        body: JSON.stringify({
          question: state.trivia.question.number - 1,
          choice: Number(button.dataset.choice),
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

  $('buddy-candidates').addEventListener('click', async (event) => {
    const button = event.target.closest('button[data-buddy-id]');
    if (!button || button.disabled || !state) return;
    button.disabled = true;
    try {
      applyState(await api('/api/buddy/select', {
        method: 'POST',
        body: JSON.stringify({ buddyId: button.dataset.buddyId }),
      }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  });

  $('buddy-clear').addEventListener('click', async () => {
    $('buddy-clear').disabled = true;
    try {
      applyState(await api('/api/buddy/select', {
        method: 'POST',
        body: JSON.stringify({ buddyId: null }),
      }));
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      $('buddy-clear').disabled = false;
    }
  });

  $('buddy-choices').addEventListener('click', async (event) => {
    const button = event.target.closest('button[data-buddy-choice]');
    if (!button || button.disabled || !state || !state.buddy || !state.buddy.turn) return;
    button.disabled = true;
    try {
      applyState(await api('/api/buddy/answer', {
        method: 'POST',
        body: JSON.stringify({
          question: state.buddy.turn.number - 1,
          choice: Number(button.dataset.buddyChoice),
        }),
      }));
    } catch (error) {
      toast(error.message);
      refresh();
    }
  });

  $('buddy-text-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    if (!state || !state.buddy || !state.buddy.turn) return;
    const text = $('buddy-text').value.trim();
    if (!text) {
      toast('Type an answer');
      return;
    }
    const button = $('buddy-text-form').querySelector('button');
    button.disabled = true;
    try {
      applyState(await api('/api/buddy/answer', {
        method: 'POST',
        body: JSON.stringify({ question: state.buddy.turn.number - 1, text }),
      }));
      $('buddy-text').value = '';
    } catch (error) {
      toast(error.message);
      refresh();
    } finally {
      button.disabled = false;
    }
  });

  (async () => {
    restorePlayerName();
    try {
      await loadMeta();
      applyState(await api('/api/state'));
      startLiveUpdates();
    } catch (error) {
      showLogin();
      if (error.status !== 401) toast(error.message);
    }
  })();
})();
