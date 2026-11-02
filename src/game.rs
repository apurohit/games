use std::collections::BTreeSet;

use rand::seq::SliceRandom;

use crate::auth::ApiError;
use crate::model::{
    now_ms, random_claim_id, random_player_id, random_ticket_id, Call, Categories, Category, Claim,
    ClaimStatus, Player, State, Status, Ticket, Winners, CATEGORY_ORDER,
};

pub fn generate_ticket() -> Ticket {
    let mut grid = [[None; 5]; 5];
    let ranges = [(1u8, 15u8), (16, 30), (31, 45), (46, 60), (61, 75)];
    let mut rng = rand::thread_rng();

    for (c, (lo, hi)) in ranges.iter().copied().enumerate() {
        let mut pool: Vec<u8> = (lo..=hi).collect();
        pool.shuffle(&mut rng);
        let mut numbers: Vec<u8> = pool.into_iter().take(5).collect();
        numbers.sort_unstable();
        for (r, number) in numbers.into_iter().enumerate() {
            grid[r][c] = Some(number);
        }
    }
    grid[2][2] = None;

    Ticket {
        id: random_ticket_id(),
        grid,
        daubs: Vec::new(),
    }
}

pub fn is_marked(ticket: &Ticket, r: usize, c: usize) -> bool {
    (r == 2 && c == 2) || ticket.daubs.contains(&(r as u8, c as u8))
}

pub fn marked_count(ticket: &Ticket) -> usize {
    1 + ticket.daubs.len()
}

fn row_complete(ticket: &Ticket, row: usize) -> bool {
    (0..5).all(|c| is_marked(ticket, row, c))
}

fn column_complete(ticket: &Ticket, column: usize) -> bool {
    (0..5).all(|r| is_marked(ticket, r, column))
}

pub fn qualifies_ticket(ticket: &Ticket, category: Category) -> bool {
    match category {
        Category::Jaldi5 => marked_count(ticket) >= 5,
        Category::Row1 => row_complete(ticket, 0),
        Category::Row2 => row_complete(ticket, 1),
        Category::Row3 => row_complete(ticket, 2),
        Category::Row4 => row_complete(ticket, 3),
        Category::Row5 => row_complete(ticket, 4),
        Category::Col1 => column_complete(ticket, 0),
        Category::Col2 => column_complete(ticket, 1),
        Category::Col3 => column_complete(ticket, 2),
        Category::Col4 => column_complete(ticket, 3),
        Category::Col5 => column_complete(ticket, 4),
        Category::DiagDown => (0..5).all(|i| is_marked(ticket, i, i)),
        Category::DiagUp => (0..5).all(|i| is_marked(ticket, i, 4 - i)),
        Category::FullHouse => marked_count(ticket) == 25,
    }
}

pub fn qualifies_player(player: &Player, category: Category) -> bool {
    player
        .tickets
        .iter()
        .any(|ticket| qualifies_ticket(ticket, category))
}

pub fn ensure_player<'a>(
    state: &'a mut State,
    key: &str,
    ip: &str,
    tickets_per_player: usize,
) -> (&'a mut Player, bool) {
    if !state.game.players.contains_key(key) {
        let mut id = random_player_id();
        while state.game.players.values().any(|player| player.id == id) {
            id = random_player_id();
        }
        let player = Player {
            id,
            name: None,
            ip: ip.to_string(),
            created_at: now_ms(),
            tickets: (0..tickets_per_player).map(|_| generate_ticket()).collect(),
        };
        state.game.players.insert(key.to_string(), player);
        return (
            state.game.players.get_mut(key).expect("just inserted"),
            true,
        );
    }

    let player = state.game.players.get_mut(key).expect("entry exists");
    let changed = player.ip != ip;
    if changed {
        player.ip = ip.to_string();
    }
    (player, changed)
}

fn player_qualifies(state: &State, player_id: &str, category: Category) -> bool {
    state
        .game
        .players
        .values()
        .any(|player| player.id == player_id && qualifies_player(player, category))
}

pub fn call_next(state: &mut State) -> Result<Call, ApiError> {
    if !state.game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    if state.game.status == Status::Finished {
        return Err(ApiError::conflict("Game is finished"));
    }
    let called: BTreeSet<u8> = state.game.called.iter().map(|call| call.n).collect();
    let remaining: Vec<u8> = (1..=75).filter(|n| !called.contains(n)).collect();
    if remaining.is_empty() {
        return Err(ApiError::conflict("All numbers have been called"));
    }
    let n = *remaining
        .choose(&mut rand::thread_rng())
        .expect("remaining is non-empty");
    let call = Call { n, at: now_ms() };
    state.game.called.push(call.clone());
    Ok(call)
}

