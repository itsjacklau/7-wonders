/* A fair test of two networks in one kind of game. Every deal is played twice, with the seats changed over, so luck counts for both.
   ./panel FILE OTHER MODULES [deals] [first deal] [threads] [ahead] [fewest] [most] [turns] [free]
   MODULES: 0 is the base game, 127 every expansion, -1 another mix for each deal
   ahead: FILE plays each good move out this many times before it decides, such as 32. OTHER never does.
   fewest, most: how many players the tables have, 3 to 7 when left out
   turns: the search stops after this many turns and trusts the value, 0 plays to the end. free: 1 lets it ignore the policy */
#include <math.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include "search.h"

typedef struct { const Net *net; int from, to, first, modules, ahead, fewest, most; double sum[6], square[6], win[2], seat[2], points[2]; long deals[6]; } Share;

static void *play(void *arg) {
  Share *s = arg;
  for (int k = s->from; k < s->to; k++) {
    static __thread Game g;
    Setup setup;
    uint64_t rng = (uint64_t)(s->first + k) * 1000003 + 29;
    const int n = s->fewest + (s->first + k) % (s->most - s->fewest + 1), side = 1 + (int)(draw(&rng) % ((1u << n) - 2));
    double ahead = 0, pairs = 0;
    const int modules = s->modules < 0 ? mix_modules(&rng) : s->modules;
    shuffle_setup(&setup, n, modules, EXPERT | BONUS, draw(&rng));
    for (int turned = 0; turned < 2; turned++) {
      const int mine = turned ? ~side : side;
      start_game(&g, &setup);
      while (g.asked) {
        Move by[2][1][SEATS], move[SEATS] = {{0}};
        for (int w = 0; w < 2; w++) net_moves(&s->net[w], &g, 1, by[w], NULL);
        for (int i = 0; i < n; i++) if (g.asked >> i & 1) {
          static __thread Move all[MOVES];
          static __thread Price price[MOVES];
          const int who = !(mine >> i & 1);
          move[i] = by[who][0][i];
          if (s->ahead && !who && moves(&g, i, all, price) > 1) move[i] = all[search(&s->net[0], &g, i, s->ahead, &rng)];
        }
        take_turn(&g, move);
      }
      for (int i = 0; i < n; i++) {
        const int who = !(mine >> i & 1), a = final_place(&g, i);
        int column[COLUMNS];
        score(&g, i, column), s->points[who] += column[COLUMNS - 1], s->win[who] += a == 0, s->seat[who]++;
        for (int j = 0; j < n; j++) if (!who && !(mine >> j & 1)) {
          const int b = final_place(&g, j);
          pairs++, ahead += a < b ? 1 : a == b ? 0.5 : 0;
        }
      }
    }
    const double x = ahead / pairs;
    for (int q = 0; q < 2; q++) { const int at = q ? n - 2 : 0; s->sum[at] += x, s->square[at] += x * x, s->deals[at]++; }
  }
  return NULL;
}

int main(int argc, char **argv) {
  Net net[2];
  if (argc < 4) return fprintf(stderr, "usage: panel FILE OTHER MODULES [deals] [first deal] [threads] [ahead] [fewest] [most] [turns] [free]\n"), 1;
  for (int w = 0; w < 2; w++) if (!net_load(&net[w], argv[1 + w])) return fprintf(stderr, "%s is not a network this version can read\n", argv[1 + w]), 1;
  const int deals = argc > 4 ? atoi(argv[4]) : 4000, first = argc > 5 ? atoi(argv[5]) : 0;
  int threads = argc > 6 ? atoi(argv[6]) : 4;
  threads = threads < 1 ? 1 : threads > 32 ? 32 : threads;
  const int fewest = argc > 8 ? atoi(argv[8]) : 3, most = argc > 9 ? atoi(argv[9]) : SEATS;
  if (fewest < 3 || most > SEATS || fewest > most) return fprintf(stderr, "a table has 3 to 7 players\n"), 1;
  if (argc > 10) search_turns = atoi(argv[10]);
  if (argc > 11) search_free = atoi(argv[11]);
  pthread_t thread[32];
  Share share[32] = {0}, all = {0};
  for (int t = 0; t < threads; t++) {
    share[t] = (Share){.net = net, .from = (int)((long)deals * t / threads), .to = (int)((long)deals * (t + 1) / threads), .first = first, .modules = atoi(argv[3]), .ahead = argc > 7 ? atoi(argv[7]) : 0, .fewest = fewest, .most = most};
    pthread_create(&thread[t], NULL, play, &share[t]);
  }
  for (int t = 0; t < threads; t++) {
    pthread_join(thread[t], NULL);
    for (int q = 0; q < 6; q++) all.sum[q] += share[t].sum[q], all.square[q] += share[t].square[q], all.deals[q] += share[t].deals[q];
    for (int w = 0; w < 2; w++) all.win[w] += share[t].win[w], all.seat[w] += share[t].seat[w], all.points[w] += share[t].points[w];
  }
  printf("%s%s against %s, %d deals played twice:", argv[1], share[0].ahead ? " looking ahead" : "", argv[2], deals);
  for (int q = 0; q < 6; q++) {
    if (!all.deals[q]) continue;
    const double mean = all.sum[q] / (double)all.deals[q], error = sqrt((all.square[q] / (double)all.deals[q] - mean * mean) / (double)all.deals[q]);
    if (q) printf("  %dp %.1f", q + 2, 100 * mean);
    else printf(" ahead %.2f%% +-%.2f |", 100 * mean, 196 * error);
  }
  printf(" | wins per seat %.1f%% and %.1f%% | points %.1f and %.1f\n", 100 * all.win[0] / all.seat[0], 100 * all.win[1] / all.seat[1], all.points[0] / all.seat[0], all.points[1] / all.seat[1]);
  return 0;
}
