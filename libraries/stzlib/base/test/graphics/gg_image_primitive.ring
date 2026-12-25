load "../../stzBase.ring"

/*---------------------------------------------------------------------------
	ADDIMAGE -- a field of samples, drawn in ONE call

	A standing request from the sound plane since SN5, with the cost measured
	THERE rather than guessed here:

	    a 760x260 spectrogram had to be drawn as one rectangle per cell --
	    1,574 rects, 88 ms, ~104 KB of SVG -- because stzCanvas had no way
	    to say "here is a field of values, draw it".

	It is also the primitive `image -> data` needs anyway: a plane that can
	analyse an image but not draw one is halfway.

	Run:  ring gg_image_primitive.ring
---------------------------------------------------------------------------*/

decimals(2)
$nOk = 0  $nBad = 0

? "=============================================================="
? " ADDIMAGE -- one call instead of one rect per cell"
? "=============================================================="

#---------------------------------------------------------------------------
? ""
? "-- 1. The SVG tier carries it with no device at all ---------"
#
# Checked FIRST because it needs no GPU: the vector tier is the floor of
# the ladder, and an image that only existed on the pixel tier would have
# broken the promise that ToSVG() always works.
#---------------------------------------------------------------------------

IW = 32  IH = 32
cRamp = _Ramp(IW, IH)

oV = new stzCanvas(200, 160)
oV.SetBackgroundQ("#FFFFFF")
oV.AddImage(20, 20, 160, 120, IW, IH, cRamp)
cSvg = oV.ToSVG()
? "   SVG : " + len(cSvg) + " chars"
chk("the SVG tier emits an <image>", StzFindFirst("<image", cSvg) > 0)
chk("...carried as a self-contained data URI",
    StzFindFirst("data:image/png;base64,", cSvg) > 0)
chk("...and it is not letterboxed into the box it was given",
    StzFindFirst("preserveAspectRatio", cSvg) > 0)

#---------------------------------------------------------------------------
? ""
? "-- 2. ONE command, whatever the cell count ------------------"
#
# The claim the sound plane is waiting on. A scene's command count is the
# honest witness: 1,024 cells drawn as rects is 1,024 commands.
#---------------------------------------------------------------------------

oOne = new stzCanvas(200, 160)
oOne.AddImage(0, 0, 200, 160, IW, IH, cRamp)
nCmdImage = oOne.ShapeCount()

oMany = new stzCanvas(200, 160)
for y = 0 to IH - 1
	for x = 0 to IW - 1
		oMany.Flush()
		oMany.FillQ("#808080").AddRect(x * 6, y * 5, 6, 5)
	next
next
nCmdRects = oMany.ShapeCount()

? "   " + (IW * IH) + " cells as rects : " + nCmdRects + " commands"
? "   the same field as an image : " + nCmdImage + " command"
chkeq("an image is ONE command", nCmdImage, 1)
chk("...against one per cell the other way", nCmdRects >= IW * IH)

nSvgMany = len(oMany.ToSVG())
nSvgOne = len(oOne.ToSVG())
? "   SVG size : " + nSvgMany + " chars as rects, " + nSvgOne + " as an image"
chk("and the vector file is smaller too", nSvgOne < nSvgMany)

#---------------------------------------------------------------------------
? ""
? "-- 3. The pixels ARRIVE, and arrive in the right place ------"
#
# "It drew something" is too weak. The ramp has a known value at every
# cell, so the rendered pixel is checked against the SOURCE -- and the
# corners are checked separately, because an image drawn upside down or
# mirrored would pass a centre-only test.
#---------------------------------------------------------------------------

if NOT StzGraphicsDevice()
	? "   (no device -- the SVG tier above needed none)"
