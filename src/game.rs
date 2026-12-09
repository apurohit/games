use std::collections::{BTreeMap, BTreeSet};

use rand::seq::{IndexedRandom, SliceRandom};

use crate::auth::{self, ApiError};
use crate::model::{
    now_ms, random_claim_id, random_player_id, random_ticket_id, BuddyPairPhase, Call, Categories,
    Category, Claim, ClaimReason, ClaimStatus, Game, GameKind, Player, State, Status, Ticket,
    TriviaPhase, CATEGORY_ORDER,
};

pub fn require_kind(game: &Game, kind: GameKind) -> Result<(), ApiError> {
    if game.kind != kind {
        return Err(ApiError::bad("Wrong game type for this action"));
    }
    Ok(())
}

pub fn require_active(game: &Game) -> Result<(), ApiError> {
    if game.status != Status::Active {
        return Err(ApiError::conflict("Game is finished"));
    }
    Ok(())
}

/// Rows of the middle column that hold a number; row 2 is the free space.
const MIDDLE_ROWS: [usize; 4] = [0, 1, 3, 4];

pub fn generate_ticket() -> Ticket {
    let mut grid = [[None; 5]; 5];
    let ranges = [(1u8, 15u8), (16, 30), (31, 45), (46, 60), (61, 75)];
    let mut rng = rand::rng();

    for (c, (lo, hi)) in ranges.iter().copied().enumerate() {
        // The middle column fills four cells, not five. Dealing it five and dropping
        // the middle value would throw away the median of the draw and bias the
        // column towards its lowest and highest numbers.
        let free_center = c == 2;
        let mut pool: Vec<u8> = (lo..=hi).collect();
        pool.shuffle(&mut rng);
        let dealt = if free_center { MIDDLE_ROWS.len() } else { 5 };
        let mut numbers: Vec<u8> = pool.into_iter().take(dealt).collect();
        numbers.sort_unstable();
        for (index, number) in numbers.into_iter().enumerate() {
            let r = if free_center {
                MIDDLE_ROWS[index]
            } else {
                index
            };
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

/// Cells forming the fixed pattern of a line-based category. `Jaldi5` and
/// `FullHouse` have no fixed pattern and are handled separately.
fn pattern_cells(category: Category) -> Vec<(usize, usize)> {
    match category {
        Category::Row1 => (0..5).map(|c| (0, c)).collect(),
        Category::Row2 => (0..5).map(|c| (1, c)).collect(),
        Category::Row3 => (0..5).map(|c| (2, c)).collect(),
        Category::Row4 => (0..5).map(|c| (3, c)).collect(),
        Category::Row5 => (0..5).map(|c| (4, c)).collect(),
        Category::Col1 => (0..5).map(|r| (r, 0)).collect(),
        Category::Col2 => (0..5).map(|r| (r, 1)).collect(),
        Category::Col3 => (0..5).map(|r| (r, 2)).collect(),
        Category::Col4 => (0..5).map(|r| (r, 3)).collect(),
        Category::Col5 => (0..5).map(|r| (r, 4)).collect(),
        Category::DiagDown => (0..5).map(|i| (i, i)).collect(),
        Category::DiagUp => (0..5).map(|i| (i, 4 - i)).collect(),
        Category::Jaldi5 | Category::FullHouse => Vec::new(),
    }
}

/// Timestamp of the call that completed `category` on `ticket`: the pattern number
/// called last. The free space counts as already marked. Returns `None` when the
/// ticket does not qualify or its pattern includes a number that was never called.
pub fn winning_call_at(game: &Game, ticket: &Ticket, category: Category) -> Option<u64> {
    if !qualifies_ticket(ticket, category) {
        return None;
    }
    let called_at: BTreeMap<u8, u64> = game.called.iter().map(|call| (call.n, call.at)).collect();
    let cell_at = |r: usize, c: usize| -> Option<u64> {
        ticket.grid[r][c].and_then(|number| called_at.get(&number).copied())
    };
    let times: Vec<u64> = match category {
        Category::Jaldi5 => {
            // The free space is one of the five marks, so the fourth daub completes
            // the prize when daubs follow the calls.
            let mut daub_times: Vec<u64> = ticket
                .daubs
                .iter()
                .filter_map(|&(r, c)| cell_at(r as usize, c as usize))
                .collect();
            daub_times.sort_unstable();
            daub_times.into_iter().take(4).collect()
        }
        Category::FullHouse => (0..5)
            .flat_map(|r| (0..5).map(move |c| (r, c)))
            .filter_map(|(r, c)| cell_at(r, c))
            .collect(),
        _ => pattern_cells(category)
            .into_iter()
            .filter_map(|(r, c)| cell_at(r, c))
            .collect(),
    };
    times.into_iter().max()
}

/// Delay between the first moment `player` could have claimed `category` and the
/// claim itself. A player holding several qualifying tickets reacted to the
/// earliest one.
fn claim_response_ms(
    game: &Game,
    player: &Player,
    category: Category,
    claimed_at: u64,
) -> Option<u64> {
    player
        .tickets
        .iter()
        .filter_map(|ticket| winning_call_at(game, ticket, category))
        .min()
        .map(|winning_at| claimed_at.saturating_sub(winning_at))
}

pub fn ensure_player<'a>(
    game: &'a mut Game,
    key: &str,
    ip: &str,
    _tickets_per_player: usize,
) -> (&'a mut Player, bool) {
    if !game.players.contains_key(key) {
        let mut id = random_player_id();
        while game.players.values().any(|player| player.id == id) {
            id = random_player_id();
        }
        let tickets = if game.kind == GameKind::Bingo {
            vec![generate_ticket()]
        } else {
            Vec::new()
        };
        let player = Player {
            id,
            name: None,
            ip: ip.to_string(),
            created_at: now_ms(),
            tickets,
        };
        game.players.insert(key.to_string(), player);
        return (game.players.get_mut(key).expect("just inserted"), true);
    }

    let player = game.players.get_mut(key).expect("entry exists");
    let changed = player.ip != ip;
    if changed {
        player.ip = ip.to_string();
    }
    (player, changed)
}

pub fn add_ticket<'a>(game: &'a mut Game, key: &str, limit: usize) -> Result<&'a Ticket, ApiError> {
    require_kind(game, GameKind::Bingo)?;
    if game.started {
        return Err(ApiError::conflict(
            "Cannot add a card after the game has started",
        ));
    }
    let player = game
        .players
        .get_mut(key)
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    if player.tickets.len() >= limit {
        return Err(ApiError::conflict(format!(
            "You can have at most {limit} card{}",
            if limit == 1 { "" } else { "s" }
        )));
    }
    player.tickets.push(generate_ticket());
    Ok(player.tickets.last().expect("just pushed"))
}

