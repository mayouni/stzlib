# The seed inside the loop: every throw restarts the same sequence, so the five hundred throws are one throw
# repeated five hundred times, and n ends at 0 or 500 whatever the coin -- never near the promised half.
n = 0
for i = 1 to 500
	SeedRandom(11)
	if StzRandom01() < 0.5  n++  ok
next
? n
? fabs(n - 250) <= 50
