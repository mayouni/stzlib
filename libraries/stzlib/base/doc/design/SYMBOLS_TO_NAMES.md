# From symbols to names -- how a class of the library is converted

Haro retires the symbol (`:Name`) in `.haro` files (HARO-SYMBOL-RETIRE-01, ruled 2026-12-22; Haro's
`doc/SYMBOLS.md`). `stzCounter` is the first class converted, and this is what it taught. Keys and list items
(`[ :center, x ]`) are left to Haro's own converter. What a person must decide is below.

## The rule: both forms, the new one documented

A converted function takes named arguments and still reads the older form, because `.ring` programs can write no
other: in a `.ring` file arguments go by position. The old tests of the class are not edited. They are the proof
that the older form still works. The older form goes when Haro stops accepting symbols, not before.

## An options list becomes defaults

    def init(pxParams = [], pnStartAt = 1, pnStep = 1, pnWhenYouReach = 0, ...)

    new stzCounter(StartAt: 1, WhenYouReach: 4)        # .haro
    new stzCounter([ :StartAt = 1, :WhenYouReach = 4 ]) # .ring, unchanged

- The list keeps the FIRST place, with `[]` as its default, so every existing call still reaches it.
- The caller's name is the parameter's without its letters: `pnStartAt` is written `StartAt:`.
- Refuse options given both ways at once. Haro cannot see that; the class compares each to its default.
- A default is a literal. A maker function (`StzCounterQ`) repeats the header, defaults included.
- What it buys: `StartsAt:` is refused with the list of the right names, and a text for a number is refused by the
  letter. The list form accepted neither check.

## A one-word parameter (`[ :To = n ]`) becomes the parameter's name

`Counting(pxNumber)` became `Counting(pxTo)`, so `Counting(To: 13)` reads as before and `Counting(13)` still works.
The parameter keeps the letter `x` while it must also read the older list. Several spellings of one thing (eight for
`:ReturnNth`) become ONE name; do not add a parameter for each.

## A closed set of words becomes a choice

- Name it with `Stz` first: `StzPlace.Last`. A choice's name belongs to the whole program, so a plain `Place` would
  clash with a user's own.
- Declare a set that several modules use in `common/stzChoices.haro`, once. Haro refuses one name with two sets.
- A parameter that takes ONLY the set is written `pkPlace of StzPlace`, and Haro checks it, also turning a `.ring`
  caller's text into the value.
- A parameter that takes a number OR the set cannot say so in its header. Convert it in one shared function beside
  the choice, as `StzNthOf(pxNth, pnMany)` does for a position, the first or the last.

## What failed on the way

- `Type(x)` inside a class calls the object's own `Type` method, not Haro's function. Ask it in a function outside
  any class, which is why `StzNthOf` is one.
- The `p` mark is a parameter's alone: a local copy of `pxTo` is `xMany`.
- A text and a choice's value cannot be compared; Haro refuses it. Settle texts first, then the choice.
- `other`, `to`, `or` are keywords in any case. `To:` as an argument's name is accepted; a choice named `Other` is not.

## The order of work, per class

1. List its callers and its tests. Leave the tests alone.
2. Convert, and write a new guard that asks for each result both ways, with the expected values written by hand.
3. `haro check` each file (seconds), try a new helper alone in a file that does not load the library (seconds), and
   only then pay for the full runs.
4. New guard, old tests, doc gate, then commit.

## How much there is

Haro's count of stzlib at 4760d0adf (`study/symbols/s0.txt`): 1,556 tests for a named parameter, 567 comparisons and 312
cases. The first figure is smaller work than it looks. The file `list/stzListNamedParams.haro` holds 1,350 symbols,
nearly all of them in small helper functions that each test for one spelling, and those go together at the end, when
nothing calls them. What needs a person is the 410 functions, in 61 files, that accept a named parameter; `stzTable`
(73), `stzList` (71) and `stzFuncs` (33) hold the most.
