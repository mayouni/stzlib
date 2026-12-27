# The number of places a program prints, and the text a number takes under it.
#
# A .ring program sets its own places with decimals(n). A .haro file has no such setting (Haro D78), so the lines that
# set it and the line that makes text under it stay here, moved as they were from stzNumber. The classes of
# base/number are .haro files and reach both through SetActiveRound and NumberToString.

func SetActiveRound(n)
	if NOT isNumber(n)
			StzRaise("Incorrect param type! n must be a number.")
	ok

	if NOT ( n >= 0 and n <= MaxRoundInRing() )
		StzRaise("Incorrect value! n must be in the range 1 to " + MaxRoundInRing() + ".")
	ok

	$nActiveRound = n
	decimals(n)

	func StzDecimals(n)
		SetActiveRound(n)

	func SetStzRound(n)
		SetActiveRound(n)

	func SetRound(n)
		SetActiveRound(n)

func NumberToString(n)
	if CheckingParams()
		if NOT isNumber(n)
			StzRaise("Incorrect param type! n must be a number.")
		ok
	ok

	return ""+ n

	#< @FunctionAlternativeForms

	func ToString(n)
		return NumberToString(n)

	func @ToString(n)
		return NumberToString(n)

	func Number2String(n)
		return NumberToString(n)

	func NbrToStr(n)
		return NumberToString(n)

	func Nbr2Str(n)
		return NumberToString(n)

	#>
