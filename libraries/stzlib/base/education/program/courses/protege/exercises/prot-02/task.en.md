### A rule, not only facts

The clerk now knows where things are kept. This is its brain so far:

    knowledge "clerk"

    facts
        granary-1 | part-of | storehouse
        granary-2 | part-of | storehouse
        storehouse | part-of | cooperative

But ask it what `granary-1` is part of, and it names the storehouse and stops: it has not understood that a granary in the storehouse is also in the cooperative. You could write that out one fact at a time. Do not: teach it **one rule** instead, so that it follows the chain by itself, for these granaries and for any granary you add later.

A rule goes in a second section of the file, under the facts:

    ontology
        <relation> | <the rule>

The rule you need is the one that lets a relation continue along a chain. Hand in the whole brain. The cooperative will ask what `granary-1`, `granary-2` and the `storehouse` are part of, and the checker will also look for the rule itself.
