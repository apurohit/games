# Bingo

Bingo is entered with its own game password. One admin draws numbers and players daub only the numbers that have been called on their 5x5 tickets.

## Rules

- The admin creates each game in the **Games** panel with its own password. Creating a game opens a lobby; players who enter that password get one ticket and see "Awaiting new game…" until the admin picks its prize categories and presses Start Game. While the lobby is open, a player can add more cards up to `TICKETS_PER_PLAYER`.
- Several games can be in progress at once. Each game has its own players, tickets, calls, claims and winners, and the admin selects which game to control from **Games**.
- Before starting a game, the admin can force-logout individual players from **Active players**, or choose **Log out all players**. A logged-out browser must enter the game password again and rejoins as a new player.
- A password identifies exactly one open game, so it must be unique among open games. The admin can change a game's password while it is open; this only affects future logins.
- A browser session belongs to one game at a time: joining a different game replaces the previous login, and the earlier room keeps that player record. Use another browser or device to play two rooms.
- Game passwords are stored as salted Argon2id hashes. If a finished game is reopened (clear a winner or undo a call), its password is always cleared so logins stay unambiguous; set a new one from **Games**.
- Closing a game removes it from the dashboard. A started game is archived first; new logins to a finished game are rejected.
- Numbers are drawn from 1-75. Columns are B (1-15), I (16-30), N (31-45), G (46-60), O (61-75). The center square is FREE.
- Prizes: each row, each column, both diagonals, Full House, and Quick 5 / Jaldi 5 (any five marked). The enabled set is configurable (see [Prize categories](#prize-categories)). Each enabled prize has one winner, and the game finishes when all are won.
- Players daub called numbers on their own ticket and claim a prize. The admin sees claims live and the pending claim with the fastest response time for each prize is marked **Fastest**; the admin still confirms the winner. Each claim records its response time: the delay between the call that completed that player's winning pattern and the claim, shown in tenths of a second (for example `2.3s`).
- A **Hint** button highlights the called-but-undabbed squares on the player's tickets for five seconds; it is disabled until the game starts.
- The admin's call history lists the newest call first. Claims needing an action come first, newest first, followed by resolved claims, also newest first.
- The admin and player pages receive changes over a server-sent event stream, with two-second polling as a fallback.
- Admin undo removes the last called number and any daubs of it; winners that no longer qualify are revoked. Clearing a winner lets the admin pick again.
- Players can enter an optional display name (up to 24 characters, control characters stripped) at login; the admin sees it next to the 5-digit player ID in claims and winners. The name is a label only, not an authentication identity.
- Tickets are tied to the browser session cookie plus the client IP. Clearing cookies or using a different browser creates a new player with new tickets.

## Prize categories

`CATEGORIES` lists the enabled prizes as comma-separated keys; anything not listed is disabled. If unset, the defaults below apply.

| Key | Prize | Default |
|---|---|---|
| `jaldi5` | Quick 5 (Jaldi 5) — any five marked squares | off |
| `row1`–`row5` | Horizontal row 1–5 | on |
| `col1`–`col5` | Vertical column B, I, N, G, O | on |
| `diagdown` | Diagonal ↘ (top-left to bottom-right) | off |
| `diagup` | Diagonal ↗ (top-right to bottom-left) | off |
| `fullhouse` | Full House | on |

For example, the default set:

```sh
CATEGORIES=row1,row2,row3,row4,row5,col1,col2,col3,col4,col5,fullhouse
```

The admin page can toggle categories for a game while it is still in the lobby, with **Select all** and **Deselect all** shortcuts; they are locked once it has begun. Those choices are saved with the game. A `CATEGORIES` value in the environment only supplies the default set for newly created games; it never changes games that already exist.
