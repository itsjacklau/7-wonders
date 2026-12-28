/* Between search.rs and the search in training/src: copies a table by playing its game again, then looks ahead. */
#include <stdlib.h>
#include <string.h>
#include "search.h"

/* Only the first moves of large games with every expansion take longer. Everyone at the table waits for this. */
static const double SECONDS = 0.25;
enum { SHIPYARDS_DEALT = 1, TILES_DEALT = 2 };

/* What a table looked like before a decision, and what was decided. */
typedef struct {
  uint8_t ask, asked, isles[3], isle[3][9], offers[SEATS], offer[SEATS][9];
  int16_t coins[SEATS], debt[SEATS], extra[SEATS];
  Move move[SEATS];
} Step;

/* A network from the numbers in its file, without the first 16 bytes. */
Net *site_network(const float *all, int hidden) {
  Net *net = malloc(sizeof *net);
  *net = net_new(hidden, 0);
  memcpy(net->all, all, (size_t)net->size * sizeof *all);
  return net;
}

/* The page shuffles the islands in its own way. */
void site_islands(Game *g, const Step *s) {
  memcpy(g->isles, s->isles, sizeof g->isles), memcpy(g->isle, s->isle, sizeof g->isle);
  if (g->ask == PICK_ISLAND)
    for (int i = 0; i < g->n; i++) {
      g->offers[i] = g->picks[i] = s->offers[i];
      for (int k = 0; k < s->offers[i]; k++) g->offer[i][k] = g->pick[i][k] = s->offer[i][k];
    }
}

/* Whether the copy is at the same decision. */
static int match(Game *g, const Step *s) {
  if (g->ask != s->ask || g->asked != s->asked) return 0;
  for (int i = 0; i < g->n; i++) {
    if (g->seat[i].debt != s->debt[i]) return 0;
    g->seat[i].coins = s->coins[i];
  }
  site_islands(g, s);
  return 1;
}

/* The move of a seat at the last of these steps. known: what has been dealt so far, with `decks` Ages.
   Returns how many moves it could make, or 0 when the copy is not the same as the table. */
int site_search(const Net *net, const Setup *known, int dealt, int decks, const Step *step, int steps, int seat, int games, uint64_t seed, Move *best) {
  static __thread Move all[MOVES];
  static __thread Price price[MOVES];
  Setup s;
  Game *g = malloc(sizeof *g);
  int found = 0;
  shuffle_setup(&s, known->n, known->modules, known->options, seed);
  memcpy(s.wonder, known->wonder, sizeof s.wonder), memcpy(s.night, known->night, sizeof s.night), memcpy(s.project, known->project, sizeof s.project);
  memcpy(s.leader, known->leader, sizeof s.leader), memcpy(s.leader_box, known->leader_box, sizeof s.leader_box), s.box = known->box;
  if (dealt & SHIPYARDS_DEALT) memcpy(s.yard, known->yard, sizeof s.yard), memcpy(s.isles, known->isles, sizeof s.isles), memcpy(s.isle, known->isle, sizeof s.isle);
  if (dealt & TILES_DEALT) memcpy(s.tile, known->tile, sizeof s.tile);
  if (decks) s.hands = known->hands, memcpy(s.deck, known->deck, (size_t)decks * sizeof s.deck[0]);
  start_game(g, &s);
  for (int k = 0; k < steps; k++) {
    if (!match(g, &step[k])) goto end;
    if (k == steps - 1) break;
    for (int i = 0; i < g->n; i++) g->seat[i].coins += step[k].extra[i]; /* the page lets people choose whom they pay */
    take_turn(g, step[k].move);
  }
  found = moves(g, seat, all, price);
  /* With these questions the cards of somebody else are on the table, and the search would see them. */
  const int open = g->ask == PICK_ISLAND || g->ask == GIVE_LEADER || g->ask == TAKE_LEADER;
  search_time = SECONDS;
  *best = all[found > 1 ? search(net, g, seat, open ? 1 : games, &seed) : 0];
end:
  free(g);
  return found;
}