fn player_qualifies(game: &Game, player_id: &str, category: Category) -> bool {
    game.players
        .values()
        .any(|player| player.id == player_id && qualifies_player(player, category))
}

pub fn call_next(game: &mut Game) -> Result<Call, ApiError> {
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    if game.status == Status::Finished {
        return Err(ApiError::conflict("Game is finished"));
    }
    let called: BTreeSet<u8> = game.called.iter().map(|call| call.n).collect();
    let remaining: Vec<u8> = (1..=75).filter(|n| !called.contains(n)).collect();
    if remaining.is_empty() {
        return Err(ApiError::conflict("All numbers have been called"));
    }
    let n = *remaining
        .choose(&mut rand::rng())
        .expect("remaining is non-empty");
    let call = Call { n, at: now_ms() };
    game.called.push(call.clone());
    Ok(call)
}

pub fn undo_last_call(game: &mut Game) -> Result<Call, ApiError> {
    let call = game
        .called
        .pop()
        .ok_or_else(|| ApiError::conflict("No numbers to undo"))?;

    for player in game.players.values_mut() {
        for ticket in player.tickets.iter_mut() {
            let grid = ticket.grid;
            ticket
                .daubs
                .retain(|&(r, c)| grid[r as usize][c as usize] != Some(call.n));
        }
    }

    revoke_and_restore(game);
    recalc_status(game);
    Ok(call)
}

