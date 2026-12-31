# Mods

What this project adds to each game, in a folder by the game's tag, e.g. `aa`. The
game plays without any of it:

- `modernui/` is how our own interface looks for the game, such as its logo and colours.
- `base/` is what the game needs of us in either interface, such as its cheat words.
- `bench/` is a map for timing the game, left out of releases. `makemap` in
  [`map`](../crates/map) makes it from the description beside it.

Each is laid out as [`data/`](../data) is, whose README says how to write
what goes in it. They're read after the game's files and before `data/`, so they
add to a game but never change what it has. That's unlike the mods the original
games' `addmod` adds, which can replace the game's files and which every player in a
match has to share.

Only these folders are read: one that changed the rules would put a match out of step
with players who don't have it.

Licences are as [`data/`](../data) gives them.
