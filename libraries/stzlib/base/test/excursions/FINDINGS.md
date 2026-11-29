# Excursions: what the triples' relations found

`triples_narrated.haro` is written by `testoor excursions` from the library's graph (`TESTOOR_PROTOCOL_3.md` 6.12): for each
`Verb` / `Verbed` / `VerbQ` triple that takes no parameter, three relations on each input of its class's domain. Write it
again from the graph rather than by hand.

Walked 2026-11-29 on haro.exe v0.78: 77 triples, 1,515 claims, **65 triples hold every relation on every input.** The 12
below do not. When one is settled, the tour turns its claims kept on the next walk.

## Settled 2026-11-29

Walked again after the fixes: 1,405 claims kept, 88 diverged. Every triple left red is one of these, by design.

| triple | how it is settled |
|---|---|
| `stzList.Objectify` | **fixed**: `StzClasses` (common/stzFuncs.haro) lettered its list of pairs a vector of texts, `vt`, and haro.exe refused it; it is `v` now, and the triple holds |
| `stzListOfLists.Pairify` | **fixed**: it padded a shorter second list with `_NULL`, which nothing declares (R24); it pads with `""`, as its other branch does. Its claims left red are its documented refusal of anything but two lists |
| `stzStringCharList.Uppercase` | **fixed**: in place it put `SS` in one item, two characters in a list of characters; it goes through `ToUpper` now, which splits the text again, so `ß` becomes `S`, `S` both ways |
| `stzList.Stringify` | by design: `Stringify` turns each item into text in place, and `Stringified` is `ToCode`, the whole list as one text, which twenty callers read; its doc block says so |
| `stzListClassifier.Classify`, `stzListOfLists.Classify`, `stzListMerger.Unzip`, `stzListOfLists.Index`, `stzListOfNumbers.Adjust` and `Justify` | by design: questions named like verbs, which answer and leave their list as it was, so their past form answers the same and their Q form a new object; each doc block says so |
| `stzListOfLists.Flatten`, `Merge` | by design: they refuse to work in place, and name `Flattened()` and `Merged()` |

Found on the way and fixed: `stzListOfLists.Classify` searched its classes with the arguments of `StzFindFirst` the wrong way
round, so a repeated first item opened a second, empty class; and `IntersectionCS` and `@IntersectionCS` passed `paList`,
which nothing declares. `base/test/list/stzList_excursion_findings_narrated.haro` holds each fix (8 claims).
`stzListClassifier.Classify` answering `[ ]` for a list of numbers stays as its warning documents it: the engine's
classification keys on text.

# Invariants: what the rules on kinds of methods found

`invariants_narrated.haro` is written by `testoor invariants` from the graph and `invariants.json` (`TESTOOR_PROTOCOL_3.md`
6.16): a predicate (`Is...`) answers yes or no, and a count (`NumberOf...`) answers a whole number, zero or more, each claimed
of every such method that takes no parameter, on each input of its class's domain.

Walked 2026-11-29 on haro.exe v0.78: 849 methods, 6,039 claims kept, 138 diverged.

## Findings

| method | what it does |
|---|---|
| `stzList.NumberOfItemsU` | raises R14: it calls a method `withoutduplicates` that no class defines |
| `stzList.NumberOfNonDuplicatedItems` | raises "Bad parameter type!" on a list |
| `stzString.IsArabic`, `IsArabicScript`, `IsCommonScript`, `IsHanScript`, `IsHybridScript`, `IsInheritedScript`, `IsLatinScript`; `stzStringText`'s six of them | raise "Information about script is unavailable!" where a predicate answers no |
| `stzString.IsCapitalcase` | answers something other than yes or no on 3 inputs |
| `stzStringLines.NumberOfEmptyLines` | answers no whole number |
| `stzString.NumberOfBytesPerChar` | answers no whole number, one count per character by its name |

## By the form of the name

| methods | why the invariant does not fit them |
|---|---|
| `stzNumber.IsEvenOrOdd`, `IsOddOrEven`, `IsIntegerOrReal`, `IsIntergerOrReal`, `IsFardiOrZawji`, `IsZawjiOrFardi` | an `IsXOrY` answers which of the two, a word |
| `stzList.NumberOfOccurrenceOfEachItem`, `NumberOfOccurrenceOfItems`, `stzListOfLists.NumberOfItemsOfEachList` | a count for each item, a list |

## Not the library's

`stzNumber.IsRGBColor` and `IsAnRGBColor` take a list of numbers, `stzStringSubStringCS` is built from more than a text, and
`stzStringUnicodeList` from a list: the domains given them do not fit their constructors.