pub fn add_claim(game: &mut Game, player_key: &str, category: Category) -> Result<Claim, ApiError> {
    if !game.categories.get(category) {
        return Err(ApiError::bad("Category is disabled"));
    }
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    if game.status != Status::Active {
        return Err(ApiError::conflict("Game is finished"));
    }
    if game.winners.get(category).is_some() {
        return Err(ApiError::conflict("Prize already won"));
    }

    let at = now_ms();
    let (player_id, qualifies, response_ms) = {
        let player = game
            .players
            .get(player_key)
            .ok_or_else(|| ApiError::not_found("Player not found"))?;
        (
            player.id.clone(),
            qualifies_player(player, category),
            claim_response_ms(game, player, category, at),
        )
    };
    if !qualifies {
        return Err(ApiError::bad("Your ticket does not qualify yet"));
    }
    if game.claims.iter().any(|claim| {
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
        at,
        response_ms,
        status: ClaimStatus::Pending,
        reason: None,
    };
    game.claims.push(claim.clone());
    Ok(claim)
}

pub fn confirm_winner(game: &mut Game, claim_id: &str) -> Result<(), ApiError> {
    let index = game
        .claims
        .iter()
        .position(|claim| claim.id == claim_id)
        .ok_or_else(|| ApiError::not_found("Claim not found"))?;
    let category = game.claims[index].category;

    if !game.categories.get(category) {
        return Err(ApiError::conflict("Category is disabled"));
    }
    if game.claims[index].status != ClaimStatus::Pending {
        return Err(ApiError::conflict("Claim is not pending"));
    }
    if game.winners.get(category).is_some() {
        return Err(ApiError::conflict("Prize already won"));
    }

    game.claims[index].status = ClaimStatus::Winner;
    game.claims[index].reason = None;
    let winner_claim_id = game.claims[index].id.clone();
    game.winners.set(category, Some(winner_claim_id));

    for claim in game.claims.iter_mut() {
        if claim.category == category && claim.status == ClaimStatus::Pending {
            claim.status = ClaimStatus::Rejected;
            claim.reason = Some(ClaimReason::CategoryAlreadyWon);
        }
    }

    recalc_status(game);
    Ok(())
}

pub fn clear_winner(game: &mut Game, category: Category) -> Result<(), ApiError> {
    let winner_id = game
        .winners
        .get(category)
        .cloned()
        .ok_or_else(|| ApiError::conflict("No winner to clear"))?;

    if let Some(claim) = game.claims.iter_mut().find(|c| c.id == winner_id) {
        claim.status = ClaimStatus::Pending;
        claim.reason = None;
    }
    game.winners.set(category, None);
    restore_rejected(game, category);
    recalc_status(game);
    Ok(())
}

pub fn set_categories(game: &mut Game, categories: Categories) -> Result<(), ApiError> {
    if game.started {
        return Err(ApiError::conflict(
            "Categories are locked once the game has started",
        ));
    }
    if !categories.any_enabled() {
        return Err(ApiError::bad("At least one category must be enabled"));
    }
    let previously_enabled = game.categories.enabled();
    game.categories = categories;

    for category in previously_enabled {
        if !game.categories.get(category) {
            for claim in game.claims.iter_mut() {
                if claim.category == category && claim.status == ClaimStatus::Pending {
                    claim.status = ClaimStatus::Rejected;
                    claim.reason = Some(ClaimReason::CategoryDisabled);
                }
            }
        }
    }

    recalc_status(game);
    Ok(())
}

pub fn start_game(game: &mut Game) -> Result<(), ApiError> {
    require_kind(game, GameKind::Bingo)?;
    if game.started {
        return Err(ApiError::conflict("Game already started"));
    }
    if !game.categories.any_enabled() {
        return Err(ApiError::bad("At least one category must be enabled"));
    }
    game.started = true;
    game.started_at = now_ms();
    recalc_status(game);
    Ok(())
}

pub fn logout_player(game: &mut Game, player_id: &str) -> Result<(), ApiError> {
    if game.started {
        return Err(ApiError::conflict(
            "Cannot log out players after the game has started",
        ));
    }
    let key = game
        .players
        .iter()
        .find(|(_, player)| player.id == player_id)
        .map(|(key, _)| key.clone())
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    crate::buddy::forget_player(game, &key);
    game.players.remove(&key);
    Ok(())
}

pub fn logout_all_players(game: &mut Game) -> Result<(), ApiError> {
    if game.started {
        return Err(ApiError::conflict(
            "Cannot log out players after the game has started",
        ));
    }
    game.players.clear();
    game.buddy.selections.clear();
    Ok(())
}

fn clean_password(raw: &str) -> Result<&str, ApiError> {
    let password = raw.trim();
    if password.is_empty() || password.chars().count() > 64 {
        return Err(ApiError::bad("Game password must be 1-64 characters"));
    }
    Ok(password)
}

fn password_in_use(state: &State, password: &str, except_game_id: Option<&str>) -> bool {
    state.games.iter().any(|game| {
        game.status != Status::Finished
            && Some(game.id.as_str()) != except_game_id
            && !game.password_hash.is_empty()
            && auth::game_password_matches(password, &game.password_hash)
    })
}

pub fn create_game<'a>(
    state: &'a mut State,
    password: &str,
    kind: GameKind,
    categories: Categories,
) -> Result<&'a mut Game, ApiError> {
    let password = clean_password(password)?;
    if password_in_use(state, password, None) {
        return Err(ApiError::conflict("Password already in use"));
    }
    let hash = auth::hash_game_password(password);
    let number = state.next_game_number.max(1);
    state.next_game_number = number + 1;
    state.games.push(Game::new(number, kind, categories));
    let game = state.games.last_mut().expect("just pushed");
    game.password_hash = hash;
    Ok(game)
}

