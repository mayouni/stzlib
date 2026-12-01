#--------------------------------------------------------------#
#      SOFTANZA LIBRARY (V1.2) - STZPDF                         #
#--------------------------------------------------------------#
#                                                              #
#   Description  : stzPdf -- the TEXT LAYER of a born-digital   #
#                  PDF, read by the engine (engine/src/pdf.zig, #
#                  in stz_file.dll): its blocks in reading      #
#                  order, typed as headings, paragraphs, list   #
#                  items, code, tables, captions and page       #
#                  furniture. No model, no OCR, no network: it  #
#                  is the deterministic FLOOR of the document   #
#                  faculty. A scanned page has no text layer    #
#                  and yields no text -- HasText() says so.     #
#   Author       : Mansour Ayouni (kalidianow@gmail.com)       #
#                                                              #
#--------------------------------------------------------------#

# Returns a stzPdf over the PDF at pcPath, read once by the engine.
#
#   pcPath     the path of the PDF file
#   returns    a stzPdf object; a file that is not a readable PDF raises, saying why
func StzPdfQ(pcPath)
	return new stzPdf(pcPath)

# Returns the body text of the PDF at pcPath in reading order, blocks separated by a blank line.
#
#   pcPath     the path of the PDF file
#   returns    text; page headers and footers are left out
func StzPdfText(pcPath)
	return StzPdfQ(pcPath).Text()

