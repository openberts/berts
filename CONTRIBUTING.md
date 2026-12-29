# Contributing

Bug reports, ideas and pull requests are welcome. What a pull request needs
depends on whether it's small or significant, as below.

## Clean room

Because of the [clean-room approach](README.md), contributions must never come
from the original games' code: nothing taken from disassembling or decompiling
it, or from leaked source, and nothing that mirrors its structure. That holds
for any tool you use, AI assistants included.

What you can work from is the [behavior specs](docs/spec/README.md), the games'
data files, and the games themselves, played.

Papers, talks and interviews that the games' developers published are welcome too, but as sources
for the specs: suggest one in an issue rather than coding from it, since it may describe how the
original was built. Leaked or decompiled material never counts, wherever it was published.

## Small changes

Open a pull request directly for something a reviewer can see is clean by
reading it, for example:

- a fix that makes the code follow a rule already in the specs
- docs, tests, tools, builds and packaging

Say what was wrong and how you know what's right.

## Significant changes

A change is significant if it adds or reworks how a game behaves, or reads more
of a file format, beyond a small fix. It's what the change does that counts
more than its length, and if you're not sure, treat it as significant.

We can't tell from code alone where its author's knowledge came from, so for
these we ask for a record of it:

1. **Open an issue first**, and wait for us to agree the approach before
   writing code. Say there if you've ever studied the original games' code, or
   notes made from it. That needn't rule you out, but it limits what you can
   work on.
2. **Give a source for each behavior** in the pull request: the spec rule's ID,
   the data file and key, or what you saw in the game with steps that let us
   see it too.
3. **State in the pull request** that you wrote it without using the original
   games' code, or anything derived from it other than the specs here, and
   name any AI tools you used.

If the specs don't cover something, ask in the issue rather than guessing or
looking for the answer in the executables. Specs aren't open to pull requests,
because of [how they're written](docs/spec/README.md), but do report a rule that
the game contradicts.

We'll decline a significant change whose sources we can't check, however good
the code is.
