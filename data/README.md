# Data

What this project's own interface needs whichever game it's playing, such as its
fonts, and stand-ins for what the games' data names but doesn't hold. The game
won't start without it. What's for one game alone goes in [`mods/`](../mods).

It's laid out and written as the games' files are, and read the same way after the
game's own: a path or id the game has is the game's. Name new ones so they can't
clash, e.g. starting `modern_`.

Images can be SVGs, drawn without text, so letters have to be paths. Icons are
drawn as big as they're shown, so they stay sharp at any scale; any other SVG is
drawn at the size it gives itself, so give it about three times the texels it's
shown at.

The fonts are under the SIL Open Font License, given beside each, e.g.
[`Fonts/TrueType/OFL.txt`](Fonts/TrueType/OFL.txt); GitHub's mark
is from [Octicons](https://github.com/primer/octicons), under the MIT License, and is GitHub's
trademark; the rest is under this project's [licence](../LICENSE).
