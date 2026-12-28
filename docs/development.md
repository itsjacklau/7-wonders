# Development

Start with the picture in the [README](../README.md#how-it-fits-together). There are two servers that give the same answers:

| | Start it from the main folder | You need |
| --- | --- | --- |
| Rust, which everyone plays on | `cargo run --release --manifest-path rust/Cargo.toml` | Rust and a C compiler |
| Python, the quickest to try a change in | `python3 -m seven_wonders` | Python 3.11 or later |

Both take the same options, and `--help` lists them. The website has no build step: change a file in `web/` and reload the page. All tests together also need Node, Python 3.12 and uv. The PyTorch trainer has [its own needs](../training/README.md#try-your-own-ideas-in-python).

Before you change how something looks, read the [design playbook](design.md).

## Run the tests

`python3 tools/check.py` runs all of these on your computer, several at once, in two to five minutes.| Command | What it checks |
| --- | --- |
| `python3 -S -m unittest discover -s tests` | Rules, scores, privacy, saves, reconnects, AI agents, and that the C rules match the Python rules |
| `python3 -S tests/playthroughs.py` | 400 complete games over all seat counts and expansion mixes |
| `python3 -S tests/settings.py` | Every combination of room settings |
| `node tests/cards.mjs` | Card text, pictures and symbols, and the release list |
| `node tests/replay.mjs` | Replays show the same cities as the games they came from |
| `make -C training check` | The C rules, with memory and arithmetic checks |
| `cargo test --release --manifest-path rust/Cargo.toml` | The [Rust server](#the-rust-server) gives the same answers as the Python one |

Three more to run by hand:

- `python3 -S tests/load.py` plays 36 tables at once for about a minute and prints response times.
- `python3 -S tests/docker_smoke.py` builds the container and plays a game in it, with a restart in the middle.
- `python3 -S tests/agent_matches.py --games 10` plays AI agents against a host and bots over HTTP.

## Common changes

| To change | Edit | Then |
| --- | --- | --- |
| A card, Wonder or Leader | `seven_wonders/engine/cards/data/*.json` | `python3 tools/build_card_data.py` and `python3 training/tables.py` |
| A rule | `seven_wonders/engine/rules/`, the file of the same name in `rust/src/`, and `training/src/rules.c` | `python3 -S tests/test_native.py` compares the C rules, and `cargo test` the Rust ones |
| An answer of the server | The Python file and [its partner in Rust](#the-server-files) | `cargo test --release --manifest-path rust/Cargo.toml` |
| The coach | `advice` in `expert.py` and `expert.rs`, and `coachPanel` in `web/js/table.js` | the same |
| Search results and link previews | The top of `web/index.html`, `web/preview.jpg` (raise its `?v=` when it changes, because other sites keep the old picture) and `web/robots.txt` | the unit tests |
| What a player may see | `view` in `table.py` and `table.rs` | the same, and the unit tests |
| A house rule | `variants.py` and `variants.rs`, and `modeChips` in `web/js/modes.js`. The C rules and the trained network do not know them | `python3 -S -m unittest tests.test_modes` |
| Room settings | `room_options` in `lobby.py` and `lobby.rs`, and `gameForm` in `web/js/room.js` | `python3 -S tests/settings.py` |
| The look | `web/css/theme.css` | Look at every page, also on a phone |
| What a Leader says | `web/js/voices.js` | Record it again as an MP3 with their name in `web/voices` |
| The Expert bot | `python3 tools/crown.py FILE KIND`, which adds a champion only if the network is stronger | It prints what to run next |
| The rating | `elo` in `ratings.py` and `ratings.rs` | `python3 -S tools/check_rating.py`, also after a new Expert. After changing a bot also `python3 -S tools/rate_bots.py`, then `python3 -S tools/benchmark.py` for the reference scores |
| The music of the open-source copy | `tools/compose_music.mjs` | `node tools/compose_music.mjs` (needs ffmpeg) |

A saved game stores its seed and its moves, and replays them when it is opened. A rule change must therefore leave older saves alone: give new rooms a new option instead of changing what an old room does.

## Two sets of pictures

`web/js/artwork.js` has one switch, `printedArt`. When it is on, the game shows the publisher's printed boards, cards and symbols. When it is off, it uses only our own paintings and the symbols drawn in that file. The open-source copy has it off and does not contain the printed files. Try both after changing how a card or board looks.

## The server files

The two servers have the same parts, mostly under the same names. They read and write the same saves and accounts, so you can stop one and start the other on the same folder.

| Part | Rust, in `rust/src/` | Python, in `seven_wonders/` |
| --- | --- | --- |
| The web server, the page and its files | `server.rs`, and `main.rs` for the command line | `server.py` |
| Every request of a browser | `api.rs` | `rooms.py` |
| Rooms, saves and who is there | `rooms.rs` | `rooms.py` |
| What people do in a room, such as join, start and pick a card | `actions.rs` | `rooms.py`, with one function for each in `ACTIONS` |
| The lobby, finished games and leaderboards | `directory.rs` | `rooms.py` |
| A waiting room: options, seats, bots and Wonders | `lobby.rs` | `lobby.py` |
| One game: moves, bots, and what each seat may see | `table.rs`, and `room.rs` for how it is saved | `table.py` |
| Accounts, sessions, who is online and chat | `accounts.rs`, `accounts.sql` | `accounts.py` |
| Places, ranked games and Elo ratings | `ratings.rs` | `ratings.py` |
| Seats for AI agents, over web requests and MCP | `agents.rs` | `agents.py` |
| The leaderboard of networks | `arena.rs` | `arena.py` |
| The review of a finished game, in a process of its own | `review.rs` | `review.py` |
| The Expert bot and the coach | `expert.rs` | `expert.py` |
| The Master bot | `search.rs`, `search.c` | None. There the Master plays like the Expert |
| The rules | `game.rs`, `player.rs`, `pay.rs`, `trade.rs`, `offers.rs`, `score.rs`, and one file for each expansion | `engine/rules/` |
| The cards and their text | `cards.rs`, `text.rs` | `engine/cards/`, `engine/text.py` |
| The bots without a network | `bots.rs` | `engine/bots/` |

The card data, the networks (`*.bin`) and `champions.json` exist once, in `seven_wonders/`. The Rust program has them built in.

**How they stay the same.** The tests of `rust/` send the same random requests to both servers and compare every answer and every saved file. `GAMES=200 FIRST=1000` tries others. Change both servers in the same commit, or these tests fail.

**The Master** plays the game so far again in the C rules, checks that both tables are the same, and looks ahead there. That is why the Rust server needs a C compiler.

**The apps** for Windows and Mac are small windows around the Rust server: `deploy/windows/app.cs` and `deploy/mac/app.swift`. They start it with `--attached`, so it stops when the app does. `.github/workflows/image.yml` builds both, installs them on real computers and publishes a release only when they work.

## The browser files

`web/index.html` loads everything in order. The scripts share one page and no framework.

| Script | What it draws |
| --- | --- |
| `artwork.js` | Which pictures to use, and our own symbols |
| `core.js` | What the others share: text, dates, buttons, icons, windows and what the browser remembers. Look here before you write a helper |
| `app.js` | The menu, the connection to the server and what each button does |
| `lobby.js`, `room.js`, `chat.js` | The lobby, Create game and the waiting room, and the chat |
| `pages.js`, `people.js` | Signing in, My games and Rulebooks, then profiles, the leaderboard and credits |
| `table.js` | The table: whose turn it is, your actions and your neighbors |
| `modes.js` | Tips, the end of an Age, the story of a finished game, and house rules |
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

Every page has its own address. A new page needs a line in `pagePaths` in `app.js` and in `PAGES` in `server.py` and `server.rs`.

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