pub fn undo_last_call(state: &mut State) -> Result<Call, ApiError> {
    let call = state
        .game
        .called
        .pop()
        .ok_or_else(|| ApiError::conflict("No numbers to undo"))?;

    for player in state.game.players.values_mut() {
        for ticket in player.tickets.iter_mut() {
            let grid = ticket.grid;
            ticket
                .daubs
                .retain(|&(r, c)| grid[r as usize][c as usize] != Some(call.n));
        }
    }

    revoke_and_restore(state);
    recalc_status(state);
    Ok(call)
}

pub fn add_claim(
    state: &mut State,
    player_key: &str,
    category: Category,
) -> Result<Claim, ApiError> {
    if !state.categories.get(category) {
        return Err(ApiError::bad("Category is disabled"));
    }
    if !state.game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    if state.game.status != Status::Active {
        return Err(ApiError::conflict("Game is finished"));
    }
    if state.game.winners.get(category).is_some() {
        return Err(ApiError::conflict("Prize already won"));
    }

    let (player_id, qualifies) = {
        let player = state
            .game
            .players
            .get(player_key)
            .ok_or_else(|| ApiError::not_found("Player not found"))?;
        (player.id.clone(), qualifies_player(player, category))
    };
    if !qualifies {
        return Err(ApiError::bad("Your ticket does not qualify yet"));
    }
    if state.game.claims.iter().any(|claim| {
        claim.player_id == player_id
            && claim.category == category
            && claim.status == ClaimStatus::Pending
    }) {
        return Err(ApiError::conflict("You already claimed this prize"));
    }

    let claim = Claim {
        id: random_claim_id(),
        player_id,
        category,
        at: now_ms(),
        status: ClaimStatus::Pending,
        reason: None,
    };
    state.game.claims.push(claim.clone());
    Ok(claim)
}

pub fn confirm_winner(state: &mut State, claim_id: &str) -> Result<(), ApiError> {
    let index = state
        .game
        .claims
        .iter()
        .position(|claim| claim.id == claim_id)
        .ok_or_else(|| ApiError::not_found("Claim not found"))?;
    let category = state.game.claims[index].category;

    if !state.categories.get(category) {
        return Err(ApiError::conflict("Category is disabled"));
    }
    if state.game.claims[index].status != ClaimStatus::Pending {
        return Err(ApiError::conflict("Claim is not pending"));
    }
    if state.game.winners.get(category).is_some() {
        return Err(ApiError::conflict("Prize already won"));
    }

    state.game.claims[index].status = ClaimStatus::Winner;
    state.game.claims[index].reason = None;
    let winner_claim_id = state.game.claims[index].id.clone();
    state.game.winners.set(category, Some(winner_claim_id));

    for claim in state.game.claims.iter_mut() {
        if claim.category == category && claim.status == ClaimStatus::Pending {
            claim.status = ClaimStatus::Rejected;
            claim.reason = Some("Category already won".to_string());
        }
    }

    recalc_status(state);
    Ok(())
}

pub fn clear_winner(state: &mut State, category: Category) -> Result<(), ApiError> {
    let winner_id = state
        .game
        .winners
        .get(category)
        .cloned()
        .ok_or_else(|| ApiError::conflict("No winner to clear"))?;

    if let Some(claim) = state.game.claims.iter_mut().find(|c| c.id == winner_id) {
        claim.status = ClaimStatus::Pending;
        claim.reason = None;
    }
    state.game.winners.set(category, None);
    restore_rejected(state, category);
    recalc_status(state);
    Ok(())
}

pub fn set_categories(state: &mut State, categories: Categories) -> Result<(), ApiError> {
    if state.game.started {
        return Err(ApiError::conflict(
            "Categories are locked once the game has started",
        ));
    }
    if !categories.any_enabled() {
        return Err(ApiError::bad("At least one category must be enabled"));
    }
    let previously_enabled = state.categories.enabled();
    state.categories = categories;

    for category in previously_enabled {
        if !state.categories.get(category) {
            for claim in state.game.claims.iter_mut() {
                if claim.category == category && claim.status == ClaimStatus::Pending {
                    claim.status = ClaimStatus::Rejected;
                    claim.reason = Some("Category disabled".to_string());
                }
            }
        }
    }

    recalc_status(state);
    Ok(())
}

pub fn start_game(state: &mut State) -> Result<(), ApiError> {
    if state.game.started {
        return Err(ApiError::conflict("Game already started"));
    }
    if !state.categories.any_enabled() {
        return Err(ApiError::bad("At least one category must be enabled"));
    }
    state.game.started = true;
    state.game.started_at = now_ms();
    recalc_status(state);
    Ok(())
}

