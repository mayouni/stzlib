### Le commis croit une chose fausse

Quelqu'un a dit au commis une chose fausse, et il y croit. Voici son cerveau :

    knowledge "clerk"

    facts
        millet | stored-in | granary-9
        cowpea | stored-in | granary-2

    ontology
        stored-in | unique

Le mil n'est pas rangé dans `granary-9` : ce grenier n'existe pas. Il est dans `granary-1`. Demandez au commis où est le mil, et lisez **pourquoi** il répond ainsi : la raison nomme la ligne qu'il croit. Puis corrigez le commis comme on corrige un monde, à la ligne fausse, et non à sa réponse.

Rendez le cerveau corrigé. La coopérative demandera où sont rangés le mil et le niébé. Le commis doit donner le bon endroit pour le mil, ne plus dire le mauvais, et ne pas avoir oublié le niébé.

La section `ontology` dit qu'une chose n'est rangée qu'à un seul endroit. Si on dit deux endroits au commis, il ne répondra pas, et il dira pourquoi.