else
	W = 256  H = 256
	oP = new stzCanvas(W, H)
	oP.SetBackgroundQ("#000000")
	oP.AddImage(0, 0, W, H, IW, IH, cRamp)
	cPx = oP.ToPixels()

	# the ramp is red = x*8, green = y*8, blue = 128
	aCases = [
		[ "top-left",     16,  16 ],
		[ "top-right",   240,  16 ],
		[ "bottom-left",  16, 240 ],
		[ "bottom-right",240, 240 ],
		[ "centre",      128, 128 ]
	]
	nWrong = 0
	_aA99_ = aCases
	_nA99_ = len(_aA99_)
	for _iA99_ = 1 to _nA99_
		a = _aA99_[_iA99_]
		nSx = floor(a[2] * IW / W)
		nSy = floor(a[3] * IH / H)
		nWantR = nSx * 8
		nWantG = nSy * 8
		aGot = _At(cPx, W, a[2], a[3])
		nD = fabs(aGot[1] - nWantR) + fabs(aGot[2] - nWantG) + fabs(aGot[3] - 128)
		? "   " + PadR(a[1], 13) + " got " + aGot[1] + "," + aGot[2] + "," + aGot[3] +
		  "   want " + nWantR + "," + nWantG + ",128" + iif(nD <= 30, "", "   WRONG")
		if nD > 30  nWrong++  ok
	next
	chkeq("every corner and the centre match the source", nWrong, 0)

	# THE NEGATIVE SIBLING: a flipped image would pass a centre test and
	# fail this one, so prove the check can tell the difference.
	aTL = _At(cPx, W, 16, 16)
	aBR = _At(cPx, W, 240, 240)
	chk("top-left and bottom-right are NOT the same pixel",
	    fabs(aTL[1] - aBR[1]) + fabs(aTL[2] - aBR[2]) > 60)
ok

#---------------------------------------------------------------------------
? ""
? "-- 4. A still image UPLOADS ONCE ----------------------------"
#
# The property that makes a live spectrogram affordable. The scene already
# proves this for vertices; an image is far bigger than its vertices, so a
# per-frame re-upload would be the dominant cost of a window that showed
# one.
#---------------------------------------------------------------------------

if StzGraphicsDevice()
	oStill = new stzCanvas(200, 160)
	oStill.AddImage(0, 0, 200, 160, IW, IH, cRamp)
	oStill.ToPixels()
	aS1 = oStill.Stats()
	for i = 1 to 5
		oStill.ToPixels()
	next
	aS2 = oStill.Stats()
	? "   builds after 1 render : " + aS1[5] + "   after 6 : " + aS2[5]
	chkeq("six renders of an unchanged image rebuild nothing", aS2[5], aS1[5])
ok

#---------------------------------------------------------------------------
? ""
? "-- 5. Refusals name the size they wanted --------------------"
#---------------------------------------------------------------------------