pub fn logout_player(state: &mut State, player_id: &str) -> Result<(), ApiError> {
    if state.game.started {
        return Err(ApiError::conflict(
            "Cannot log out players after the game has started",
        ));
    }
    let key = state
        .game
        .players
        .iter()
        .find(|(_, player)| player.id == player_id)
        .map(|(key, _)| key.clone())
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    state.game.players.remove(&key);
    Ok(())
}

pub fn logout_all_players(state: &mut State) -> Result<(), ApiError> {
    if state.game.started {
        return Err(ApiError::conflict(
            "Cannot log out players after the game has started",
        ));
    }
    state.game.players.clear();
    Ok(())
}

pub fn reset_game(state: &mut State, tickets_per_player: usize) {
    for player in state.game.players.values_mut() {
        player.tickets = (0..tickets_per_player).map(|_| generate_ticket()).collect();
    }
    state.game.id = crate::model::random_game_id();
    state.game.number += 1;
    state.game.started_at = now_ms();
    state.game.started = false;
    state.game.status = Status::Active;
    state.game.called.clear();
    state.game.claims.clear();
    state.game.winners = Winners::default();
}

fn restore_rejected(state: &mut State, category: Category) {
    let promote: Vec<String> = state
        .game
        .claims
        .iter()
        .filter(|claim| {
            claim.category == category
                && claim.status == ClaimStatus::Rejected
                && claim.reason.as_deref() == Some("Category already won")
                && player_qualifies(state, &claim.player_id, category)
        })
        .map(|claim| claim.id.clone())
        .collect();

    for id in promote {
        if let Some(claim) = state.game.claims.iter_mut().find(|c| c.id == id) {
            claim.status = ClaimStatus::Pending;
            claim.reason = None;
        }
    }
}

fn revoke_and_restore(state: &mut State) {
    let mut cleared = Vec::new();
    for category in CATEGORY_ORDER {
        let Some(winner_id) = state.game.winners.get(category).cloned() else {
            continue;
        };
        let still_qualifies = state
            .game
            .claims
            .iter()
            .find(|claim| claim.id == winner_id)
            .map(|claim| player_qualifies(state, &claim.player_id, category))
            .unwrap_or(false);

        if !still_qualifies {
            if let Some(claim) = state
                .game
                .claims
                .iter_mut()
                .find(|claim| claim.id == winner_id)
            {
                claim.status = ClaimStatus::Rejected;
                claim.reason = Some("Invalidated by undo".to_string());
            }
            cleared.push(category);
        }
    }
    for category in cleared {
        state.game.winners.set(category, None);
    }

    let invalid: Vec<String> = state
        .game
        .claims
        .iter()
        .filter(|claim| {
            claim.status == ClaimStatus::Pending
                && !player_qualifies(state, &claim.player_id, claim.category)
        })
        .map(|claim| claim.id.clone())
        .collect();
    for id in invalid {
        if let Some(claim) = state.game.claims.iter_mut().find(|c| c.id == id) {
            claim.status = ClaimStatus::Rejected;
            claim.reason = Some("No longer qualifies".to_string());
        }
    }

    for category in CATEGORY_ORDER {
        if state.game.winners.get(category).is_none() {
            restore_rejected(state, category);
        }
    }
}

