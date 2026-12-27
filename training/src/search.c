#include <math.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "search.h"

enum { ROWS = 64 }; /* questions that the network answers at once */
enum { STEP = 16, WIDE = (INPUTS + STEP - 1) / STEP * STEP }; /* the inputs are compared a few at a time, and the last few are always 0 */

typedef struct {
  float x[WIDE], none[WIDE], out[ROWS * PARTS], *h, *h2;
  uint16_t part[ROWS][PARTS];
  Parts option[ROWS][MOVES];
  Move legal[ROWS][MOVES], *to[ROWS];
  int count[ROWS], rows;
  Row row[ROWS];
  /* What each seat saw at its last decision and the first layer's sums for it, so that the next one only adds what changed.
     SEATS places for how a search starts, then SEATS for each of its tables. */
  float (*past)[WIDE], *sum;
  uint8_t *known;
  int places;
} Desk;

/* A thread gives its desk back when it ends. */
static pthread_key_t leaving;
static void clear_desk(void *desk) { Desk *d = desk; free(d->h), free(d->past), free(d->sum), free(d->known), free(d); }
__attribute__((constructor)) static void on_leaving(void) { pthread_key_create(&leaving, clear_desk); }

static Desk *desk_of(const Net *net) {
  static __thread Desk *desk;
  static __thread int hidden;
  if (!desk) desk = calloc(1, sizeof *desk), pthread_setspecific(leaving, desk);
  if (hidden != net->hidden) {
    hidden = net->hidden, desk->places = 0;
    desk->h = realloc(desk->h, sizeof(float) * (size_t)(2 * ROWS * hidden)), desk->h2 = desk->h + ROWS * hidden;
  }
  return desk;
}

/* A new search: nobody at its tables has seen anything yet. */
static void forget(const Net *net, Desk *d, int tables) {
  const int places = (1 + tables) * SEATS;
  if (places > d->places) {
    d->places = places, d->known = realloc(d->known, (size_t)places);
    d->past = realloc(d->past, sizeof *d->past * (size_t)places), d->sum = realloc(d->sum, sizeof(float) * (size_t)(places * net->hidden));
  }
  memset(d->known, 0, (size_t)places);
}

/* The first layer for what is in d->x. place: where this seat's last sight is and the new one goes, or -1. */
static void first_layer(const Net *net, Desk *d, int place, float *h) {
  const int n = net->hidden, from = place < 0 || d->known[place] ? place : place % SEATS, fresh = place < 0 || !d->known[from];
  const float *x = d->x, *old = fresh ? d->none : d->past[from];
  uint16_t at[WIDE];
  float more[WIDE];
  int count = 0;
  for (int k = 0; k < WIDE; k += STEP) {
    int other = 0;
    for (int j = k; j < k + STEP; j++) other |= x[j] != old[j];
    for (int j = k; other && j < k + STEP; j++) at[count] = (uint16_t)j, more[count] = x[j] - old[j], count += x[j] != old[j];
  }
  net_add(net, fresh ? net->b1 : d->sum + from * n, at, more, count, h);
  if (place >= 0) memcpy(d->past[place], x, sizeof d->x), memcpy(d->sum + place * n, h, (size_t)n * sizeof *h), d->known[place] = 1;
}

static void answer(const Net *net, Desk *d, uint64_t *rng) {
  if (!d->rows) return;
  net_rest(net, d->row, d->rows, d->h, d->h2, d->out, NULL);
  for (int r = 0; r < d->rows; r++) {
    float score[MOVES], sum = 0;
    int best = 0;
    for (int k = 0; k < d->count[r]; k++) score[k] = move_score(d->out + r * PARTS, d->option[r][k]), best = score[k] > score[best] ? k : best;
    if (rng) {
      const float top = score[best];
      for (int k = 0; k < d->count[r]; k++) sum += score[k] = expf(score[k] - top);
      float u = sum * (float)(draw(rng) >> 40) / 16777216.f;
      for (best = 0; best < d->count[r] - 1 && (u -= score[best]) >= 0;) best++;
    }
    *d->to[r] = d->legal[r][best];
  }
  d->rows = 0;
}

