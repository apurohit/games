# Games

A self-hosted games server for three game kinds: **Bingo** (one admin draws numbers, players get a 5x5 ticket and daub only numbers that have been called), **Trivia** (players answer a timed or untimed set of questions) and **Buddy Quiz** (players pair up and answer questions about each other, graded by the admin). Each game is entered with its own password.

## Games

Rules, setup options and configuration for each game kind live in its own page:

- **[Bingo](bingo-readme.md)** — tickets, calls, claims, prizes and prize categories.
- **[Trivia](trivia-readme.md)** — setup, timing, scores and the question bank.
- **[Buddy Quiz](buddy-quiz-readme.md)** — pairing, grading, results and the question bank.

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
| `CATEGORIES` | rows, columns, full house | Default comma-separated prize categories for newly created games. See [Prize categories](bingo-readme.md#prize-categories). |
| `PORT` | `3000` | HTTP port. |
| `DATA_DIR` | `data` | Directory for `state.json` and the `games/` archive (Docker image sets `/data`). |
| `TRUST_PROXY` | `false` | Set `true` behind a reverse proxy so `X-Forwarded-For` is used for the player's IP. |
| `COOKIE_SECURE` | `false` | Set `true` when served over HTTPS. |
| `TRIVIA_DAY_OFFSET_MINUTES` | `0` | Minutes to shift the daily trivia no-repeat boundary from UTC. Set `-480` for UTC-08:00 (Pacific midnight), `330` for IST. |
| `RUST_LOG` | `info` | Console log filter, e.g. `debug`, `info,games=debug`, or `warn`. Logs are written to stdout only. |

The player and admin login endpoints each allow 10 attempts per client address in a five-minute window; over budget they answer `429` with `Retry-After`, and a successful login clears that endpoint's count. Login request bodies are capped at 4 KiB, and failed logins are delayed slightly to slow password guessing.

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

## Past games

Every game has a unique ID (`G-<started-at-ms>-<suffix>`). When a game finishes, or when the admin closes a started game, a snapshot of the whole game is written to `<DATA_DIR>/games/<game-id>.json`: Bingo categories, calls, claims and winners; Trivia questions and scores; or Buddy pairs, answers and grades, along with the players. Admin → **Past games** lists the archives newest first with each game's winners and leaderboards, players and times.

Archives are plain JSON, so they can be backed up or kept alongside `state.json`; they never contain game password hashes. The admin link is at `/admin/past-games`.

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
