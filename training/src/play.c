/* Self-play for metal.py and nvidia.py: the games of train.c on every core, and its decisions as flat arrays for a graphics chip. */
#define main train_main
#include "train.c"
#undef main

typedef struct { Net net, past[PAST]; Worker *worker[2]; Tables *tables[2][THREADS]; int threads, kept, turn; uint64_t rng; } Pool;

int play_sizes(int which) { return (int[]){INPUTS, PARTS, NO_PART, SAMPLES, PIECES}[which]; }

Pool *play_open(const char *path, int hidden, int threads, int modules, int only, int seed, int low, int high) {
  fewest = low, most_players = high;
  Pool *p = calloc(1, sizeof *p);
  p->threads = threads < 1 ? 1 : threads > THREADS ? THREADS : threads, p->rng = (uint64_t)seed + 1000003;
  if (!net_load(&p->net, path)) {
    FILE *f = fopen(path, "rb");
    if (f) return fclose(f), free(p), NULL;
    p->net = net_new(hidden, draw(&p->rng));
  }
  for (int set = 0; set < 2; set++) {
    p->worker[set] = calloc((size_t)p->threads, sizeof(Worker));
    for (int k = 0; k < p->threads; k++) {
      Worker *w = &p->worker[set][k];
      *w = (Worker){.net = &p->net, .rng = draw(&p->rng), .modules = modules, .only = only};
      w->sample = malloc(sizeof(Decision) * SAMPLES), w->choice = malloc(sizeof(Parts) * CHOICES);
      w->at = malloc(sizeof(uint16_t) * (SAMPLES * SEEN + CHOICES * PIECES)), w->is = malloc(sizeof(float) * SAMPLES * SEEN);
    }
  }
  return p;
}
int play_hidden(const Pool *p) { return p->net.hidden; }
float *play_weights(Pool *p) { return p->net.all; }
int play_save(const Pool *p, const char *path) { return net_save(&p->net, path); }

/* order gets every decision of a round, used every input that is seen. Every worker counts its own. */
typedef struct { Worker *w; Tables *end; int *order, first; double sum, squares; uint8_t used[INPUTS]; } Count;
static void *count_worker(void *arg) {
  Count *c = arg;
  const Worker *w = c->w;
  if (c->end) end_tables(c->w, c->end);
  c->sum = c->squares = 0, memset(c->used, 0, sizeof c->used);
  for (int s = 0; s < w->samples; s++) {
    const Decision *d = &w->sample[s];
    c->order[s] = c->first + s, c->sum += d->gain, c->squares += (double)d->gain * d->gain;
    for (int j = 0; j < d->row.inputs; j++) c->used[d->row.at[j]] = 1;
  }
  return NULL;
}
static int count_round(const Pool *p, int set, int ends, int *order, uint8_t *used, double *tally) {
  static Count each[2][THREADS];
  Worker *w = p->worker[set];
  int total = 0;
  double sum = 0, squares = 0;
  memset(tally, 0, 7 * sizeof *tally);
  for (int k = 0; k < p->threads; total += w[k++].samples) {
    Count *c = &each[set][k];
    c->w = &w[k], c->end = ends ? p->tables[set][k] : NULL, c->order = order + total, c->first = k * SAMPLES;
  }
  parallel(count_worker, each[set], sizeof(Count), p->threads);
  for (int k = 0; k < p->threads; k++) {
    const Count *c = &each[set][k];
    tally[0] += w[k].games, tally[1] += w[k].vs_places, tally[2] += w[k].vs_seats, tally[3] += w[k].old_places, tally[4] += w[k].old_seats;
    sum += c->sum, squares += c->squares;
    for (int j = 0; j < INPUTS; j++) used[j] |= c->used[j];
  }
  tally[5] = sum / total, tally[6] = sqrt(squares / total - tally[5] * tally[5]) + 1e-6;
  return total;
}

/* One round into one of the two sets, so the other can be learned from meanwhile. */
int play_round(Pool *p, int set, int *order, uint8_t *used, double *tally) {
  Worker *w = p->worker[set];
  if (p->turn++ % 100 == 0) {
    const int k = p->kept < PAST ? p->kept++ : (int)(draw(&p->rng) % PAST);
    if (!p->past[k].all) p->past[k] = net_new(p->net.hidden, 0);
    net_copy(&p->past[k], &p->net);
  }
  for (int k = 0; k < p->threads; k++) w[k].old = &p->past[draw(&p->rng) % (uint64_t)p->kept];
  parallel(self_play, w, sizeof *w, p->threads);
  return count_round(p, set, 0, order, used, tally);
}