/* Puts one seat's decision on the desk. Returns how many moves it has. place: see first_layer. */
static int ask_net(const Net *net, Desk *d, Game *g, int seat, const int *total, Move *to, uint64_t *rng, int place) {
  static __thread Move all[MOVES];
  static __thread Price price[MOVES];
  const int count = moves(g, seat, all, price);
  if (count == 1) return *to = all[0], 1;
  if (d->rows == ROWS) answer(net, d, rng);
  const int r = d->rows++;
  look(g, seat, total, all, price, count, d->x), parts_of(g, seat, all, price, count, d->option[r]);
  memcpy(d->legal[r], all, (size_t)count * sizeof *all);
  first_layer(net, d, place, d->h + r * net->hidden);
  d->row[r] = (Row){NULL, NULL, d->part[r], 0, distinct_parts(d->option[r], count, d->part[r])}, d->count[r] = count, d->to[r] = to;
  return count;
}

static void totals(Game *g, int *total) {
  int column[COLUMNS];
  for (int i = 0; i < g->n; i++) score(g, i, column), total[i] = column[COLUMNS - 1];
}

/* place: where the sights of these tables are, or -1 */
static void all_moves(const Net *net, Desk *d, Game *g, int tables, Move (*move)[SEATS], uint64_t *rng, int place) {
  for (int t = 0; t < tables; t++) {
    int total[SEATS];
    if (g[t].asked) totals(&g[t], total);
    for (int m = g[t].asked; m; m &= m - 1) {
      const int i = __builtin_ctz(m);
      ask_net(net, d, &g[t], i, total, &move[t][i], rng, place < 0 ? -1 : place + t * SEATS + i);
    }
  }
  answer(net, d, rng);
}
void net_moves(const Net *net, Game *g, int tables, Move (*move)[SEATS], uint64_t *rng) { all_moves(net, desk_of(net), g, tables, move, rng, -1); }

int search_turns = 0, search_free = 0;
double search_time = 0;

/* What the network expects for this seat at each table where it is asked and has a choice, in the units of results(). It marks those tables as done. */
static void expect(const Net *net, Desk *d, Game *g, int tables, int seat, int place, const int *turn, uint8_t *done, float *worth) {
  int at[ROWS];
  float value[ROWS];
  Move none;
  for (int t = 0; t <= tables; t++) {
    if (d->rows == ROWS || (t == tables && d->rows)) {
      net_rest(net, d->row, d->rows, d->h, d->h2, d->out, value);
      for (int r = 0; r < d->rows; r++) worth[at[r]] = value[r], done[at[r]] = 1;
      d->rows = 0;
    }
    if (t == tables || done[t] || !(g[t].asked >> seat & 1) || turn[t] < search_turns) continue;
    int total[SEATS];
    totals(&g[t], total), at[d->rows] = t;
    ask_net(net, d, &g[t], seat, total, &none, NULL, place + t * SEATS + seat);
  }
}

static double seconds(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (double)t.tv_sec + 1e-9 * (double)t.tv_nsec; }

