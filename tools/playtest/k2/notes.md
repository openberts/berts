# Playing K2

What a player knows going in. The rules behind each point are in `docs/spec`, which
`tools/spec.py find WORDS -g k2` searches.

A point marked *Guide* is from
[players' advice on the original](https://forum.quartertothree.com/t/kohan-ii-opening-tips/13627),
much of it on multiplayer. It only stands in until a run has tried it: go by the screen where they
differ, and note what you found, which replaces it.

## The screen

- A `survey` lists what's yours (`mine`), others' things in sight (`seen`), and buildings the fog
  shows as last seen (`known`), each with its id and place in metres. Click things by id.
- What the screen says (messages, subtitles, banners, objectives) comes in `heard`. Tutorials and
  missions say what they want there, and often wait for you to do what they name.
- Each of yours lists the orders it can be given in `orders`, and `cannot` says why the rest can't
  be given now. `explain` an order to read its tooltip: name, cost, upkeep and what it's for.
- An order during a scripted scene is refused as `scene`: give it again once the scene ends. A
  pause asked for during one lands when it ends.
- `explain` a new building and it gives its cost and any upkeep, not what it makes.
- `explain` can leave a page open or something else selected, so afterwards select again what a
  mission asked you to.
- Directions in the game's text follow the minimap on the screen, which is turned from a survey's
  plans: east is towards more x and more y, south towards more x and less y.
- The number at the top left of the screen is experience, not the time.
- `visibilityactor_*` things among yours are invisible helpers that show you ground: ignore them.

## Money and resources

- Gold is the only price of anything, and the only thing stockpiled. Stone, wood, iron and mana
  are rates: production either covers what your companies and outposts use or the shortfall costs
  gold, about 2 for each stone.
- Settlement centres bring in gold, more at each level. Quarries, woodmills and blacksmiths make
  stone, wood and iron, and libraries and shrines mana. Markets and mines add more.
- *Guide*: Stone and wood shortfalls are cheap to cover with gold, iron and mana ones aren't.

## Settlements

- Select a settlement's centre for its orders. Structures go in the settlement, and it has room for
  only so many: upgrading the centre makes more, and raises how many companies you can have. Every
  place has to be filled before it can be upgraded.
- A settlement's `build` takes no `at`. Its workers come out to build, and put up walls by
  themselves once it's a town.
- A new settlement is founded by a settler company's `build`, `at` the id of a free settlement
  marker, which shows once the monster camp on it is destroyed. The settlers are used up.
- Centres, forts and outposts give supply round them, and nothing else does.
- *Guide*: Scout and expand first. Build a woodmill, recruit companies to explore with, then upgrade
  the village to a town and send a settler to a second site.

## Companies

- A settlement recruits whole companies from a design, not single units. There's no queue: a company
  appears at once with its captain, and its other positions fill in afterwards, in supply, even on
  the march: a pikeman company took under a minute.
- In a fight a company's banner can stay behind while its units go forward: go by the survey for
  where they are.
- A settlement under siege can't recruit.
- Companies heal and replace their dead only in supply and out of a fight, so bring hurt ones home.
- A hero from the pool can lead a company, attached while it's in supply, and costs nothing.
- Settlements and lairs send out militia or monsters at enemies that come near.
- *Guide*: Give scouting companies heroes early, and take on lairs with two companies, not one.
  Leave the tougher lairs for later.
- *Guide*: Siege units need front line units with them.
