/* Looks ahead with the network: imagines the hidden cards, tries the best moves and plays each game to the end. */
#ifndef SEARCH_H
#define SEARCH_H
#include "network.h"

#ifndef TRIES
#define TRIES 6 /* how many different moves one search compares */
#endif
extern int search_turns; /* stop after this many turns and take the network's value, 0 plays to the end */
extern int search_free;  /* choose by the outcome alone: no cut by the policy, no margin for its favorite. Build with -DTRIES=105 for every move */

extern double search_time; /* after 8 games for each move, start no more once this many seconds are over. 0 plays them all */

/* The network's own move for every seat in g->asked. With rng it draws from its chances, without it takes the best. */
void net_moves(const Net *net, Game *g, int tables, Move (*move)[SEATS], uint64_t *rng);
/* The place in moves() of the best move for this seat, after playing `games` imagined games with each candidate. */
int search(const Net *net, const Game *g, int seat, int games, uint64_t *rng);
/* The same, but it compares at least `least` moves and returns what it found: the places of the moves it compared, how much better than the first each one ended, and how sure that is.
   Returns how many. The arrays need TRIES places. */
int search_all(const Net *net, const Game *g, int seat, int games, int least, uint64_t *rng, int *place, double *gain, double *error);
#endif
