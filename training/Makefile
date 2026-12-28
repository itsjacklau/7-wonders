# make            build the trainer
# make judge      build the test of the network's value
# make versus     build the comparison of two networks
# make panel      build the paired test of two networks in one kind of game
# make duel       build the test of the search
# make library    build the library that the Python environments use
# make play       build the games for metal.py and nvidia.py, which learn on a graphics chip
# make speed      time the rules alone
# make check      play random games with memory and arithmetic checks
# On Linux it uses OpenBLAS when that is installed (libopenblas-dev), which trains about three times as fast.
CFLAGS ?= -O3 -march=native -ffast-math
CFLAGS += -std=gnu11 -Wall -Wextra
ifeq ($(shell uname),Darwin)
LIBS = -framework Accelerate
else
BLAS := $(shell echo 'int main(void) { return 0; }' | $(CC) -include cblas.h -xc - -o /dev/null -lopenblas 2>/dev/null && echo -lopenblas)
ifneq ($(BLAS),)
CFLAGS += -DBLAS
LIBS = $(BLAS)
endif
endif

train: src/train.c src/network.c src/rules.c src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/train.c src/network.c src/rules.c $(LIBS) -lpthread -lm
judge: src/judge.c src/train.c src/network.c src/rules.c src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/judge.c src/network.c src/rules.c $(LIBS) -lpthread -lm
duel: src/duel.c src/search.c src/network.c src/rules.c src/search.h src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/duel.c src/search.c src/network.c src/rules.c $(LIBS) -lpthread -lm
versus: src/versus.c src/search.c src/network.c src/rules.c src/search.h src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/versus.c src/search.c src/network.c src/rules.c $(LIBS) -lpthread -lm
panel: src/panel.c src/search.c src/network.c src/rules.c src/search.h src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/panel.c src/search.c src/network.c src/rules.c $(LIBS) -lpthread -lm
LIBRARY = libsevenwonders.$(if $(filter Darwin,$(shell uname)),dylib,so)
library: $(LIBRARY)
$(LIBRARY): src/batch.c src/search.c src/network.c src/rules.c src/search.h src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -shared -fPIC -o $@ src/batch.c src/search.c src/network.c src/rules.c $(LIBS) -lm
# More tables for each core suit nvidia.py, where the card also picks the moves: make play TABLES=128
TABLES ?= 48
play: src/play.c src/train.c src/network.c src/rules.c src/network.h src/rules.h src/cards.h
	$(CC) $(CFLAGS) -DTABLES=$(TABLES) -shared -fPIC -o libplay.$(if $(filter Darwin,$(shell uname)),dylib,so) src/play.c src/network.c src/rules.c $(LIBS) -lpthread -lm
speed: src/speed.c src/rules.c src/rules.h src/cards.h
	$(CC) $(CFLAGS) -o $@ src/speed.c src/rules.c && ./speed
# The example card_tables in ../rust writes src/cards.h. It is not a rule here, because a fresh clone would then need Rust to build.
# The address checker does not work on every Mac, so only Linux uses it.
CHECKS = undefined$(if $(filter Linux,$(shell uname)),$(comma)address)
comma = ,
check: src/speed.c src/rules.c src/rules.h src/cards.h
	$(CC) -O1 -g -std=gnu11 -Wall -Wextra -fsanitize=$(CHECKS) -fno-sanitize-recover=all -o checked src/speed.c src/rules.c -lm
	for mix in "0 0" "32 0" "127 6" "127 7" "71 2" "40 4"; do ./checked 4 $$mix || exit 1; done
clean:
	rm -f $(LIBRARY) libplay.* train judge versus panel duel speed checked
.PHONY: check clean library play
