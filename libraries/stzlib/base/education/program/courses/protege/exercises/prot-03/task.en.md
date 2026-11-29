### The clerk believes something false

Someone told the clerk something wrong, and it believes it. This is its brain:

    knowledge "clerk"

    facts
        millet | stored-in | granary-9
        cowpea | stored-in | granary-2

    ontology
        stored-in | unique

Millet is not kept in `granary-9`: there is no such granary. It is kept in `granary-1`. Ask the clerk where the millet is kept, and read **why** it answers as it does: the reason names the line it believes. Then correct the clerk the way you correct a world, at the line that is wrong, not at its answer.

Hand in the corrected brain. The cooperative will ask where the millet and the cowpea are kept. The clerk must give the right place for the millet, must no longer say the wrong one, and must not have forgotten the cowpea.

The section `ontology` says a thing is kept in one place only. If the clerk is told two places, it will not answer, and it will say why.
