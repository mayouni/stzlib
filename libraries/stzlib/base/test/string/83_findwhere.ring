# Narrative
# --------
# #narration  (W conditional: FindWhere / ItemsWhere)
#
# Extracted from stzStringTest.ring, block #83.
#
# A condition given as text answers simple questions (SplitQ(" ").FindW(' len(@item) > 3 ') -> [1,3,5]).
# This one asks for a method with a computed argument, which the engine does not read, so FindWhere
# REFUSES it (until 2026-12-31 it answered [] without a word). The WF forms take a function instead.

load "../../stzBase.ring"

pr()

o1 = new stzString("okay one pepsi two three ")

cMyConditionIsVerified = '
	Q(This[@i]).ContainsAnyOfThese( Q("vwto").Chars() )
'

try
	o1.SplitQ(" ").FindWhere(cMyConditionIsVerified)
	? "read"
catch
	? "refused"
done
#--> refused

? @@( o1.SplitQ(" ").FindWF("HasOneOfThem") )
#--> [ 1, 2, 4, 5 ]

? @@( o1.SplitQ(" ").ItemsWF("HasOneOfThem") )
#--> [ "okay", "one", "two", "three" ]

pf()

func HasOneOfThem(cWord)
	nLen = len(cWord)
	for i = 1 to nLen
		if cWord[i] = "v" or cWord[i] = "w" or cWord[i] = "t" or cWord[i] = "o"
			return 1
		ok
	next
	return 0
