# The Expert and the Master

The networks behind the two strongest bots: how good they are, how each was made, and how to go on. Training stopped on December 27, 2026. To train a network of your own from the start, read [Train a network](README.md).

- **Now:** [the networks](#the-networks) · [how strong they are](#how-strong-is-it) · [how the Master looks ahead](#look-ahead)
- **Go on:** [continue](#continue-from-a-network) · [rent a machine](#on-a-rented-machine) · [judge the result](#judge-a-new-network) · [make it the Expert](#become-the-expert)
- **Records:** [how each was trained](#how-each-was-trained) · [what to try next](#what-to-train-next) · [what did not help](#what-did-not-help)

## The networks

The Expert is four files in `game/`. All have two hidden layers of 512. Each plays the games in which it is the strongest, because a network that learned one kind of game is weak in the others.

| File | Name while training | Plays | Weak in |
| --- | --- | --- | --- |
| `expert-three.bin` | base-s33 | The base game with three players | It finishes ahead of `expert-base.bin` in 53% of the games with three, and in only 44% with four |
| `expert-base.bin` | base-c3 | The base game with four or more | Games with expansions |
| `expert-all.bin` | all-c4 | Five or more expansions with Armada | It finishes ahead of `expert.bin` in 52% of its own games, and in only 19% of base games |
| `expert.bin` | mix-c3 | All other mixes, and teams | The games of the other three |

A `.bin` file here and a `.net` file from the trainer have the same format. These four are exact copies of the trained networks, so you can continue from them. The older networks, such as `all-c3.net` and the wide ones, are only in `training/examples/overnight/` on the Mac that trained them. Git does not have them. A copy from December 29, 2026 is in the owner's private archive, so save the folder again after more training.

## How strong is it?

The Expert that is online now won, as one player against Hard bots at tables of 3 to 7, where an equal player would win 22%:

| Games | Won |
| --- | --- |
| Every expansion | 97% of 1,600 |
| A random mix of expansions | 87% of 800 |
| Base game only | 75% of 1,600, and 91% of those with three players |

It won all of 200 games with every expansion against Medium bots, and all of 200 against Easy bots. It chooses a move in less than a millisecond.

[Train again](#how-each-was-trained) lists how each network was made, from more than 300 million games together. [How we trained the AI](https://www.thejacklau.com/projects/7-wonders/training) shows how each version compared with the one before, and which of 40 experiments helped. [How to win](https://www.thejacklau.com/projects/7-wonders/how-to-win) shows what the Expert's own games say about playing well.

### Does it know who is winning?

The network also estimates how well each seat will do. `make judge && ./judge ../game/expert.bin 6000` lets it play itself and compares that estimate with the result. In 6,000 games with some expansions, at tables of 3 to 7:

| Asked at the start of | Its favorite won | The leader on points won | A guess would win |
| --- | --- | --- | --- |
| Age I | 37% | 21% | 22% |
| Age II | 51% | 29% | 22% |
| Age III | 63% | 47% | 22% |

All seats play equally well here, so nobody could be right every time. The hidden cards still decide much.

## Look ahead

The **Master** bot on the site is the Expert with `search` in `src/search.c`, which thinks before each move:

1. It deals the cards that its seat cannot see again at random. It remembers the hands that it passed on, and what others built from them, as a good player does. In a game with three players it knows almost every hand after a few turns.
2. It tries up to six moves that the network likes, and plays the game on to the end with the network in every seat. It does this up to 32 times with new cards. After half of them it drops the moves that can no longer be the best.
3. It leaves the network's own move only for a clear gain.

It never reads the real hidden cards. [A test](../rust/tests/native.rs) checks this: the dealt cards must be the same when all hidden cards are somewhere else.

How often the seats with the search finished ahead of the same network without it, with 32 games for each move at tables of 3 to 7:

| Search | Base game | Every expansion |
| --- | --- | --- |
| Stops after two turns and trusts the network's estimate | 53.2% ±0.8 | 53.3% ±1.8 |
| Stops after four turns | 54.8% ±1.0 | 54.0% ±1.7 |
| To the end of the game, as on the site | 54.8% ±0.8 | 55.9% ±1.7 |

At tables of three and four, memory of the passed hands raised the base game from 53.9% to 57.9%. With 128 games for each move instead of 32 it was not stronger at tables of five to seven: 53.4% ±1.2 instead of 53.9% ±1.2. A search that ignores which moves the network likes was much weaker: 44.0% ±1.5.

`panel` measures all of this with the same network on both sides. The last four numbers are the games for each move, the fewest and most players, and the turns, where 0 plays to the end:

```sh
./panel ../game/expert-base.bin ../game/expert-base.bin 0 1500 60000000 4 32 3 7 0
```

From Python, `Tables.search(network, table, seat)` gives its move. On the site, [search.rs](../rust/src/search.rs) copies the table into these C rules and asks for one.

## Continue from a network

Copy the file and train the copy. On the Mac:

```sh
cd training
python3 -m venv env && source env/bin/activate
pip install mlx numpy
make play panel
cp ../game/expert.bin some.net
python3 metal.py some.net --only -1 --threads 4 --minutes 60
```

`--only` says which games it learns: `0` the base game, `127` every expansion with every Leader and no teams, `-1` the mix of the leaderboard with teams. `--fewest` and `--most` set the number of players. A file that does not exist starts from nothing.

| Program | Where it learns | Base games a second | With every expansion |
| --- | --- | --- | --- |
| `./train` | Processor, 4 cores of an Apple M5 | 2,200 | 520 |
| `metal.py` | Graphics chip of the same Mac | 4,700 | 1,400 |
| `nvidia.py` | RTX PRO 6000, 30 threads for the games | 15,000 | 5,700 |

These are for networks of 512. All three use the same method and take the same options, and `./train` needs no packages. A new network from `./train` is 256 wide unless you add `--hidden 512`.

- Give one long run instead of several short ones. The learning rate and the random tries fall until the last minute, so a network is weakest in the middle. After 2.5 of its 4 hours all-c4 was at 48.7% ±0.7 against its start, and it ended at 51.2%.
- Use at least two threads. With one, a round of base games is too short to fill a batch.
- `nvidia.py` saves every two minutes, `train` every ten seconds and `metal.py` only at the end. Ctrl-C saves and stops all three.

## On a rented machine

We used [Quadrillion](https://app.quadrillion.ai) with its program `qualia`. At the end of December 2026 a spot RTX PRO 6000 with 32 cores cost $2.79 an hour and an L4 with 32 cores $1.20. The four-hour run above therefore cost about $11 for four networks. Any Linux machine with an NVIDIA card, a C compiler and PyTorch will do.

1. Sign in to `qualia` and set `QUALIA_WORKSPACE` in your shell. Keep both out of the repository.
2. Pack the code and the networks, from the main folder:

   ```sh
   git archive --format=tgz -o train.tgz HEAD training game
   ```

3. Write `run.sh`. For another network, change the start file, the name and `--only`.

   ```sh
   W=$PWD; mkdir -p out /tmp/run; tar xzf train.tgz -C /tmp/run; cd /tmp/run/training
   make play TABLES=128
   cp ../game/expert.bin some.net
   python3 -u nvidia.py some.net --only -1 --threads 32 --minutes 240 --seed 1 > $W/out/some.log 2>&1 &
   while kill -0 $! 2>/dev/null; do sleep 60; cp some.net $W/out/; done
   cp some.net $W/out/; tail -n 1 $W/out/some.log
   ```

4. Rent a machine, send both files and start. `offers` lists the names and prices, and `add` prints the `ID`.

   ```sh
   qualia compute offers
   qualia compute add rtx_pro_6000x1-32c256g --pricing spot -y
   qualia cp --force train.tgz :train.tgz
   qualia cp --force run.sh :run.sh
   (sleep 15900; qualia compute rm ID -y) &
   qualia exec --on ID -- bash run.sh
   ```

   The line with `sleep` gives the machine back after 4 hours and 25 minutes, whatever happens. Set it a little longer than the training, and keep your computer awake and online.

5. Fetch the network, then give the machine back and check what it cost.

   ```sh
   qualia cp --force :out/some.net some.net
   qualia cp --force :out/some.log some.log
   qualia compute rm ID -y
   qualia usage
   ```

This script is a shorter version of the ones we used. It ran on a Mac without a card, not on a rented machine, so watch its first minutes.

- A spot machine can disappear. The folder `out/` stays, because all machines of a workspace share it. Start again from the last file.
- An idle machine is removed after 15 minutes. Remove it yourself anyway.
- Send a script instead of a long command, because `exec` loses quotes.
- Two machines of one type can differ by a quarter in speed. Compare speeds only on the same one.
- One training does not fill a large card. On the RTX PRO 6000 four at once played about 17,000 base games a second in total, or 7,700 with every expansion. Start several `nvidia.py` with different files, and divide the threads among them.

## Judge a new network

1. **Compare it with its start on new deals.** Choose on some deals and confirm on others, so give a first deal that you have not used before.

   ```sh
   ./panel some.net ../game/expert.bin -1 20000 50000000 4
   ```

   The numbers are the kind of game, the deals, the first deal and the threads. `panel` plays every deal twice with the seats changed over, so luck with the cards counts for both. The ± covers 95% of the cases. A gain of one point needs about 20,000 deals. Add `0 3 3` to test only tables of three.
2. **Let it take the place.** From the main folder, [crown](#become-the-expert) tests it on random new deals. Only a clear win counts. For `all` and `some` it plays several mixes, and the network may not be weaker in any.

   ```sh
   cargo run --release --manifest-path rust/Cargo.toml --example crown -- training/some.net some
   ```

3. **Fit the coach's chance to win.** Put the three numbers of the formula in `CHANCE` in [expert.rs](../rust/src/expert.rs).

   ```sh
   cd training && make judge && ./judge some.net 6000 some
   ```

4. **Measure the scores and ratings again**, from the main folder. Then run the tests and release. The Master's lead over the Expert is `AHEAD` in [ratings.rs](../rust/src/ratings.rs), from `panel` [with the search](#look-ahead).

   ```sh
   cargo run --release --manifest-path rust/Cargo.toml --example benchmark
   cargo run --release --manifest-path rust/Cargo.toml --example check_rating
   python3 tools/check.py
   ```

5. Update the numbers under [How strong is it?](#how-strong-is-it) and the tables on this page.

## Become the Expert

The Expert bot is always the strongest network so far. It is [four files](#the-networks), and each one plays the games in which it is the strongest.

```sh
cargo run --release --manifest-path rust/Cargo.toml --example crown -- my.net base       # or three, all or some
```

Run it in the main folder. It plays thousands of new deals against the network that has the place now. Only a clear win counts, and then it puts the file in place and adds a line to [champions.json](../game/champions.json). The game shows that line under **Leaderboard → Agents**. Nobody gets a message about it. The first Expert keeps the rating 2000, so each new one has a higher number and no player's rating moves.

## How each was trained

All of it was [self-play with PPO](README.md#how-it-learns), with the default learning rate of 0.0003 unless the table says otherwise. The first Expert, two layers of 256, came from 40 minutes of `./train` on an Apple M5 and 2.97 million games.

"Gain" is how often the network finished ahead of the one before it, on new deals. 50% means no gain.

**`expert-base.bin`**: 128 million games in 5 hours.

| Step | From | Command | Computer | Minutes | Games | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| base-c1 | Nothing | `nvidia.py --only 0 --threads 32` | RTX PRO 6000 | 90 | 41.4 million | |
| base-c2 | base-c1 | `nvidia.py --only 0` | L4 | 120 | 30.9 million | 50.4% ±0.2 |
| base-c3 | base-c2 | `nvidia.py --only 0 --threads 22 --seed 301` | RTX PRO 6000, shared by two | 100 | 55.3 million | 50.5% ±0.2 |

**`expert-three.bin`**: 43 million games more.

| Step | From | Command | Computer | Minutes | Games | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| base-s33 | base-c3 | `nvidia.py --only 0 --fewest 3 --most 3 --threads 9 --packers 2 --seed 101` | RTX PRO 6000, shared by four | 95 | 43 million | 53.3% ±0.3 with three players |

**`expert-all.bin`**: 96 million games in 15 hours.

| Step | From | Command | Computer | Minutes | Games | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| all-ppo | First Expert | `train --only 127 --threads 4 --seed 31` | Apple M5 | 40 | 2.0 million | |
| all-w1 | all-ppo and the first Expert, joined to one of 512 | `train --only 127 --seed 42` | Apple M5 | 100 | 3.1 million | 52.5% ±0.3 |
| all-w1s | all-w1 | The same with `--search 16 --rate 0.0001 --seed 44` | Apple M5 | 60 | 4,800 | 50.1% ±0.3 |
| all-w2 | all-w1s | `train --only 127 --threads 4 --seed 52` | Apple M5 | 100 | 3.1 million | 51.4% ±0.2 |
| all-g1 | all-w2 | `metal.py --only 127 --threads 4 --seed 72` | Apple M5, graphics chip | 60 | 4.9 million | 52.7% ±0.2 |
| all-c1 | all-g1 | `nvidia.py --only 127 --threads 32` | RTX PRO 6000 | 90 | 17.0 million | 54.5% ±0.2 |
| all-c2 | all-c1 | `nvidia.py --only 127` | L4 | 120 | 11.8 million | 51.1% ±0.2 |
| all-c3 | all-c2 | `nvidia.py --only 127 --threads 22 --seed 302` | RTX PRO 6000, shared by two | 100 | 21.0 million | 51.4% ±0.2 |
| all-c4 | all-c3 | `nvidia.py --only 127 --threads 13 --packers 2 --seed 101` | RTX PRO 6000, shared by four | 240 | 33.6 million | 51.2% ±0.3 |

The step with `--search` learned from [searched moves](#look-ahead) and gained nothing, so `train` no longer has that option. You do not need the joined start either. all-n1 learned from nothing for 120 minutes on an L4 and drew level with all-c1: 49.7% ±0.2.

**`expert.bin`**: 80 million games in 9 hours, the first 2 million as part of all-ppo.

| Step | From | Command | Computer | Minutes | Games | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| mix-c1 | all-ppo and the first Expert, joined | `nvidia.py --only -1` | L4 | 102 of 120, then the machine was taken back | 14.3 million | |
| mix-c2 | mix-c1 | `nvidia.py --only -1 --threads 15` | L4, shared by two | 150 | 18.2 million | 52.6% ±0.2 |
| mix-c3 | mix-c2 | `nvidia.py --only -1 --threads 13 --packers 2 --seed 101` | RTX PRO 6000, shared by four | 240 | 44.9 million | 52.1% ±0.3 |

What the records do not say, or what differs from today:

- The seeds of base-c1, base-c2, all-c1, all-c2, mix-c1 and mix-c2 are not in the notes, nor are the threads of all-w1, base-c2, all-c2 and mix-c1. The script for the rented machines used 32 when nothing else was given.
- mix-c1 was planned for an L4. The notes do not confirm that it ran on one.
- all-g1 may have learned once from each game instead of twice. A short trial decided that, and its result was not kept.
- all-ppo to all-w2 learned before some cards were corrected on December 26. Everything after them learned with today's cards.
- The gains of mix-c2 and mix-c3 were measured in games with every expansion, because `panel` took `-1` for that. It now plays a mix. There mix-c3 finished ahead of mix-c2 in 52.0% ±0.5 of 6,000 deals.
- No run can be repeated exactly. The learning rate follows the clock, so the speed of the computer changes the result.

## What to train next

1. **`expert.bin`, the other mixes.** Its last run still gained about two points, so continue it for four hours or more.
2. **`expert-all.bin`.** Its last run gained 1.2 points.
3. **The base game with four or more players** is the weakest place. The Expert wins 78% against Hard bots with four players, 71% with five or six and 63% with seven. More of the same did not help here: four more hours with a wider network gave 49.8% ±0.4, and 95 minutes on tables of four to seven gave 49.8% ±0.3. So try something new. Starting from nothing with `--rate 0.0006` gave 50.5% ±0.3 against the usual rate after 12 minutes, and nobody has tried it in a long run.
4. **A better [look ahead](#look-ahead)** makes every network stronger without training. Memory of the passed hands doubled what it gains at small tables. The next idea is to guess the hidden hands from what the others played, instead of dealing them evenly.

## What did not help

Each idea played against the same training without it, or against the network that it continued from. 50% means no change.

| Idea | Base game | Every expansion |
| --- | --- | --- |
| Learn from searched moves instead of PPO, 30 and 90 minutes on a card | 49.9% ±0.3 | 50.1% ±0.3 |
| A transformer, 95 minutes from nothing. It played 7.5 million games, and the usual network 49.7 million | 49.5% ±0.3 | |
| A second network that sees all cards and only helps to learn | 49.5% ±0.4 | 47.1% ±0.4 |
| Two copies that average what they learned, both at twice the rate | 50.2% ±0.3 | |
| Learn once from each game instead of twice | 48.1% ±0.3 | |
| Learn three times from each game | | 46.9% ±0.6 |
| Batches of 16,384 with twice the rate | 48.7% ±0.3 | |
| Judge a move only by the end of the game | | 49.2% ±0.6 |
| Remember the hands that were passed on | 50.1% ±0.1 | |
| See more of the players far away | 49.9% ±0.3 | |
| Also predict every final score | 50.0% ±0.3 | |
| Train against rivals that favor one color | 50.0% ±0.3 | |
| Join two networks of 256 to one of 512, without training | 50.0% ±0.3 | |
| Train only at tables of six and seven, measured there | 50.0% ±0.4 | |

Two networks of 512 joined to one of 1,024 gained 1.2 points with every expansion and 0.3 in the base game. Four more hours of training added nothing to that. It is twice as wide as [the site allows](README.md#what-a-network-sees-and-answers).

The code of the first four, of joining networks and of a model for the chance to win at every moment is not in this folder. The other ideas were small changes to copies of the trainer that were not kept in git.