pub fn recalc_status(state: &mut State) {
    if !state.game.started {
        state.game.status = Status::Active;
        return;
    }
    let enabled = state.categories.enabled();
    let finished = !enabled.is_empty()
        && enabled
            .iter()
            .all(|cat| state.game.winners.get(*cat).is_some());
    state.game.status = if finished {
        Status::Finished
    } else {
        Status::Active
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Game;

    fn non_free_cells() -> Vec<(u8, u8)> {
        let mut cells = Vec::new();
        for r in 0..5 {
            for c in 0..5 {
                if !(r == 2 && c == 2) {
                    cells.push((r as u8, c as u8));
                }
            }
        }
        cells
    }

    fn add_player_with_daubs(state: &mut State, key: &str, daubs: Vec<(u8, u8)>) {
        let (player, _) = ensure_player(state, key, "127.0.0.1", 1);
        player.tickets[0].daubs = daubs;
    }

    fn started_state() -> State {
        let mut state = State::new();
        state.game.started = true;
        state
    }

    #[test]
    fn ticket_columns_are_sorted_and_in_range() {
        let ticket = generate_ticket();
        for c in 0..5 {
            let lo = (c * 15 + 1) as u8;
            let hi = lo + 14;
            let mut previous = 0;
            for r in 0..5 {
                if r == 2 && c == 2 {
                    assert!(ticket.grid[r][c].is_none());
                    continue;
                }
                let n = ticket.grid[r][c].expect("number");
                assert!(n >= lo && n <= hi, "column {c} value {n} out of range");
                assert!(n > previous, "column {c} not sorted");
                previous = n;
            }
        }
    }

    #[test]
    fn jaldi_five_counts_the_free_center() {
        let mut ticket = generate_ticket();
        ticket.daubs = vec![(0, 0), (0, 1), (0, 2)];
        assert!(!qualifies_ticket(&ticket, Category::Jaldi5));
        ticket.daubs.push((0, 3));
        assert!(qualifies_ticket(&ticket, Category::Jaldi5));
    }

    #[test]
    fn row_column_and_diagonal_detection_include_free_center() {
        let mut ticket = generate_ticket();
        ticket.daubs = vec![(2, 0), (2, 1), (2, 3), (2, 4)];
        assert!(qualifies_ticket(&ticket, Category::Row3));
        assert!(!qualifies_ticket(&ticket, Category::Row2));

        let mut ticket = generate_ticket();
        ticket.daubs = vec![(0, 2), (1, 2), (3, 2), (4, 2)];
        assert!(qualifies_ticket(&ticket, Category::Col3));
        assert!(!qualifies_ticket(&ticket, Category::Col2));

        let mut ticket = generate_ticket();
        ticket.daubs = vec![(0, 0), (1, 1), (3, 3), (4, 4)];
        assert!(qualifies_ticket(&ticket, Category::DiagDown));
        assert!(!qualifies_ticket(&ticket, Category::DiagUp));

        let mut ticket = generate_ticket();
        ticket.daubs = vec![(0, 4), (1, 3), (3, 1), (4, 0)];
        assert!(qualifies_ticket(&ticket, Category::DiagUp));
        assert!(!qualifies_ticket(&ticket, Category::DiagDown));
    }

    #[test]
    fn full_house_needs_every_square() {
        let ticket = generate_ticket();
        let cells = non_free_cells();
        let mut ticket = ticket;
        ticket.daubs = cells.iter().take(23).copied().collect();
        assert!(!qualifies_ticket(&ticket, Category::FullHouse));
        ticket.daubs = cells;
        assert!(qualifies_ticket(&ticket, Category::FullHouse));
    }

    #[test]
    fn undo_removes_daubs_and_invalidates_winner() {
        let mut state = started_state();
        add_player_with_daubs(
            &mut state,
            "key",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        let numbers: Vec<u8> = {
            let ticket = &state.game.players["key"].tickets[0];
            ticket
                .daubs
                .iter()
                .map(|&(r, c)| ticket.grid[r as usize][c as usize].unwrap())
                .collect()
        };
        state.game.called = numbers.iter().map(|n| Call { n: *n, at: 1 }).collect();

        let claim = add_claim(&mut state, "key", Category::Row1).unwrap();
        confirm_winner(&mut state, &claim.id).unwrap();
        assert!(state.game.winners.row1.is_some());

        undo_last_call(&mut state).unwrap();

        assert_eq!(
            state.game.players["key"].tickets[0].daubs.len(),
            4,
            "daubed number was removed"
        );
        assert!(state.game.winners.row1.is_none());
        assert_eq!(
            state
                .game
                .claims
                .iter()
                .find(|c| c.id == claim.id)
                .unwrap()
                .status,
            ClaimStatus::Rejected
        );
        assert_eq!(state.game.status, Status::Active);
    }

    #[test]
    fn clear_winner_restores_pending_claims() {
        let mut state = started_state();
        add_player_with_daubs(
            &mut state,
            "k1",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        add_player_with_daubs(
            &mut state,
            "k2",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        let first = add_claim(&mut state, "k1", Category::Row1).unwrap();
        let second = add_claim(&mut state, "k2", Category::Row1).unwrap();
        confirm_winner(&mut state, &first.id).unwrap();
        assert_eq!(
            state
                .game
                .claims
                .iter()
                .find(|c| c.id == second.id)
                .unwrap()
                .status,
            ClaimStatus::Rejected
        );

        clear_winner(&mut state, Category::Row1).unwrap();
        assert!(state.game.winners.row1.is_none());
        for claim in &state.game.claims {
            assert_eq!(claim.status, ClaimStatus::Pending);
        }
    }

    #[test]
    fn logout_player_removes_only_the_matching_player() {
        let mut state = State::new();
        let (player, _) = ensure_player(&mut state, "k1", "127.0.0.1", 1);
        let first_id = player.id.clone();
        let (player, _) = ensure_player(&mut state, "k2", "127.0.0.1", 1);
        let second_id = player.id.clone();

        logout_player(&mut state, &first_id).unwrap();

        assert!(!state.game.players.contains_key("k1"));
        assert!(state.game.players.contains_key("k2"));
        assert_eq!(state.game.players["k2"].id, second_id);
        assert_eq!(
            logout_player(&mut state, &first_id).unwrap_err().message,
            "Player not found"
        );
    }

    #[test]
    fn logout_all_players_clears_everyone() {
        let mut state = State::new();
        ensure_player(&mut state, "k1", "127.0.0.1", 1);
        ensure_player(&mut state, "k2", "127.0.0.1", 1);

        logout_all_players(&mut state).unwrap();

        assert!(state.game.players.is_empty());
    }

    #[test]
    fn cannot_log_out_players_after_the_game_starts() {
        let mut state = started_state();
        let (player, _) = ensure_player(&mut state, "k1", "127.0.0.1", 1);
        let id = player.id.clone();

        assert_eq!(logout_player(&mut state, &id).unwrap_err().status.as_u16(), 409);
        assert_eq!(logout_all_players(&mut state).unwrap_err().status.as_u16(), 409);
        assert!(state.game.players.contains_key("k1"));
    }

    #[test]
    fn reset_keeps_players_and_issues_new_tickets() {
        let mut state = started_state();
        let (player, _) = ensure_player(&mut state, "key", "127.0.0.1", 1);
        let player_id = player.id.clone();
        let old_ticket_id = player.tickets[0].id.clone();
        state.game.called.push(Call { n: 7, at: 1 });
        let old_game_number = state.game.number;

        reset_game(&mut state, 2);

        let player = &state.game.players["key"];
        assert_eq!(player.id, player_id);
        assert_eq!(player.tickets.len(), 2);
        assert_ne!(player.tickets[0].id, old_ticket_id);
        assert_eq!(state.game.number, old_game_number + 1);
        assert!(state.game.called.is_empty());
        assert!(state.game.claims.is_empty());
        assert!(state.game.winners.get(Category::Jaldi5).is_none());
        assert!(!state.game.started);
        assert_eq!(state.game.status, Status::Active);
    }

    #[test]
    fn status_finishes_only_when_every_enabled_category_is_won() {
        let mut state = started_state();
        state.categories = Categories::from_csv("row1,row2").unwrap();
        state.game.winners.row1 = Some("x".to_string());
        recalc_status(&mut state);
        assert_eq!(state.game.status, Status::Active);

        state.game.winners.row2 = Some("x".to_string());
        recalc_status(&mut state);
        assert_eq!(state.game.status, Status::Finished);
    }

    #[test]
    fn confirmed_winner_blocks_later_claims() {
        let mut state = started_state();
        add_player_with_daubs(
            &mut state,
            "k1",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        add_player_with_daubs(
            &mut state,
            "k2",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        let first = add_claim(&mut state, "k1", Category::Row1).unwrap();
        let second = add_claim(&mut state, "k2", Category::Row1).unwrap();
        assert_eq!(second.status, ClaimStatus::Pending);

        confirm_winner(&mut state, &first.id).unwrap();

        let other = state
            .game
            .claims
            .iter()
            .find(|claim| claim.id == second.id)
            .unwrap();
        assert_eq!(other.status, ClaimStatus::Rejected);
        assert_eq!(other.reason.as_deref(), Some("Category already won"));

        let error = add_claim(&mut state, "k2", Category::Row1).unwrap_err();
        assert_eq!(error.status.as_u16(), 409);
        assert_eq!(error.message, "Prize already won");
    }

    #[test]
    fn play_requires_a_started_game() {
        let mut state = State::new();
        add_player_with_daubs(
            &mut state,
            "key",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        assert!(call_next(&mut state).is_err());
        assert!(add_claim(&mut state, "key", Category::Row1).is_err());

        start_game(&mut state).unwrap();
        assert!(state.game.started);
        assert!(call_next(&mut state).is_ok());
        assert!(start_game(&mut state).is_err());
    }

    #[test]
    fn call_next_never_repeats_numbers() {
        let mut state = started_state();
        let mut seen = BTreeSet::new();
        for _ in 0..75 {
            let call = call_next(&mut state).unwrap();
            assert!(seen.insert(call.n));
        }
        assert!(call_next(&mut state).is_err());
    }

    #[test]
    fn game_default_has_number_one_and_active() {
        let game = Game::new();
        assert_eq!(game.number, 1);
        assert_eq!(game.status, Status::Active);
    }
}
