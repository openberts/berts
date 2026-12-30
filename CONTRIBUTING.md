# Contributing

Contributions of every size are welcome, and you don't need to write code to help:

- **Play it** and report what differs from the original. Side-by-side
  observations are some of the most useful things we get.
- **Fix or improve** code, docs, tests, tools, builds or packaging.
- **Take on something bigger**, like a missing behavior or a file format.
  Open an issue and we'll work out the approach together.

## The one firm rule

This is a [clean-room project](README.md): nothing here may come from the
original games' code. That means nothing from disassembly, decompilation or
leaked source, and nothing that mirrors its structure, whether it reached you
directly, through someone else's notes or through an AI assistant. This protects
everyone who contributes to the project or uses it.

There's still plenty to work from: the [behavior specs](docs/spec/README.md),
the games' data files, and the games themselves, played.

If you've studied the original code, or notes made from it, you may still be
able to help. Tell us before you start and we'll find an area that suits.

## Small changes

For fixes that follow an existing spec rule, and for docs, tests, tools and
builds, just open a pull request. Say what was wrong and how you know what's
right.

## Bigger changes

For anything that adds or reworks how a game behaves, or reads more of a file
format:

1. **Start with an issue**, so we can agree the approach and point you to the
   right specs before you put the time in.
2. **Give a source for each behavior** in the pull request: a spec rule's ID, a
   data file and key, or steps to see it in the game. If you're missing one, ask
   and we'll help you look. We can't merge behavior without a source.

Not sure which kind yours is? Ask in an issue.

## When the specs fall short

If a spec is silent, unclear or contradicted by the game, open an issue rather
than guessing. We write the specs [separately](docs/spec/README.md), so we can't
take pull requests for them, but reports directly improve them. The same goes
for papers, talks and interviews the developers published: suggest them in an
issue rather than coding from them.
