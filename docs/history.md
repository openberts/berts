# History of the engine

Where the engine behind AA and K2 came from, and what became of it, as told by public sources
and the games' data files.

## Before it: the first Kohan

Alan and Adel Chaveleh founded [TimeGate Studios](https://en.wikipedia.org/wiki/TimeGate_Studios)
in Texas in 1998. Its first game was
[Kohan: Immortal Sovereigns](https://en.wikipedia.org/wiki/Kohan:_Immortal_Sovereigns) (2001),
followed the same year by a standalone expansion, Ahriman's Gift.

The first Kohan ran on a sprite-based engine that TimeGate wrote from scratch, according to the
[postmortem](https://media.gdcvault.com/GD_Mag_Archives/GDM_August_2001.pdf) by its producer, Adel
Chaveleh, and lead programmer, Denis Papp (Game Developer, August 2001, page 58). Much of what
defines the later games is already there: companies as the smallest thing a player commands, zones
of supply and control, an economy of upkeep, random maps and a map editor.

## Kohan II and Axis & Allies

The engine this project reimplements is TimeGate's own, over a graphics engine licensed from
Numerical Design Limited (NDL).

<p>
<img src="screenshots/original-k2-main-menu.jpg" width="49%" alt="The original K2's main menu">
<img src="screenshots/original-aa-main-menu.jpg" width="49%" alt="The original AA's main menu">
</p>

*The main menus of the original K2 and AA. These two images are copyright of the games' owners and
aren't covered by this project's license.*

- **2002**: K2 is shown at E3, [to be powered by NDL's NetImmerse](https://www.gamespot.com/articles/e3-2002-kohan-ii-unveiled-impressions/1100-2866945/).
- **2003**: NetImmerse [becomes Gamebryo](https://en.wikipedia.org/wiki/Gamebryo). Atari and
  TimeGate [announce AA](https://worthplaying.com/article/2003/5/13/news/10094-new-axis-allies-experience-announced/)
  in May, and NDL [announces that K2 uses Gamebryo](https://www.gamespot.com/articles/gamebryo-chosen-for-kohan-kings-of-war/1100-6075096/)
  in September.
- **2004**: NDL [lists both games](https://worthplaying.com/article/2004/5/10/news/16949-ndl-announces-gamebryo-powered-titles/)
  as Gamebryo titles. K2 is released in September and AA in November.

The change of name shows in AA's models, a few of which are still in
[NetImmerse's version of the format](../crates/nif/src/lib.rs).

AA is often described as built on K2's engine, as in
[GameSpot's review](https://www.gamespot.com/reviews/axis-and-allies-review/1900-6112225/), but the
two were developed at the same time, according to a
[paper on their computer players](https://cdn.aaai.org/ojs/18712/18712-52-22343-1-10-20210928.pdf)
by TimeGate's Kevin Dill and Denis Papp (2005). [The games spec](spec/games.toml) says what they
share and where they differ.

> [!NOTE]
> That paper also describes how the original's computer players work inside, so it's a source for
> the specs and [not one to code from](../CONTRIBUTING.md#when-the-specs-fall-short).

## After it

No other released game is known to have used the engine. TimeGate's later games ran on other
companies':

| Game | Engine |
|---|---|
| F.E.A.R. [Extraction Point](https://en.wikipedia.org/wiki/F.E.A.R._Extraction_Point) (2006) and [Perseus Mandate](https://en.wikipedia.org/wiki/F.E.A.R._Perseus_Mandate) (2007) | Monolith's LithTech Jupiter EX |
| [Section 8](https://www.gamedeveloper.com/business/creating-dedicated-pc-servers-for-console-games) (2009) and [Prejudice](https://en.wikipedia.org/wiki/Section_8:_Prejudice) (2011) | Epic's Unreal Engine 3 |
| [Minimum](https://gamersnexus.net/gg/1620-minimum-game-preview) (2014), completed by Human Head Studios | Epic's Unreal Engine |

An unannounced online game was
[to use Gamebryo](https://www.gamedeveloper.com/game-platforms/timegate-studios-to-use-emergent-elements-for-mmo)
in 2006, but had [moved to Trinigy's Vision Engine](https://www.gamedeveloper.com/programming/timegate-licenses-vision-engine-for-mmo-project)
by 2009. Neither report says whether it took anything from the strategy games.

TimeGate went bankrupt and closed in 2013.

## What isn't known

- Whether any of the first Kohan's code was carried into K2.
- What exactly ENGAGE was: publicity for K2 [credits it](https://worthplaying.com/article/2004/9/14/news/19198-kohan-ii-kings-of-war-screens/)
  as TimeGate's technology for controlling and organizing units, which may be a name for the engine
  or for a part of it.