pub fn set_game_password(state: &mut State, game_id: &str, password: &str) -> Result<(), ApiError> {
    {
        let game = state
            .games
            .iter()
            .find(|game| game.id == game_id)
            .ok_or_else(|| ApiError::not_found("Game not found"))?;
        if game.status == Status::Finished {
            return Err(ApiError::conflict("Game is finished"));
        }
    }
    let password = clean_password(password)?;
    if password_in_use(state, password, Some(game_id)) {
        return Err(ApiError::conflict("Password already in use"));
    }
    get_game_mut(state, game_id)?.password_hash = auth::hash_game_password(password);
    Ok(())
}

/// A game that leaves `Finished` must not keep a password that another open game
/// may already use. Salted Argon2 hashes cannot be compared, so reopening always
/// clears the password and the admin sets a new one.
pub fn clear_password_on_reactivate(state: &mut State, game_id: &str) {
    if let Some(game) = state.games.iter_mut().find(|game| game.id == game_id) {
        game.password_hash.clear();
    }
}

pub fn get_game_mut<'a>(state: &'a mut State, game_id: &str) -> Result<&'a mut Game, ApiError> {
    state
        .games
        .iter_mut()
        .find(|game| game.id == game_id)
        .ok_or_else(|| ApiError::not_found("Game not found"))
}

pub fn game_kind(state: &State, game_id: &str) -> Result<GameKind, ApiError> {
    state
        .games
        .iter()
        .find(|game| game.id == game_id)
        .map(|game| game.kind)
        .ok_or_else(|| ApiError::not_found("Game not found"))
}

pub fn take_game(state: &mut State, game_id: &str) -> Result<Game, ApiError> {
    let index = state
        .games
        .iter()
        .position(|game| game.id == game_id)
        .ok_or_else(|| ApiError::not_found("Game not found"))?;
    Ok(state.games.remove(index))
}

pub enum LoginMatch<'a> {
    Open(&'a Game),
    Ended,
    None,
}

pub fn find_login_game<'a>(state: &'a State, provided: &str) -> LoginMatch<'a> {
    let provided = provided.trim();
    if provided.is_empty() {
        return LoginMatch::None;
    }
    for game in &state.games {
        if game.status != Status::Finished
            && !game.password_hash.is_empty()
            && auth::game_password_matches(provided, &game.password_hash)
        {
            return LoginMatch::Open(game);
        }
    }
    for game in &state.games {
        if game.status == Status::Finished
            && !game.password_hash.is_empty()
            && auth::game_password_matches(provided, &game.password_hash)
        {
            return LoginMatch::Ended;
        }
    }
    LoginMatch::None
}

fn restore_rejected(game: &mut Game, category: Category) {
    let promote: Vec<String> = game
        .claims
        .iter()
        .filter(|claim| {
            claim.category == category
                && claim.status == ClaimStatus::Rejected
                && claim.reason == Some(ClaimReason::CategoryAlreadyWon)
                && player_qualifies(game, &claim.player_id, category)
        })
        .map(|claim| claim.id.clone())
        .collect();

    for id in promote {
        if let Some(claim) = game.claims.iter_mut().find(|c| c.id == id) {
            claim.status = ClaimStatus::Pending;
            claim.reason = None;
        }
    }
}

fn revoke_and_restore(game: &mut Game) {
    let mut cleared = Vec::new();
    for category in CATEGORY_ORDER {
        let Some(winner_id) = game.winners.get(category).cloned() else {
            continue;
        };
        let still_qualifies = game
            .claims
            .iter()
            .find(|claim| claim.id == winner_id)
            .map(|claim| player_qualifies(game, &claim.player_id, category))
            .unwrap_or(false);

        if !still_qualifies {
            if let Some(claim) = game.claims.iter_mut().find(|claim| claim.id == winner_id) {
                claim.status = ClaimStatus::Rejected;
                claim.reason = Some(ClaimReason::InvalidatedByUndo);
            }
            cleared.push(category);
        }
    }
    for category in cleared {
        game.winners.set(category, None);
    }

    let invalid: Vec<String> = game
        .claims
        .iter()
        .filter(|claim| {
            claim.status == ClaimStatus::Pending
                && !player_qualifies(game, &claim.player_id, claim.category)
        })
        .map(|claim| claim.id.clone())
        .collect();
    for id in invalid {
        if let Some(claim) = game.claims.iter_mut().find(|c| c.id == id) {
            claim.status = ClaimStatus::Rejected;
            claim.reason = Some(ClaimReason::NoLongerQualifies);
        }
    }

    for category in CATEGORY_ORDER {
        if game.winners.get(category).is_none() {
            restore_rejected(game, category);
        }
    }
}

