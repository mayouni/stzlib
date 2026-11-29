# Excursions: what the triples' relations found

`triples_narrated.haro` is written by `testoor excursions` from the library's graph (`TESTOOR_PROTOCOL_3.md` 6.12): for each
`Verb` / `Verbed` / `VerbQ` triple that takes no parameter, three relations on each input of its class's domain. Write it
again from the graph rather than by hand.

Walked 2026-11-29 on haro.exe v0.78: 77 triples, 1,515 claims, **65 triples hold every relation on every input.** The 12
below do not. When one is settled, the tour turns its claims kept on the next walk.

## Refused by design

| triple | what it does |
|---|---|
| `stzListOfLists.Flatten` | refuses to flatten in place: "Instead you can return a flattened copy of it using Flattened()" |
| `stzListOfLists.Merge` | refuses to merge in place, and names `Merged()` |

## Findings

| triple | the relation it breaks | seen on |
|---|---|---|
| `stzList.Stringify` | in place it leaves the list as it was; `Stringified` answers a text | every input |
| `stzListClassifier.Classify` | in place it changes nothing; `Classified` answers `[ ]` for `[1, 2, 3]` | 6 of 7 inputs |
| `stzListOfLists.Classify` | in place it changes nothing; `classified` answers a key `@undefined` | 5 of 6 inputs |
| `stzListMerger.Unzip` | in place it changes nothing; `Unzipped` answers `[ [ ], [ ] ]` for `[ ]` | every input |
| `stzListOfLists.Index` | in place it changes nothing; `Indexed` answers the index | 5 of 6 inputs |
| `stzListOfNumbers.Adjust` | in place it changes nothing; `Adjusted` answers texts (`"1."`) | every input |
| `stzListOfNumbers.Justify` | as `Adjust` | every input |
| `stzStringCharList.Uppercase` | in place `ß` becomes two items `S`, `S`; `Uppercased` keeps one item `SS` | `MiXeD 123 ß` |
| `stzList.Objectify` | raises: `vtStzClassesXT` is lettered a vector of texts and its first item is a vector | every input |
| `stzListOfLists.Pairify` | raises `R24`, a variable `_null` never set, where it means to refuse an input that is not a pair of lists | 3 of 6 inputs |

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
