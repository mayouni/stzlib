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
