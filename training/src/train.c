/* Learns the game with every expansion by playing itself: proximal policy optimization (PPO), all in C. */
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "network.h"

#ifndef TABLES
#define TABLES 48
#endif
enum { LONGEST = 72, SEEN = 800, PAST = 12, THREADS = 64 };
enum { SAMPLES = TABLES * 5 * 48, CHOICES = 24 * SAMPLES }; /* room for one round, which a long one may fill early */

/* While playing we allow up to SEEN inputs. For learning we keep only those in use and the distinct parts. */
typedef struct { uint16_t options, inputs, at[SEEN]; float is[SEEN]; } Sample;
typedef struct { Row row; uint32_t first; uint16_t options, pick; float chance, value, gain, goal; } Decision;
static Row row_of(const Sample *s, const Parts *option, uint16_t *part) {
  return (Row){s->is, s->at, part, s->inputs, distinct_parts(option, s->options, part)};
}
typedef struct { int seat, table, first, count; } Turn;
typedef struct {
  const Net *net, *old;
  uint64_t rng;
  int modules, only, samples, choices, games, old_places, old_seats, vs_places, vs_seats;
  Decision *sample;
  uint16_t *at;
  float *is;
  Parts *choice;
  void *buffer[16];
  int buffers;
} Worker;

static volatile sig_atomic_t stop;
static void on_signal(int s) { (void)s, stop = 1; }
static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return (double)t.tv_sec + 1e-9 * (double)t.tv_nsec;
}
static float uniform(uint64_t *rng) { return (float)(draw(rng) >> 40) / 16777216.f; }

/* Turns the scores of the legal moves into chances. */
static void chances(const float *parts, const Parts *option, int n, float *p) {
  float top = -1e30f, sum = 0;
  for (int k = 0; k < n; k++) p[k] = move_score(parts, option[k]), top = p[k] > top ? p[k] : top;
  for (int k = 0; k < n; k++) sum += p[k] = expf(p[k] - top);
  for (int k = 0; k < n; k++) p[k] /= sum;
}
static int choose(const float *p, int n, uint64_t *rng) {
  float u = uniform(rng);
  int k = 0;
  while (k < n - 1 && (u -= p[k]) >= 0) k++;
  return k;
}

static int fewest = 3, most_players = SEATS; /* how many players the tables have */

static void set_table(Game *g, int allowed, int only, uint64_t *rng) {
  Setup s;
  const int n = fewest + (int)(draw(rng) % (uint64_t)(most_players - fewest + 1));
  const int modules = only < 0 ? allowed & mix_modules(rng) : only;
  int options = only < 0 ? (draw(rng) & 1 ? EXPERT : 0) | (draw(rng) % 4 ? BONUS : 0) : EXPERT | BONUS;
  if (only < 0 && modules & ARMADA && !(n & 1) && draw(rng) % 4 == 0) options |= TEAMS;
  shuffle_setup(&s, n, modules, options, draw(rng));
  start_game(g, &s);
}

/* A worker's buffers, allocated once and used again every round. */
static void *buffer(Worker *w, size_t size) {
  void **place = &w->buffer[w->buffers++];
  if (!*place) *place = calloc(1, size);
  if (!*place) fputs("out of memory\n", stderr), exit(1);
  return *place;
}

/* The tables of one worker in a round, between one question to the network and the next. */
typedef struct {
  Game *game;
  uint16_t *part;
  Parts *option;
  Move *legal, (*move)[SEATS];
  Turn *turn[2];
  Sample *seen[2];
  Row *row[2];
  int (*history)[SEATS][LONGEST], length[TABLES][SEATS], rows[2], used;
  uint8_t learner[TABLES];
  uint16_t *index;
  float *values;
} Tables;

