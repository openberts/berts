# client

Plays the matches of games on TimeGate's engine, such as Axis & Allies (2004)
and Kohan II, drawn by [`render`](../render), as a way to try the rules in
[`sim`](../sim) as they arrive. It opens on menus leading to a custom
game's lobby, where you pick a map, how its sides team up and the side you
play, the computer taking the rest, or starts straight away on a map it's
given.

Its program, `berts`, plays whichever game is in the folder it's given:

```sh
cargo run --release -p client -- "/path/to/Axis and Allies 2004" ["(2v2)Berlin"]
```

Everything about the game comes from its data and from this project's own in
[`data/`](../../data) and [`mods/`](../../mods).

Run it without arguments for the options, such as taking
requests of what a player does as MCP tools, as
[driving the game](../../docs/driving.md) says.

It has the same system requirements on Linux as [`editor`](../editor).

Licensed under the [GNU GPL v3 or later](../../LICENSE).
