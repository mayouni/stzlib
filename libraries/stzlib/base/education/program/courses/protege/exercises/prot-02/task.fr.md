### Une règle, pas seulement des faits

Le commis sait maintenant où l'on range les choses. Voici son cerveau jusqu'ici :

    knowledge "clerk"

    facts
        granary-1 | part-of | storehouse
        granary-2 | part-of | storehouse
        storehouse | part-of | cooperative

Mais demandez-lui de quoi `granary-1` fait partie : il nomme l'entrepôt et s'arrête. Il n'a pas compris qu'un grenier de l'entrepôt est aussi dans la coopérative. Vous pourriez l'écrire fait par fait. Ne le faites pas : apprenez-lui **une seule règle**, pour qu'il suive la chaîne tout seul, pour ces greniers et pour tout grenier que vous ajouterez plus tard.

Une règle se met dans une seconde section du fichier, sous les faits :

    ontology
        <relation> | <la règle>

La règle qu'il vous faut est celle qui permet à une relation de se prolonger le long d'une chaîne. Rendez le cerveau entier. La coopérative demandera de quoi `granary-1`, `granary-2` et `storehouse` font partie, et le vérificateur cherchera aussi la règle elle-même.