static Tables *set_tables(Worker *w) {
  const int most = TABLES * SEATS;
  w->buffers = 0;
  Tables *a = buffer(w, sizeof *a);
  memset(a, 0, sizeof *a);
  a->game = buffer(w, TABLES * sizeof *a->game);
  a->part = buffer(w, sizeof(uint16_t) * (size_t)(2 * most * PARTS));
  a->option = buffer(w, sizeof(Parts) * (size_t)most * MOVES);
  a->legal = buffer(w, sizeof(Move) * (size_t)most * MOVES);
  for (int k = 0; k < 2; k++) {
    a->seen[k] = buffer(w, sizeof(Sample) * (size_t)most);
    a->row[k] = buffer(w, sizeof(Row) * (size_t)most);
    a->turn[k] = buffer(w, sizeof(Turn) * (size_t)most);
  }
  a->history = buffer(w, sizeof(int) * TABLES * SEATS * LONGEST);
  a->move = buffer(w, TABLES * sizeof *a->move);
  a->index = w->at, a->values = w->is;
  w->samples = w->choices = w->games = w->old_places = w->old_seats = w->vs_places = w->vs_seats = 0;
  for (int t = 0; t < TABLES; t++) {
    Game *g = &a->game[t];
    uint8_t *learner = &a->learner[t];
    set_table(g, w->modules, w->only, &w->rng);
    *learner = 127; /* at a quarter of the tables, some seats play as an earlier self */
    if (w->old && t % 4 == 0) *learner = (uint8_t)(1 << draw(&w->rng) % g->n | (draw(&w->rng) & 127));
    if (g->options & TEAMS) *learner = (uint8_t)((*learner & 21 ? *learner & 21 : 1) * 3); /* partners play alike */
  }
  return a;
}

/* Lists the inputs that are not 0. Most are 0, so it passes over eight at a time. */
static int not_zero(const float *x, uint16_t *at, float *is) {
  int n = 0;
  for (int k = 0; k < INPUTS && n <= SEEN - 8; k += 8) {
    const int left = INPUTS - k < 8 ? INPUTS - k : 8;
    uint64_t pair[4] = {0};
    if (left == 8) memcpy(pair, x + k, sizeof pair);
    if (left == 8 && !(pair[0] | pair[1] | pair[2] | pair[3])) continue;
    for (int j = k; j < k + left; j++) at[n] = (uint16_t)j, is[n] = x[j], n += x[j] != 0;
  }
  return n;
}

/* What every seat that has to decide sees, in seen, option and turn. Returns 0 when all games are over. */
static int see_tables(Tables *a) {
  static __thread Move all[MOVES];
  static __thread Price price[MOVES];
  float x[INPUTS];
  int live = 0;
  a->rows[0] = a->rows[1] = a->used = 0;
  for (int t = 0; t < TABLES; t++) {
    Game *g = &a->game[t];
    int total[SEATS];
    for (int i = 0; g->asked && i < g->n; i++) {
      int column[COLUMNS];
      score(g, i, column), total[i] = column[COLUMNS - 1];
    }
    for (int m = g->asked; m; m &= m - 1) {
      const int i = __builtin_ctz(m), count = moves(g, i, all, price);
      live = 1;
      if (count == 1) { /* nothing to decide */
        a->move[t][i] = all[0];
        continue;
      }
      const int who = !(a->learner[t] >> i & 1), at = a->rows[who]++;
      look(g, i, total, all, price, count, x), parts_of(g, i, all, price, count, a->option + a->used);
      memcpy(a->legal + a->used, all, (size_t)count * sizeof *all);
      Sample *s = &a->seen[who][at];
      s->inputs = (uint16_t)not_zero(x, s->at, s->is), s->options = (uint16_t)count;
      a->row[who][at] = row_of(s, a->option + a->used, a->part + (who * TABLES * SEATS + at) * PARTS);
      a->turn[who][at] = (Turn){i, t, a->used, count}, a->used += count;
    }
  }
  return live;
}

/* Plays the move that was picked for a row, and keeps the decision to learn from when this network made it. */
static void answer(Worker *w, Tables *a, int who, int r, int pick, float chance, float value) {
  const Turn *now_ = &a->turn[who][r];
  const int t = now_->table, i = now_->seat;
  a->move[t][i] = a->legal[now_->first + pick];
  if (who || w->samples == SAMPLES || a->length[t][i] == LONGEST || w->choices + now_->count > CHOICES) return;
  Decision *s = &w->sample[w->samples];
  const Row *row = &a->row[who][r];
  memcpy(a->values, row->is, (size_t)row->inputs * sizeof *a->values);
  memcpy(a->index, row->at, (size_t)row->inputs * sizeof *a->index);
  memcpy(a->index + row->inputs, row->part, (size_t)row->parts * sizeof *a->index);
  s->row = (Row){a->values, a->index, a->index + row->inputs, row->inputs, row->parts};
  a->values += row->inputs, a->index += row->inputs + row->parts;
  s->first = (uint32_t)w->choices, s->options = (uint16_t)now_->count, s->pick = (uint16_t)pick;
  s->chance = chance, s->value = value;
  memcpy(w->choice + w->choices, a->option + now_->first, (size_t)now_->count * sizeof(Parts)), w->choices += now_->count;
  a->history[t][i][a->length[t][i]++] = w->samples++;
}

