# host

Sets matches up from a game's data and hosts them: the lobby, the seats, and
the orders it passes between clients as [`sim`](../sim) plays the match.
It reaches its clients over any link, from one in memory for a game played on
one machine to those [`net`](../net) makes, and has no network of its own.

Licensed under the [GNU GPL v3 or later](../../LICENSE).
