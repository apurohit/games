# Bingo

A small self-hosted bingo caller: one admin draws numbers, players get a 5x5 ticket and daub only numbers that have been called.

## Run with Docker

```sh
cp .env.example .env
# edit .env and set ADMIN_PASSWORD
docker compose up --build -d
```

- Players: <http://localhost:3000>
- Admin: <http://localhost:3000/admin>

Game state is written to `/data/state.json` under the host directory `./data` (bind-mounted to `/data` in the container), so restarts resume the open games. Finished and closed games are archived under `/data/games/` and listed under **Past games** in the admin UI. A game is finished once every enabled prize category has a confirmed winner; call next is then blocked until the game is closed.

The host directory must be writable by uid 1000 (the container's `bingo` user); create it with `mkdir -p ./data` before the first start.

`state.json` holds the cookie-signing secret and the open games' password hashes, so the service creates the data directory `0700`, the state file and the archives `0600`, and tightens those modes on every start. Do not widen them: anyone who can read `state.json` can mint an admin cookie.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `ADMIN_PASSWORD` | required | Admin UI password. |
| `SESSION_SECRET` | generated | Optional cookie-signing secret. If unset, one is generated and stored next to the game state. |
| `TICKETS_PER_PLAYER` | `1` | Maximum cards per player (1-6). Players start with one card and can add more in the lobby up to this limit. |
| `CATEGORIES` | rows, columns, full house | Default comma-separated prize categories for newly created games. See below. |
| `PORT` | `3000` | HTTP port. |
| `DATA_DIR` | `data` | Directory for `state.json` and the `games/` archive (Docker image sets `/data`). |
| `TRUST_PROXY` | `false` | Set `true` behind a reverse proxy so `X-Forwarded-For` is used for the player's IP. |
| `COOKIE_SECURE` | `false` | Set `true` when served over HTTPS. |
| `TRIVIA_DAY_OFFSET_MINUTES` | `0` | Minutes to shift the daily trivia no-repeat boundary from UTC. Set `-480` for UTC-08:00 (Pacific midnight), `330` for IST. |

### Prize categories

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

The admin page can toggle categories for a game while it is still in the lobby; they are locked once it has begun. Those choices are saved with the game. A `CATEGORIES` value in the environment only supplies the default set for newly created games; it never changes games that already exist.

## Production deployment

The public site is <https://bingo.localhost:5151>. Caddy on the edge terminates TLS and forwards plain HTTP to this instance on its internal port; the app itself never sees the public port and builds no absolute URLs, so no hostname configuration is needed. The URL only affects cookies and client-IP handling.

Copy `.env.production.example` to `.env` on the server and fill in the admin password. It sets:

```sh
TRUST_PROXY=true   # take the player IP from X-Forwarded-For instead of Caddy's address
COOKIE_SECURE=true # mark session cookies Secure; they are only sent over HTTPS
```

Keep bingo's port reachable only from Caddy. `TRUST_PROXY=true` makes the app believe `X-Forwarded-For`, so an instance exposed directly lets clients spoof their IP: publish the port only on the interface Caddy dials, or share a Docker network with it.

## Game rules

- The admin creates each game in the **Games** panel with its own password. Creating a game opens a lobby; players who enter that password get one ticket and see "Awaiting new game…" until the admin picks its prize categories and presses Start Game. While the lobby is open, a player can add more cards up to `TICKETS_PER_PLAYER`.
- Several games can be in progress at once. Each game has its own players, tickets, calls, claims and winners, and the admin selects which game to control from **Games**.
- Before starting a game, the admin can force-logout individual players from **Active players**, or choose **Log out all players**. A logged-out browser must enter the game password again and rejoins as a new player.
- A password identifies exactly one open game, so it must be unique among open games. The admin can change a game's password while it is open; this only affects future logins.
- A browser session belongs to one game at a time: joining a different game replaces the previous login, and the earlier room keeps that player record. Use another browser or device to play two rooms.
- If a finished game is reopened (clear a winner or undo a call) and another open game now uses its password, the reopened game's password is cleared so logins stay unambiguous; set a new one from **Games**.
- Closing a game removes it from the dashboard. A started game is archived first; new logins to a finished game are rejected.
- Numbers are drawn from 1-75. Columns are B (1-15), I (16-30), N (31-45), G (46-60), O (61-75). The center square is FREE.
- Prizes: each row, each column, both diagonals, Full House, and Quick 5 / Jaldi 5 (any five marked). The enabled set is configurable (see above). Each enabled prize has one winner, and the game finishes when all are won.
- Players daub called numbers on their own ticket and claim a prize. The admin sees claims in order and marks the first caller.
- Admin undo removes the last called number and any daubs of it; winners that no longer qualify are revoked. Clearing a winner lets the admin pick again.
- Players can enter an optional display name at login; the admin sees it next to the 5-digit player ID in claims and winners. The name is a label only, not an authentication identity.
- Tickets are tied to the browser session cookie plus the client IP. Clearing cookies or using a different browser creates a new player with new tickets.

## Past games

Every game has a unique ID (`G-<started-at-ms>-<suffix>`). When a game finishes, or when the admin closes a started game, a snapshot is written to `<DATA_DIR>/games/<game-id>.json` containing the enabled categories, called numbers, players, claims and winners. Admin → **Past games** lists the archives newest first with the winners, players and game times.

Archives are plain JSON, so they can be backed up or kept alongside `state.json`; they never contain game password hashes. The admin link is at `/admin/past-games`.

## Local development

```sh
ADMIN_PASSWORD=aa DATA_DIR=./data cargo run
```

Then open <http://localhost:3000> and <http://localhost:3000/admin>.

```sh
cargo test
```