static void play_on(Tables *a) {
  for (int t = 0; t < TABLES; t++) if (a->game[t].asked) take_turn(&a->game[t], a->move[t]);
}

static void end_tables(Worker *w, Tables *a) {
  for (int t = 0; t < TABLES && !stop; t++, w->games++) {
    Game *g = &a->game[t];
    float out[SEATS];
    results(g, out);
    for (int i = 0; i < g->n; i++) {
      float gain = 0, after = out[i];
      for (int k = a->length[t][i] - 1; k >= 0; k--) { /* how much better than expected each move turned out */
        Decision *s = &w->sample[a->history[t][i][k]];
        gain = after - s->value + 0.97f * gain;
        s->gain = gain, s->goal = gain + s->value, after = s->value;
      }
      if (w->old && t % 4 == 0) {
        const int place = 100 * final_place(g, i) / (g->n / (g->options & TEAMS ? 2 : 1) - 1);
        if (a->learner[t] >> i & 1) w->vs_places += place, w->vs_seats++;
        else w->old_places += place, w->old_seats++;
      }
    }
  }
}

static void *self_play(void *arg) {
  Worker *w = arg;
  const int most = TABLES * SEATS;
  Tables *a = set_tables(w);
  float *h = buffer(w, sizeof(float) * (size_t)(2 * most * w->net->hidden)), *parts = buffer(w, sizeof(float) * (size_t)(most * PARTS));
  float *value = buffer(w, sizeof(float) * (size_t)most);
  for (int live = 1; live && !stop;) {
    live = see_tables(a);
    for (int who = 0; who < 2; who++) {
      if (!a->rows[who]) continue;
      net_run(who ? w->old : w->net, a->row[who], a->rows[who], h, parts, value);
      for (int r = 0; r < a->rows[who]; r++) {
        const Turn *now_ = &a->turn[who][r];
        float p[MOVES];
        chances(parts + r * PARTS, a->option + now_->first, now_->count, p);
        const int pick = choose(p, now_->count, &w->rng);
        answer(w, a, who, r, pick, logf(p[pick] + 1e-9f), value[r]);
      }
    }
    play_on(a);
  }
  end_tables(w, a);
  return NULL;
}

typedef struct {
  const Net *net;
  Net grad;
  Worker *from;
  const int *pick; /* which samples: worker * SAMPLES + place */
  int rows, batch;
  float entropy, clip, mean, spread, loss[3];
  Row *row;
  float *x, *w1, *h, *work, *parts, *value, *dp, *dv;
} Lesson;

enum { BLOCK = 512 };
static void study_rows(Lesson *l, int first, int rows, const Inputs *in) {
  const int *pick = l->pick + first;
  const Row *row = l->row + first;
  net_batch(l->net, row, rows, l->h, l->parts, l->value, in);
  const float scale = 1.f / (float)l->batch;
  for (int r = 0; r < rows; r++) {
    const Worker *from = &l->from[pick[r] / SAMPLES];
    const Decision *s = &from->sample[pick[r] % SAMPLES];
    const Parts *option = from->choice + s->first;
    static __thread float p[MOVES];
    float entropy = 0;
    float *slope = l->dp + r * PARTS;
    slope[NO_PART] = 0;
    for (int k = 0; k < row[r].parts; k++) slope[row[r].part[k]] = 0;
    chances(l->parts + r * PARTS, option, s->options, p);
    for (int k = 0; k < s->options; k++) entropy -= p[k] * logf(p[k] + 1e-9f);
    const float gain = (s->gain - l->mean) / l->spread, ratio = expf(logf(p[s->pick] + 1e-9f) - s->chance);
    const int held = gain > 0 ? ratio > 1 + l->clip : ratio < 1 - l->clip;
    for (int k = 0; k < s->options; k++) {
      float d = held ? 0 : -gain * ratio * ((k == s->pick) - p[k]);
      d += l->entropy * p[k] * (logf(p[k] + 1e-9f) + entropy);
      for (int q = 0; q < PIECES; q++) slope[option[k][q]] += d * scale;
    }
    const float miss = l->value[r] - s->goal;
    l->dv[r] = miss * scale;
    l->loss[0] += miss * miss * scale, l->loss[1] += entropy * scale, l->loss[2] += (float)held * scale;
  }
  net_learn(l->net, row, rows, l->h, l->dp, l->dv, l->work, &l->grad, in);
}