# Reads the text layer of a PDF and answers its blocks in reading order, typed by what they are.
#
# The reading is done once, in the engine, when the object is made; every method then reads that result.
#
#   receiver   o1 = new stzPdf("_data/golden_v1/d03.pdf")
#   example    ? o1.NumberOfPages()
#              #--> 1
#   see        StzPdfQ, StzPdfText
class stzPdf from stzObject

	@cPath = ""
	@aInfo = []
	@aBlocks = []
	@tText = ""
	@aImages = []
	@aOcrBy = []
	@aOcrMarks = []
	@cOcrLang = ""
	@aOcrImages = []	# per page read through OCR: [ nPage, cImageItWasReadFrom, nPixelsPerPoint ]
	@aOcrLines = []	# per page read through OCR: [ nPage, its lines [ :text, :box ] ]
	@aOcrFigures = []	# the stamps and logos the OCR read as lines: [ :page, :kind, :box (points), :text ]
	@aOcrReadAgain = []	# the lines a drawn stroke touched, read again without it: [ :page, :box (points), :first, :text ]

	# Reads the PDF at pcPath through the engine and keeps its blocks, its text and its facts.
	#
	#   pcPath     the path of the PDF file
	#   warning    a file that is not a PDF, an encrypted PDF or one without pages raises with the reason
	def init(pcPath)
		@cPath = pcPath
		_n_ = StzEnginePdfOpen(pcPath)
		if _n_ < 0
			_cWhy_ = StzEnginePdfError()
			StzEnginePdfClose()
			stzraise("Can't read the PDF '" + pcPath + "': " + _cWhy_ + ".")
		ok
		@aInfo = StzEnginePdfInfo()
		@aBlocks = StzEnginePdfBlocks()
		@tText = StzEnginePdfText()
		@aImages = StzEnginePdfImages()
		StzEnginePdfClose()

	  #------------------#
	 #  THE DOCUMENT    #
	#------------------#

	# Returns the path the PDF was read from, as it was given.
	#
	#   returns    text
	def Path()
		return @cPath

	# Returns how many pages the page tree of the PDF holds.
	#
	#   returns    a number
	def NumberOfPages()
		return @aInfo[1]

	# Returns the PDF version written in the file's header, such as 1.4 or 1.7.
	#
	#   returns    text
	def Version()
		return @aInfo[2]

	# Returns the height of page pnPage in points, from its crop box (or its media box).
	#
	#   pnPage     the page number, from 1
	#   returns    a number; 0 for a page that does not exist
	def PageHeight(pnPage)
		if len(@aInfo) < 7 or pnPage < 1 or pnPage > len(@aInfo[7]) return 0 ok
		return @aInfo[7][pnPage]

	# TRUE if the PDF carries a structure tree (a tagged PDF), which this reader does not use yet.
	def IsTagged()
		return @aInfo[4]

	# Returns how many glyphs the text layer holds; 0 for a scanned PDF, which needs OCR.
	#
	#   returns    a number
	def NumberOfGlyphs()
		return @aInfo[5]

	# TRUE if the PDF has a text layer; FALSE for a scanned page, which needs OCR instead.
	def HasText()
		return @aInfo[5] > 0

	  #------------------#
	 #  THE TEXT        #
	#------------------#

	# Returns the body text in reading order, blocks separated by a blank line, page headers and footers left out.
	#
	#   returns    text
	def Text()
		return @tText

	# Returns the text of the blocks of page pnPage in reading order, page headers and footers left out.
	#
	#   pnPage     the page number, from 1
	#   returns    text; empty for a page with no text
	def TextOfPage(pnPage)
		_c_ = ""
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			_aB_ = @aBlocks[_i_]
			if _aB_[1] != pnPage loop ok
			if _aB_[2] = "page_header" or _aB_[2] = "page_footer" loop ok
			if _c_ != "" _c_ += char(10) + char(10) ok
			_c_ += _aB_[11]
		next
		return _c_

	  #------------------#
	 #  THE BLOCKS      #
	#------------------#

	# Returns every block in reading order, each as a hash list of its page, kind, level, box, style, text and rows.
	#
	#   returns    a list of [ :page, :kind, :level, :box = [ x0, y0, x1, y1 ], :size, :bold, :mono, :text, :rows ]
	#   note       the box is in points from the page's top-left corner; :rows holds a table's cells
	def Blocks()
		_aRes_ = []
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			_a_ = @aBlocks[_i_]
			_aRes_ + [ :page = _a_[1], :kind = _a_[2], :level = _a_[3], :box = [ _a_[4], _a_[5], _a_[6], _a_[7] ],
				   :size = _a_[8], :bold = _a_[9], :mono = _a_[10], :text = _a_[11], :rows = _a_[12] ]
		next
		return _aRes_

	# Counts the blocks the reader found, every kind included.
	#
	#   returns    a number
	def NumberOfBlocks()
		return ring_len(@aBlocks)

	# Returns the text of every block of the kind pcKind, in reading order.
	#
	#   pcKind     heading, paragraph, list_item, code, table, caption, page_header or page_footer
	#   returns    a list of texts
	def BlocksOfKind(pcKind)
		_cK_ = lower("" + pcKind)
		_aRes_ = []
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			if @aBlocks[_i_][2] = _cK_ _aRes_ + @aBlocks[_i_][11] ok
		next
		return _aRes_

	# Returns the headings with their level, 1 for the largest type, in reading order.
	#
	#   returns    a list of [ level, text ] pairs
	def Headings()
		return This._LeveledOf("heading")

	# Returns the list items with their nesting level, 0 for the outermost, in reading order.
	#
	#   returns    a list of [ level, text ] pairs
	#   note       a bullet drawn as a shape counts as a marker; a written marker (1., a)) stays in the text
	def ListItems()
		return This._LeveledOf("list_item")

	# Returns the paragraphs of body text in reading order.
	#
	#   returns    a list of texts
	def Paragraphs()
		return This.BlocksOfKind("paragraph")

	# Returns the code blocks, set in a monospaced font, with their lines and indentation kept.
	#
	#   returns    a list of texts, lines separated by a newline
	def CodeBlocks()
		return This.BlocksOfKind("code")

	# Returns the captions found right above or below a table.
	#
	#   returns    a list of texts
	def Captions()
		return This.BlocksOfKind("caption")

	# Returns every table as its rows of cells; a merged cell repeats its text in every cell it covers.
	#
	#   returns    a list of tables, each a list of rows, each a list of texts
	#   note       only tables drawn with ruling lines are found; a table without rules reads as paragraphs
	def Tables()
		_aRes_ = []
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			if @aBlocks[_i_][2] = "table" _aRes_ + @aBlocks[_i_][12] ok
		next
		return _aRes_

	# Returns the page headers and footers, the text repeated in the page margins, page numbers included.
	#
	#   returns    a list of texts
	def Furniture()
		_aRes_ = []
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			if @aBlocks[_i_][2] = "page_header" or @aBlocks[_i_][2] = "page_footer" _aRes_ + @aBlocks[_i_][11] ok
		next
		return _aRes_

	def _LeveledOf(pcKind)
		_aRes_ = []
		_n_ = ring_len(@aBlocks)
		for _i_ = 1 to _n_
			if @aBlocks[_i_][2] = pcKind _aRes_ + [ @aBlocks[_i_][3], @aBlocks[_i_][11] ] ok
		next
		return _aRes_

	  #------------------#
	 #  PAGE IMAGES     #
	#------------------#

	# Returns the images drawn on the pages, in page order, each as a record.
	#
	#   returns    a list of records [ :page, :box, :width, :height, :bits, :components, :filter, :kind ]
	#   note       the box is in page points, y down; width and height are in pixels; components is 1 gray, 3 RGB
	#              or 4 CMYK; kind is "samples" when the engine decoded the image, "jpeg" when the stream is a
	#              JPEG the engine hands out as it is, "unsupported" when it is neither (JPX, CCITT, JBIG2)
	def PageImages()
		_aRes_ = []
		_n_ = ring_len(@aImages)
		for _i_ = 1 to _n_
			_a_ = @aImages[_i_]
			_aRes_ + [ :page = _a_[1], :box = [ _a_[2], _a_[3], _a_[4], _a_[5] ], :width = _a_[6], :height = _a_[7],
				   :bits = _a_[8], :components = _a_[9], :filter = _a_[10], :kind = _a_[11] ]
		next
		return _aRes_

	# Returns how many images the document draws, over all pages.
	def NumberOfImages()
		return ring_len(@aImages)

	# TRUE if the document draws at least one image on any page.
	def HasImages()
		return ring_len(@aImages) > 0

	# TRUE if the document is a scan: pages with images and no text layer.
	def IsScanned()
		return NOT This.HasText() and This.HasImages()

	# Writes one image of the document to a file and returns the path it wrote.
	#
	#   pnImage     the image's number in PageImages(), from 1
	#   pcPathBase  the path to write, without extension (the right one is added)
	#   returns     the path written: pcPathBase with ".jpg" for a JPEG stream, ".bmp" for decoded samples
	#   warning     raises when the image is of a kind the engine does not hand out, or cannot be written
	def SaveImage(pnImage, pcPathBase)
		if pnImage < 1 or pnImage > ring_len(@aImages)
			stzraise("stzPdf: no image number " + pnImage + " (the document has " + ring_len(@aImages) + ")")
		ok
		_cKind_ = @aImages[pnImage][11]
		if _cKind_ = "unsupported"
			stzraise("stzPdf: image " + pnImage + " is " + @aImages[pnImage][10] + "-encoded, which the engine does not hand out")
		ok
		_cPath_ = pcPathBase + ".bmp"
		if _cKind_ = "jpeg" _cPath_ = pcPathBase + ".jpg" ok
		_n_ = StzEnginePdfOpen(@cPath)
		if _n_ < 0
			_cWhy_ = StzEnginePdfError()
			StzEnginePdfClose()
			stzraise("Can't re-read the PDF '" + @cPath + "': " + _cWhy_ + ".")
		ok
		_bOk_ = StzEnginePdfImageSave(pnImage, _cPath_)
		_cWhy_ = StzEnginePdfError()
		StzEnginePdfClose()
		if NOT _bOk_
			stzraise("stzPdf: image " + pnImage + " could not be written: " + _cWhy_)
		ok
		return _cPath_

	# Writes the largest image of a page to a temporary file and returns its path ("" when the page has none).
	#
	#   pnPage     the page, 1 is the first
	#   returns    a text, the path of the file written; empty when the page has no image
	def PageImageFile(pnPage)
		_nBest_ = This.PageImageNumber(pnPage)
		if _nBest_ = 0 return "" ok
		return This.SaveImage(_nBest_, sysget("TEMP") + "\stz_pdf_p" + pnPage + "_" + random(999999))

	# Returns how many of an image's pixels make one printed point (1/72 inch).
	#
	#   pnImage    the image's number in PageImages()
	#   returns    pixels per printed point (150 dpi: 2.083)
	#   note       this is the scale the page marks are found at (a rule is 28 pt long, a bullet 2.5 to 9 pt). A PDF
	#              that sizes its page in real points says it directly (its width between 400 and 900 points: a
	#              sheet of paper). A phone's scan app often sizes the page to the image instead (one point per
	#              pixel: 1660 points wide), and then the paper is read from the image's proportions -- A4 at
	#              1.41, US Letter at 1.29 -- and the image is taken to span its width. Anything else keeps the
	#              PDF's own scale
	def ImagePixelsPerPoint(pnImage)
		_a_ = @aImages[pnImage]
		_nW_ = _a_[4] - _a_[2]
		_nPx_ = _a_[6]
		_nPy_ = _a_[7]
		if _nW_ <= 0 or _nPx_ <= 0 return 150 / 72 ok
		if _nW_ >= 400 and _nW_ <= 900 return _nPx_ / _nW_ ok
		_nR_ = _nPy_ / _nPx_
		if _nR_ < 1 _nR_ = 1 / _nR_ ok
		_nShort_ = _nPx_
		if _nPy_ < _nPx_ _nShort_ = _nPy_ ok
		_dA_ = _nR_ - 1.414
		if _dA_ < 0 _dA_ = -_dA_ ok
		_dL_ = _nR_ - 1.294
		if _dL_ < 0 _dL_ = -_dL_ ok
		if _dA_ <= 0.04 return _nShort_ / 595.3 ok
		if _dL_ <= 0.04 return _nShort_ / 612 ok
		return _nPx_ / _nW_

	# Returns the number of a page's largest image the engine hands out, 0 when it has none.
	#
	#   pnPage     the page, from 1
	#   returns    a number in PageImages(), or 0
	def PageImageNumber(pnPage)
		_nBest_ = 0
		_nArea_ = 0
		_n_ = ring_len(@aImages)
		for _i_ = 1 to _n_
			if @aImages[_i_][1] = pnPage and @aImages[_i_][11] != "unsupported"
				_nA_ = @aImages[_i_][6] * @aImages[_i_][7]
				if _nA_ > _nArea_
					_nArea_ = _nA_
					_nBest_ = _i_
				ok
			ok
		next
		return _nBest_

	# Returns the recognition reader over the pages' images; the registry picks its implementation.
	#
	#   pcLang     the language pack to read with, or "" for the user's own languages
	#   returns    a stzOcr
	#   note       the implementation is the platform floor until a model is measured better; the reader's Text()
	#              is the pages' text in reading order of the lines
	#   warning    raises when the document has no image the engine hands out
	def Ocr(pcLang)
		_aPages_ = []
		_nP_ = This.NumberOfPages()
		for _i_ = 1 to _nP_
			_c_ = This.PageImageFile(_i_)
			if _c_ != "" _aPages_ + _c_ ok
		next
		if ring_len(_aPages_) = 0
			stzraise("stzPdf: no page image to read -- the document has no image the engine hands out")
		ok
		return StzOcrQ([ :pages = _aPages_, :lang = pcLang ])

	# Returns the text layer when there is one, else the recognised text of the page images.
	#
	#   pcLang     the language pack for the recognition, used only when there is no text layer
	#   returns    a text
	def TextOrOcr(pcLang)
		if This.HasText() return @tText ok
		return This.Ocr(pcLang).Text()

	# Reads the document again with its scanned pages recognised from their images.
	#
	#   pcLang     the language of the pages ("fr-FR", "ar-SA", "ru-RU"), or "" for the user's own languages
	#   returns    nothing; ReadOcrQ chains
	#   note       OCR slice O4: each page with no text layer is read by the :ocr faculty (the registry picks the
	#              implementation per language), and its lines, each with its box, enter the reader's layout as
	#              fragments; Blocks(), Text() and Info() are then those of the scan, built by the reader's own
	#              rules: headings, lists, tables, page furniture and reading order. A page that has a text layer
	#              keeps it and is not read this way; a font size is ESTIMATED from each line's box, and no
	#              recognised line is bold (the faculty does not say); a coloured stamp's lines and a logo's are drawn,
	#              not written, and are kept out of the text (OcrFigures)
	#   warning    raises when the faculty cannot read the language, or the PDF cannot be read again
	def ReadOcr(pcLang)
		# the pages that already have text keep it
		_aHas_ = []
		_nB_ = ring_len(@aBlocks)
		for _i_ = 1 to _nB_
			if ring_find(_aHas_, @aBlocks[_i_][1]) = 0 _aHas_ + @aBlocks[_i_][1] ok
		next
		StzEnginePdfOcrClear()
		@aOcrBy = []
		@aOcrMarks = []
		@aOcrImages = []
		@aOcrLines = []
		@aOcrFigures = []
		@aOcrReadAgain = []
		_nP_ = This.NumberOfPages()
		for _i_ = 1 to _nP_
			if ring_find(_aHas_, _i_) > 0 loop ok
			_nImg_ = This.PageImageNumber(_i_)
			if _nImg_ = 0 loop ok
			_cImg_ = This.PageImageFile(_i_)
			# a scan turned by a quarter of a degree or more is read from a level copy (its lines' boxes stay as tall
			# as their letters and its ruled lines stay lines; the copy turns about the centre, so the boxes still
			# land where their text is, within a few points at the corners), and a soft one from a sharpened copy when
			# the platform will read it (blur costs the platform's OCR; the PP-OCR model reads a blurred page better
			# as it is)
			_bMay_ = 0
			if StzOcrImplementationFor(pcLang) = "platform" _bMay_ = 1 ok
			_aPrep_ = StzEngineNeuralOcrPrepare(_cImg_, _cImg_ + "_prepared.bmp", 0.25, _bMay_)
			_nSkew_ = 0
			_bSharp_ = 0
			if ring_len(_aPrep_) = 4
				_nSkew_ = _aPrep_[1]
				_bSharp_ = _aPrep_[3]
				if _aPrep_[4] = 1 _cImg_ = _cImg_ + "_prepared.bmp" ok
			ok
			_aL_ = StzOcrLinesWithBoxes(_cImg_, pcLang)
			_cBy_ = $cStzOcrLinesBy
			_nPpt_ = This.ImagePixelsPerPoint(_nImg_)
			# light text on a dark band is read again by the model when the platform read the page
			_nBands_ = 0
			if _cBy_ = "platform"
				_aL_ = StzOcrWithDarkBands(_cImg_, _nPpt_, _aL_, pcLang)
				_nBands_ = $nStzOcrDarkBandsRead
			ok
			@aOcrBy + [ _i_, _cBy_, ring_len(_aL_), _nSkew_, _bSharp_, _nBands_ ]
			@aOcrImages + [ _i_, _cImg_, _nPpt_ ]
			@aOcrLines + [ _i_, _aL_ ]
			# what the page shows besides its letters (rules, bullets, shadings) and each line's stroke width
			_cBoxes_ = ""
			_nL_ = ring_len(_aL_)
			for _k_ = 1 to _nL_
				_aBx_ = _aL_[_k_][:box]
				if _k_ > 1 _cBoxes_ += ";" ok
				if ring_len(_aBx_) = 4
					_cBoxes_ += "" + _aBx_[1] + " " + _aBx_[2] + " " + _aBx_[3] + " " + _aBx_[4]
				else
					_cBoxes_ += "0 0 0 0"
				ok
			next
			_aMk_ = StzEngineNeuralOcrMarks(_cImg_, _nPpt_, _cBoxes_)
			_aStrokes_ = []
			if ring_len(_aMk_) = 2
				_nM_ = ring_len(_aMk_[1])
				for _k_ = 1 to _nM_
					_m_ = _aMk_[1][_k_]
					StzEnginePdfOcrMark(_i_, _m_[1], _m_[2], _m_[3], _m_[4], _m_[5])
				next
				_aStrokes_ = _aMk_[2]
				@aOcrMarks + [ _i_, _nM_ ]
			ok
			# a coloured stamp and a logo are drawn, not written: their lines leave the text and are kept as figures
			# (a line shaped like a logo stays text when it reads as words -- a title in two colours)
			_aFig_ = StzEngineNeuralOcrFigures(_cImg_, _nPpt_, _cBoxes_)
			_aIsFig_ = []
			for _k_ = 1 to _nL_
				_aIsFig_ + 0
			next
			if ring_len(_aFig_) = _nL_
				for _k_ = 1 to _nL_
					_cK_ = _aFig_[_k_][1]
					if _cK_ = "" or HasKey(_aL_[_k_], :band) loop ok
					if _cK_ = "logo" and _StzOcrIsMadeOfWords(_aL_[_k_][:text], pcLang) loop ok
					_aIsFig_[_k_] = 1
					_aFb_ = [ _aFig_[_k_][2] / _nPpt_, _aFig_[_k_][3] / _nPpt_, _aFig_[_k_][4] / _nPpt_, _aFig_[_k_][5] / _nPpt_ ]
					# the lines of one stamp make one figure
					_nAt_ = 0
					_nF_ = ring_len(@aOcrFigures)
					for _j_ = 1 to _nF_
						if @aOcrFigures[_j_][:page] = _i_ and @aOcrFigures[_j_][:kind] = _cK_ and @aOcrFigures[_j_][:box][1] = _aFb_[1] and
						   @aOcrFigures[_j_][:box][2] = _aFb_[2]
							_nAt_ = _j_
						ok
					next
					if _nAt_ > 0
						@aOcrFigures[_nAt_][:text] = @aOcrFigures[_nAt_][:text] + " " + _aL_[_k_][:text]
					else
						@aOcrFigures + [ :page = _i_, :kind = _cK_, :box = _aFb_, :text = This._OcrLogoText(_cImg_, _aL_[_k_], _aFig_[_k_], _k_, pcLang) ]
					ok
				next
			ok
			# a stamp's own words read better alone: each stamp is read again from its region enlarged twice, and keeps
			# the lines of that reading that read as words -- its title; its curved border comes back as nonsense or not
			# at all (the page's reading stands when nothing of it reads as words). The title is the signatory's: it goes
			# back into the text as ONE line, where its first line stands and as tall -- its lines are set in a stamp's
			# letters, sized apart by their descenders, and given as two they split into a heading and a paragraph
			_aStampL_ = []
			_nF_ = ring_len(@aOcrFigures)
			for _j_ = 1 to _nF_
				if @aOcrFigures[_j_][:page] != _i_ or @aOcrFigures[_j_][:kind] != "stamp" loop ok
				_b_ = @aOcrFigures[_j_][:box]
				_cReg_ = _cImg_ + "_stamp" + _j_ + ".bmp"
				if StzEngineNeuralOcrRegion(_cImg_, _cReg_, _b_[1] * _nPpt_, _b_[2] * _nPpt_, _b_[3] * _nPpt_, _b_[4] * _nPpt_, 2) = 1
					_aRL_ = StzOcrLinesWithBoxes(_cReg_, pcLang)
					_cT_ = _StzOcrWordsOf(_aRL_, pcLang)
					if _cT_ != ""
						@aOcrFigures[_j_][:text] = _cT_
						# the region's pixels back to the page's: the region starts at the stamp's corner, twice as large
						_nOx_ = floor(_b_[1] * _nPpt_)
						_nOy_ = floor(_b_[2] * _nPpt_)
						_aU_ = []
						_nRL_ = ring_len(_aRL_)
						for _r_ = 1 to _nRL_
							_t_ = "" + _aRL_[_r_][:text]
							if StzLen(_t_) < 2 or _StzOcrWordsNotRead(_t_, pcLang) > 0 or ring_len(_aRL_[_r_][:box]) != 4 loop ok
							_rb_ = _aRL_[_r_][:box]
							if ring_len(_aU_) = 0
								_aU_ = [ _rb_[1], _rb_[2], _rb_[3], _rb_[4], _aRL_[_r_][:tight] ]
							else
								if _rb_[1] < _aU_[1] _aU_[1] = _rb_[1] ok
								if _rb_[3] > _aU_[3] _aU_[3] = _rb_[3] ok
							ok
						next
						if ring_len(_aU_) = 5
							_aStampL_ + [ _nOx_ + _aU_[1] / 2, _nOy_ + _aU_[2] / 2, _nOx_ + _aU_[3] / 2, _nOy_ + _aU_[4] / 2, _cT_, _aU_[5] ]
						ok
					ok
				ok
			next
			# a signature or a stamp drawn across a printed line costs it a letter: the line is read again from a copy
			# without the drawn ink, and keeps the second reading when fewer of its words fail to read as words
			_aT_ = StzEngineNeuralOcrWipeDrawn(_cImg_, _cImg_ + "_wiped.bmp", _nPpt_, _cBoxes_)
			if ring_len(_aT_) = _nL_ and ring_find(_aT_, 1) > 0
				_aW_ = StzOcrLinesWithBoxes(_cImg_ + "_wiped.bmp", pcLang)
				for _k_ = 1 to _nL_
					if _aT_[_k_] = 0 or _aIsFig_[_k_] = 1 or HasKey(_aL_[_k_], :band) loop ok
					_cNew_ = _StzOcrTextAt(_aW_, _aL_[_k_][:box])
					if _cNew_ = "" or _cNew_ = _aL_[_k_][:text] loop ok
					if _StzOcrWordsNotRead(_cNew_, pcLang) < _StzOcrWordsNotRead(_aL_[_k_][:text], pcLang)
						_aBx_ = _aL_[_k_][:box]
						@aOcrReadAgain + [ :page = _i_, :box = [ _aBx_[1] / _nPpt_, _aBx_[2] / _nPpt_, _aBx_[3] / _nPpt_, _aBx_[4] / _nPpt_ ],
								   :first = _aL_[_k_][:text], :text = _cNew_ ]
						_aL_[_k_][:text] = _cNew_
					ok
				next
				@aOcrLines[ring_len(@aOcrLines)][2] = _aL_
			ok
			for _k_ = 1 to _nL_
				_aBx_ = _aL_[_k_][:box]
				if ring_len(_aBx_) = 4 and _aIsFig_[_k_] = 0
					_nSt_ = 0
					if _k_ <= ring_len(_aStrokes_) _nSt_ = _aStrokes_[_k_] ok
					# (a line on a dark band: light letters, no ink to measure)
					if HasKey(_aL_[_k_], :band) _nSt_ = 0 ok
					# (the middle of a platform line's words: an Arabic line's size is read from it)
					_nMt_ = 0
					_nMb_ = 0
					if HasKey(_aL_[_k_], :mid) and ring_len(_aL_[_k_][:mid]) = 2
						_nMt_ = _aL_[_k_][:mid][1]
						_nMb_ = _aL_[_k_][:mid][2]
					ok
					StzEnginePdfOcrAdd(_i_, _aBx_[1], _aBx_[2], _aBx_[3], _aBx_[4], _aL_[_k_][:text], _aL_[_k_][:tight], _nSt_, _nMt_, _nMb_)
				ok
			next
			# the stamp's title, read on its own (no stroke measured: the stamp's ink is not the page's print)
			_nSL_ = ring_len(_aStampL_)
			for _k_ = 1 to _nSL_
				_s_ = _aStampL_[_k_]
				StzEnginePdfOcrAdd(_i_, _s_[1], _s_[2], _s_[3], _s_[4], _s_[5], _s_[6], 0)
			next
		next
		_n_ = StzEnginePdfOpenOcr(@cPath)
		StzEnginePdfOcrClear()
		if _n_ < 0
			_cWhy_ = StzEnginePdfError()
			StzEnginePdfClose()
			stzraise("Can't re-read the PDF '" + @cPath + "' with its OCR lines: " + _cWhy_ + ".")
		ok
		@aInfo = StzEnginePdfInfo()
		@aBlocks = StzEnginePdfBlocks()
		@tText = StzEnginePdfText()
		StzEnginePdfClose()
		@cOcrLang = "" + pcLang

		def ReadOcrQ(pcLang)
			This.ReadOcr(pcLang)
			return This

	# TRUE if the last re-read laid out at least one page from recognised lines.
	def IsReadByOcr()
		return ring_len(@aOcrBy) > 0

	# Returns which implementation read each scanned page in the last re-read.
	#
	#   returns    a list of [ nPage, cImplementation, nLines, nSkew, bSharpened, nDarkBands ] per page
	#   note       the implementation is "platform" or "ppocr"; nSkew is the degrees the page was turned level by,
	#              0 when it was level; bSharpened is 1 when the page was soft and read from a sharpened copy;
	#              nDarkBands is how many dark bands holding light text the model read again (StzOcrWithDarkBands)
	def OcrPages()
		return @aOcrBy

	# Returns the stamps and logos the last re-read found on its scanned pages, drawn rather than written.
	#
	# Their lines were kept out of Blocks() and Text().
	#
	#   returns    a list of [ :page = n, :kind = "stamp" | "logo", :box = [ x0, y0, x1, y1 ] in page points, :text = what
	#              the OCR read from it ]
	#   note       a stamp is a ring of coloured ink (its lines make one figure, its box is the ring's, its text what of it
	#              reads as words when it is read again on its own, enlarged -- that text, the signatory's title, is in
	#              Blocks() too, where it stands on the page); a logo is a tall line pairing a coloured emblem with letters
	#              that do not read as words (StzEngineNeuralOcrFigures), its text its letters read again without the
	#              emblem
	def OcrFigures()
		return @aOcrFigures

	# A logo's letters, read again without its emblem: on a scanned letter the emblem read as a digit tight against
	# the letters, and the letters cut out alone read as printed at every scale tried. The cut runs from the emblem's
	# far edge to the line's (whichever side the emblem stands), enlarged twice; it keeps the lines of that reading
	# that mix no letters and digits -- a wordmark is a name, so no word list judges it. The first reading stands when
	# the logo has no emblem's extent or nothing of the second reading is kept.
	def _OcrLogoText(pcImg, paLine, paFig, pnK, pcLang)
		_cFirst_ = "" + paLine[:text]
		_b_ = paLine[:box]
		if ring_len(paFig) < 7 or ring_len(_b_) != 4 return _cFirst_ ok
		_ex0_ = paFig[6]
		_ex1_ = paFig[7]
		if _ex1_ <= _ex0_ return _cFirst_ ok
		_h_ = _b_[4] - _b_[2]
		if (_ex0_ + _ex1_) / 2 < (_b_[1] + _b_[3]) / 2
			_x0_ = _ex1_ + _h_ * 0.05
			_x1_ = _b_[3] + _h_ * 0.25
		else
			_x0_ = _b_[1] - _h_ * 0.25
			_x1_ = _ex0_ - _h_ * 0.05
		ok
		if _x1_ - _x0_ < _h_ * 0.5 return _cFirst_ ok
		_cReg_ = pcImg + "_logo" + pnK + ".bmp"
		if StzEngineNeuralOcrRegion(pcImg, _cReg_, _x0_, _b_[2] - _h_ * 0.15, _x1_, _b_[4] + _h_ * 0.15, 2) != 1 return _cFirst_ ok
		_cT_ = _StzOcrWordsOf(StzOcrLinesWithBoxes(_cReg_, pcLang), "")
		if _cT_ = "" return _cFirst_ ok
		return _cT_

	# Returns the scanned-page lines that a drawn stroke touched and that read better from a copy without the drawn ink.
	#
	# A signature or a stamp crossing a printed line is such a stroke.
	#
	#   returns    a list of [ :page = n, :box = [ x0, y0, x1, y1 ] in page points, :first = the first reading, :text = the
	#              reading kept ]
	#   note       the copy wipes coloured ink drawn mostly outside the lines (StzEngineNeuralOcrWipeDrawn); a touched line
	#              keeps the second reading only when fewer of its words fail to read as words (_StzOcrWordsNotRead)
	def OcrReadAgain()
		return @aOcrReadAgain

	# Writes an inspection page of the last re-read: each OCR page as an image beside its blocks, linked both ways.
	#
	# Moving over the image draws the box of what was read there and marks it in the list; moving over a block
	# (or, on a toggle, an OCR line) draws its box on the image (StzOcrInspectionHtml). It is OcrInspectionXT with
	# no notes.
	#
	#   pcHtml     the HTML file to write; its images go in a folder beside it, named after it with "_files"
	#   returns    the HTML file's path
	#   warning    raises when no page was read through OCR (call ReadOcr first)
	#   see        OcrInspectionXT
	def OcrInspection(pcHtml)
		return This.OcrInspectionXT(pcHtml, [])

	# Writes an inspection page of the last re-read, with notes on its blocks.
	#
	#   pcHtml     the HTML file to write
	#   paNotes    a list of [ :block = n, :mark = "=" | "x" | "-" | "+" | any, :note = a sentence, :page = p ]: n counts the
	#              blocks of Blocks() from 1; a note with :block = 0 has no block and is listed at the end of its :page
	#              ("-": a block a test expected and the read does not have)
	#   returns    the HTML file's path
	def OcrInspectionXT(pcHtml, paNotes)
		if ring_len(@aOcrImages) = 0
			stzraise("stzPdf: no page was read through OCR -- call ReadOcr(cLang) before OcrInspection()")
		ok
		_cBase_ = pcHtml
		if lower(right(_cBase_, 5)) = ".html" _cBase_ = left(_cBase_, len(_cBase_) - 5) ok
		_cDir_ = _cBase_ + "_files"
		StzMakeDir(_cDir_)
		_cRel_ = _cDir_
		_nS_ = 0
		_nC_ = len(_cDir_)
		for _k_ = 1 to _nC_
			if _cDir_[_k_] = "/" or _cDir_[_k_] = "\" _nS_ = _k_ ok
		next
		if _nS_ > 0 _cRel_ = right(_cDir_, _nC_ - _nS_) ok
		_aBlocks_ = This.Blocks()
		_aPages_ = []
		_nP_ = ring_len(@aOcrImages)
		for _i_ = 1 to _nP_
			_nPage_ = @aOcrImages[_i_][1]
			_cImg_ = @aOcrImages[_i_][2]
			_nPpt_ = @aOcrImages[_i_][3]
			_cExt_ = ".bmp"
			if lower(right(_cImg_, 4)) = ".jpg" _cExt_ = ".jpg" ok
			StzFileCopy(_cImg_, _cDir_ + "/page" + _nPage_ + _cExt_)
			# the blocks of the page, their boxes from page points to the image's pixels
			_aB_ = []
			_nB_ = ring_len(_aBlocks_)
			for _k_ = 1 to _nB_
				if _aBlocks_[_k_][:page] != _nPage_ loop ok
				_b_ = _aBlocks_[_k_][:box]
				_aN_ = This._OcrNoteOf(paNotes, _k_)
				_aB_ + [ :kind = _aBlocks_[_k_][:kind], :text = _aBlocks_[_k_][:text],
					 :box = [ _b_[1] * _nPpt_, _b_[2] * _nPpt_, _b_[3] * _nPpt_, _b_[4] * _nPpt_ ], :mark = _aN_[1], :note = _aN_[2] ]
			next
			# the stamps and logos, kept out of the text -- but a stamp's title, read on its own, is in it
			_nF_ = ring_len(@aOcrFigures)
			for _k_ = 1 to _nF_
				if @aOcrFigures[_k_][:page] != _nPage_ loop ok
				_b_ = @aOcrFigures[_k_][:box]
				_cNote_ = "drawn, not text: kept out of the blocks"
				if @aOcrFigures[_k_][:kind] = "stamp"
					for _q_ = 1 to _nB_
						if _aBlocks_[_q_][:page] = _nPage_ and _aBlocks_[_q_][:text] = @aOcrFigures[_k_][:text]
							_cNote_ = "drawn: its title, read on its own, is in the blocks; the rest kept out"
							exit
						ok
					next
				ok
				_aB_ + [ :kind = @aOcrFigures[_k_][:kind], :text = @aOcrFigures[_k_][:text],
					 :box = [ _b_[1] * _nPpt_, _b_[2] * _nPpt_, _b_[3] * _nPpt_, _b_[4] * _nPpt_ ], :mark = "", :note = _cNote_ ]
			next
			# the lines a drawn stroke touched, read again without it
			_nF_ = ring_len(@aOcrReadAgain)
			for _k_ = 1 to _nF_
				if @aOcrReadAgain[_k_][:page] != _nPage_ loop ok
				_b_ = @aOcrReadAgain[_k_][:box]
				_aB_ + [ :kind = "read again", :text = @aOcrReadAgain[_k_][:text],
					 :box = [ _b_[1] * _nPpt_, _b_[2] * _nPpt_, _b_[3] * _nPpt_, _b_[4] * _nPpt_ ], :mark = "",
					 :note = "a drawn stroke touched it; first read: " + @aOcrReadAgain[_k_][:first] ]
			next
			_nN_ = ring_len(paNotes)
			for _k_ = 1 to _nN_
				if paNotes[_k_][:block] = 0 and paNotes[_k_][:page] = _nPage_
					_aB_ + [ :kind = "", :text = paNotes[_k_][:note], :box = [], :mark = paNotes[_k_][:mark], :note = "" ]
				ok
			next
			_aL_ = []
			_nL2_ = ring_len(@aOcrLines)
			for _k_ = 1 to _nL2_
				if @aOcrLines[_k_][1] = _nPage_ _aL_ = @aOcrLines[_k_][2] ok
			next
			_aLines_ = []
			_nL_ = ring_len(_aL_)
			for _k_ = 1 to _nL_
				_aLines_ + [ :text = _aL_[_k_][:text], :box = _aL_[_k_][:box] ]
			next
			_cSum_ = ""
			_nO_ = ring_len(@aOcrBy)
			for _k_ = 1 to _nO_
				if @aOcrBy[_k_][1] = _nPage_ _cSum_ = "read by " + @aOcrBy[_k_][2] + ", " + @aOcrBy[_k_][3] + " lines" ok
			next
			_aPages_ + [ :page = _nPage_, :image = _cRel_ + "/page" + _nPage_ + _cExt_, :summary = _cSum_, :blocks = _aB_, :lines = _aLines_ ]
		next
		_cName_ = @cPath
		_nC_ = len(_cName_)
		_nS_ = 0
		for _k_ = 1 to _nC_
			if _cName_[_k_] = "/" or _cName_[_k_] = "\" _nS_ = _k_ ok
		next
		if _nS_ > 0 _cName_ = right(_cName_, _nC_ - _nS_) ok
		write(pcHtml, StzOcrInspectionHtml("OCR inspection: " + _cName_ + " (" + @cOcrLang + ")", _aPages_))
		return pcHtml

	def _OcrNoteOf(paNotes, pnBlock)
		_n_ = ring_len(paNotes)
		for _i_ = 1 to _n_
			if paNotes[_i_][:block] = pnBlock return [ "" + paNotes[_i_][:mark], "" + paNotes[_i_][:note] ] ok
		next
		return [ "", "" ]

	# Returns how many marks (rules, bullets, shadings) the last re-read found in each scanned page's pixels.
	#
	#   returns    a list of [ nPage, nMarks ] per scanned page
	def OcrMarks()
		return @aOcrMarks