/* The same round when a graphics chip picks the moves: every worker fills its part of one long list of questions, and the
   next step plays the answers. There is one list for the network and one for its earlier self. */
typedef struct { int *place, *row; float *is; uint16_t *part; const int *pick; const float *chance, *value; } Ask;
typedef struct { Worker *w; Tables **tables; Ask *ask; atomic_int *count; const int *room; int begin, live, full, base[2], first[2]; } Step;

static void *step(void *arg) {
  Step *s = arg;
  s->live = s->full = 0;
  Worker *w = s->w;
  if (s->begin) *s->tables = set_tables(w);
  Tables *a = *s->tables;
  if (!s->begin) {
    for (int who = 0; who < 2; who++) {
      const Ask *q = &s->ask[who];
      for (int r = 0, k = s->base[who], first = s->first[who]; r < a->rows[who]; first += a->turn[who][r++].count, k++) {
        const int pick = q->pick[k] - first;
        if (pick < 0 || pick >= a->turn[who][r].count) return s->full = 1, NULL; /* not one of its moves */
        answer(w, a, who, r, pick, q->chance[k], q->value[k]);
      }
    }
    play_on(a);
  }
  s->live = see_tables(a);
  for (int who = 0; who < 2; who++) {
    const Ask *q = &s->ask[who];
    int inputs = 0, moves = 0;
    for (int r = 0; r < a->rows[who]; r++) inputs += a->row[who][r].inputs, moves += a->turn[who][r].count;
    int row = atomic_fetch_add(&s->count[3 * who], a->rows[who]), in = atomic_fetch_add(&s->count[3 * who + 1], inputs), at = atomic_fetch_add(&s->count[3 * who + 2], moves);
    s->base[who] = row, s->first[who] = at;
    if (row + a->rows[who] > s->room[0] || in + inputs > s->room[1] || at + moves > s->room[2]) return s->full = 1, NULL;
    for (int r = 0; r < a->rows[who]; r++, row++) {
      const Row *seen = &a->row[who][r];
      const Turn *now_ = &a->turn[who][r];
      for (int k = 0; k < seen->inputs; k++) q->place[in] = row * INPUTS + seen->at[k], q->is[in++] = seen->is[k];
      memcpy(q->part + at * PIECES, a->option + now_->first, (size_t)now_->count * sizeof(Parts));
      for (int k = 0; k < now_->count; k++) q->row[at++] = row;
    }
  }
  return NULL;
}

/* begin: deal new games. count gets the rows, inputs and moves of both lists. Returns 0 when all games are over, -1 when room is too small or an answer is not a move. */
int play_step(Pool *p, int set, int begin, int past, Ask *ask, const int *room, int *count) {
  static Step each[2][THREADS];
  atomic_int sum[6] = {0};
  int live = 0, full = 0;
  for (int k = 0; k < p->threads; k++) {
    Step *s = &each[set][k];
    s->w = &p->worker[set][k], s->tables = &p->tables[set][k], s->ask = ask, s->count = sum, s->room = room, s->begin = begin;
    if (begin) s->w->old = past ? &p->net : NULL; /* only says that there is one */
  }
  parallel(step, each[set], sizeof(Step), p->threads);
  for (int k = 0; k < p->threads; k++) live |= each[set][k].live, full |= each[set][k].full;
  for (int k = 0; k < 6; k++) count[k] = sum[k];
  return full ? -1 : live;
}
int play_end(Pool *p, int set, int *order, uint8_t *used, double *tally) {
  return count_round(p, set, 1, order, used, tally);
}
int play_tables(void) { return TABLES; }

/* Decisions as flat lists. place: row * width + column of each input. Returns the inputs, and the moves in *moves; -1 when they do not fit. */
int play_pack(const Pool *p, int set, const int *pick, int rows, const int *column, int width, int room, int *place, float *is,
              int most, uint16_t *part, int *row, int *chosen, float *fact, int *moves) {
  int seen = 0, count = 0;
  for (int r = 0; r < rows; r++) {
    const Worker *w = &p->worker[set][pick[r] / SAMPLES];
    const Decision *d = &w->sample[pick[r] % SAMPLES];
    if (seen + d->row.inputs > room || count + d->options > most) return -1;
    for (int k = 0; k < d->row.inputs; k++) place[seen] = r * width + column[d->row.at[k]], is[seen++] = d->row.is[k];
    chosen[r] = count + d->pick;
    memcpy(part + count * PIECES, w->choice + d->first, d->options * sizeof(Parts));
    for (int k = 0; k < d->options; k++) row[count++] = r;
    fact[3 * r] = d->chance, fact[3 * r + 1] = d->gain, fact[3 * r + 2] = d->goal;
  }
  return *moves = count, seen;
}
