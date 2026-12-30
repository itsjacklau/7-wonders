# Development

Start with the picture in the [README](../README.md#how-it-fits-together). Then run the game from the main folder:

```sh
cargo run --release --manifest-path rust/Cargo.toml -- --open
```

You need Rust and a C compiler. `--help` lists the options. The website has no build step: change a file in `web/` and reload the page. All tests together also need Node, Python 3.11 or later and uv. The PyTorch trainer has [its own needs](../training/README.md#try-your-own-ideas-in-python).

Before you change how something looks, read the [design playbook](design.md).

## Run the tests

`python3 tools/check.py` runs all of these on your computer, several at once, in about two minutes.| Command | What it checks |
| --- | --- |
| `cargo test --manifest-path rust/Cargo.toml` | Rules, scores, privacy, saves, accounts, AI agents and the leaderboard. It also plays hundreds of whole games, and compares the C rules with the Rust rules |
| `node tests/cards.mjs` | Card text, pictures and symbols, and the release list |
| `node tests/replay.mjs` | Replays show the same cities as the games they came from |
| `make -C training check` | The C rules, with memory and arithmetic checks |

Two more to run by hand:

- `python3 -S tests/load.py` plays 36 tables at once for about a minute and prints response times.
- `python3 -S tests/docker_smoke.py` builds the container and plays a game in it, with a restart in the middle.

### The tests of the server

They are in `rust/tests/`, and `cargo test --manifest-path rust/Cargo.toml --test rulebook` runs one group:

| Group | What it checks |
| --- | --- |
| `rulebook`, `expansions` | One rule at a time, on a table that the test sets up |
| `website` | What a browser gets, from a real server on a free port |
| `agents_and_networks` | The same for AI agents, and the leaderboard of networks |
| `native` | The C rules, move for move against the Rust rules |
| `fairness` | Every seat gets every card and Wonder equally often |
| `generated` | The files that are made from the card data are up to date |
| The others | The same requests and games as before give the same answers |

The answers of the last group are in `rust/tests/recorded/`. If you change a rule or an answer on purpose, these tests fail and name the first difference. Read it. If it is what you wanted, record the new answers:

```sh
BLESS=1 cargo test --manifest-path rust/Cargo.toml --test games
```

## Common changes

| To change | Edit | Then |
| --- | --- | --- |
| A card, Wonder or Leader | `game/cards/*.json` | The [tools](#the-tools) `card_data` and `card_tables` |
| A rule | [Its file](#the-server-files) in `rust/src/`, and `training/src/rules.c` | `cargo test`, which compares both |
| An answer of the server | [Its file](#the-server-files) in `rust/src/` | `cargo test` |
| The coach | `advice` in `expert.rs`, and `coachPanel` in `web/js/table.js` | the same |
| Search results and link previews | The top of `web/index.html`, `web/preview.jpg` (raise its `?v=` when it changes, because other sites keep the old picture) and `web/robots.txt` | the same |
| What a player may see | `view` in `table.rs` | the same |
| A house rule | `variants.rs`, and `modeChips` in `web/js/modes.js`. The C rules and the trained network do not know them | the same |
| Room settings | `room_options` in `lobby.rs`, and `gameForm` in `web/js/room.js` | the same |
| The look | `web/css/theme.css` | Look at every page, also on a phone |
| What a Leader says | `web/js/voices.js` | Record it again as an MP3 with their name in `web/voices` |
| The Expert bot | The tool `crown`, which adds a champion only if the network is stronger | It prints what to run next |
| The rating | `elo` in `ratings.rs` | The tool `check_rating`, also after a new Expert. After changing a bot also `rate_bots`, then `benchmark` for the reference scores |
| The music of the open-source copy | `tools/compose_music.mjs` | `node tools/compose_music.mjs` (needs ffmpeg) |

A saved game stores its seed and its moves, and replays them when it is opened. A rule change must therefore leave older saves alone: give new rooms a new option instead of changing what an old room does.

## The tools

These play many games or make files, so they are in Rust, in `rust/examples/`. Run one from the main folder. The top of its file lists its options, which go after `--`:

```sh
cargo run --release --manifest-path rust/Cargo.toml --example card_data
```

| Tool | What it does |
| --- | --- |
| `card_data` | Writes the cards for the website, `web/js/card-data.js` and `card-prints.js` |
| `card_tables` | Writes the cards for the C rules, `training/src/cards.h` |
| `crown` | Makes a network a champion if it is stronger than the one it would replace |
| `benchmark` | Measures the reference scores, `web/benchmark.json` |
| `check_rating` | Checks that the leaderboard finds the true order of players |
| `rate_bots` | Measures how strong each level of bot is |
| `match_networks` | Lets networks and bots play each other |
| `replay_games` | Plays the games of `tests/replay.mjs` |

## Two sets of pictures

`web/js/artwork.js` has one switch, `printedArt`. When it is on, the game shows the publisher's printed boards, cards and symbols. When it is off, it uses only our own paintings and the symbols drawn in that file. The open-source copy has it off and does not contain the printed files. Try both after changing how a card or board looks.

## The server files

| Part | In `rust/src/` |
| --- | --- |
| The web server, the page and its files | `server.rs`, and `main.rs` for the command line |
| Every request of a browser | `api.rs` |
| Rooms, saves and who is there | `rooms.rs` |
| What people do in a room, such as join, start and pick a card | `actions.rs` |
| The lobby, finished games and leaderboards | `directory.rs` |
| A waiting room: options, seats, bots and Wonders | `lobby.rs` |
| One game: moves, bots, and what each seat may see | `table.rs`, and `room.rs` for how it is saved |
| Accounts, sessions, who is online and chat | `accounts.rs`, `accounts.sql` |
| Places, ranked games and Elo ratings | `ratings.rs` |
| Seats for AI agents, over web requests and MCP | `agents.rs` |
| The leaderboard of networks | `arena.rs` |
| The review of a finished game, in a process of its own | `review.rs` |
| The Expert bot and the coach | `expert.rs` |
| The Master bot | `search.rs`, `search.c` |
| The rules | `game.rs`, `player.rs`, `pay.rs`, `trade.rs`, `offers.rs`, `score.rs`, and one file for each expansion |
| The cards and their text | `cards.rs`, `text.rs` |
| The bots without a network | `bots.rs` |

The card data, the networks (`*.bin`) and `champions.json` are in `game/`. The program has them built in.

**The Master** plays the game so far again in the C rules, checks that both tables are the same, and looks ahead there. That is why the server needs a C compiler.

**The apps** for Windows and Mac are small windows around the server: `deploy/windows/app.cs` and `deploy/mac/app.swift`. They start it with `--attached`, so it stops when the app does. `.github/workflows/image.yml` builds both, installs them on real computers and publishes a release only when they work.

## The browser files

`web/index.html` loads everything in order. The scripts share one page and no framework.

| Script | What it draws |
| --- | --- |
| `artwork.js` | Which pictures to use, and our own symbols |
| `core.js` | What the others share: text, dates, buttons, icons, windows and what the browser remembers. Look here before you write a helper |
| `app.js` | The menu, the connection to the server and what each button does |
| `lobby.js`, `room.js`, `chat.js` | The lobby, Create game and the waiting room, and the chat |
| `pages.js`, `people.js` | Signing in, My games and How to play, then profiles, the leaderboard and credits |
| `table.js` | The table: whose turn it is, your actions and your neighbors |
| `modes.js` | Tips, the end of an Age, the story of a finished game, and house rules |
| `picture.js` | The picture of a finished game to share |
| `review.js` | The review below the final scores |
| `scores.js`, `log.js` | Points, and the game log |
| `cards.js`, `guide.js` | Cards and their text, and the Card guide |
| `wonders.js`, `boards.js` | Wonder boards and cities, and boards side by side with each stage explained |
| `hints.js` | The box that explains the card under the mouse |
| `armada.js`, `babel.js`, `edifice.js` | What each expansion adds |
| `replay.js`, `rules.js`, `train.js`, `arena.js`, `statistics.js`, `getapp.js`, `sounds.js`, `releases.js` | Replays, How to play, Train an AI, the leaderboard of agents, Leaderboard → Scores, Get the app, sound and Version history |
| `voices.js` | What each Leader says, and where the line comes from |
| `card-data.js`, `card-prints.js` | Generated. Do not edit |

`theme.css` holds the colors, sizes and fonts that every page uses by name. It knows nothing about 7 Wonders, so another game can start from a copy. Cards, boards and tokens keep their own colors.

The styles load from general to specific: `theme`, `base`, `lobby`, `city`, `cards`, `table`, `choices`, one for each expansion, `details`, `replay`, `leaderboard`, `watch`, `train`, `modes`, `review`, `statistics`, and `phone` last.

Every page has its own address. A new page needs a line in `pagePaths` in `app.js` and in `PAGES` in `server.rs`.

## Names

Use the words of the printed rulebook in code and on screen: *military conflict*, *Commercial*, *bury*, *recruit*, *stage*. Some stored names are older than the labels and stay, because saves and AI agents use them:

| In the code | On screen |
| --- | --- |
| `adaptive`, `greedy`, `random`, `neural`, `search` | Hard, Medium, Easy, Expert, Master |
| `pace` | Turn timer |
| `capacity` | Players |
| `sides` A and B | Day and Night |
| `mode` | How Wonders are dealt |

Write American English, as the rulebook and the screens do. Only the card data and the short effect labels made from it say `neighbours` and `colour`, because saved games hold those labels.

## Make a release

1. Add an entry at the top of [web/js/releases.js](../web/js/releases.js).
2. Push to `main`.