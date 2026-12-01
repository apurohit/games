# Games

A self-hosted games server for three game kinds: **Bingo** (one admin draws numbers, players get a 5x5 ticket and daub only numbers that have been called), **Trivia** (players answer a timed or untimed set of questions) and **Buddy Quiz** (players pair up and answer questions about each other, graded by the admin). Each game is entered with its own password.

## Run with Docker

```sh
cp .env.example .env
# edit .env and set ADMIN_PASSWORD
docker compose up --build -d
```

- Players: <http://localhost:3000>
- Admin: <http://localhost:3000/admin>

Game state is written to `/data/state.json` under `GAMES_DATA_DIR`, which defaults to the Docker-managed `games-data` volume, so restarts resume the open games. Finished and closed games are archived under `/data/games/` and listed under **Past games** in the admin UI. Game numbers are an odometer: at startup every archived game is numbered `1..N` in the order it was played (its start time, else the archive's generation time, else the file's modification time) and the next game continues above the highest number, so numbering survives a lost `state.json`. A Bingo game is finished once every enabled prize category has a confirmed winner; calling the next number is then blocked until the game is closed.

Set `GAMES_DATA_DIR` to a host path (for example `./data`) to use a bind mount instead; that directory must be writable by uid 1000 (the container's `app` user) and created before the first start. `docker-compose.yml` reads these compose-only variables from `.env`:

| Variable | Default | Meaning |
|---|---|---|
| `GAMES_DATA_DIR` | `games-data` volume | Host path for a bind mount, or the named volume name. |
| `GAMES_BIND_ADDR` | `0.0.0.0` | Host interface for the published port; use `127.0.0.1` when Caddy runs on the same host. |
| `GAMES_PORT` | `3000` | Host port; the container still listens on `PORT`. |

An existing deployment must set `GAMES_DATA_DIR` to its old host path before upgrading, otherwise the app starts with an empty `./data` directory.

`state.json` holds the cookie-signing secret and the open games' password hashes, so the service creates the data directory `0700`, the state file and the archives `0600`, and tightens those modes on every start. Do not widen them: anyone who can read `state.json` can mint an admin cookie. A missing state file starts fresh; an unparseable file is renamed to `state.json.corrupt-<ms>` and starts fresh; any other read error (permissions or I/O) aborts startup instead of overwriting the file.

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
| `RUST_LOG` | `info` | Console log filter, e.g. `debug`, `info,games=debug`, or `warn`. Logs are written to stdout only. |

The player and admin login endpoints each allow 10 attempts per client address in a five-minute window; over budget they answer `429` with `Retry-After`, and a successful login clears that endpoint's count. Login request bodies are capped at 4 KiB, and failed logins are delayed slightly to slow password guessing.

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

The admin page can toggle categories for a game while it is still in the lobby, with **Select all** and **Deselect all** shortcuts; they are locked once it has begun. Those choices are saved with the game. A `CATEGORIES` value in the environment only supplies the default set for newly created games; it never changes games that already exist.

## Production deployment

The public site is <https://games.localhost:5151>. Caddy on the edge terminates TLS and forwards plain HTTP to this instance on its internal port; the app itself never sees the public port and builds no absolute URLs, so no hostname configuration is needed. The URL only affects cookies and client-IP handling.

Copy `.env.production.example` to `.env` on the server, fill in the admin password, and keep `GAMES_DATA_DIR` pointed at the existing data directory. It sets:

```sh
TRUST_PROXY=true   # take the player IP from X-Forwarded-For instead of Caddy's address
COOKIE_SECURE=true # mark session cookies Secure; they are only sent over HTTPS
GAMES_DATA_DIR=./data
GAMES_BIND_ADDR=0.0.0.0 # or 127.0.0.1 when Caddy shares the host
```

Keep the games service's port reachable only from Caddy. `TRUST_PROXY=true` makes the app believe `X-Forwarded-For`, so an instance exposed directly lets clients spoof their IP: publish the port only on the interface Caddy dials, or share a Docker network with it.

## Bingo rules

- The admin creates each game in the **Games** panel with its own password. Creating a game opens a lobby; players who enter that password get one ticket and see "Awaiting new game…" until the admin picks its prize categories and presses Start Game. While the lobby is open, a player can add more cards up to `TICKETS_PER_PLAYER`.
- Several games can be in progress at once. Each game has its own players, tickets, calls, claims and winners, and the admin selects which game to control from **Games**.
- Before starting a game, the admin can force-logout individual players from **Active players**, or choose **Log out all players**. A logged-out browser must enter the game password again and rejoins as a new player.
- A password identifies exactly one open game, so it must be unique among open games. The admin can change a game's password while it is open; this only affects future logins.
- A browser session belongs to one game at a time: joining a different game replaces the previous login, and the earlier room keeps that player record. Use another browser or device to play two rooms.
- Game passwords are stored as salted Argon2id hashes. If a finished game is reopened (clear a winner or undo a call), its password is always cleared so logins stay unambiguous; set a new one from **Games**.
- Closing a game removes it from the dashboard. A started game is archived first; new logins to a finished game are rejected.
- Numbers are drawn from 1-75. Columns are B (1-15), I (16-30), N (31-45), G (46-60), O (61-75). The center square is FREE.
- Prizes: each row, each column, both diagonals, Full House, and Quick 5 / Jaldi 5 (any five marked). The enabled set is configurable (see above). Each enabled prize has one winner, and the game finishes when all are won.
- Players daub called numbers on their own ticket and claim a prize. The admin sees claims live and the pending claim with the fastest response time for each prize is marked **Fastest**; the admin still confirms the winner. Each claim records its response time: the delay between the call that completed that player's winning pattern and the claim, shown in tenths of a second (for example `2.3s`).
- A **Hint** button highlights the called-but-undabbed squares on the player's tickets for five seconds; it is disabled until the game starts.
- The admin's call history lists the newest call first. Claims needing an action come first, newest first, followed by resolved claims, also newest first.
- The admin and player pages receive changes over a server-sent event stream, with two-second polling as a fallback.
- Admin undo removes the last called number and any daubs of it; winners that no longer qualify are revoked. Clearing a winner lets the admin pick again.
- Players can enter an optional display name (up to 24 characters, control characters stripped) at login; the admin sees it next to the 5-digit player ID in claims and winners. The name is a label only, not an authentication identity.
- Tickets are tied to the browser session cookie plus the client IP. Clearing cookies or using a different browser creates a new player with new tickets.

## Past games

Every game has a unique ID (`G-<started-at-ms>-<suffix>`). When a game finishes, or when the admin closes a started game, a snapshot of the whole game is written to `<DATA_DIR>/games/<game-id>.json`: Bingo categories, calls, claims and winners; Trivia questions and scores; or Buddy pairs, answers and grades, along with the players. Admin → **Past games** lists the archives newest first with each game's winners and leaderboards, players and times.

Archives are plain JSON, so they can be backed up or kept alongside `state.json`; they never contain game password hashes. The admin link is at `/admin/past-games`.

## Trivia games

The admin can create a **Trivia** game from the **Games** panel. Trivia games use the same per-game password and lobby flow as bingo, then show the configured categories and difficulties instead of prize categories.

Before starting, choose the categories, difficulties (`easy`, `medium`, `hard`), question count (1-50), whether questions are timed, and the timer length (3-120 seconds); **Select all** and **Deselect all** toggle every category, and each category shows how many matching questions remain on the current trivia day. Timed questions are off by default; the timer only auto-reveals the answer, while response elapsed time is recorded and shown in the results either way, to a tenth of a second (for example `2.3s`). Each player answers each question once; the admin reveals the answer and advances. Scores are the count of correct answers, and each question also records the fastest correct answer. The game finishes after the last question and is archived under **Past games** with its scores and the quickest correct answer for each question.

By default the app uses the bundled question bank in `public/trivia-questions.json`. To use custom questions, write `<DATA_DIR>/trivia.json` with the same shape:

```json
{
  "questions": [
    {
      "id": "sci-1",
      "category": "Science",
      "difficulty": "easy",
      "prompt": "Which planet is closest to the Sun?",
      "choices": ["Venus", "Mercury", "Mars", "Earth"],
      "answer": 1
    }
  ]
}
```

`id` must be unique, `category` and `prompt` non-empty, and `choices` must contain either four non-empty strings (multiple choice) or two non-empty strings (true/false); `answer` is a zero-based index below the number of choices. `difficulty` is optional and defaults to `medium` when omitted. True/false questions use the same answer flow: the player picks one of the two choices, and the UI renders them in file order without A/B badges.

On first start the app converts the question bank into a SQLite database at `<DATA_DIR>/trivia.db` and uses that database for category, difficulty and question queries. While `trivia.db` exists it is opened read-only and `trivia.json` is ignored, so later edits to `trivia.json` have no effect until the database is rebuilt. The **Admin → Trivia maintenance → Rebuild SQLite DB** button recreates `trivia.db` from the JSON seed and switches the running server to the new question bank without a restart; deleting `trivia.db` and restarting still works. A rebuild requires `<DATA_DIR>/trivia.json` while `trivia.db` exists: without the file the request is refused, so a custom bank that exists only as `trivia.db` is never replaced by the bundled seed. A rebuild also reconciles the saved setup of trivia games that have not started: categories missing from the new bank are dropped, difficulties widen when the selection matches nothing, and the question count is clamped to what the new bank can supply. A database that exists but cannot be read or validated aborts startup with its path; a missing one is recreated from the seed. The database can be queried directly, for example:

```sh
sqlite3 data/trivia.db 'select category, count(*) from questions group by 1 order by 1'
```

If `<DATA_DIR>/trivia.json` exists but cannot be read or parsed and no database exists, startup fails with the file path instead of silently falling back to the bundled bank. `public/trivia-questions-samples.json` is a 20-question example bank you can copy to `<DATA_DIR>/trivia.json` as a starting point.

Questions already asked on the same trivia day are skipped until the fresh pool is exhausted, so consecutive games do not repeat questions. The day boundary is UTC by default; set `TRIVIA_DAY_OFFSET_MINUTES` (see **Configuration**) to align it with local midnight. The **Admin → Trivia maintenance → Clear question cache** button forgets those recorded ids, so the next game may ask questions that were already used.

## Buddy Quiz games

The admin can create a **Buddy Quiz** game from the **Games** panel. Players join with the game password, then each picks a buddy from the logged-in players. A pair exists only when both players pick each other; everyone else sits out. Pairing locks when the game starts.

Before starting, choose the question count per pair (1-50) and any question tags to include. The admin then picks the next pair at random; the two players answer one question at a time, and the admin grades each answer as **Wrong** (0 points), **Partial** (½ point) or **Correct** (1 point). A player always sees their own answer, but the partner's answer stays hidden until the admin has graded both of them; the admin console and the finished-game results show every answer. A pair's joint score is the sum of both players' points. Each pair gets a fresh random draw, so different pairs may see some of the same questions. The game finishes when every pair has played and is archived under **Past games**. Results show two ranked, highest-first lists — **Buddy scores** (each pair's joint points) and **Individual scores** (each player's own points) — on the player screen, the admin console and **Past games**; the archive keeps every answer and grade. Once the game is finished, every pair and every player tied at the top with a non-zero score is marked **Winner**, so ties produce co-winners.

By default the app uses the bundled bank in `public/buddy-questions.json`. To use custom questions, write `<DATA_DIR>/buddy.json` with the same shape:

```json
{
  "questions": [
    { "id": "bq-1", "prompt": "What is your buddy's favorite color?", "choices": ["Red", "Blue", "Green", "Yellow"] },
    { "id": "bq-2", "tag": "couple", "prompt": "Where did you and your buddy go on your first date?" }
  ]
}
```

`id` and `prompt` must be non-empty and ids unique. `tag` is optional and trimmed. `choices` may be omitted or empty for a free-text answer, otherwise it must contain exactly two or four non-empty strings for a single-selection answer. Untagged questions are generic and always eligible; tagged questions are only drawn once the admin selects their tag. The bank is read at startup, so restart the server after editing `<DATA_DIR>/buddy.json`. There is no timer: questions stay open until the admin grades both players and advances.

## Local development

```sh
ADMIN_PASSWORD=aa DATA_DIR=./data cargo run
```

Then open <http://localhost:3000> and <http://localhost:3000/admin>.

```sh
cargo test
npm ci
npm run lint
npm test
```
