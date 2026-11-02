(() => {
  'use strict';

  const claimsOf = (state) => state.claims || (state.me && state.me.claims) || [];

  function logStateChanges(previous, next, labelFor) {
    if (!previous || !next || previous.game.id !== next.game.id) return;

    if (!previous.game.started && next.game.started) {
      console.log(`[bingo] Game started — game ${next.game.number} (${next.game.id})`);
    }

    const previousCalls = new Set(previous.game.called.map((call) => call.n));
    next.game.called.forEach((call) => {
      if (!previousCalls.has(call.n)) {
        console.log(`[bingo] Number called — ${call.letter} ${call.n}`);
      }
    });

    const previousClaims = new Map(claimsOf(previous).map((claim) => [claim.id, claim]));
    claimsOf(next).forEach((claim) => {
      const earlier = previousClaims.get(claim.id);
      const label = labelFor ? labelFor(claim.category) : claim.category;
      const player = claim.playerName || claim.playerId;
      if (!earlier) {
        console.log(`[bingo] Claim — ${player} (${label})`);
      } else if (earlier.status !== claim.status && claim.status === 'winner') {
        console.log(`[bingo] Claim approved — ${player} (${label})`);
      }
    });

    if (previous.game.status !== 'finished' && next.game.status === 'finished') {
      console.log(`[bingo] Game finished — game ${next.game.number} (${next.game.id})`);
    }
  }

  window.logStateChanges = logStateChanges;
})();