int search_all(const Net *net, const Game *now, int seat, int games, int least, uint64_t *rng, int *place, double *gain, double *error) {
  Desk *d = desk_of(net);
  Game g = *now;
  Move first, pick[TRIES];
  int total[SEATS], tries = 0, still[TRIES], left, played[TRIES] = {0};
  double sum[TRIES] = {0}, squares[TRIES] = {0};
  float score[MOVES], top = -1e30f;
  totals(&g, total);
  forget(net, d, TRIES * games);
  const int count = ask_net(net, d, &g, seat, total, &first, NULL, seat);
  place[0] = 0, gain[0] = error[0] = 0;
  if (count == 1) return 1;
  net_rest(net, d->row, 1, d->h, d->h2, d->out, NULL), d->rows = 0;
  for (int k = 0; k < count; k++) score[k] = move_score(d->out, d->option[0][k]), top = score[k] > top ? score[k] : top;
  while (tries < TRIES && tries < count) { /* the best ones, and all that the network plays at least once in 50 times as often as its best */
    int best = 0;
    for (int k = 1; k < count; k++) if (score[k] > score[best]) best = k;
    if (!search_free && tries >= least && score[best] < top - 3.9f) break;
    pick[tries] = d->legal[0][best], place[tries++] = best, score[best] = -1e30f;
  }
  if (tries < 2) return tries;
  const int half = (games + 1) / 2, part = search_time ? 4 : half; /* with a time limit it goes on in small steps */
  const double start = search_time ? seconds() : 0;
  Game *table = malloc(sizeof(Game) * (size_t)(tries * part));
  Move(*move)[SEATS] = malloc(sizeof *move * (size_t)(tries * part));
  uint8_t *done = malloc((size_t)(tries * part));
  float *worth = malloc(sizeof *worth * (size_t)(tries * part));
  int *turn = malloc(sizeof *turn * (size_t)(tries * part));
  for (left = 0; left < tries; left++) still[left] = left;
  for (int from = 0, many; from < games && left > 1; from += many) {
    many = part < games - from ? part : games - from;
    double best = 0;
    for (int s = 0; s < many; s++) {
      g = *now, imagine(&g, seat, draw(rng));
      all_moves(net, d, &g, 1, move, NULL, 0); /* what the others do does not depend on this move */
      for (int k = 0; k < left; k++) {
        Move mine[SEATS];
        memcpy(mine, move[0], sizeof mine), mine[seat] = pick[still[k]];
        table[s * left + k] = g, take_turn(&table[s * left + k], mine);
      }
    }
    for (int t = 0; t < left * many; t++) done[t] = 0, turn[t] = 1;
    for (int live = 1; live;) {
      live = 0;
      if (search_turns) expect(net, d, table, left * many, seat, SEATS, turn, done, worth);
      for (int t = 0; t < left * many; t++) if (done[t]) table[t].asked = 0; /* the rest of the game is not played */
      all_moves(net, d, table, left * many, move, NULL, SEATS);
      for (int t = 0; t < left * many; t++) if (table[t].asked) turn[t] += table[t].asked >> seat & 1, take_turn(&table[t], move[t]), live = 1;
    }
    for (int t = 0; t < left * many; t++) if (!done[t]) {
      float out[SEATS];
      results(&table[t], out), worth[t] = out[seat];
    }
    /* The same imagined cards for every move, so only the differences with the first one count. */
    for (int k = 1; k < left; k++) {
      const int at = still[k];
      for (int s = 0; s < many; s++) {
        const double more = worth[s * left + k] - worth[s * left];
        sum[at] += more, squares[at] += more * more;
      }
      const double n = played[at] += many, mean = sum[at] / n;
      gain[at] = mean, error[at] = sqrt((squares[at] / n - mean * mean) / n), best = mean > best ? mean : best;
    }
    if (search_time && from + many >= 8 && seconds() - start > search_time) break; /* fewer games say nothing */
    if (from + many < half) continue; /* after half of the games, only moves that can still be the best go on */
    int kept = 1;
    for (int k = 1; k < left; k++) if (gain[still[k]] + 2 * error[still[k]] >= best) still[kept++] = still[k];
    left = kept;
  }
  free(table), free(move), free(done), free(worth), free(turn);
  return tries;
}

int search(const Net *net, const Game *now, int seat, int games, uint64_t *rng) {
  int place[TRIES], best = 0;
  double gain[TRIES], error[TRIES], most = 0;
  const int tries = search_all(net, now, seat, games, 1, rng, place, gain, error);
  if (search_free) { /* by the value alone */
    for (int k = 1; k < tries; k++) if (gain[k] > gain[best]) best = k;
    return place[best];
  }
  /* Leave the network's move only for a clear gain. */
  for (int k = 1; k < tries; k++) if (gain[k] - error[k] > most) best = k, most = gain[k] - error[k];
  return place[best];
}