static void *study(void *arg) {
  Lesson *l = arg;
  memset(l->grad.all, 0, (size_t)l->grad.size * sizeof(float));
  memset(l->loss, 0, sizeof l->loss);
  Inputs in = {.x = l->x, .w1 = l->w1};
  int at[INPUTS];
  const int n = l->net->hidden;
  for (int i = 0; i < l->rows; i++) {
    const int j = l->pick[i];
    Row *r = &l->row[i];
    *r = l->from[j / SAMPLES].sample[j % SAMPLES].row;
    for (int k = 0; k < r->inputs; k++) in.col[r->at[k]] = 1;
  }
  /* Keep the input order and accumulate one gradient across all blocks. */
  for (int k = 0; k < INPUTS; k++) if (in.col[k]) {
    memcpy(in.w1 + in.count * n, l->net->w1 + k * n, (size_t)n * sizeof(float));
    in.col[k] = in.count, at[in.count++] = k;
  }
  for (int i = 0; i < l->rows; i += BLOCK) study_rows(l, i, l->rows - i < BLOCK ? l->rows - i : BLOCK, &in);
  /* Expand backwards so a row never overwrites one we still need. */
  for (int k = in.count - 1; k >= 0 && at[k] != k; k--) {
    memcpy(l->grad.w1 + at[k] * n, l->grad.w1 + k * n, (size_t)n * sizeof(float));
    memset(l->grad.w1 + k * n, 0, (size_t)n * sizeof(float));
  }
  return NULL;
}

/* Adam, on one slice of the weights for each thread. */
typedef struct { Net *net, *first, *second; Lesson *lesson; int threads, from, to; float shrink, rate; double norm; } Slice;
static void *add_up(void *arg) {
  Slice *s = arg;
  float *g = s->lesson[0].grad.all;
  double norm = 0;
  for (int k = 1; k < s->threads; k++) for (int j = s->from; j < s->to; j++) g[j] += s->lesson[k].grad.all[j];
  for (int j = s->from; j < s->to; j++) norm += g[j] * g[j];
  return s->norm = norm, NULL;
}
static void *update(void *arg) {
  Slice *s = arg;
  const float *g = s->lesson[0].grad.all;
  float *net = s->net->all, *first = s->first->all, *second = s->second->all;
  for (int j = s->from; j < s->to; j++) {
    const float d = g[j] * s->shrink;
    first[j] = 0.9f * first[j] + 0.1f * d, second[j] = 0.999f * second[j] + 0.001f * d * d;
    net[j] -= s->rate * first[j] / (sqrtf(second[j]) + 1e-8f);
  }
  return NULL;
}

/* A team of threads that stays alive between jobs. Starting new ones for every step of the games took about a quarter of the time
   on a rented machine. A member looks for work for a moment before it sleeps. */
enum { SPIN = 2000 };
static struct {
  pthread_mutex_t caller, lock;
  pthread_cond_t go, done;
  void *(*job)(void *);
  char *each;
  size_t size;
  int count, members, from[THREADS];
  atomic_int round, left;
} team = {.caller = PTHREAD_MUTEX_INITIALIZER, .lock = PTHREAD_MUTEX_INITIALIZER, .go = PTHREAD_COND_INITIALIZER, .done = PTHREAD_COND_INITIALIZER};

static void rest(void) {
#if defined(__x86_64__)
  __builtin_ia32_pause();
#endif
}

static void *member(void *arg) {
  const int k = (int)(intptr_t)arg;
  for (int seen = team.from[k];;) {
    for (int turn = 0; turn < SPIN && team.round == seen; turn++) rest();
    if (team.round == seen) {
      pthread_mutex_lock(&team.lock);
      while (team.round == seen) pthread_cond_wait(&team.go, &team.lock);
      pthread_mutex_unlock(&team.lock);
    }
    seen = team.round;
    if (k < team.count) team.job(team.each + (size_t)k * team.size);
    if (atomic_fetch_sub(&team.left, 1) == 1) {
      pthread_mutex_lock(&team.lock);
      pthread_cond_signal(&team.done);
      pthread_mutex_unlock(&team.lock);
    }
  }
  return NULL;
}