pub fn recalc_status(game: &mut Game) {
    if game.kind == GameKind::Trivia {
        game.status = if game.started && game.trivia.phase == TriviaPhase::Done {
            Status::Finished
        } else {
            Status::Active
        };
        return;
    }
    if game.kind == GameKind::BuddyQuiz {
        let finished = game.started
            && !game.buddy.pairs.is_empty()
            && game
                .buddy
                .pairs
                .iter()
                .all(|pair| pair.phase == BuddyPairPhase::Done);
        game.status = if finished {
            Status::Finished
        } else {
            Status::Active
        };
        return;
    }
    if !game.started {
        game.status = Status::Active;
        return;
    }
    let enabled = game.categories.enabled();
    let finished =
        !enabled.is_empty() && enabled.iter().all(|cat| game.winners.get(*cat).is_some());
    game.status = if finished {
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

    fn add_player_with_daubs(game: &mut Game, key: &str, daubs: Vec<(u8, u8)>) {
        let (player, _) = ensure_player(game, key, "127.0.0.1", 1);
        player.tickets[0].daubs = daubs;
    }

    fn started_game(categories: Categories) -> Game {
        let mut game = Game::new(1, GameKind::Bingo, categories);
        game.started = true;
        game
    }

    #[test]
    fn winning_call_is_the_last_pattern_number_called() {
        let mut game = started_game(Categories::default());
        let mut ticket = generate_ticket();
        let top_row: Vec<u8> = (0..5)
            .map(|c| ticket.grid[0][c].expect("row numbers"))
            .collect();
        for (index, number) in top_row.iter().enumerate() {
            game.called.push(Call {
                n: *number,
                at: 1_000 + index as u64 * 1_000,
            });
        }
        ticket.daubs = (0..5).map(|c| (0u8, c as u8)).collect();

        assert_eq!(winning_call_at(&game, &ticket, Category::Row1), Some(5_000));
        assert_eq!(winning_call_at(&game, &ticket, Category::Row2), None);
    }

    #[test]
    fn claim_records_response_time_from_the_winning_call() {
        let mut game = started_game(Categories::default());
        let (player, _) = ensure_player(&mut game, "k1", "127.0.0.1", 1);
        let top_row: Vec<u8> = (0..5)
            .map(|c| player.tickets[0].grid[0][c].expect("row numbers"))
            .collect();
        let winning_at = now_ms().saturating_sub(2_300);
        for (index, number) in top_row.iter().enumerate() {
            let at = if index == 4 {
                winning_at
            } else {
                winning_at.saturating_sub(10_000)
            };
            game.called.push(Call { n: *number, at });
        }
        game.players.get_mut("k1").expect("player").tickets[0].daubs =
            (0..5).map(|c| (0u8, c as u8)).collect();

        let claim = add_claim(&mut game, "k1", Category::Row1).expect("claim");
        let response = claim.response_ms.expect("response time is recorded");
        assert!(response >= 2_300, "response {response} ms");
    }

    #[test]
    fn ticket_columns_are_sorted_and_in_range() {
        let ticket = generate_ticket();
        for (c, previous) in [0u8; 5].iter_mut().enumerate() {
            let lo = (c * 15 + 1) as u8;
            let hi = lo + 14;
            for (r, row) in ticket.grid.iter().enumerate() {
                if r == 2 && c == 2 {
                    assert!(row[c].is_none());
                    continue;
                }
                let n = row[c].expect("number");
                assert!(n >= lo && n <= hi, "column {c} value {n} out of range");
                assert!(n > *previous, "column {c} not sorted");
                *previous = n;
            }
        }
    }

    #[test]
    fn ticket_numbers_are_uniform_in_every_column() {
        const TICKETS: usize = 4000;

        let mut counts = [0usize; 76];
        for _ in 0..TICKETS {
            let ticket = generate_ticket();
            assert!(ticket.grid[2][2].is_none(), "center is the free space");
            let mut filled = 0;
            for (r, row) in ticket.grid.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    if r == 2 && c == 2 {
                        continue;
                    }
                    let n = cell.expect("every other cell holds a number") as usize;
                    counts[n] += 1;
                    filled += 1;
                }
            }
            assert_eq!(filled, 24, "a card has 24 numbers");
        }

        // Every column deals five of its fifteen numbers, except the middle one, which
        // deals four because the center is free.
        for (n, count) in counts.iter().enumerate().skip(1) {
            let expected = if (n - 1) / 15 == 2 {
                TICKETS * 4 / 15
            } else {
                TICKETS * 5 / 15
            };
            let count = *count;
            // A biased middle column puts about 1.25x the expected count on its ends;
            // this window is 1.5x wide, so it fails for bias but not for sampling noise.
            assert!(
                count > expected * 3 / 4 && count < expected * 5 / 4,
                "number {n} drawn {count} times, expected about {expected}"
            );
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
        let mut game = started_game(Categories::default());
        add_player_with_daubs(
            &mut game,
            "key",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        let numbers: Vec<u8> = {
            let ticket = &game.players["key"].tickets[0];
            ticket
                .daubs
                .iter()
                .map(|&(r, c)| ticket.grid[r as usize][c as usize].unwrap())
                .collect()
        };
        game.called = numbers.iter().map(|n| Call { n: *n, at: 1 }).collect();

        let claim = add_claim(&mut game, "key", Category::Row1).unwrap();
        confirm_winner(&mut game, &claim.id).unwrap();
        assert!(game.winners.get(Category::Row1).is_some());

        undo_last_call(&mut game).unwrap();

        assert_eq!(
            game.players["key"].tickets[0].daubs.len(),
            4,
            "daubed number was removed"
        );
        assert!(game.winners.get(Category::Row1).is_none());
        assert_eq!(
            game.claims
                .iter()
                .find(|c| c.id == claim.id)
                .unwrap()
                .status,
            ClaimStatus::Rejected
        );
        assert_eq!(game.status, Status::Active);
    }

    #[test]
    fn clear_winner_restores_pending_claims() {
        let mut game = started_game(Categories::default());
        add_player_with_daubs(
            &mut game,
            "k1",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        add_player_with_daubs(
            &mut game,
            "k2",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        let first = add_claim(&mut game, "k1", Category::Row1).unwrap();
        let second = add_claim(&mut game, "k2", Category::Row1).unwrap();
        confirm_winner(&mut game, &first.id).unwrap();
        assert_eq!(
            game.claims
                .iter()
                .find(|c| c.id == second.id)
                .unwrap()
                .status,
            ClaimStatus::Rejected
        );

        clear_winner(&mut game, Category::Row1).unwrap();
        assert!(game.winners.get(Category::Row1).is_none());
        for claim in &game.claims {
            assert_eq!(claim.status, ClaimStatus::Pending);
        }
    }

    #[test]
    fn logout_player_removes_only_the_matching_player() {
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        let (player, _) = ensure_player(&mut game, "k1", "127.0.0.1", 1);
        let first_id = player.id.clone();
        let (player, _) = ensure_player(&mut game, "k2", "127.0.0.1", 1);
        let second_id = player.id.clone();

        logout_player(&mut game, &first_id).unwrap();

        assert!(!game.players.contains_key("k1"));
        assert!(game.players.contains_key("k2"));
        assert_eq!(game.players["k2"].id, second_id);
        assert_eq!(
            logout_player(&mut game, &first_id).unwrap_err().message,
            "Player not found"
        );
    }

    #[test]
    fn logout_all_players_clears_everyone() {
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        ensure_player(&mut game, "k1", "127.0.0.1", 1);
        ensure_player(&mut game, "k2", "127.0.0.1", 1);

        logout_all_players(&mut game).unwrap();

        assert!(game.players.is_empty());
    }

    #[test]
    fn cannot_log_out_players_after_the_game_starts() {
        let mut game = started_game(Categories::default());
        let (player, _) = ensure_player(&mut game, "k1", "127.0.0.1", 1);
        let id = player.id.clone();

        assert_eq!(
            logout_player(&mut game, &id).unwrap_err().status.as_u16(),
            409
        );
        assert_eq!(
            logout_all_players(&mut game).unwrap_err().status.as_u16(),
            409
        );
        assert!(game.players.contains_key("k1"));
    }

    #[test]
    fn passwords_are_unique_among_open_games() {
        let mut state = State::new();
        create_game(&mut state, "alpha", GameKind::Bingo, Categories::default()).unwrap();
        let err =
            create_game(&mut state, "alpha", GameKind::Bingo, Categories::default()).unwrap_err();
        assert_eq!(err.status.as_u16(), 409);
        assert_eq!(err.message, "Password already in use");
    }

    #[test]
    fn open_game_password_frees_up_after_finish() {
        let mut state = State::new();
        create_game(&mut state, "alpha", GameKind::Bingo, Categories::default()).unwrap();
        state.games[0].status = Status::Finished;
        create_game(&mut state, "alpha", GameKind::Bingo, Categories::default()).unwrap();
        assert_eq!(state.games.len(), 2);
    }

    #[test]
    fn creating_games_allocates_increasing_numbers() {
        let mut state = State::new();
        create_game(&mut state, "one", GameKind::Bingo, Categories::default()).unwrap();
        create_game(&mut state, "two", GameKind::Bingo, Categories::default()).unwrap();
        assert_eq!(state.games[0].number, 1);
        assert_eq!(state.games[1].number, 2);
        assert_eq!(state.next_game_number, 3);
    }

    #[test]
    fn games_keep_calls_and_players_separate() {
        let mut state = State::new();
        let first = create_game(&mut state, "one", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        let second = create_game(&mut state, "two", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        start_game(get_game_mut(&mut state, &first).unwrap()).unwrap();
        ensure_player(
            get_game_mut(&mut state, &first).unwrap(),
            "p1",
            "127.0.0.1",
            1,
        );
        call_next(get_game_mut(&mut state, &first).unwrap()).unwrap();

        assert_eq!(state.games[0].called.len(), 1);
        assert_eq!(state.games[1].called.len(), 0);
        assert!(state.games[0].players.contains_key("p1"));
        assert!(!state.games[1].players.contains_key("p1"));
        assert_eq!(state.games[0].id, first);
        assert_eq!(state.games[1].id, second);
    }

    #[test]
    fn password_validation_and_lifecycle() {
        let mut state = State::new();
        assert_eq!(
            create_game(&mut state, "   ", GameKind::Bingo, Categories::default())
                .unwrap_err()
                .status
                .as_u16(),
            400
        );
        assert_eq!(
            create_game(
                &mut state,
                &"x".repeat(65),
                GameKind::Bingo,
                Categories::default()
            )
            .unwrap_err()
            .status
            .as_u16(),
            400
        );
        let first = create_game(&mut state, "one", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        let second = create_game(&mut state, "two", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();

        {
            let game = get_game_mut(&mut state, &first).unwrap();
            start_game(game).unwrap();
        }
        set_game_password(&mut state, &first, "changed").unwrap();
        assert_eq!(
            set_game_password(&mut state, &second, "changed")
                .unwrap_err()
                .message,
            "Password already in use"
        );

        get_game_mut(&mut state, &second).unwrap().status = Status::Finished;
        let finished_error = set_game_password(&mut state, &second, "brand-new").unwrap_err();
        assert_eq!(finished_error.status.as_u16(), 409);
        assert_eq!(finished_error.message, "Game is finished");
        assert_eq!(
            set_game_password(&mut state, "G-missing", "fresh")
                .unwrap_err()
                .status
                .as_u16(),
            404
        );
    }

    #[test]
    fn reactivated_game_clears_its_password() {
        let mut state = State::new();
        let first = create_game(&mut state, "alpha", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        get_game_mut(&mut state, &first).unwrap().status = Status::Finished;
        create_game(&mut state, "alpha", GameKind::Bingo, Categories::default()).unwrap();

        get_game_mut(&mut state, &first).unwrap().status = Status::Active;
        clear_password_on_reactivate(&mut state, &first);

        assert!(state.games[0].password_hash.is_empty());
        assert!(!state.games[1].password_hash.is_empty());
    }

    #[test]
    fn login_trims_the_same_way_as_creation() {
        let mut state = State::new();
        create_game(
            &mut state,
            "  alpha  ",
            GameKind::Bingo,
            Categories::default(),
        )
        .unwrap();
        assert!(matches!(
            find_login_game(&state, "alpha"),
            LoginMatch::Open(_)
        ));
        assert!(matches!(
            find_login_game(&state, "  alpha  "),
            LoginMatch::Open(_)
        ));
    }

    #[test]
    fn login_matches_open_then_ended_games() {
        let mut state = State::new();
        let open = create_game(&mut state, "open", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        let finished = create_game(&mut state, "done", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        get_game_mut(&mut state, &finished).unwrap().status = Status::Finished;

        match find_login_game(&state, "open") {
            LoginMatch::Open(game) => assert_eq!(game.id, open),
            _ => panic!("expected the open game to match"),
        }
        assert!(matches!(find_login_game(&state, "done"), LoginMatch::Ended));
        assert!(matches!(find_login_game(&state, "nope"), LoginMatch::None));
        assert!(matches!(find_login_game(&state, ""), LoginMatch::None));
    }

    #[test]
    fn take_game_removes_only_the_named_game() {
        let mut state = State::new();
        let first = create_game(&mut state, "one", GameKind::Bingo, Categories::default())
            .unwrap()
            .id
            .clone();
        create_game(&mut state, "two", GameKind::Bingo, Categories::default()).unwrap();
        let removed = take_game(&mut state, &first).unwrap();
        assert_eq!(removed.id, first);
        assert_eq!(state.games.len(), 1);
        assert_eq!(
            take_game(&mut state, &first).unwrap_err().status.as_u16(),
            404
        );
    }

    #[test]
    fn status_finishes_only_when_every_enabled_category_is_won() {
        let mut game = started_game(Categories::default());
        game.categories = Categories::from_csv("row1,row2").unwrap();
        game.winners.set(Category::Row1, Some("x".to_string()));
        recalc_status(&mut game);
        assert_eq!(game.status, Status::Active);

        game.winners.set(Category::Row2, Some("x".to_string()));
        recalc_status(&mut game);
        assert_eq!(game.status, Status::Finished);
    }

    #[test]
    fn confirmed_winner_blocks_later_claims() {
        let mut game = started_game(Categories::default());
        add_player_with_daubs(
            &mut game,
            "k1",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );
        add_player_with_daubs(
            &mut game,
            "k2",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        let first = add_claim(&mut game, "k1", Category::Row1).unwrap();
        let second = add_claim(&mut game, "k2", Category::Row1).unwrap();
        assert_eq!(second.status, ClaimStatus::Pending);

        confirm_winner(&mut game, &first.id).unwrap();

        let other = game
            .claims
            .iter()
            .find(|claim| claim.id == second.id)
            .unwrap();
        assert_eq!(other.status, ClaimStatus::Rejected);
        assert_eq!(other.reason, Some(ClaimReason::CategoryAlreadyWon));

        let error = add_claim(&mut game, "k2", Category::Row1).unwrap_err();
        assert_eq!(error.status.as_u16(), 409);
        assert_eq!(error.message, "Prize already won");
    }

    #[test]
    fn play_requires_a_started_game() {
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        add_player_with_daubs(
            &mut game,
            "key",
            vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 4)],
        );

        assert!(call_next(&mut game).is_err());
        assert!(add_claim(&mut game, "key", Category::Row1).is_err());

        start_game(&mut game).unwrap();
        assert!(game.started);
        assert!(call_next(&mut game).is_ok());
        assert!(start_game(&mut game).is_err());
    }

    #[test]
    fn call_next_never_repeats_numbers() {
        let mut game = started_game(Categories::default());
        let mut seen = BTreeSet::new();
        for _ in 0..75 {
            let call = call_next(&mut game).unwrap();
            assert!(seen.insert(call.n));
        }
        assert!(call_next(&mut game).is_err());
    }

    #[test]
    fn game_new_starts_as_a_lobby() {
        let game = Game::new(7, GameKind::Bingo, Categories::default());
        assert_eq!(game.number, 7);
        assert_eq!(game.status, Status::Active);
        assert!(!game.started);
        assert!(game.password_hash.is_empty());
    }

    #[test]
    fn require_active_rejects_finished_games() {
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        assert!(require_active(&game).is_ok());
        game.status = Status::Finished;
        assert_eq!(
            require_active(&game).unwrap_err().message,
            "Game is finished"
        );
    }

    #[test]
    fn bingo_actions_reject_trivia_games() {
        let game = Game::new(1, GameKind::Trivia, Categories::default());
        assert_eq!(
            require_kind(&game, GameKind::Bingo).unwrap_err().message,
            "Wrong game type for this action"
        );
    }

    #[test]
    fn players_start_with_one_ticket_and_add_up_to_the_limit() {
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        let (player, _) = ensure_player(&mut game, "k", "127.0.0.1", 4);
        assert_eq!(player.tickets.len(), 1);

        add_ticket(&mut game, "k", 3).unwrap();
        assert_eq!(game.players["k"].tickets.len(), 2);
        add_ticket(&mut game, "k", 3).unwrap();
        assert_eq!(game.players["k"].tickets.len(), 3);
        assert_eq!(
            add_ticket(&mut game, "k", 3).unwrap_err().status.as_u16(),
            409
        );

        game.started = true;
        assert_eq!(
            add_ticket(&mut game, "k", 6).unwrap_err().status.as_u16(),
            409
        );
    }

    #[test]
    fn trivia_players_get_no_tickets() {
        let mut game = Game::new(1, GameKind::Trivia, Categories::default());
        let (player, _) = ensure_player(&mut game, "k", "127.0.0.1", 3);
        assert!(player.tickets.is_empty());
        assert_eq!(
            add_ticket(&mut game, "k", 3).unwrap_err().status.as_u16(),
            400
        );
    }
}
