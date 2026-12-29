# Behaviour specs

This folder is the boundary of a clean-room reimplementation. The games'
executables are studied separately, by disassembly and decompilation,
the games are watched in play, and what their developers published about
them (papers, postmortems, interviews) is read. What that finds is
written here as what the game does, in our own words. The code in this
repo is written from these specs, the data files and the running game,
never from the executables, so none of the original program's code
reaches it.

Specs are written only by analysis sessions (`/spec`), which work in a
private repo and commit here nothing but this folder. Implementers only
read them, and bring their questions to an analysis session. The git
history of this folder is the record of everything that crossed.

One file per subject, named for the area of play (`combat.toml`,
`buildings.toml`), each paragraph or list item of a text on one line, and
a text of one line in a single `'''…'''`:

```toml
subject = "<Subject>"
summary = '''<What the subject covers.>'''
only = ["<aa|k2>", ...]            # optional: the games that reach it, if not all do
checked = ["<aa|k2>", ...]         # the games its rules were checked in
games = '''<Optional: what the two fields above don't say of the games.>'''
intro = '''<Optional: what holds across the topics.>'''

[[topic]]
title = "<Topic>"
under = "<Optional: the topic this one is part of>"
only = ["<aa|k2>", ...]            # optional, as is `checked`
checked = ["<aa|k2>", ...]
intro = '''<Optional: what the topic is about.>'''

[[topic.rule]]
id = "<rule-id>"
tags = ["<code|game|data|published|guess>", ...]
only = ["<aa|k2>", ...]            # optional, as is `checked`
checked = ["<aa|k2>", ...]
text = '''<Rule, Markdown.>'''
quirk = '''<Optional: why this looks like a mistake in the game, and what it evidently meant.>'''

[[topic.rule.example]]            # optional, any number
given = { <name> = <value>, ... }
then = { <name> = <value>, ... }
note = "<optional>"

[[open]]
q = '''<Question still to settle.>'''
by = "<analysis|implementer>"
asked = <date asked>
```

- A rule's `id` is stable: tests name the rule they check by it
  (`supply#relay-connection`), and its git history is the rule's.
- `tags` are the rule's, in that order, and hold for all of it: a rule
  that is partly a guess is two rules. A rule with none hasn't been
  tagged yet.
- `only` lists the games that reach a rule (`aa` is Axis & Allies, `k2`
  Kohan II) when not all of them do, usually because only their data uses
  something the engine supports in every game. A rule without one holds in
  every game. It doesn't say that the programs differ: where they do, the
  rule's text does.
- `checked` lists the games a rule was checked in, in the program or its
  data. In any other game that reaches it, the rule is expected to hold but
  nobody has confirmed it. Where a rule was only partly checked in a game,
  or that's in doubt, the game is left out. A rule may have been checked
  just in a game its `only` leaves out, whose program holds the same code.
- Both list games in the order `aa`, `k2`. Each is a rule's own if it has
  one, else its topic's, else its spec's, so it's given only where it
  differs from what it would inherit. Nothing undoes an inherited `only`: a
  topic or spec has one only when no rule in it holds for every game.
  Topics don't inherit from the one they're `under`.
- A `quirk` marks a rule where the game evidently does something it didn't
  mean (a crash, a doubled entry, a stale value). The rule still says what
  the game does; whether ours copies it or fixes it is aak2's decision, in
  its divergences.
- Examples are worked cases of their rule, in the rule's own terms, for
  tests to load and check.
- A link's `#fragment` names a topic (its title in kebab case) or a
  rule ID.

## Finding a rule

Each subject lives in one spec; others link to it rather than repeat it.
[`tools/spec.py`](../../tools/spec.py) lists the specs with what each
covers, finds rules by their words, shows one rule or topic, and says
which rules the code cites.

## What goes in

- Rules as they'd be explained to a player or a board-game designer: what
  happens, when, to whom, and in what order where the order is visible.
- Formulas and constants, saying which data field or game variable a value
  comes from by the name the data files use (`recharge_time`,
  `CombatDamageMinimum`), with stock values where they matter.
- Edge cases, ties, limits and timings.
- How sure we are, tagged on each rule: `[code]` read in the engine,
  `[game]` seen in the running game, `[data]` borne out by the shipped
  data files, `[published]` said by the games' developers in something they
  published, `[guess]` inferred and unchecked. A rule seen more than one
  way takes each tag (`[code, game]`).
- What the developers published, where it helps. Leaked or decompiled
  material doesn't count as published. Where a source disagrees with the
  shipped game or its data, the rule says what the game does. What a source
  says was only meant goes in the rule's `quirk`, and earns no tag.
- What's still unsettled, as questions under Open questions, rather than
  left as "is open" in a rule alone.
- Which game a rule or value belongs to, where the games differ: the
  subject's spec states both. A rule not every game reaches has `only`, with
  the reason the others never do where that's known; a shared rule names the
  game beside a value ("20 in AA"). One game's part of a shared rule is a
  rule of its own if it stands alone.
  [games](games.toml) maps each game's words for the same things and lists
  only the differences that span the engine.

## What stays out

- Addresses, offsets, internal class, function, member or state names, and
  anything else only the engine's code holds. Names the data files hold are
  fine.
- The engine's structure: how its code is split into functions, objects or
  state machines, its call order, helpers or variable layout. Describe
  outcomes ("an engagement interrupts the order, which resumes afterwards"),
  not mechanism ("pushes a state over the move state").
- Pseudocode that follows the engine's code. A formula is fine; a
  transcribed procedure is not.
- A published source's own words or figures, and its account of how the
  game was built.
- Anything about our own code: the spec is the game's behaviour, not a
  description of `tgsim`.

A check run on every spec before it's committed here catches the
mechanical leaks; the structural ones need a read-through.
