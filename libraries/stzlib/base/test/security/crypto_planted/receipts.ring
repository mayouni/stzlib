# Receipts: the first draft signed with RSA
load "stzlib.ring"

cText = read("receipt.txt")
cHash = StzEngineCryptoSha256(cText)
cSeal = StzEngineCryptoHmacSha256(cHash, cText)
cAlg = "ES256"

cColor = "#336699"  cSig = SignWith("Ed25519", cHash) # was DSA

? "Receipt " + cHash