static void parallel(void *(*job)(void *), void *each, size_t size, int count) {
  pthread_mutex_lock(&team.caller);
  for (pthread_t thread; team.members < count - 1; pthread_detach(thread)) {
    const int k = team.members + 1;
    team.from[k] = team.round;
    if (pthread_create(&thread, NULL, member, (void *)(intptr_t)k)) fputs("cannot start a thread\n", stderr), exit(1);
    team.members = k;
  }
  team.job = job, team.each = each, team.size = size, team.count = count, team.left = team.members;
  pthread_mutex_lock(&team.lock);
  team.round++;
  pthread_cond_broadcast(&team.go);
  pthread_mutex_unlock(&team.lock);
  job(each);
  for (int turn = 0; turn < SPIN && team.left; turn++) rest();
  if (team.left) {
    pthread_mutex_lock(&team.lock);
    while (team.left) pthread_cond_wait(&team.done, &team.lock);
    pthread_mutex_unlock(&team.lock);
  }
  pthread_mutex_unlock(&team.caller);
}

static double option(int argc, char **argv, const char *name, double value) {
  for (int k = 1; k + 1 < argc; k++) if (!strcmp(argv[k], name)) return atof(argv[k + 1]);
  return value;
}

int main(int argc, char **argv) {
  if (argc < 2 || argv[1][0] == '-') {
    fprintf(stderr, "usage: train FILE [--minutes 30] [--threads 6] [--hidden 256] [--modules 127] [--only -1] [--rate 0.0003] [--epochs 2] [--seed 1] [--fewest 3] [--most 7]\n"
                    "--only plays one kind of game: -1 is the usual mix, 0 the base game, 127 every expansion with every Leader and no teams.\n"
                    "Continues from FILE when it exists. Stop early with Ctrl-C: the network is saved first.\n");
    return 2;
  }
  const char *path = argv[1];
  const double minutes = option(argc, argv, "--minutes", 30), rate = option(argc, argv, "--rate", 3e-4);
  int threads = (int)option(argc, argv, "--threads", 6);
  threads = threads < 1 ? 1 : threads > THREADS ? THREADS : threads;
  const int modules = (int)option(argc, argv, "--modules", 127), only = (int)option(argc, argv, "--only", -1), batch = 4096, epochs = (int)option(argc, argv, "--epochs", 2);
  fewest = (int)option(argc, argv, "--fewest", 3), most_players = (int)option(argc, argv, "--most", SEATS);
  if (fewest < 3 || most_players > SEATS || fewest > most_players) return fprintf(stderr, "a table has 3 to 7 players\n"), 2;
  uint64_t rng = (uint64_t)option(argc, argv, "--seed", 1) + 1000003;
  Net net;
  if (!net_load(&net, path)) {
    FILE *f = fopen(path, "rb");
    if (f) return fclose(f), fprintf(stderr, "%s is not a network this version can read\n", path), 1;
    net = net_new((int)option(argc, argv, "--hidden", 256), draw(&rng));
  }
  signal(SIGINT, on_signal), signal(SIGTERM, on_signal);
  Net past[PAST], first = net_new(net.hidden, 0), second = net_new(net.hidden, 0);
  int kept = 0, steps = 0;
  const int share = batch / threads + batch % threads; /* the last thread also takes what is left over */
  Worker *worker = calloc((size_t)threads, sizeof *worker);
  Lesson *lesson = calloc((size_t)threads, sizeof *lesson);
  Slice *slice = calloc((size_t)threads, sizeof *slice);
  for (int k = 0; k < threads; k++) {
    worker[k] = (Worker){.net = &net, .rng = draw(&rng), .modules = modules, .only = only};
    worker[k].sample = malloc(sizeof(Decision) * SAMPLES), worker[k].choice = malloc(sizeof(Parts) * CHOICES);
    worker[k].at = malloc(sizeof(uint16_t) * (SAMPLES * SEEN + CHOICES * PIECES));
    worker[k].is = malloc(sizeof(float) * SAMPLES * SEEN);
    lesson[k] = (Lesson){.net = &net, .grad = net_new(net.hidden, 0), .from = worker, .batch = batch, .clip = 0.2f};
    size_t row = (size_t)(share < BLOCK ? share : BLOCK) * sizeof(float);
    slice[k] = (Slice){.net = &net, .first = &first, .second = &second, .lesson = lesson, .threads = threads,
                       .from = (int)((long)net.size * k / threads), .to = (int)((long)net.size * (k + 1) / threads)};
    lesson[k].row = malloc(sizeof(Row) * (size_t)share);
    lesson[k].x = malloc(row * INPUTS), lesson[k].w1 = malloc(sizeof(float) * INPUTS * (size_t)net.hidden);
    lesson[k].h = malloc(row * 2 * (size_t)net.hidden), lesson[k].work = malloc(row * 2 * (size_t)net.hidden);
    lesson[k].parts = malloc(row * PARTS), lesson[k].dp = malloc(row * PARTS), lesson[k].value = malloc(row), lesson[k].dv = malloc(row);
  }
  int *order = malloc(sizeof(int) * (size_t)(SAMPLES * threads));
  const double begin = now();
  double told = begin, played = 0, learned = 0;
  long games = 0, samples = 0;
  for (int turn = 0; !stop; turn++) {
    const double at = now(), done = (at - begin) / (60 * minutes);
    if (done >= 1) break;
    for (int k = 0; k < threads; k++) worker[k].old = kept ? &past[draw(&rng) % (uint64_t)kept] : NULL;
    parallel(self_play, worker, sizeof *worker, threads);
    if (stop) break;
    const double middle = now();
    int total = 0, places[4] = {0};
    double sum = 0, squares = 0;
    for (int k = 0; k < threads; k++) {
      games += worker[k].games;
      places[0] += worker[k].vs_places, places[1] += worker[k].vs_seats, places[2] += worker[k].old_places, places[3] += worker[k].old_seats;
      for (int s = 0; s < worker[k].samples; s++) order[total++] = k * SAMPLES + s, sum += worker[k].sample[s].gain, squares += worker[k].sample[s].gain * worker[k].sample[s].gain;
    }
    samples += total;
    const float mean = (float)(sum / total), spread = sqrtf((float)(squares / total) - mean * mean) + 1e-6f;
    float loss[3] = {0};
    int batches = 0;
    for (int epoch = 0; epoch < epochs; epoch++) {
      for (int k = total - 1; k > 0; k--) {
        int j = (int)(draw(&rng) % (uint64_t)(k + 1)), t = order[k];
        order[k] = order[j], order[j] = t;
      }
      for (int from = 0; from + batch <= total; from += batch, batches++) {
        for (int k = 0; k < threads; k++) {
          int a = batch / threads * k, b = k + 1 == threads ? batch : a + batch / threads;
          lesson[k].pick = order + from + a, lesson[k].rows = b - a, lesson[k].mean = mean, lesson[k].spread = spread;
          lesson[k].entropy = (float)(0.01 * (1 - done) + 0.001);
        }
        parallel(study, lesson, sizeof *lesson, threads);
        parallel(add_up, slice, sizeof *slice, threads);
        double norm = 0;
        for (int k = 0; k < threads; k++) norm += slice[k].norm;
        for (int k = 0; k < threads; k++) for (int j = 0; j < 3; j++) loss[j] += lesson[k].loss[j];
        steps++;
        for (int k = 0; k < threads; k++) {
          slice[k].shrink = norm > 0.25 ? (float)(0.5 / sqrt(norm)) : 1;
          slice[k].rate = (float)(rate * (1 - 0.95 * done) * sqrt(1 - pow(0.999, steps)) / (1 - pow(0.9, steps)));
        }
        parallel(update, slice, sizeof *slice, threads);
      }
    }
    if (turn % 100 == 0) {
      int k = kept < PAST ? kept++ : (int)(draw(&rng) % PAST);
      if (k == kept - 1 && turn / 100 < PAST) past[k] = net_new(net.hidden, 0);
      net_copy(&past[k], &net);
    }
    const double end = now();
    played += middle - at, learned += end - middle;
    if (end - told > 10) {
      printf("%5.1f min  %8ld games  %5.0f games/s  value miss %.3f  entropy %.3f  clipped %.2f  beats its past self at %.0f%% of places  (play %.0f%%)\n",
             (end - begin) / 60, games, (double)games / (end - begin), loss[0] / (float)batches, loss[1] / (float)batches, loss[2] / (float)batches,
             places[1] && places[3] ? 50 + 0.5 * ((double)places[2] / places[3] - (double)places[0] / places[1]) : 0, 100 * played / (played + learned));
      fflush(stdout), told = end;
      if (!net_save(&net, path)) return fprintf(stderr, "cannot write %s\n", path), 1;
    }
  }
  if (!net_save(&net, path)) return fprintf(stderr, "cannot write %s\n", path), 1;
  printf("Saved %s after %ld games and %ld decisions.\n", path, games, samples);
  return 0;
}
