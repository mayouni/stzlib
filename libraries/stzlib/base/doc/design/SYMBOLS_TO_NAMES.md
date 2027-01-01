# From symbols to names -- how a class of the library is converted

Haro retires the symbol (`:Name`) in `.haro` files (HARO-SYMBOL-RETIRE-01, ruled 2026-12-22; Haro's
`doc/SYMBOLS.md`). `stzCounter` is the first class converted, then `stzFuncs` and `stzList`, and this is what they taught. Keys and list items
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

## What `stzFuncs` added

- `And:`, `Of:`, `In:` and `CaseSensitive:` all work as argument names, though `and` and `in` are keywords. So
  `StzBothAreNumbers(3, And: 5)`, `StzUnicode(Of: "a")`, `StzFind("b", In: tText)`.
- Rename the parameter in the short names that forward to the function too, or `BothAreNumbers(3, And: 5)` is refused.
- Haro refuses a wrong argument name of a global function when COMPILING. A guard cannot hold such a call, even inside
  a `try`: the whole file would not run. A method's is refused when it runs, so there a guard can.
- Ten words for two answers (`:InAList`, `:AsList`, `:List`...) became the choice `StzAs`, with `StzWantsList(x)`
  beside it to read both forms.
- Left alone: functions whose main work is to read the older form (`StzStartingAt`, `StzStoppingAt`, `StzDirection`,
  `StzBounds`, `StzCaseSensitive`, `StzIsCaseSensitive`). They go with the symbols.
- Look for a result held in a name of the wrong letter (`nResult` given a list): five functions raised for that, or for
  another old fault, before anyone converted them.

## What `stzList` added

- **163 headers, by script.** `Of:`, `With:`, `And:`, `Or:`, `Nor:`, `Than:`, `As:`, `Using:`, `From:`,
  `To:`, `Times:` and `Position:` are each the name of the parameter that used to be read as `[ :Of, x ]`.
  The rename stays inside one method at a time: the same `pxItem` is `Of:` in `ReplaceNth` and `Item:` in `Find`.
- **Keep each method's own words.** A first version read `[ "for", x ]` wherever `[ "of", x ]` was read. Then
  `Find([ "for", 3 ])` looked for 3 and no longer for the pair. `StzUnworded(pxValue, [ "of" ])` takes the exact words.
- **A list can still hold a pair that looks like a parameter.** `Find([ "item", 3 ])` looks for 3, as it always has. That
  ends with the older form, and is a good reason to end it.
- **`StzWalked`** says what a walk gives back: `.Positions`, `.Items`, `.LastPosition`, `.LastItem`. Eleven walkers had
  their own copy of that reading; one method, `_Walked`, now holds it.
- **`StzPlaceOf(pxNth, pnMany)`** reads a position, `StzPlace.First`, `StzPlace.Last` or the older words, and leaves
  any other value as it is. `Section` keeps its own reading, since a text there may be an item of the list.
- **Options in any order** (`AddWalker`, `ExtendXT`, `YieldXT`) keep their first places for the older form and gain one
  named parameter for each option.
- **Look for the parameters read without a helper.** A first scan found 47 methods; 32 more unwrap the pair by hand,
  in seven different ways of writing it.
- **Two faults hid behind the older form**, both from the day the class moved to Haro, and seven old tests stopped at one
  or the other. A parameter lettered for a number (`pnStartingAt`) refuses the pair `[ :StartingAt, n ]` before the
  method can read it: the letter must be `x` as long as the older form is read. And `xValue != ""` raises when the value
  is a list or a number: ask `StzIsEmptyText(xValue)`.
- **A result that changed.** `LastWalkedItem` answered the item whose place is the NUMBER of positions walked. It answers the
  item at the last position now: `[a b c d e]` walked two at a time ends on `e`, and not on `c`.

## What `stzString` added

- **One name for each option.** The methods in `XT` read any of a dozen words from one place: `ContainsXT("two",
  :BoundedBy = [ "<", ">" ])`. Each word is now a parameter of its own, `ContainsXT("two", BoundedBy: [ "<", ">" ])`, and
  `StzGivenAs(pxElse, [ [ "boundedby", pxBoundedBy ], ... ])` puts the one that was given back in the older form, so the
  body reads one form only. Its place in the header still takes the older pair.
- **An option whose empty text means something cannot use `StzGivenAs`**, which takes the empty text as "not given".
- **A method that only hands a value on must widen its letter too.** `ReplaceQ(ptOld, ptNew)` refused `[ "with", x ]`
  before `Replace` could read it. A script carried each new name through the methods that forward to it, eight rounds deep.
- **`StzWay.Forward` and `StzWay.Backward`** say which way to go.
- **A list named in a loop that fills it** gave `NumberOfOccurrenceXT` a wrong count with several sections; it is `xOne` now.
- **A local's letter refuses the older pair too.** `tNew = pxWith` stops on `[ "with", x ]` one line before the method takes
  the pair apart. Such a local is lettered x. So is one that holds a number or the word "last" (`stzCCode`, `stzListFinder`).
- **Two sections that start together are ordered by their end**, so `FindAsSections([ "---", "--" ])` has one answer.

## What `stzTable` added

- **A cell or a part of one**: `Find("Ali")`, `Find(Value: "Ali")`, `Find(SubValue: "A")`. One rule for 300 headers.
- **`StzChosenPlace` leaves texts alone.** `StzPlaceOf` reads the text "first" as 1, and a column may be named `first`. In a
  table a text is a name, and the choice `StzPlace.First` is a place.
- **`:With` was written in the tests and never read** by `ReplaceRow`, `ReplaceCol`, `ReplaceCellsInRow` and `Fill`: five old
  tests stopped there. A row or a column given too short changes only its first cells; one too long is cut.
- **A column's name is accepted where its number is**, `ColName(:Age)`, and `Section(:FirstCell, :LastCell)` is the table.
- **An alias hands its values straight on**: `return this.FindAll(pxValue, pxSubValue)`, one line. A line that regroups them
  first made 91 aliases look like new, undocumented methods to the doc gate. Run the gate before the long comparison.

## The order of work, per class

1. List its callers and its tests. Leave the tests alone.
2. Convert, and write a new guard that asks for each result both ways, with the expected values written by hand.
3. `haro check` each file (seconds), try a new helper alone in a file that does not load the library (seconds), and
   only then pay for the full runs.
4. Build the library once, `haro prefix stzBase.ring` with a private `HARO_CACHE`; each test then takes about a second
   or two. Nothing else runs before that build ends: a test without the library compiles it whole, 1.8 GB each, and four
   of them beside the build left the machine 640 MB. When a run is stopped, stop its `xargs` as well.
   Run every existing test that calls the class BEFORE and AFTER, and compare the outputs line by line.
5. New guard, doc gate, then commit. A rebuilt `haro.exe` or an edited library file needs a new prefix.