chk("a short pixel buffer is refused", Raises('
	o = new stzCanvas(100, 100)
	o.AddImage(0, 0, 50, 50, 32, 32, "tooshort")
'))
chk("a box with no area is refused", Raises('
	o = new stzCanvas(100, 100)
	o.AddImage(0, 0, 0, 50, 2, 2, _Ramp(2, 2))
'))
try
	oE = new stzCanvas(100, 100)
	oE.AddImage(0, 0, 50, 50, 32, 32, "tooshort")
catch
	cMsg = cCatchError
done
? "   " + cMsg
chk("...and the message says how many bytes it needed",
    StzFindFirst("4096", cMsg) > 0)

#---------------------------------------------------------------------------
? ""
? "-- 6. A TINT multiplies, and white leaves it alone ----------"
#---------------------------------------------------------------------------

if StzGraphicsDevice()
	oT = new stzCanvas(64, 64)
	oT.AddImageXT(0, 0, 64, 64, IW, IH, cRamp, :White)
	aPlain = _At(oT.ToPixels(), 64, 32, 32)

	oT2 = new stzCanvas(64, 64)
	oT2.AddImageXT(0, 0, 64, 64, IW, IH, cRamp, "#FF0000")
	aTint = _At(oT2.ToPixels(), 64, 32, 32)

	# the UNTINTED image, to compare a white tint against. The first version
	# of this scene wrote `... or TRUE`, which is an assertion that cannot
	# fail -- it passed while proving nothing at all.
	oNo = new stzCanvas(64, 64)
	oNo.AddImage(0, 0, 64, 64, IW, IH, cRamp)
	aNone = _At(oNo.ToPixels(), 64, 32, 32)

	? "   untinted   : " + aNone[1] + "," + aNone[2] + "," + aNone[3]
	? "   white tint : " + aPlain[1] + "," + aPlain[2] + "," + aPlain[3]
	? "   red tint   : " + aTint[1] + "," + aTint[2] + "," + aTint[3]
	chk("a white tint leaves the image exactly as it was",
	    fabs(aPlain[1] - aNone[1]) + fabs(aPlain[2] - aNone[2]) +
	    fabs(aPlain[3] - aNone[3]) <= 2)
	chk("a red tint removes the other channels",
	    aTint[2] < aPlain[2] / 2 and aTint[3] < aPlain[3] / 2)
ok

? ""
#---------------------------------------------------------------------------
? ""
? "-- 7. WHAT A RENDERER OWES THE FILE IT WRITES ---------------"
#
# Central re-encoded a 594 KB diagram to 103 KB and handed over the method.
# Its picture was large because something upstream had been through a lossy
# step and left 16,414 distinct colours in a drawing with about twelve:
# PNG compresses RUNS, and noise destroys runs. Its remedy was to quantise.
#
# THIS PLANE'S ANSWER IS DIFFERENT, and the difference is the finding. There
# is no lossy upstream here -- the encoder is handed the exact pixels the
# renderer drew -- so quantising would INVENT loss to fix somebody else's
# problem. What this renderer owes its file is EXACTNESS, and then not
# spending bytes on defaults it can see are wrong. Two it could see:
#
#   the FILTER    every row was written with filter None, when PNG's whole
#                 compression story is that a row is usually cheaper as a
#                 difference from its neighbours
#   the COLOUR TYPE   8-bit RGBA regardless of what was drawn, when a canvas
#                 that drew line art KNOWS its colours and never has to
#                 infer them the way an external optimiser does
#
# Both are lossless, so Central's rule 3 -- decode your own output back and
# diff it -- becomes an ASSERTION here rather than a distribution.
#---------------------------------------------------------------------------

oEnc = new stzCanvas(600, 400)
oEnc.SetBackgroundQ("#FFFFFF")
oEnc.FillQ("#2255CC").StrokeQ("#000000", 2).AddRect(50, 50, 200, 120)
oEnc.FillQ("#22AA55").StrokeQ("#000000", 2).AddRect(300, 200, 200, 120)
oEnc.Flush()
cFlat = oEnc.ToPNG("")
aFlat = StzEnginePngLastStat()

? "   flat art 600x400 : " + len(cFlat) + " bytes, " + aFlat[1] +
  " colours, type " + aFlat[2]
chk("a picture the renderer drew is INDEXED when it can be", aFlat[2] = 3)
chk("...and the palette is the drawing's own, not a quantisation",
    aFlat[1] > 0 and aFlat[1] <= 256)

# RULE 3: DECODE YOUR OWN OUTPUT BACK. An encoder that is wrong is usually
# wrong in a way that still opens in a viewer, so "it looks fine" proves
# nothing. Lossless means the comparison is equality, not a distribution.
aBack = StzEngineGpuImageDecode(cFlat)
cSrc = oEnc.ToPixels()
? "   decoded back : " + aBack[1] + "x" + aBack[2] + ", " + len(aBack[3]) + " bytes"
chkeq("the file decodes to the size it claims", aBack[1] * aBack[2] * 4, len(cSrc))
nDiff = 0
for i48 = 1 to len(cSrc)
	if aBack[3][i48] != cSrc[i48]  nDiff++  ok
next
? "   pixels that differ from what was drawn : " + nDiff
chkeq("INDEXED IS EXACT -- every pixel keeps its own colour", nDiff, 0)

# ...AND THE OTHER SIDE, which is where quantisation would have been the
# mistake. A picture with more colours than a palette can hold keeps every
# one of them: they are the DRAWING -- a gradient, a blend, an antialiased
# edge -- and not damage to be undone.
#
# THE SCENE HAS TO EARN THAT. A first version drew a filled circle and
# called it antialiased; it came back with FIVE colours and the assertion
# passed for the wrong reason. The ramp below is 1,600 colours by
# construction -- red = x*8, green = y*8 -- so the branch under test is
# the one that actually runs.
oAA = new stzCanvas(600, 400)
oAA.SetBackgroundQ("#FFFFFF")
oAA.AddImage(100, 50, 400, 300, 40, 40, _Ramp(40, 40))
oAA.Flush()
cAA = oAA.ToPNG("")
aAA = StzEnginePngLastStat()
? "   many-coloured 600x400 : " + len(cAA) + " bytes, " + aAA[1] +
  " colours, type " + aAA[2]
chkeq("a picture past 256 colours reports so", aAA[1], 257)
chk("...and is NOT forced into a palette", aAA[2] != 3)

# THIS ASSERTION USED TO READ `= 6`, AND IT WAS RED ON MAIN, committed and
# pushed. What it means is the line above -- a picture past a palette's reach
# is not crushed into one -- and 6 was how that looked on the day it was
# written, before the encoder learned to drop an alpha channel carrying
# nothing. The scene here composites onto an OPAQUE background, so every
# pixel really is opaque and colour type 2 is the correct, lossless answer;
# the guard was asserting the encoder's old answer rather than its promise.
#
# A stale assertion of this shape is worse than a missing one, because it
# reports a regression in code that got BETTER, and the fix looks like
# lowering a standard. So the decision is pinned properly instead: the two
# branches are named, and each is asserted on a scene that reaches it.
chkeq("an opaque picture drops the channel nothing used", aAA[2], 2)

oTr = new stzCanvas(600, 400)
oTr.AddImage(100, 50, 400, 300, 40, 40, _Ramp(40, 40))
oTr.Flush()
cTr = oTr.ToPNG("")
aTr = StzEnginePngLastStat()
? "   same ramp, no background : " + len(cTr) + " bytes, " + aTr[1] +
  " colours, type " + aTr[2]
chkeq("...and a picture that CARRIES alpha keeps it -- the negative sibling",
      aTr[2], 6)
chk("...which costs bytes, and is why the drop is worth making",
    len(cTr) > len(cAA))

aBackAA = StzEngineGpuImageDecode(cAA)
cSrcAA = oAA.ToPixels()
nDiffAA = 0
for i48 = 1 to len(cSrcAA)
	if aBackAA[3][i48] != cSrcAA[i48]  nDiffAA++  ok
next
? "   pixels that differ : " + nDiffAA
chkeq("...and RGBA with a Paeth pass is exact too", nDiffAA, 0)

# THE FILTERS EARNED THEIR PASS ON ONE PATH AND NOT THE OTHER, and that
# split is measured, not tasteful. Trying all five per row bought:
#
#   indexed, 1100x760 flat art   29,189 -> 7,607 bytes   4.6 -> 6.7 ms
#   RGBA, the same size diagram  35,155 -> 31,111 bytes  4.7 -> 18.9 ms
#
# One byte per pixel over flat art is exactly what row differencing is for.
# Four bytes per pixel with many colours is already near deflate's floor, so
# the trials re-discover the same answer over 3.3 MB, five times. RGBA rows
# take Paeth instead -- one pass, 31,506 bytes, 10.4 ms.
nChose = aFlat[5] + aFlat[6] + aFlat[7] + aFlat[8]
? "   indexed rows choosing a filter other than None : " + nChose +
  " of " + (aFlat[4] + nChose)
chk("indexed rows really do choose, per row", nChose > 0)
chk("...and more than one filter wins somewhere in the picture",
    (iif(aFlat[4] > 0, 1, 0) + iif(aFlat[5] > 0, 1, 0) + iif(aFlat[6] > 0, 1, 0) +
     iif(aFlat[7] > 0, 1, 0) + iif(aFlat[8] > 0, 1, 0)) >= 2)
? "   RGBA filters : none=" + aAA[4] + " sub=" + aAA[5] + " up=" + aAA[6] +
  " avg=" + aAA[7] + " paeth=" + aAA[8]
chkeq("the RGBA path spends ONE pass, not five", aAA[8], aAA[4] + aAA[5] +
      aAA[6] + aAA[7] + aAA[8])

# AND THE PROFILE HAS TO ACCOUNT FOR EVERY ROW, which nothing above checks.
# Each assertion so far reads the profile for a SHAPE -- some row chose, one
# filter won everywhere -- and a stat that silently counted half the picture
# satisfies every one of them. The sum is the only reading that cannot: PNG
# writes exactly one filter byte per row, so the five counters must total the
# HEIGHT and nothing else.
#
# The third canvas is not padding. Both pictures above are 400 tall, so an
# accounting bug that answered a constant 400 would pass twice and look
# confirmed; 250 is what makes the assertion about rows instead of about a
# number that happens to be right.
oSh = new stzCanvas(600, 250)
oSh.SetBackgroundQ("#FFFFFF")
oSh.FillQ("#CC2255").AddRect(10, 10, 100, 60)
oSh.Flush()
cSh = oSh.ToPNG("")
aSh = StzEnginePngLastStat()
? "   rows accounted for : " + (aFlat[4] + aFlat[5] + aFlat[6] + aFlat[7] + aFlat[8]) +
  " / " + (aAA[4] + aAA[5] + aAA[6] + aAA[7] + aAA[8]) +
  " / " + (aSh[4] + aSh[5] + aSh[6] + aSh[7] + aSh[8]) + " of 400 / 400 / 250"
chkeq("the indexed profile accounts for every row it wrote",
      aFlat[4] + aFlat[5] + aFlat[6] + aFlat[7] + aFlat[8], 400)
chkeq("the RGBA profile accounts for every row it wrote",
      aAA[4] + aAA[5] + aAA[6] + aAA[7] + aAA[8], 400)
chkeq("...and it is the HEIGHT, not the constant those two share",
      aSh[4] + aSh[5] + aSh[6] + aSh[7] + aSh[8], 250)

# WHAT THIS PLANE REFUSES, PRICED. The encoder never quantises: it is handed
# the exact pixels the renderer drew, so building a palette from the dominant
# colours would INVENT loss to fix an upstream this plane does not have.
# Measured 2026-09-08 on the math catalogue, that refusal costs about 1.6x on
# the third of the corpus antialiasing carries past 256 colours -- the word
# cloud is 2.13x -- at a fidelity nothing here would have noticed: not one
# pixel in five re-encoded pictures moved by more than 32/255, against a worst
# single pixel of 101/255 in the noisy source Central measured. The number is
# in SOFTANZA_GRAPHICS_PLAN.md so that the refusal is an informed trade and
# not an assumption. What holds it in place is the line below: a caller is
# promised the pixels it drew, and that promise is worth more than the bytes.
chkeq("the promise the price buys : every pixel, both paths", nDiff + nDiffAA, 0)

? "=============================================================="
? " " + $nOk + " ok, " + $nBad + " failed"
? "=============================================================="

#---------------------------------------------------------------------------

func chk cWhat, bCond
	if bCond
		? "   ok   " + cWhat
		$nOk++
	else
		? "  FAIL  " + cWhat
		$nBad++
	ok

func chkeq cWhat, xGot, xWant
	chk(cWhat + "  [got " + xGot + ", want " + xWant + "]", xGot = xWant)

func Raises cCode
	try
		eval(cCode)
	catch
		return TRUE
	done
	return FALSE

func PadR c, n
	_s_ = "" + c
	while len(_s_) < n  _s_ += " "  end
	return _s_

# red = x*8, green = y*8, blue = 128 -- a field whose value at any cell is
# known without rendering it, which is what makes scene 3 an assertion
# rather than an eyeball.
func _Ramp nW, nH
	_c_ = ""
	for _y_ = 0 to nH - 1
		for _x_ = 0 to nW - 1
			_c_ += char(_x_ * 8) + char(_y_ * 8) + char(128) + char(255)
		next
	next
	return _c_

func _At cPx, nW, nX, nY
	_i_ = (nY * nW + nX) * 4 + 1
	if _i_ + 2 > len(cPx)  return [ 0, 0, 0 ]  ok
	return [ ascii(substr(cPx, _i_, 1)), ascii(substr(cPx, _i_ + 1, 1)),
	         ascii(substr(cPx, _i_ + 2, 1)) ]
