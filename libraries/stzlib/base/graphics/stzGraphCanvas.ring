#---------------------------------------------------------------------------#
#  STZGRAPHCANVAS -- a graph draws itself, and what it looks like is        #
#  COMPUTED FROM WHAT IT IS (GG2 of SOFTANZA_GRAPH_PLANE_PLAN.md).          #
#---------------------------------------------------------------------------#
#
#     oG = new stzGraph("supply")
#     oG.AddNodes([ "mine", "smelt", "chip", "car" ])
#     oG.AddEdge("mine", "smelt")   ...
#
#     oC = oG.ToCanvasQ([ :Layout = :Hierarchical,
#                         :SizeBy = :Impact,
#                         :ColorBy = :Impact ])
#     oC.ToPNG("supply.png")        # and ToSVG() with no GPU at all
#
# THE POINT, and it is the whole reason this class exists: SizeBy and
# ColorBy bind to properties the graph COMPUTES ABOUT ITSELF, not to
# attributes somebody set by hand. :Impact is "how many nodes fail if this
# one does" -- a reachability count. :Depth is the layer. :Degree is the
# edge count. A node is big because it is important, and it is important
# because of the graph's shape.
#
# That binding is what no shader graph can do. A shader graph's nodes are
# SYNTAX: an authoring UI consumed at compile time, which your program can
# never interrogate. Here the graph is a computational object, so the
# picture is a QUESTION ANSWERED about it.
#
# Two layouts, both from the GG1 tier:
#   :Hierarchical  longest-path layers, then the engine's barycentre sweep
#                  (best-keeping, so it never makes a picture worse)
#   :Force         Fruchterman-Reingold, seeded and deterministic
#                  (:Device = :CPU keeps it on the processor; from about
#                  1,500 nodes it runs on the GPU when one is there, GS3 --
#                  an equally good arrangement, the same bytes run after run
#                  on one card, but not the processor's bytes)
#
# Both come back in RAW coordinates, so this class normalises them into the
# canvas -- fitting the bounding box with a margin. Without that a caller
# gets numbers in whatever range the layout happened to produce, which is
# not a picture.
#
# It answers an stzCanvas, so it inherits BOTH output tiers free: ToSVG()
# with no device anywhere, ToPNG() through one. Same trick plots and org
# charts used in GR6.

func StzGraphCanvasQ(poGraph, paOptions)
	return new stzGraphCanvas(poGraph, paOptions)

# Named so it reads as a question about the graph. Values are computed on
# demand -- nothing is stored on the nodes, so a graph that changes gives a
# different picture without anything being invalidated by hand.
# ONE call into the engine, over the graph THAT ALREADY LIVES THERE.
#
# This function has been wrong twice, and the second version is instructive.
#
#   v1  computed everything in Ring. :Impact called PathExists for every
#       ORDERED PAIR -- quadratic work with a language boundary inside the
#       loop. 300 nodes: 2,684 ms.
#   v2  moved the algorithms into the engine but still MARSHALLED: walk the
#       edge list in Ring, map every endpoint to an index by linear search,
#       hand two arrays across. 300 nodes: 30 ms -- and at 1,000 nodes all
#       three metrics cost the same ~200 ms, which is the tell: the metric
#       was no longer the cost, the marshalling was.
#   v3  this. stzGraph is ENGINE-BACKED. The adjacency is already there, so
#       a metric over it takes the GRAPH, not a copy of the graph.
#
# The lesson is the one the house rule states: push the processing into the
# engine -- and pushing the ALGORITHM while leaving the DATA in Ring only
# moves the bottleneck.
func StzGraphMetric(poGraph, cWhich)
	_n_ = len(poGraph.NodesIds())
	if _n_ = 0
		return []
	ok

	switch StzLower("" + cWhich)
	on "impact"    return _StzGraphAllMetric(poGraph, :Impact, _n_)
	on "depth"     return _StzGraphAllMetric(poGraph, :Depth, _n_)
	on "degree"    return _StzGraphAllMetric(poGraph, :Degree, _n_)
	on "indegree"  return _StzGraphAllMetric(poGraph, :InDegree, _n_)
	on "outdegree" return _StzGraphAllMetric(poGraph, :OutDegree, _n_)
	other
		StzRaise("stzGraphCanvas: I do not compute '" + cWhich + "'. " +
			"Use :Impact, :Depth, :Degree, :InDegree or :OutDegree.")
	off

# The engine returns [ [name, value], ... ] in NODE ORDER, the shape every
# whole-graph metric in stz_graph already uses. Only the values are wanted
# here; the names are the graph's own and already known.
func _StzGraphAllMetric(poGraph, cWhich, nCount)
	if NOT poGraph.HasEngine()
		StzRaise("stzGraphCanvas: this graph is not engine-backed, so its " +
			"metrics cannot be computed. The engine is where the work " +
			"belongs -- Ring is the face, not the tier that computes.")
	ok
	_h_ = poGraph.EngineHandle()

	switch StzLower("" + cWhich)
	on "impact"    _r_ = StzEngineGraphImpactAll(_h_)
	on "depth"     _r_ = StzEngineGraphLayersAll(_h_)
	on "degree"    _r_ = StzEngineGraphDegreeAll(_h_)
	on "indegree"  _r_ = StzEngineGraphInDegreeAll(_h_)
	on "outdegree" _r_ = StzEngineGraphOutDegreeAll(_h_)
	off

	if len(_r_) = 0
		if StzLower("" + cWhich) = "impact"
			StzRaise("stzGraphCanvas: :Impact is exact transitive " +
				"reachability and its bitset is O(n^2/8) -- refused above " +
				"20,000 nodes. Use :Degree or :Depth on a graph that large.")
		ok
		# :Depth is longest-path layering, a propagation to a fixed point.
		# On a CYCLE there is no fixed point -- every node is deeper than
		# itself -- so the engine refuses rather than handing back the
		# state its pass cap happened to stop at. Measured before the
		# refusal existed: a 6-node cycle answered [42,37,38,39,40,41].
		if StzLower("" + cWhich) = "depth"
			StzRaise("stzGraphCanvas: :Depth is longest-path layering, and " +
				"this graph has a CYCLE -- a node cannot be deeper than " +
				"itself, so no layering exists. Break the cycle, or bind " +
				":Degree or :Impact, which are defined on cyclic graphs.")
		ok
		StzRaise("stzGraphCanvas: the engine refused " + cWhich + ".")
	ok

	_o_ = []
	for _i_ = 1 to len(_r_)
		_o_ + _r_[_i_][2]
	next
	return _o_

# ---- layout inputs ------------------------------------------------------
#
# The LAYOUTS still take arrays, and that is legitimate: a sweep needs an
# order and layer starts, which are properties of the drawing rather than of
# the graph, so there is nothing resident to point at. What is NOT legitimate
# is paying O(n*e) to build them -- the id->index map is a HASHLIST lookup,
# not a linear scan through every node for every endpoint.

func _StzGraphEdgeArrays(poGraph, paIds)
	_n_ = len(paIds)
	_map_ = []
	for _i_ = 1 to _n_
		_map_ + [ "" + paIds[_i_], _i_ ]
	next
	_aE_ = poGraph.Edges()
	_ne_ = len(_aE_)
	_u_ = []  _v_ = []
	for _e_ = 1 to _ne_
		_a_ = _map_[ "" + _aE_[_e_][:from] ]
		_b_ = _map_[ "" + _aE_[_e_][:to] ]
		if isNumber(_a_) and isNumber(_b_) and _a_ > 0 and _b_ > 0
			_u_ + (_a_ - 1)
			_v_ + (_b_ - 1)
		ok
	next
	return [ _u_, _v_ ]

# CSR keyed by the FIRST array: _StzCsr(from, to, n) indexes, for each
# `from`, the `to`s that leave it. Swap the arguments for the other
# direction -- one builder, not two.
func _StzCsr(paFrom, paTo, n)
	_cnt_ = []
	for _i_ = 1 to n  _cnt_ + 0  next
	_ne_ = len(paFrom)
	for _e_ = 1 to _ne_  _cnt_[paFrom[_e_] + 1]++  next
	_off_ = []  _acc_ = 0
	for _i_ = 1 to n  _off_ + _acc_  _acc_ += _cnt_[_i_]  next
	_off_ + _acc_
	_src_ = []
	for _i_ = 1 to _acc_  _src_ + 0  next
	_fill_ = []
	for _i_ = 1 to n  _fill_ + 0  next
	for _e_ = 1 to _ne_
		_f_ = paFrom[_e_]
		_src_[_off_[_f_ + 1] + _fill_[_f_ + 1] + 1] = paTo[_e_]
		_fill_[_f_ + 1]++
	next
	return [ _off_, _src_ ]

# Draws a graph so that what each node looks like is computed from the graph's own shape, its impact, depth or degree.
#
# SizeBy and ColorBy bind to properties the graph computes about itself, not to attributes set by
# hand: :Impact is how many nodes fail downstream if this one does, :Depth is the layer, :Degree the
# edge count. A node is big because it is important, and it is important because of the graph's
# shape. Layouts are hierarchical (longest-path layers with a crossing-reducing sweep, the default),
# force, ring, modes, sequence and mesh, and the raw coordinates are fitted into the canvas with a
# margin. ToCanvas answers a stzCanvas, so ToSVG works with no device and ToPNG goes through the
# graphics device without opening a window. The metrics are computed in the engine.
#
#   receiver   oG = new stzGraph("supply") oG.AddNodes([ "mine", "smelt", "chip", "car", "wheel" ])
#              oG.AddEdge("mine", "smelt") oG.AddEdge("smelt", "chip") oG.AddEdge("chip", "car")
#              oG.AddEdge("wheel", "car") oG.AddEdge("smelt", "wheel") o1 = new stzGraphCanvas(oG, [
#              :SizeBy = :Impact, :ColorBy = :Impact, :Width = 400, :Height = 300 ])
#   example    ? @@( o1.MetricValues(:Impact) )
#              #--> [ 4, 3, 1, 0, 1 ]
#              ? @@( o1.MetricValues(:Depth) )
#              #--> [ 0, 1, 2, 3, 2 ]
#              ? o1.LayerCount()
#              #--> 4
#              ? o1.Width()
#              #--> 400
#              ? @@( o1.Positions()[1] )
#              #--> [ "mine", 200, 70 ]
#              ? left(o1.ToSVG(), 4)
#              #--> <svg
#              o1.SetSize(200, 150)
#              ? o1.Height()
#              #--> 150
#   see        stzGraph, stzCanvas, stzDiagram
class stzGraphCanvas from stzObject

	# the MODE each node landed in, and how many modes exist -- a property
	# of the graph, refilled by the modes layout
	@aModeOf = []
	@nModeCount = 0

	@oGraph = ""
	@aOpt = []
	@nW = 1000
	@nH = 620
	@aX = []
	@aY = []
	@aIds = []
	@aSize = []
	@aColor = []
	@aIdMap = []

	# What the layout KNEW before _Normalise stretched it to the canvas:
	# the raw coordinate span, the layer count, and whether x is unit-true
	# (engine slot units, 1.0 = one minimum separation) or ordinal. A face
	# doing NATURAL sizing needs these to derive the picture's size from
	# the content -- without them it can only stretch, and stretching is
	# how a 1-unit minimum gap became 2px in a crowded rank.
	@nRawSpanX = 0
	@nRawSpanY = 0
	@nLayerCount = 1
	@bUnitX = 0

	# [ [ fromId, toId, [ [x,y], ... ] ], ... ] -- the route a long edge
	# takes through the ranks it crosses, in the same coordinate space as
	# Positions(). Empty for a graph whose edges are all rank-adjacent.
	@aBendOf = []
	@aDumEdge = []
	@nRealCount = 0

	# The layout's own x per node, kept before _Normalise rewrites it into
	# canvas pixels -- the space a pin lives in, and the one a cursor
	# position must be translated back into for a drag to become a pin.
	@aXRaw = []

	# The crossing count of the FINAL order -- after the engine sweep AND
	# after cluster compaction, because that is the order that is drawn.
	# A structure fact the graph tier answers so a face (or a guard) can
	# ask "does this picture contain only the crossings the graph
	# requires?" without rebuilding CSR arrays by hand. -1 = no
	# hierarchical layout has run.
	@nLayoutCrossings = -1

	# Lays a graph out and works out the size and colour of every node from the graph's own shape.
	#
	#   poGraph     the stzGraph to draw
	#   paOptions   a hash list, such as :Layout = :Hierarchical (also :Force, :Ring, :Modes,
	#               :Sequence, :Mesh), :SizeBy and :ColorBy = :Impact, :Depth, :Degree, :InDegree or
	#               :OutDegree, :Width, :Height, :Background, :EdgeColor, :Font, :LabelSize and
	#               :LabelColor
	#   returns     nothing; the layout is computed when the object is built
	#   note        the size defaults to 1000 by 620 and both metrics to :Degree; nodes are circles,
	#               edges are straight lines, and labels are drawn only when a :Font is given
	#   warning     a value that is not a graph raises error stzGraphCanvas: give me an stzGraph; a
	#               graph with no node raises error stzGraphCanvas: that graph has no nodes to draw;
	#               binding :Depth on a graph with a cycle raises an error saying a node cannot be
	#               deeper than itself
	#   see         Positions, ToCanvas, SetSize
	def init(poGraph, paOptions)
		if NOT isObject(poGraph)
			StzRaise("stzGraphCanvas: give me an stzGraph.")
		ok
		@oGraph = poGraph
		@aOpt = paOptions
		if NOT isList(@aOpt)  @aOpt = []  ok
		@aIds = poGraph.NodesIds()
		@aIdMap = []
		for _i_ = 1 to len(@aIds)
			@aIdMap + [ "" + @aIds[_i_], _i_ ]
		next
		if len(@aIds) = 0
			StzRaise("stzGraphCanvas: that graph has no nodes to draw.")
		ok

		# :Width and :Height are OPTIONS like every other. They were not
		# read here, so a caller passing them got the 1000x620 default and
		# a layout that did not fit whatever it was drawing into -- an
		# options list that silently ignores two of its keys, which is the
		# port-knob trap: what the caller SENDS and what the face READS
		# have to be the same list.
		_w_ = This._Opt(:Width, 0)
		_h_ = This._Opt(:Height, 0)
		if isNumber(_w_) and _w_ >= 1  @nW = _w_  ok
		if isNumber(_h_) and _h_ >= 1  @nH = _h_  ok

		This._Compute()

	# Returns the width of the drawing, in pixels.
	#
	#   returns    a number, 1000 unless :Width or SetSize gave another
	#   see        Height, SetSize
	def Width()
		return @nW
	# Returns the height of the drawing, in pixels.
	#
	#   returns    a number, 620 unless :Height or SetSize gave another
	#   see        Width, SetSize
	def Height()
		return @nH

	# Returns the route each long edge takes through the ranks it crosses, in the same space as Positions.
	#
	#   returns    a list of [ from, to, [ [ x, y ], ... ] ]; [ ] when every edge joins neighbouring
	#              ranks
	#   note       an edge a to d over three ranks is one route with two bend points
	#   see        Positions
	#@ aka  The bend points of every edge that spans more than one rank, in the SAME normalised space as Positions() -- so a face transforms both with one rule and cannot place an edge in a different frame from the nodes it joins.
	def EdgeRoutes()
		return @aBendOf

	# Returns how wide the layout was before it was fitted to the canvas.
	#
	#   returns    a number in layout units; 1 for one minimum separation
	#   see        RawSpanY, IsUnitX
	def RawSpanX()
		return @nRawSpanX
	# Returns how tall the layout was before it was fitted to the canvas.
	#
	#   returns    a number in layout units
	#   see        RawSpanX, LayerCount
	def RawSpanY()
		return @nRawSpanY
	# Returns how many layers, ranks from top to bottom, the layout has.
	#
	#   returns    a number; 1 for the layouts that have no layers
	#   note       the chain mine, smelt, chip, car has 4
	#   see        RawSpanY, Positions
	def LayerCount()
		return @nLayerCount
	# a node's signed demand in slot units, zero where none was sent
	def _DemandOf(paXtra, nId)
		if NOT isList(paXtra) or nId < 1 or nId > len(paXtra)  return 0  ok
		if NOT isNumber(paXtra[nId])  return 0  ok
		return paXtra[nId]

	# TRUE if the horizontal positions of the layout are in true slot units, not ordinal.
	#
	#   returns    TRUE or FALSE, as 1 or 0
	#   note       it is 1 for the hierarchical layout and 0 for the modes, sequence, mesh and ring
	#              layouts
	#   see        RawSpanX, RawPositions
	def IsUnitX()
		return @bUnitX
	# Returns how many edge crossings the drawn order contains.
	#
	#   returns    a number; -1 when no hierarchical layout has run, as with the force layout
	#   note       the count is of the order that is drawn, after the sweep and after clusters are
	#              compacted
	#   see        LayerCount
	def LayoutCrossings()
		return @nLayoutCrossings

	# Changes the size of the drawing and lays the graph out again for it.
	#
	#   pnW        the new width in pixels, at least 1
	#   pnH        the new height in pixels, at least 1
	#   returns    nothing; the layout is recomputed. SetSizeQ returns the object for chaining
	#   note       a window reports 0x0 while minimised, so skip that frame rather than call it
	#   warning    a size below 1, such as 0 by 5, raises error stzGraphCanvas.SetSize: refused ...
	#              a drawing needs area; a value that is not a number raises error
	#              stzGraphCanvas.SetSize: give a width and a height
	#   see        Width, Height
	#@ aka  Validate HERE. Passing 0 used to be accepted and then surfaced much later as "stzCanvas refused a 0x0 canvas" from inside ToCanvas -- an error naming a class the caller never touched, pointing away from the line responsible. A window reports 0x0 while mapping and while minimised, so this is an ordinary input, not an exotic one.
	def SetSize(pnW, pnH)
		if NOT (isNumber(pnW) and isNumber(pnH))
			StzRaise("stzGraphCanvas.SetSize: give a width and a height.")
		ok
		if pnW < 1 or pnH < 1
			StzRaise("stzGraphCanvas.SetSize: refused " + pnW + "x" + pnH +
				" -- a drawing needs area. A window reports 0x0 while it " +
				"is minimised; skip the frame rather than lay out into it.")
		ok
		@nW = pnW
		@nH = pnH
		This._Compute()

	def SetSizeQ(pnW, pnH)
		This.SetSize(pnW, pnH)
		return This

	# Returns a property the graph computes about itself, one number per node, in node order.
	#
	#   cWhich     the property, one of :Impact, :Depth, :Degree, :InDegree or :OutDegree, in any
	#              letter case
	#   returns    a list of numbers: :Impact counts the nodes that fail downstream, :Depth the
	#              layer, :Degree the edges in or out, :InDegree and :OutDegree each side
	#   note       for the chain mine, smelt, chip, car with a wheel branch, mine has an impact of 4
	#   warning    any other name, such as betweenness, raises error stzGraphCanvas: I do not
	#              compute ...; :Depth on a cyclic graph raises an error, since no layering exists
	#   see        Positions, init
	#@ aka  The computed values behind the picture, so a caller can ASSERT on them instead of squinting at pixels.
	def MetricValues(cWhich)
		return StzGraphMetric(@oGraph, cWhich)

	# Returns where every node sits on the canvas.
	#
	#   returns    a list of [ id, x, y ] in node order, in pixels
	#   note       positions are fitted into the canvas with a margin, so they change with SetSize
	#   see        RawPositions, EdgeRoutes
	def Positions()
		_a_ = []
		_n_ = len(@aIds)
		for _i_ = 1 to _n_
			_a_ + [ @aIds[_i_], @aX[_i_], @aY[_i_] ]
		next
		return _a_

	# Returns the horizontal position each node had in the layout before it was fitted to the canvas.
	#
	#   returns    a list of [ id, x ] in node order
	#   note       for the hierarchical layout this is the space a pin lives in
	#   see        Positions, IsUnitX
	#@ aka  The layout's OWN coordinates, before the fit to the canvas -- the space a pin is expressed in, and therefore the space a cursor position has to be translated back into.
	def RawPositions()
		_a_ = []
		_n_ = len(@aIds)
		for _i_ = 1 to _n_
			_rv_ = 0
			if _i_ <= len(@aXRaw)  _rv_ = @aXRaw[_i_]  ok
			_a_ + [ @aIds[_i_], _rv_ ]
		next
		return _a_

	# Builds a stzCanvas of the picture, edges first, then nodes sized and coloured by their metrics, then labels.
	#
	#   returns    a stzCanvas
	#   note       labels need a :Font option; the colours run from green for a low value to red for
	#              a high one; ToCanvasQ is the same call
	#   see        ToSVG, ToPNG
	#@ aka  -- the two tiers, inherited by handing back an stzCanvas --------------
	def ToCanvas()
		_oC_ = new stzCanvas(@nW, @nH)
		_oC_.SetBackground(This._Opt(:Background, "#0B1020"))

		# edges first, so nodes sit on top of them
		_aE_ = @oGraph.Edges()
		_ne_ = len(_aE_)
		for _e_ = 1 to _ne_
			_u_ = This._IndexOf(_aE_[_e_][:from])
			_v_ = This._IndexOf(_aE_[_e_][:to])
			if _u_ > 0 and _v_ > 0
				_oC_.AddLineQ(@aX[_u_], @aY[_u_], @aX[_v_], @aY[_v_]).
					Stroke(This._Opt(:EdgeColor, "#43558A"), 1)
			ok
		next

		_n_ = len(@aIds)
		for _i_ = 1 to _n_
			_oC_.AddCircleQ(@aX[_i_], @aY[_i_], @aSize[_i_]).
				StrokeQ("#0B1020", 2).Fill(@aColor[_i_])
		next

		# labels are optional: they need a font, and a caller without one
		# still gets the picture
		_oF_ = This._Opt(:Font, "")
		if isObject(_oF_)
			_nS_ = This._Opt(:LabelSize, 13)
			for _i_ = 1 to _n_
				_w_ = _oF_.WidthOf("" + @aIds[_i_], _nS_)
				_oC_.AddTextQ("" + @aIds[_i_],
					@aX[_i_] - _w_ / 2,
					@aY[_i_] + @aSize[_i_] + _nS_ + 4).
					SetFontQ(_oF_, _nS_).Color(This._Opt(:LabelColor, "#9FB0D8"))
			next
		ok
		return _oC_

	def ToCanvasQ()
		return This.ToCanvas()

	# Returns the picture as SVG text; no graphics device is needed.
	#
	#   returns    a text starting with <svg
	#   see        ToCanvas, ToPNG
	def ToSVG()
		_o_ = This.ToCanvas()
		return _o_.ToSVG()

	# Draws the picture on the graphics device and writes it to a PNG file.
	#
	#   pcPath     the path of the file to write
	#   returns    the PNG bytes as text; empty when no graphics device is available
	#   note       it needs a device but opens no window, and the temporary canvas is freed; do not
	#              print the answer, it is binary
	#   see        ToSVG, ToCanvas
	def ToPNG(pcPath)
		_o_ = This.ToCanvas()
		_c_ = _o_.ToPNG(pcPath)
		_o_.Free()   # the transient canvas's scene, and its GPU target, go with it
		return _c_

	#-- internals ----------------------------------------------------------

	def _Opt(cKey, xDefault)
		_n_ = len(@aOpt)
		for _i_ = 1 to _n_
			if isList(@aOpt[_i_]) and len(@aOpt[_i_]) = 2
				if StzLower("" + @aOpt[_i_][1]) = StzLower("" + cKey)
					return @aOpt[_i_][2]
				ok
			ok
		next
		return xDefault

	# O(1). It was a linear scan over every node, called twice per edge --
	# O(n*e), which on a 1,000-node chain was most of the frame and looked
	# like the metric's fault.
	def _IndexOf(cId)
		_v_ = @aIdMap[ "" + cId ]
		if isNumber(_v_)
			return _v_
		ok
		return 0

	def _Compute()
		_n_ = len(@aIds)
		_cLay_ = StzLower("" + This._Opt(:Layout, :Hierarchical))

		if _cLay_ = "force"
			This._LayoutForce()
		but _cLay_ = "ring" or _cLay_ = "circular"
			This._LayoutRing()
		but _cLay_ = "modes"
			This._LayoutModes()
		but _cLay_ = "sequence"
			This._LayoutSequence()
		but _cLay_ = "mesh"
			This._LayoutMesh()
		else
			This._LayoutHierarchical()
		ok
		This._Normalise()
		This._ExtractRoutes()

		# SIZE and COLOUR come from a COMPUTED property, which is the whole
		# claim of this class. Both default to :Degree so a caller who names
		# neither still gets a picture that MEANS something.
		_aS_ = StzGraphMetric(@oGraph, This._Opt(:SizeBy, :Degree))
		_aC_ = StzGraphMetric(@oGraph, This._Opt(:ColorBy, :Degree))

		_sMin_ = This._Opt(:MinRadius, 7)
		_sMax_ = This._Opt(:MaxRadius, 26)

		# FIT THE RADII TO THE ROOM THERE ACTUALLY IS. A node's size comes
		# from the metric, but the space between layers comes from the
		# canvas -- and nothing was reconciling the two, so a tall metric on
		# a short canvas drew a node straight through the label beneath it
		# and into the next layer. Found by looking at the picture; the
		# numbers were all correct.
		_gap_ = This._RowGap()
		if _gap_ > 0
			_need_ = 2 * _sMax_ + This._Opt(:LabelSize, 13) + 8
			if _need_ > _gap_
				_k_ = _gap_ / _need_
				_sMax_ = _sMax_ * _k_
				_sMin_ = _sMin_ * _k_
				if _sMin_ < 2  _sMin_ = 2  ok
				if _sMax_ < _sMin_ + 1  _sMax_ = _sMin_ + 1  ok
			ok
		ok
		@aSize = _StzScaleList(_aS_, _sMin_, _sMax_)

		# hue runs green (low) -> red (high): the convention every risk
		# picture already uses, so the reader needs no legend to start
		_h0_ = This._Opt(:HueLow, 140)
		_h1_ = This._Opt(:HueHigh, 0)
		_aH_ = _StzScaleList(_aC_, _h0_, _h1_)
		@aColor = []
		for _i_ = 1 to _n_
			@aColor + StzColorFromHSL(_aH_[_i_], 62, 55)
		next

	# The tightest vertical gap between two rows that actually hold nodes.
	# Returns 0 when there is only one row, or for a free-form layout where
	# rows are not a meaningful idea.
	def _RowGap()
		_n_ = len(@aY)
		if _n_ < 2  return 0  ok
		_ys_ = []
		for _i_ = 1 to _n_
			_seen_ = 0
			for _k_ = 1 to len(_ys_)
				if fabs(_ys_[_k_] - @aY[_i_]) < 0.5  _seen_ = 1  exit  ok
			next
			if NOT _seen_  _ys_ + @aY[_i_]  ok
		next
		if len(_ys_) < 2  return 0  ok
		_ys_ = ring_sort(_ys_)
		_g_ = _ys_[2] - _ys_[1]
		for _k_ = 3 to len(_ys_)
			if _ys_[_k_] - _ys_[_k_-1] < _g_  _g_ = _ys_[_k_] - _ys_[_k_-1]  ok
		next
		return _g_

	#-- MODES: what a state machine actually is -----------------------------
	#
	# The Principal, on the third try: "a state machine is not a life cycle.
	# Understand its use case in the real world, where it fits dynamic flows
	# that are NOT deterministic, since events and change of state are what
	# determine their flow."
	#
	# The sources agree, and one says it outright -- Lucid's UML tutorial: a
	# state diagram is "not necessarily the best tool for capturing an
	# overall progression of events". A tree drew a progression. A ring drew
	# a space with a centre. A lifecycle drew a progression again, sideways.
	# All three answered "what happens NEXT", and a state machine has no
	# next: it sits in a state and waits, and what happens is whatever event
	# arrives.
	#
	# So what CAN a picture honestly order? Exactly one thing, and it is a
	# fact about the graph rather than a taste:
	#
	#   INSIDE a set of mutually reachable states there is NO order. You can
	#   go Closed -> Open -> Closed all day; which one you are in is decided
	#   at runtime, by events. Drawing those as a sequence is a lie, and it
	#   is the lie every one of my templates told.
	#
	#   BETWEEN such sets the order is REAL and IRREVERSIBLE. Once a door is
	#   demolished it is never closed again. That is the condensation of the
	#   graph by its strongly connected components -- a DAG by construction,
	#   and the only thing in a state machine that has earned a rank.
	#
	# A MODE is therefore a strongly connected component: a region the
	# machine lives in, whose states are peers. The picture ranks the MODES
	# and leaves the states inside each one unordered. That is also Harel's
	# answer arriving from the other side -- the practitioners' summary of
	# statecharts is that nesting lets a group of states share their event
	# handling, and a mode is exactly such a group, DISCOVERED rather than
	# declared.
	#
	# Tarjan, iteratively: a machine deep enough to matter is deep enough to
	# blow a recursive stack.
	def _LayoutModes()
		@nLayoutCrossings = 0
		_n_ = len(@aIds)
		if _n_ = 0  return  ok

		_aAdj_ = []
		for _i_ = 1 to _n_  _aAdj_ + []  next
		_aE2_ = @oGraph.Edges()
		_nE2_ = len(_aE2_)
		for _iE2_ = 1 to _nE2_
			_e_ = _aE2_[_iE2_]
			_u_ = This._IndexOf(_e_[:from])
			_v_ = This._IndexOf(_e_[:to])
			if _u_ < 1 or _v_ < 1 or _u_ = _v_  loop  ok
			_aAdj_[_u_] + _v_
		next

		_aComp_ = This._Sccs(_aAdj_, _n_)
		_nC_ = 0
		for _i_ = 1 to _n_
			if _aComp_[_i_] > _nC_  _nC_ = _aComp_[_i_]  ok
		next
		@aModeOf = _aComp_
		@nModeCount = _nC_

		# THE CONDENSATION, RANKED: an edge between two modes is a one-way
		# door, so a longest path over the quotient is honest where a
		# longest path over the states was not
		_aCE_ = []
		for _i_ = 1 to _n_
			_aV25_ = _aAdj_[_i_]
			_nV25_ = len(_aV25_)
			for _iV25_ = 1 to _nV25_
				_v_ = _aV25_[_iV25_]
				if _aComp_[_i_] != _aComp_[_v_]
					_aCE_ + [ _aComp_[_i_], _aComp_[_v_] ]
				ok
			next
		next
		_aCLay_ = []
		for _k_ = 1 to _nC_  _aCLay_ + 0  next
		for _pass_ = 1 to _nC_
			_bMoved_ = 0
			_aCe24_ = _aCE_
			_nCe24_ = len(_aCe24_)
			for _iCe24_ = 1 to _nCe24_
				_ce_ = _aCe24_[_iCe24_]
				if _aCLay_[_ce_[2]] < _aCLay_[_ce_[1]] + 1
					_aCLay_[_ce_[2]] = _aCLay_[_ce_[1]] + 1
					_bMoved_ = 1
				ok
			next
			if NOT _bMoved_  exit  ok
		next

		# PLACEMENT. The rank axis carries the irreversible progression;
		# across it, a mode's states are peers -- side by side, in
		# declaration order, because no other order is defensible.
		_aMembers_ = []
		for _k_ = 1 to _nC_  _aMembers_ + []  next
		for _i_ = 1 to _n_  _aMembers_[ _aComp_[_i_] ] + _i_  next

		_nMaxL_ = 0
		for _k_ = 1 to _nC_
			if _aCLay_[_k_] > _nMaxL_  _nMaxL_ = _aCLay_[_k_]  ok
		next
		_aRankW_ = []
		for _L_ = 0 to _nMaxL_  _aRankW_ + 0  next
		for _k_ = 1 to _nC_
			_aRankW_[ _aCLay_[_k_] + 1 ] += len(_aMembers_[_k_])
		next

		@aX = []  @aY = []
		for _i_ = 1 to _n_  @aX + 0  @aY + 0  next
		_aUsed_ = []
		for _L_ = 0 to _nMaxL_  _aUsed_ + 0  next
		for _k_ = 1 to _nC_
			_L_ = _aCLay_[_k_]
			_w_ = _aRankW_[_L_ + 1]
			_at_ = _aUsed_[_L_ + 1]
			_m_ = len(_aMembers_[_k_])
			for _j_ = 1 to _m_
				_i_ = _aMembers_[_k_][_j_]
				@aX[_i_] = (_at_ + _j_ - 0.5) / max([ _w_, 1 ]) - 0.5
				@aY[_i_] = _L_
			next
			_aUsed_[_L_ + 1] = _at_ + _m_
		next

		# ...AND ALIGNMENT IS THE LAST WORD HERE TOO. The modes layout
		# placed every rank on its own even spread and stopped, so the
		# ONE law the layered tier learned first was missing: a lone
		# state whose only neighbour sits in another mode belongs on
		# that neighbour's column. An entry mark centred over a whole
		# region, with a jog across to the single state it enters,
		# states a relationship to the region that the graph does not
		# contain -- it enters ONE state.
		#
		# All or nothing, and only when the column is free: a partial
		# slide manufactures the near-miss this library forbids by name.
		for _k_ = 1 to _nC_
			if len(_aMembers_[_k_]) != 1  loop  ok
			_i_ = _aMembers_[_k_][1]
			_aNb_ = []
			_aV23_ = _aAdj_[_i_]
			_nV23_ = len(_aV23_)
			for _iV23_ = 1 to _nV23_
				_v_ = _aV23_[_iV23_]
				if _aComp_[_v_] != _k_  _aNb_ + _v_  ok
			next
			for _j_ = 1 to _n_
				if _aComp_[_j_] = _k_  loop  ok
				_aW22_ = _aAdj_[_j_]
				_nW22_ = len(_aW22_)
				for _iW22_ = 1 to _nW22_
					_w_ = _aW22_[_iW22_]
					if _w_ = _i_  _aNb_ + _j_  ok
				next
			next
			if len(_aNb_) != 1  loop  ok
			_tgt_ = @aX[ _aNb_[1] ]
			# free? nothing else on this node's own rank may be there
			_bFree_ = 1
			for _j_ = 1 to _n_
				if _j_ = _i_  loop  ok
				if fabs(@aY[_j_] - @aY[_i_]) > 0.01  loop  ok
				if fabs(@aX[_j_] - _tgt_) < 0.9 / max([ _n_, 1 ])
					_bFree_ = 0
					exit
				ok
			next
			if _bFree_  @aX[_i_] = _tgt_  ok
		next

		@nLayerCount = _nMaxL_ + 1
		@aBendOf = []
		@nRealCount = _n_
		@aDumEdge = []

	# The strongly connected components, Tarjan, iteratively. Answers one
	# component index per node, numbered from 1 in declaration order so a
	# region's name is deterministic.
	def _Sccs(paAdj, pnN)
		_idx_ = []  _low_ = []  _onS_ = []  _comp_ = []
		for _i_ = 1 to pnN  _idx_ + 0  _low_ + 0  _onS_ + 0  _comp_ + 0  next
		_nNext_ = 1
		_nComp_ = 0
		_aS_ = []
		for _root_ = 1 to pnN
			if _idx_[_root_] != 0  loop  ok
			_aW_ = [ [ _root_, 1 ] ]
			_idx_[_root_] = _nNext_
			_low_[_root_] = _nNext_
			_nNext_++
			_aS_ + _root_
			_onS_[_root_] = 1
			while len(_aW_) > 0
				_top_ = _aW_[ len(_aW_) ]
				_u_ = _top_[1]
				_ci_ = _top_[2]
				if _ci_ <= len(paAdj[_u_])
					_aW_[ len(_aW_) ][2] = _ci_ + 1
					_v_ = paAdj[_u_][_ci_]
					if _idx_[_v_] = 0
						_idx_[_v_] = _nNext_
						_low_[_v_] = _nNext_
						_nNext_++
						_aS_ + _v_
						_onS_[_v_] = 1
						_aW_ + [ _v_, 1 ]
					but _onS_[_v_]
						if _idx_[_v_] < _low_[_u_]  _low_[_u_] = _idx_[_v_]  ok
					ok
					loop
				ok
				_aNew_ = []
				for _q_ = 1 to len(_aW_) - 1  _aNew_ + _aW_[_q_]  next
				_aW_ = _aNew_
				if len(_aW_) > 0
					_par_ = _aW_[ len(_aW_) ][1]
					if _low_[_u_] < _low_[_par_]  _low_[_par_] = _low_[_u_]  ok
				ok
				if _low_[_u_] = _idx_[_u_]
					_nComp_++
					while len(_aS_) > 0
						_w_ = _aS_[ len(_aS_) ]
						_aNew2_ = []
						for _q_ = 1 to len(_aS_) - 1  _aNew2_ + _aS_[_q_]  next
						_aS_ = _aNew2_
						_onS_[_w_] = 0
						_comp_[_w_] = _nComp_
						if _w_ = _u_  exit  ok
					end
				ok
			end
		next
		_aMap_ = []
		for _k_ = 1 to _nComp_  _aMap_ + 0  next
		_nSeen_ = 0
		for _i_ = 1 to pnN
			if _aMap_[ _comp_[_i_] ] = 0
				_nSeen_++
				_aMap_[ _comp_[_i_] ] = _nSeen_
			ok
		next
		for _i_ = 1 to pnN  _comp_[_i_] = _aMap_[ _comp_[_i_] ]  next
		return _comp_

	# Returns the mode each node landed in, for the modes layout.
	#
	#   returns    a list of mode numbers in node order; [ ] for the other layouts
	#   note       a mode of two or more states is drawn as a region by the face
	#   see        ModeCount
	#@ aka  Which mode each node landed in, and how many there are -- read by the face, which turns a mode of two or more states into a drawn REGION.
	def ModeOf()
		return @aModeOf

	# Returns how many modes the modes layout found.
	#
	#   returns    a number; 0 for the other layouts
	#   note       on the five-node supply chain with a branch the modes layout gave five modes of
	#              one node each
	#   see        ModeOf
	def ModeCount()
		return @nModeCount

	#-- THE RING: a space with states around its border ---------------------
	#
	# The Principal's correction, and it is the deep one: A STATE MACHINE IS
	# NOT A TREE. Layered layout answers "what flows into what" -- it is
	# built for a DAG and it reads a cycle as a defect to be oriented away.
	# A statechart has no flow direction: its states are PEERS, and its
	# edges are EVENTS fired between them. Graphviz says the same thing by
	# shipping two engines: `dot` for hierarchies, `circo`/`neato` for
	# everything cyclic. Drawing a machine with `dot`'s model was the fault
	# under every mark he made -- the knot of channels, the scrambling, the
	# arbitrary up-down of states that have no up or down.
	#
	# His metaphor is the template: A SPACE, with the states as cells
	# sitting around its BORDER, and the ones that need it in the MIDDLE.
	# So:
	#
	#   THE BORDER   states on a circle, every one a peer of every other,
	#                and no state above another because none is
	#   THE MIDDLE   a HUB -- a state most of the others talk to -- moves
	#                inside, where its edges become short radials instead
	#                of long chords sawing the space in half
	#   THE ORDER    neighbours on the ring are states that talk, so an
	#                event is a SHORT chord; found by traversal (which
	#                follows the machine's own sequences) and improved by
	#                adjacent swaps against a real crossing count
	#   THE ENTRY    the initial pseudostate opens the ring at the top,
	#                where every convention puts it, and reading runs
	#                clockwise from there
	#
	# Crossings are counted, not hoped for: two chords (a,b) and (c,d)
	# cross iff exactly one of c,d lies strictly between a and b around
	# the ring. That is the whole geometry of a circular layout, and it
	# makes the improvement pass an honest hill-climb rather than a shuffle.
	# A SEQUENCE IS ONE ROW, AND THAT IS THE WHOLE LAYOUT.
	#
	# This is the mode the graph plane's plan attached its sharpest KILL
	# criterion to: a sequence diagram's y-axis is TIME and its x-axis is
	# participants, which is a schedule and not a graph layout. If it
	# could not express as a MODE over the one renderer it would be a
	# second renderer wearing a profile's clothes, and the plan said to
	# say so.
	#
	# It expresses, and the reason is that the two axes are NOT
	# symmetrical. Only ONE of them belongs to the nodes: participants
	# stand side by side and that is a single row, which this contract
	# already describes. The other axis belongs to the MESSAGES, and a
	# message is an edge -- so the time axis is not a layout question at
	# all. It is an ordinal the drawing reads off the model, the same way
	# a lane's depth or a summit's side is read.
	#
	# So the mode is four lines, and that is the finding rather than an
	# embarrassment: the hard half of a sequence diagram was never the
	# placement.
	def _LayoutSequence()
		@nLayoutCrossings = 0
		_n_ = len(@aIds)
		@aX = []  @aY = []
		for _i_ = 1 to _n_
			@aX + ((_i_ - 1) * 100)
			@aY + 0
		next
		@nLayerCount = 1
		@aBendOf = []
		@nRealCount = _n_
		@aDumEdge = []

	# THE MESH -- DN5b, and the word is the domain's own.
	#
	# A layered layout answers "what flows into what" and orients cycles
	# AWAY. A circuit is nothing but cycles: current leaves a source and
	# must return to it or nothing flows. So the smallest closed loop in
	# existence came out as a straight line with two dangling ends, and a
	# voltage divider a textbook draws roughly square came out 124 x 1141
	# because every element took a rank of its own.
	#
	# MEASURED BEFORE BUILDING. A closed RC filter is 6 nodes and 6 edges,
	# so E - V + 1 = 1: exactly one independent loop. That quantity is not
	# a metaphor borrowed from graph theory -- in circuit theory it is the
	# MESH COUNT, and mesh analysis (Kirchhoff's voltage law taken once
	# around each mesh) is the method built on it. The domain already
	# reasons in the units this layout needs.
	#
	# So: ONE RECTANGLE PER MESH, its members distributed around the
	# perimeter, and anything hanging off the loop -- a ground symbol, a
	# probe -- placed beside the node it attaches to. That is a PLACEMENT,
	# so it fills @aX and @aY like every other mode and is not a second
	# renderer.
	#
	# WHAT IT DOES NOT YET DO, said here rather than discovered later: a
	# circuit with SEVERAL independent meshes gets its first mesh as the
	# rectangle and everything else hung off it, not interlocked sharing a
	# branch the way a ladder network is drawn. Every canonical
	# two-terminal example is single-mesh and comes out right.
	def _LayoutMesh()
		@nLayoutCrossings = 0
		_n_ = len(@aIds)
		@aX = []  @aY = []
		for _i_ = 1 to _n_  @aX + 0  @aY + 0  next
		@nLayerCount = 1
		@aBendOf = []
		@nRealCount = _n_
		@aDumEdge = []
		if _n_ = 0  return  ok

		# adjacency, UNDIRECTED: a wire is joined at both ends, and which
		# end the author typed first is not a fact about the circuit
		_adj_ = []
		for _i_ = 1 to _n_  _adj_ + []  next
		_aE_ = @oGraph.Edges()
		_nE_ = len(_aE_)
		for _i_ = 1 to _nE_
			_u_ = This._IndexOf(_aE_[_i_][:from])
			_v_ = This._IndexOf(_aE_[_i_][:to])
			if _u_ < 1 or _v_ < 1 or _u_ = _v_  loop  ok
			_adj_[_u_] + _v_
			_adj_[_v_] + _u_
		next

		# THE LOOP, by spanning tree: the first edge reaching a node
		# already seen closes a fundamental cycle, and climbing both ends
		# back to their meeting point IS that cycle.
		_par_ = []
		_seen_ = []
		for _i_ = 1 to _n_  _par_ + 0  _seen_ + 0  next
		_cyc_ = []
		_q_ = [ 1 ]
		_seen_[1] = 1
		_qi_ = 1
		while _qi_ <= len(_q_) and len(_cyc_) = 0
			_u_ = _q_[_qi_]
			_qi_++
			_na_ = len(_adj_[_u_])
			for _k_ = 1 to _na_
				_v_ = _adj_[_u_][_k_]
				if _v_ = _par_[_u_]  loop  ok
				if _seen_[_v_] = 0
					_seen_[_v_] = 1
					_par_[_v_] = _u_
					_q_ + _v_
					loop
				ok
				_pa_ = [ _u_ ]
				_x_ = _u_
				while _par_[_x_] != 0
					_x_ = _par_[_x_]
					_pa_ + _x_
				end
				_pb_ = [ _v_ ]
				_y_ = _v_
				while _par_[_y_] != 0
					_y_ = _par_[_y_]
					_pb_ + _y_
				end
				_meet_ = 0
				for _ia_ = 1 to len(_pa_)
					for _ib_ = 1 to len(_pb_)
						if _pa_[_ia_] = _pb_[_ib_]
							_meet_ = _pa_[_ia_]
							exit
						ok
					next
					if _meet_ != 0  exit  ok
				next
				if _meet_ = 0  loop  ok
				for _ia_ = 1 to len(_pa_)
					_cyc_ + _pa_[_ia_]
					if _pa_[_ia_] = _meet_  exit  ok
				next
				_tail_ = []
				for _ib_ = 1 to len(_pb_)
					if _pb_[_ib_] = _meet_  exit  ok
					_tail_ + _pb_[_ib_]
				next
				for _ib_ = len(_tail_) to 1 step -1
					_cyc_ + _tail_[_ib_]
				next
				exit
			next
		end

		# NO LOOP AT ALL is an OPEN circuit, which carries no current --
		# a modelling mistake, not a picture to draw cleverly. It is laid
		# in a line and left for the rules to report; drawing it as a
		# rectangle would invent a return path the model does not have.
		if len(_cyc_) < 3
			# ...AND THE LINE RUNS DOWN THE LAYOUT, not across it.
			# This laid the chain along X, which is the axis a
			# top-down picture does NOT read along and the one a
			# left-to-right picture transposes away: a TB circuit came
			# out as parts side by side, and the fixture actually named
			# "left-to-right" came out as a column. Laying it along Y
			# puts each picture's chain on the axis its rank reads,
			# because the transpose for LR/RL happens downstream.
			for _i_ = 1 to _n_
				@aX[_i_] = 0
				@aY[_i_] = (_i_ - 1) * 100
			next
			return
		ok

		# INTERLOCKING MESHES -- the ladder, and how a circuit says it
		# has more than one.
		#
		# Everything below draws ONE rectangle and hangs the rest off
		# it, which is right for a single-mesh circuit and is what every
		# canonical two-terminal example is. A divider WITH A TAP is
		# not: R2 and the load sit in parallel between the same two
		# nets, so they are two meshes SHARING a branch, and hanging one
		# off the other put the load's two wires on the same side of it
		# -- a part with both wires on one lead is drawn as a short.
		#
		# THE DOMAIN'S OWN DECOMPOSITION, not a graph-drawing heuristic.
		# Contract every degree-2 node and a circuit becomes JUNCTIONS
		# joined by BRANCHES; where exactly two junctions carry several
		# branches, those branches are in parallel, and a schematic
		# draws parallel branches as RUNGS between two rails. That is
		# the ladder. It is the same reasoning as the mesh count itself:
		# ask the domain what the structure is rather than asking the
		# picture what would fit.
		#
		# MORE THAN TWO JUNCTIONS IS NOT DONE and falls through to the
		# single rectangle, said here rather than discovered later. A
		# three-section RC ladder has a junction per section and needs
		# rails that carry several rungs each; this handles the parallel
		# case, which is the one the shipped fixtures contain and the
		# one that was drawing a short.
		_bLadder_ = 0
		_deg_ = []
		for _i_ = 1 to _n_  _deg_ + len(_adj_[_i_])  next
		_junc_ = []
		for _i_ = 1 to _n_
			if _deg_[_i_] >= 3  _junc_ + _i_  ok
		next
		if len(_junc_) = 2
			_ja_ = _junc_[1]
			_jb_ = _junc_[2]
			# the busier junction is the bottom rail -- a ground and its
			# returns hang there, and a schematic puts that at the foot
			if _deg_[_ja_] > _deg_[_jb_]
				_jt_ = _ja_   _ja_ = _jb_   _jb_ = _jt_
			ok
			_brs_ = []
			_naJ_ = len(_adj_[_ja_])
			for _k_ = 1 to _naJ_
				_pth_ = []
				_prv_ = _ja_
				_cur_ = _adj_[_ja_][_k_]
				_bReach_ = 0
				while 1
					if _cur_ = _jb_  _bReach_ = 1  exit  ok
					if _deg_[_cur_] != 2  exit  ok
					_pth_ + _cur_
					_nx_ = 0
					_naC_ = len(_adj_[_cur_])
					for _q_ = 1 to _naC_
						if _adj_[_cur_][_q_] != _prv_
							_nx_ = _adj_[_cur_][_q_]
							exit
						ok
					next
					if _nx_ = 0  exit  ok
					_prv_ = _cur_
					_cur_ = _nx_
				end
				if _bReach_  _brs_ + _pth_  ok
			next
			if len(_brs_) >= 2
				# LONGEST RUNG ON THE LEFT. The branch carrying the
				# source is the longest one -- it holds the series
				# elements -- and every textbook drawing puts it on the
				# left, with the shunts to its right in the order a
				# reader meets them.
				_nbr_ = len(_brs_)
				for _p_ = 1 to _nbr_ - 1
					for _q_ = 1 to _nbr_ - _p_
						if len(_brs_[_q_]) < len(_brs_[_q_ + 1])
							_sw_ = _brs_[_q_]
							_brs_[_q_] = _brs_[_q_ + 1]
							_brs_[_q_ + 1] = _sw_
						ok
					next
				next
				_onCyc_ = []
				for _i_ = 1 to _n_  _onCyc_ + 0  next
				@aX[_ja_] = 0   @aY[_ja_] = 0
				@aX[_jb_] = 0   @aY[_jb_] = 1
				_onCyc_[_ja_] = 1
				_onCyc_[_jb_] = 1
				for _i_ = 1 to _nbr_
					_bxx_ = (_i_ - 1) / max([ 1, _nbr_ - 1 ])
					_pp_ = _brs_[_i_]
					_mm_ = len(_pp_)
					for _t_ = 1 to _mm_
						@aX[ _pp_[_t_] ] = _bxx_
						@aY[ _pp_[_t_] ] = 0.18 +
							(_t_ - 0.5) / _mm_ * 0.64
						_onCyc_[ _pp_[_t_] ] = 1
					next
				next
				_bLadder_ = 1
			ok
		ok

		if NOT _bLadder_

			_nc_ = len(_cyc_)
			_onCyc_ = []
			for _i_ = 1 to _n_  _onCyc_ + 0  next
			for _i_ = 1 to _nc_  _onCyc_[ _cyc_[_i_] ] = 1  next

			# THE RECTANGLE. Members walk the perimeter -- across the top,
			# down the right, back along the bottom -- so the picture reads
			# the way a schematic is read.
			# WALKED ALL THE WAY ROUND, which the first version did not: it
			# spent its members on the top, the right and the bottom and
			# never reached the LEFT side, so the edge closing the loop cut
			# straight across the middle instead of completing the rectangle.
			# A perimeter that does not come back to where it started is not
			# a perimeter.
			#
			# The walk is one parameter t in [0,1) around the rectangle, so
			# the members are spread evenly however many there are, and the
			# last one is always a step short of the first.
			# A CORNER IS A BEND, NOT A SEAT.
			#
			# The walk started at t = 0, which IS the top-left corner, and
			# with six members it seated the fourth at t = 0.5, the
			# bottom-right one. A corner is the one place on the perimeter
			# where the run changes axis, so whatever sits there has one
			# neighbour beside it and one BELOW it -- and a component has
			# two terminals along a single axis and cannot face both.
			#
			# MEASURED on the RC low-pass. The capacitor held the top-left
			# corner, so the left arm rose to the MIDDLE of the component
			# instead of past its end: the wire from OUT arrived at
			# (55.99, 95.50), the middle of the box's bottom edge, where a
			# capacitor has no terminal at all, while its left lead ran out
			# to the paper's border pointing at nothing. That dangling lead
			# is what the Principal saw. It is not a clipping fault -- the
			# box is wholly on the paper -- it is a wire meeting a BODY,
			# which is the one thing this domain's comments already say a
			# schematic may not do.
			#
			# So the walk is PHASED off the corners. The offset is chosen,
			# not assumed: every candidate is scored by how far its worst
			# member lands from the nearest corner, and the best wins. A
			# fixed half-step would have been worse than no fix at all here
			# -- at six members it puts the second one exactly on t = 0.25.
			# Corners are then bare elbows, which is how every schematic in
			# the canon draws them.
			_bestPh_ = 0
			_bestD_ = -1
			for _iPh_ = 0 to 50
				_ph_ = _iPh_ / 50
				_minD_ = 9
				for _i_ = 1 to _nc_
					_tt_ = (_i_ - 1 + _ph_) / _nc_
					_tt_ = _tt_ - floor(_tt_)
					_dd_ = 9
					for _kk_ = 0 to 4
						_d1_ = fabs(_tt_ - _kk_ / 4)
						if _d1_ < _dd_  _dd_ = _d1_  ok
					next
					if _dd_ < _minD_  _minD_ = _dd_  ok
				next
				if _minD_ > _bestD_
					_bestD_ = _minD_
					_bestPh_ = _ph_
				ok
			next

			for _i_ = 1 to _nc_
				_id_ = _cyc_[_i_]
				_t_ = (_i_ - 1 + _bestPh_) / _nc_
				_t_ = _t_ - floor(_t_)
				if _t_ < 0.25
					@aX[_id_] = _t_ * 4
					@aY[_id_] = 0
				but _t_ < 0.5
					@aX[_id_] = 1
					@aY[_id_] = (_t_ - 0.25) * 4
				but _t_ < 0.75
					@aX[_id_] = 1 - (_t_ - 0.5) * 4
					@aY[_id_] = 1
				else
					@aX[_id_] = 0
					@aY[_id_] = 1 - (_t_ - 0.75) * 4
				ok
			next
		ok


		# ...AND WHAT HANGS OFF IT. A ground symbol is on no loop -- it is
		# a stub on one node of one -- so it stands just outside the
		# rectangle beside whatever it attaches to, rather than being
		# given a rank of its own somewhere else entirely.
		for _pass_ = 1 to 3
			for _i_ = 1 to _n_
				if _onCyc_[_i_]  loop  ok
				if @aX[_i_] != 0 or @aY[_i_] != 0  loop  ok
				_na_ = len(_adj_[_i_])
				for _k_ = 1 to _na_
					_v_ = _adj_[_i_][_k_]
					if _onCyc_[_v_] = 0  loop  ok
					# OUTWARD FROM THE LOOP, not simply downward.
					# "Below its anchor" is right only for an anchor
					# on the BOTTOM run; for one on a side arm, down
					# is ALONG the arm, so the ground symbol was laid
					# on the wire and drawn across the components
					# further down it. Which way is out is read from
					# which run the anchor stands on.
					#
					# A side arm also carries the stub a little
					# further down, because a ground is drawn pointing
					# down in every schematic there is: the wire then
					# leaves the net sideways and turns into the
					# symbol's one terminal, which is the shape the
					# canon uses and what _MeshWire already builds
					# once the two are not in line.
					# THE FOOT IS ASKED FIRST. An anchor at a CORNER
					# satisfies two of these tests, so their order is
					# the answer rather than a formality: a ladder's
					# bottom rail junction is at x = 0 AND y = 1, and
					# asking about the side first sent the ground out
					# to the left of the picture on a long wire. Down
					# is where a ground goes when down is available.
					if @aY[_v_] >= 0.999
						@aX[_i_] = @aX[_v_]
						@aY[_i_] = @aY[_v_] + 0.30
					but @aX[_v_] >= 0.999
						@aX[_i_] = @aX[_v_] + 0.30
						@aY[_i_] = @aY[_v_] + 0.18
					but @aX[_v_] <= 0.001
						@aX[_i_] = @aX[_v_] - 0.30
						@aY[_i_] = @aY[_v_] + 0.18
					but @aY[_v_] <= 0.001
						@aX[_i_] = @aX[_v_]
						@aY[_i_] = @aY[_v_] - 0.30
					else
						@aX[_i_] = @aX[_v_]
						@aY[_i_] = @aY[_v_] + 0.30
					ok
					_onCyc_[_i_] = 1
					exit
				next
			next
		next

		for _i_ = 1 to _n_
			@aX[_i_] = @aX[_i_] * 1000
			@aY[_i_] = @aY[_i_] * 1000
		next

	def _LayoutRing()
		@nLayoutCrossings = 0
		_n_ = len(@aIds)
		@aX = []  @aY = []
		for _i_ = 1 to _n_  @aX + 0  @aY + 0  next
		if _n_ = 0  return  ok
		if _n_ = 1
			@aX[1] = 0  @aY[1] = 0
			@nLayerCount = 1
			@aBendOf = []
			@nRealCount = 1
			@aDumEdge = []
			return
		ok

		# undirected adjacency: an event relates two states whichever way
		# it fires, and the ring is about relation, not direction
		_aAdj_ = []
		for _i_ = 1 to _n_  _aAdj_ + []  next
		_aDeg_ = []
		for _i_ = 1 to _n_  _aDeg_ + 0  next
		_aIn_ = []
		for _i_ = 1 to _n_  _aIn_ + 0  next
		_aE1_ = @oGraph.Edges()
		_nE1_ = len(_aE1_)
		for _iE1_ = 1 to _nE1_
			_e_ = _aE1_[_iE1_]
			_u_ = This._IndexOf(_e_[:from])
			_v_ = This._IndexOf(_e_[:to])
			if _u_ < 1 or _v_ < 1 or _u_ = _v_  loop  ok
			_bDup_ = 0
			_aK21_ = _aAdj_[_u_]
			_nK21_ = len(_aK21_)
			for _iK21_ = 1 to _nK21_
				_k_ = _aK21_[_iK21_]
				if _k_ = _v_  _bDup_ = 1  exit  ok
			next
			if _bDup_  loop  ok
			_aAdj_[_u_] + _v_
			_aAdj_[_v_] + _u_
			_aDeg_[_u_]++
			_aDeg_[_v_]++
			_aIn_[_v_]++
		next

		# THE MIDDLE: a hub talks to at least half the machine and to four
		# states at least. Below that, the ring is the better place -- an
		# interior node with two neighbours is not central to anything, it
		# is just off the border where the reader's eye does not expect it.
		_aInner_ = []
		_aRing_ = []
		for _i_ = 1 to _n_
			if _aDeg_[_i_] >= 4 and _aDeg_[_i_] * 2 >= _n_ - 1
				_aInner_ + _i_
			else
				_aRing_ + _i_
			ok
		next
		# a ring of fewer than three is not a ring
		if len(_aRing_) < 3
			_aRing_ = []
			_aInner_ = []
			for _i_ = 1 to _n_  _aRing_ + _i_  next
		ok

		# THE ENTRY opens the ring: a state nothing transitions into is
		# where reading starts, and it goes to the top
		_nStart_ = _aRing_[1]
		_aI20_ = _aRing_
		_nI20_ = len(_aI20_)
		for _iI20_ = 1 to _nI20_
			_i_ = _aI20_[_iI20_]
			if _aIn_[_i_] = 0  _nStart_ = _i_  exit  ok
		next

		# THE ORDER: a traversal, so states that talk end up adjacent --
		# the machine's own sequences become the ring's arcs
		_aOrd_ = []
		_aSeen_ = []
		for _i_ = 1 to _n_  _aSeen_ + 0  next
		_bOnRing_ = []
		for _i_ = 1 to _n_  _bOnRing_ + 0  next
		_aI6_ = _aRing_
		_nI6_ = len(_aI6_)
		for _iI6_ = 1 to _nI6_
			_i_ = _aI6_[_iI6_]
			_bOnRing_[_i_] = 1
		next
		_aStack_ = [ _nStart_ ]
		_aSeen_[_nStart_] = 1
		while len(_aStack_) > 0
			_u_ = _aStack_[ len(_aStack_) ]
			_aNew_ = []
			for _k_ = 1 to len(_aStack_) - 1  _aNew_ + _aStack_[_k_]  next
			_aStack_ = _aNew_
			if _bOnRing_[_u_]  _aOrd_ + _u_  ok
			# push neighbours in reverse so the first-declared is visited
			# first: a machine reads in the order its author wrote it
			for _k_ = len(_aAdj_[_u_]) to 1 step -1
				_v_ = _aAdj_[_u_][_k_]
				if _aSeen_[_v_]  loop  ok
				_aSeen_[_v_] = 1
				_aStack_ + _v_
			next
		end
		_aI19_ = _aRing_
		_nI19_ = len(_aI19_)
		for _iI19_ = 1 to _nI19_
			_i_ = _aI19_[_iI19_]
			if _aSeen_[_i_] = 0  _aOrd_ + _i_  ok
		next

		# IMPROVE BY MEASUREMENT: adjacent swaps kept only when the counted
		# crossing number falls. Bounded passes, deterministic order.
		_nBest_ = This._RingCrossings(_aOrd_, _aAdj_)
		_m_ = len(_aOrd_)
		for _pass_ = 1 to 6
			_bMoved_ = 0
			for _k_ = 1 to _m_
				_k2_ = _k_ + 1
				if _k2_ > _m_  _k2_ = 1  ok
				_t_ = _aOrd_[_k_]
				_aOrd_[_k_] = _aOrd_[_k2_]
				_aOrd_[_k2_] = _t_
				_nTry_ = This._RingCrossings(_aOrd_, _aAdj_)
				if _nTry_ < _nBest_
					_nBest_ = _nTry_
					_bMoved_ = 1
				else
					_t_ = _aOrd_[_k_]
					_aOrd_[_k_] = _aOrd_[_k2_]
					_aOrd_[_k2_] = _t_
				ok
			next
			if NOT _bMoved_  exit  ok
		next
		@nLayoutCrossings = _nBest_

		# ...and the entry state is rotated to the top, where every
		# convention puts it, without disturbing the order around it
		_nAt_ = 0
		for _k_ = 1 to _m_
			if _aOrd_[_k_] = _nStart_  _nAt_ = _k_  exit  ok
		next
		if _nAt_ > 1
			_aRot_ = []
			for _k_ = _nAt_ to _m_  _aRot_ + _aOrd_[_k_]  next
			for _k_ = 1 to _nAt_ - 1  _aRot_ + _aOrd_[_k_]  next
			_aOrd_ = _aRot_
		ok

		# THE SPACE. Radius 1 in layout units; _Normalise fits it to the
		# canvas, and the diagram keeps the canvas square so a circle
		# cannot arrive as an ellipse.
		_pi2_ = 6.283185307179586
		for _k_ = 1 to _m_
			_ang_ = -1.5707963267948966 + (_k_ - 1) * _pi2_ / _m_
			@aX[ _aOrd_[_k_] ] = cos(_ang_)
			@aY[ _aOrd_[_k_] ] = sin(_ang_)
		next

		# THE MIDDLE, placed where its own edges pull it, then pushed
		# apart so two hubs never share a point
		_aI18_ = _aInner_
		_nI18_ = len(_aI18_)
		for _iI18_ = 1 to _nI18_
			_i_ = _aI18_[_iI18_]
			_sx_ = 0  _sy_ = 0  _c_ = 0
			_aV17_ = _aAdj_[_i_]
			_nV17_ = len(_aV17_)
			for _iV17_ = 1 to _nV17_
				_v_ = _aV17_[_iV17_]
				if NOT _bOnRing_[_v_]  loop  ok
				_sx_ += @aX[_v_]
				_sy_ += @aY[_v_]
				_c_++
			next
			if _c_ > 0
				@aX[_i_] = _sx_ / _c_ * 0.34
				@aY[_i_] = _sy_ / _c_ * 0.34
			else
				@aX[_i_] = 0
				@aY[_i_] = 0
			ok
		next
		_nI_ = len(_aInner_)
		if _nI_ > 1
			for _k_ = 1 to _nI_
				_ang_ = (_k_ - 1) * _pi2_ / _nI_
				@aX[ _aInner_[_k_] ] += cos(_ang_) * 0.22
				@aY[ _aInner_[_k_] ] += sin(_ang_) * 0.22
			next
		ok

		# a ring has no layers, and says so: nothing downstream may read
		# rank meaning out of a picture that has none
		@nLayerCount = 1
		@aBendOf = []
		@nRealCount = _n_
		@aDumEdge = []

	# Chords (a,b) and (c,d) on a circle cross iff exactly one of c,d lies
	# strictly between a and b going one way round. Counted over the ring
	# order, which is the only geometry a circular layout has.
	def _RingCrossings(paOrd, paAdj)
		_m_ = len(paOrd)
		_aPos_ = []
		for _i_ = 1 to len(@aIds)  _aPos_ + 0  next
		for _k_ = 1 to _m_  _aPos_[ paOrd[_k_] ] = _k_  next
		_aCh_ = []
		for _k_ = 1 to _m_
			_u_ = paOrd[_k_]
			_aV16_ = paAdj[_u_]
			_nV16_ = len(_aV16_)
			for _iV16_ = 1 to _nV16_
				_v_ = _aV16_[_iV16_]
				if _aPos_[_v_] = 0  loop  ok
				if _aPos_[_v_] <= _k_  loop  ok
				_aCh_ + [ _k_, _aPos_[_v_] ]
			next
		next
		_nC_ = len(_aCh_)
		_nX_ = 0
		for _i_ = 1 to _nC_
			for _j_ = _i_ + 1 to _nC_
				_a_ = _aCh_[_i_][1]  _b_ = _aCh_[_i_][2]
				_c_ = _aCh_[_j_][1]  _d_ = _aCh_[_j_][2]
				# share an endpoint: meeting, not crossing
				if _a_ = _c_ or _a_ = _d_ or _b_ = _c_ or _b_ = _d_  loop  ok
				_bC_ = (_c_ > _a_ and _c_ < _b_)
				_bD_ = (_d_ > _a_ and _d_ < _b_)
				if (_bC_ and NOT _bD_) or (_bD_ and NOT _bC_)  _nX_++  ok
			next
		next
		return _nX_

	# THE RANK OF EVERY NODE, and cycles are a LAYOUT question here, not a
	# metric one -- DN2, where the first cyclic domain arrived.
	#
	# :Depth is a graph FACT: longest-path depth, which does not exist on
	# a cycle, and the engine rightly refuses to invent it. But a state
	# machine's whole vocabulary is cycles -- open/close, lock/unlock --
	# and "draw me" is not a question about depth. dot answered this in
	# 1993: pick an acyclic ORIENTATION (reverse the back edges found by a
	# DFS), rank against that, and draw the original arrows -- a back edge
	# simply points up the picture, which is exactly how a reader knows it
	# returns. The orientation is layout-private; no fact is misreported,
	# because no face ever sees it.
	#
	# Ring-side, deliberately, where everything else here is engine-first:
	# the DFS runs once per RENDER on a picture-sized graph (a drawable
	# state machine is tens of states), and crossing the seam would mean
	# teaching the engine a second, weaker meaning of :Depth. The acyclic
	# case keeps the engine's exact metric, so DAGs pay nothing.
	def _Layering()
		# back edges, by iterative DFS from every root (or node 1 when the
		# cycle leaves no roots at all)
		_n_ = len(@aIds)
		_aAdj_ = []
		for _i_ = 1 to _n_  _aAdj_ + []  next
		_aIn_ = []
		for _i_ = 1 to _n_  _aIn_ + 0  next
		_aE_ = @oGraph.Edges()
		_nE_ = len(_aE_)
		_aFwd_ = []                    # [ u, v ] pairs kept for ranking
		for _ei_ = 1 to _nE_
			_u_ = This._IndexOf(_aE_[_ei_][:from])
			_v_ = This._IndexOf(_aE_[_ei_][:to])
			if _u_ < 1 or _v_ < 1 or _u_ = _v_  loop  ok
			_aAdj_[_u_] + _v_
			_aIn_[_v_]++
		next

		_aState_ = []                  # 0 unseen, 1 on stack, 2 done
		for _i_ = 1 to _n_  _aState_ + 0  next
		_bCyc_ = 0
		for _root_ = 1 to _n_
			if _aState_[_root_] != 0  loop  ok
			if _aIn_[_root_] > 0 and _bCyc_ = 0  loop  ok
			_bCyc_ = This._DfsOrient(_root_, _aAdj_, _aState_, _aFwd_) or _bCyc_
		next
		# a pure cycle has no roots; sweep whatever is still unseen
		for _root_ = 1 to _n_
			if _aState_[_root_] = 0
				_bCyc_ = This._DfsOrient(_root_, _aAdj_, _aState_, _aFwd_) or _bCyc_
			ok
		next

		# AS EARLY AS ITS SOURCES ALLOW, when the domain asks for it.
		#
		# The default ranks a node by its distance from the FAR END, which
		# lines every sink up at the last rank -- a good convention when
		# the endings are the destination and a false one when they are
		# ALTERNATIVES. A business process that refuses an order at its
		# second step had that refusal drawn at the far right, level with
		# the shipment four steps later, so the picture said the two
		# outcomes happen at different times. They do not: they are the
		# two answers to one question.
		#
		# BPMN says so itself -- L5, "a node's column is source column
		# plus one" -- and a profile is where a domain says such a thing.
		# The relaxation below is exactly that rule, and it is already
		# written for the cyclic case; this only stops the acyclic case
		# taking the other road.
		_bAsap_ = 0
		_cRp_ = StzLower("" + This._Opt(:RankPolicy, :Latest))
		if _cRp_ = "earliest" or _cRp_ = "asap"  _bAsap_ = 1  ok
		if NOT _bCyc_ and NOT _bAsap_
			return This._SinkRanks(StzGraphMetric(@oGraph, :Depth))
		ok

		# longest-path ranks over the kept orientation: relax until fixed.
		# Bounded by n passes -- the orientation is acyclic by construction.
		_lay_ = []
		for _i_ = 1 to _n_  _lay_ + 0  next
		_nF_ = len(_aFwd_)
		for _pass_ = 1 to _n_
			_bMoved_ = 0
			for _k_ = 1 to _nF_
				if _lay_[_aFwd_[_k_][2]] < _lay_[_aFwd_[_k_][1]] + 1
					_lay_[_aFwd_[_k_][2]] = _lay_[_aFwd_[_k_][1]] + 1
					_bMoved_ = 1
				ok
			next
			if NOT _bMoved_  exit  ok
		next
		return This._SinkRanks(_lay_)

	# SINKS SINK -- the lifecycle template's placement rule, from the
	# rules the notation already declares: a kind that releases nothing
	# closes the lifecycle, so its nodes take the LAST rank. The reader's
	# rule it serves: the very last thing to happen sits at the very end
	# of the reading direction. Nodes only ever move DOWN ranks, so no
	# edge that was forward becomes backward.
	def _LifecycleOrder(paOrder, paStarts)
		_aSo_ = This._Opt(:Sources, [])
		_aSk_ = This._Opt(:Sinks, [])
		if (NOT isList(_aSo_) or len(_aSo_) = 0) and
		   (NOT isList(_aSk_) or len(_aSk_) = 0)
			return paOrder
		ok
		_n_ = len(@aIds)
		_bSo_ = []
		_bSk_ = []
		for _i_ = 1 to _n_  _bSo_ + 0  _bSk_ + 0  next
		if isList(_aSo_)
			_aC15_ = _aSo_
			_nC15_ = len(_aC15_)
			for _iC15_ = 1 to _nC15_
				_c_ = _aC15_[_iC15_]
				_i_ = This._IndexOf(_c_)
				if _i_ >= 1  _bSo_[_i_] = 1  ok
			next
		ok
		if isList(_aSk_)
			_aC14_ = _aSk_
			_nC14_ = len(_aC14_)
			for _iC14_ = 1 to _nC14_
				_c_ = _aC14_[_iC14_]
				_i_ = This._IndexOf(_c_)
				if _i_ >= 1  _bSk_[_i_] = 1  ok
			next
		ok
		_nL_ = len(paStarts) - 1
		for _L_ = 1 to _nL_
			_s_ = paStarts[_L_] + 1
			_e_ = paStarts[_L_ + 1]
			_aFront_ = []  _aMid_ = []  _aBack_ = []
			for _k_ = _s_ to _e_
				_v_ = paOrder[_k_]
				# order entries are 0-based; dummies past _n_ stay mid
				if _v_ + 1 <= _n_ and _bSo_[_v_ + 1]
					_aFront_ + _v_
				but _v_ + 1 <= _n_ and _bSk_[_v_ + 1]
					_aBack_ + _v_
				else
					_aMid_ + _v_
				ok
			next
			_k_ = _s_
			_aV5_ = _aFront_
			_nV5_ = len(_aV5_)
			for _iV5_ = 1 to _nV5_
				_v_ = _aV5_[_iV5_]
				paOrder[_k_] = _v_  _k_++
			next
			_aV4_ = _aMid_
			_nV4_ = len(_aV4_)
			for _iV4_ = 1 to _nV4_
				_v_ = _aV4_[_iV4_]
				paOrder[_k_] = _v_  _k_++
			next
			_aV3_ = _aBack_
			_nV3_ = len(_aV3_)
			for _iV3_ = 1 to _nV3_
				_v_ = _aV3_[_iV3_]
				paOrder[_k_] = _v_  _k_++
			next
		next
		return paOrder

	# A SOURCE SETTLES ONTO WHAT IT FEEDS, among peers. Longest-path
	# ranking puts every node with no parent on the first rank, which is
	# right for a flow -- a start is a start -- and wrong for a family
	# tree, where a spouse who married in has no parents drawn and was
	# lifted to the top rank, three generations above the partner they
	# stand beside (Nour, in the first tree). Among peers a source takes
	# the rank just above the earliest thing it feeds, which is where its
	# partner already stands. Nodes only move DOWN, so no forward edge
	# turns backward.
	def _SettleSources(paLay)
		if This._Opt(:PeerChildren, 0) != 1  return paLay  ok
		_n_ = len(@aIds)
		_aIn_ = []
		for _i_ = 1 to _n_  _aIn_ + 0  next
		_aE_ = @oGraph.Edges()
		_aUV_ = []
		for _ei_ = 1 to len(_aE_)
			_u_ = This._IndexOf(_aE_[_ei_][:from])
			_v_ = This._IndexOf(_aE_[_ei_][:to])
			if _u_ < 1 or _v_ < 1 or _u_ = _v_  loop  ok
			if paLay[_v_] <= paLay[_u_]  loop  ok      # a back edge ranks nothing
			_aIn_[_v_]++
			_aUV_ + [ _u_, _v_ ]
		next
		for _i_ = 1 to _n_
			if _aIn_[_i_] > 0  loop  ok
			_min_ = -1
			for _k_ = 1 to len(_aUV_)
				if _aUV_[_k_][1] != _i_  loop  ok
				if _min_ < 0 or paLay[_aUV_[_k_][2]] < _min_  _min_ = paLay[_aUV_[_k_][2]]  ok
			next
			if _min_ > 0 and _min_ - 1 > paLay[_i_]  paLay[_i_] = _min_ - 1  ok
		next
		return paLay

	def _SinkRanks(paLay)
		paLay = This._SettleSources(paLay)
		# SINKS SINK ONLY WHERE SINKING MEANS SOMETHING. This list is
		# INFERRED from the profile's own rules -- a kind that may not
		# release anything is a sink -- which is right for a lifecycle,
		# where the last thing to happen belongs at the end of the
		# reading direction, and wrong for a domain whose endings are
		# ALTERNATIVES. BPMN forbids outbound on an end event for the
		# same reason a state machine does, and inherited a placement it
		# never asked for: "Out of Stock", refused at the second step,
		# was drawn level with the shipment four steps later.
		#
		# So it follows the rank policy, which is the one knob that
		# already says which of the two a domain is. :Earliest means a
		# node sits as early as its sources allow -- and a sink pushed
		# to the last rank is the exact opposite of that.
		_cSkRp_ = StzLower("" + This._Opt(:RankPolicy, :Latest))
		if _cSkRp_ = "earliest" or _cSkRp_ = "asap"  return paLay  ok
		_aSk_ = This._Opt(:Sinks, [])
		if NOT isList(_aSk_) or len(_aSk_) = 0  return paLay  ok
		_n_ = len(@aIds)
		_max_ = 0
		for _i_ = 1 to _n_
			if paLay[_i_] > _max_  _max_ = paLay[_i_]  ok
		next
		_aCSk13_ = _aSk_
		_nCSk13_ = len(_aCSk13_)
		for _iCSk13_ = 1 to _nCSk13_
			_cSk_ = _aCSk13_[_iCSk13_]
			_i_ = This._IndexOf(_cSk_)
			if _i_ >= 1 and _i_ <= _n_  paLay[_i_] = _max_  ok
		next
		return paLay

	# One DFS from pnRoot: forward/cross edges join paFwd, back edges are
	# dropped (they become the upward arrows). Answers whether it saw a
	# back edge at all. Iterative -- a chain-shaped machine is as deep as
	# it is long.
	def _DfsOrient(pnRoot, paAdj, paState, paFwd)
		_bCyc_ = 0
		_aStack_ = [ [ pnRoot, 1 ] ]
		paState[pnRoot] = 1
		while len(_aStack_) > 0
			_top_ = _aStack_[ len(_aStack_) ]
			_u_ = _top_[1]
			_k_ = _top_[2]
			if _k_ > len(paAdj[_u_])
				paState[_u_] = 2
				_aNew_ = []
				for _i_ = 1 to len(_aStack_) - 1  _aNew_ + _aStack_[_i_]  next
				_aStack_ = _aNew_
				loop
			ok
			_aStack_[ len(_aStack_) ][2] = _k_ + 1
			_v_ = paAdj[_u_][_k_]
			if paState[_v_] = 1
				_bCyc_ = 1               # back edge: dropped from ranking
			but paState[_v_] = 0
				paFwd + [ _u_, _v_ ]
				paState[_v_] = 1
				_aStack_ + [ _v_, 1 ]
			else
				paFwd + [ _u_, _v_ ]     # cross/forward edge: kept
			ok
		end
		return _bCyc_

	def _LayoutHierarchical()
		# a single rank, or a graph with no edges, crosses nothing
		@nLayoutCrossings = 0
		_lay_ = This._Layering()
		_nReal_ = len(@aIds)
		_max_ = 0
		for _i_ = 1 to _nReal_
			if _lay_[_i_] > _max_  _max_ = _lay_[_i_]  ok
		next

		# DUMMY NODES FOR LONG EDGES -- the step of the Sugiyama pipeline
		# that was missing, and the one whose absence is impossible to miss
		# once drawn. An edge spanning more than one rank was a straight
		# line from source to target, so it went THROUGH every node box in
		# between: a 9-stage pipeline with a 1->9 edge drew that edge across
		# seven boxes. Nothing was wrong with the layout; the edge simply
		# had no presence in the ranks it crossed, so nothing reserved room
		# for it and nothing could route it.
		#
		# Every long edge is now CHAINED through one dummy per intervening
		# rank. Those dummies are real participants: they take part in the
		# crossing sweep (so a long edge is ordered against the nodes it
		# passes) and in the coordinate pass (so it is placed in the gap
		# rather than over a box). The chain read back out is the edge's
		# ROUTE -- which is also what turns a straight line into a curve
		# that bends the way dot's do.
		@aBendOf = []
		_aE0_ = @oGraph.Edges()
		_dumLay_ = []
		_dumEdge_ = []          # [ eIndex, [ dummy indices, in rank order ] ]
		_n_ = _nReal_
		for _ei_ = 1 to len(_aE0_)
			_u_ = This._IndexOf(_aE0_[_ei_][:from])
			_v_ = This._IndexOf(_aE0_[_ei_][:to])
			if _u_ < 1 or _v_ < 1  loop  ok
			_span_ = _lay_[_v_] - _lay_[_u_]
			if _span_ <= 1  loop  ok
			_chain_ = []
			for _dL_ = _lay_[_u_] + 1 to _lay_[_v_] - 1
				_n_++
				_dumLay_ + [ _n_, _dL_ ]
				_chain_ + _n_
			next
			_dumEdge_ + [ _ei_, _chain_ ]
		next

		# layers for the expanded node set
		_layX_ = []
		for _i_ = 1 to _nReal_  _layX_ + _lay_[_i_]  next
		_aD2_ = _dumLay_
		_nD2_ = len(_aD2_)
		for _iD2_ = 1 to _nD2_
			_d_ = _aD2_[_iD2_]
			_layX_ + _d_[2]
		next

		# group by layer, then let the ENGINE reduce crossings -- the same
		# sweep the GG1 stress suite ran over eight topologies
		_buck_ = []
		for _L_ = 0 to _max_  _buck_ + []  next
		for _i_ = 1 to _n_
			_buck_[_layX_[_i_] + 1] + (_i_ - 1)
		next
		_order_ = []
		_starts_ = []
		_acc_ = 0
		for _L_ = 1 to _max_ + 1
			_starts_ + _acc_
			for _k_ = 1 to len(_buck_[_L_])
				_order_ + _buck_[_L_][_k_]
			next
			_acc_ += len(_buck_[_L_])
		next
		_starts_ + _acc_

		# the edge list the sweep sees is the CHAINED one: a long edge is
		# its segments, so every rank it crosses has a node to order it
		# against
		_aE_ = _aE0_
		_eu_ = []  _ev_ = []
		for _e_ = 1 to len(_aE_)
			_u_ = This._IndexOf(_aE_[_e_][:from])
			_v_ = This._IndexOf(_aE_[_e_][:to])
			if _u_ < 1 or _v_ < 1  loop  ok
			_ch_ = []
			_aDe12_ = _dumEdge_
			_nDe12_ = len(_aDe12_)
			for _iDe12_ = 1 to _nDe12_
				_de_ = _aDe12_[_iDe12_]
				if _de_[1] = _e_  _ch_ = _de_[2]  exit  ok
			next
			if len(_ch_) = 0
				_eu_ + (_u_ - 1)
				_ev_ + (_v_ - 1)
			else
				_prev_ = _u_
				_aDn11_ = _ch_
				_nDn11_ = len(_aDn11_)
				for _iDn11_ = 1 to _nDn11_
					_dn_ = _aDn11_[_iDn11_]
					_eu_ + (_prev_ - 1)
					_ev_ + (_dn_ - 1)
					_prev_ = _dn_
				next
				_eu_ + (_prev_ - 1)
				_ev_ + (_v_ - 1)
			ok
		next

		_lay0_ = []
		for _i_ = 1 to _n_  _lay0_ + _layX_[_i_]  next

		_aXe_ = []
		if len(_eu_) > 0 and _max_ > 0
			_csr_ = _StzCsr(_ev_, _eu_, _n_)          # predecessors of v
			_order_ = StzEngineGraphLayoutSweep(_csr_[1], _csr_[2], _lay0_,
				_order_, _starts_, 12, _eu_, _ev_)

			# SOURCES LEAD, SINKS CLOSE -- within their rank, after the
			# sweep, because the lifecycle's reading order outranks a
			# crossing or two: the entry belongs at the top of its
			# column and the final at the bottom of its, whatever the
			# crossing count would prefer.
			_order_ = This._LifecycleOrder(_order_, _starts_)

			# ORDER IS NOT PLACEMENT. The sweep above settles who sits beside
			# whom; it says nothing about WHERE. This face used to answer that
			# with `position / (width + 1)` -- every layer stretched across the
			# whole picture whatever its population -- so a node's children
			# were placed by ordinal rather than under their parent. On a
			# 40-node binary tree the bottom row fanned across the entire
			# canvas and its edges became long diagonals crossing three rows.
			# The crossing count was optimal and the drawing was still wrong.
			# CLUSTERS CONSTRAIN THE ORDER, and they have to do it HERE --
			# between the sweep and the placement. A cluster was previously
			# a box drawn around whatever the layout produced, so a cluster
			# whose members did not happen to land together got a box
			# containing strangers: two databases at opposite ends of a rank
			# gave a "Data" box with the logger sitting inside it. Nothing
			# was wrong with the drawing; the box faithfully bounded its
			# members, and its members were scattered.
			#
			# Contiguity is an ORDERING property, so it is imposed on the
			# order the sweep produced -- not on the coordinates afterwards,
			# where moving a node would break the separation the placement
			# has just guaranteed.
			# INNERMOST FIRST, and the direction is the whole trick for
			# nesting. Compacting by the outer key preserves each group's
			# INTERNAL order, so an inner block made contiguous first stays
			# contiguous when the outer pass gathers its members. Going the
			# other way, the outer pass would be undone by the inner one.
			_cmd_ = This._ClusterMaxDepth()
			if _cmd_ = 0
				_clOf_ = This._ClusterOf(_n_, 0)
				_order_ = This._ClusterCompact(_order_, _starts_, _max_, _clOf_)
			else
				for _dpt_ = _cmd_ to 1 step -1
					_clOf_ = This._ClusterOf(_n_, _dpt_)
					_order_ = This._ClusterCompact(_order_, _starts_, _max_,
						_clOf_)
				next
			ok

			# the fact is measured on what will be DRAWN: the sweep's order
			# as constrained by the clusters, not the sweep's optimum. A
			# cluster gathering its members can buy contiguity with a
			# crossing, and the honest count includes that price.
			_aPosF_ = []
			for _i_ = 1 to _n_  _aPosF_ + 0  next
			for _L_ = 1 to _max_ + 1
				for _k_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
					_aPosF_[ _order_[_k_] + 1 ] = _k_ - _starts_[_L_]
				next
			next
			@nLayoutCrossings = StzEngineGraphLayoutCrossings(_eu_, _ev_,
				_lay0_, _aPosF_, _starts_)

			_outc_ = _StzCsr(_eu_, _ev_, _n_)         # successors of u
			# :NodeExtra is a per-node half-width demand in SLOT units --
			# a node asking for more elbow room than a slot gives. The
			# face that knows why (an edge label wider than the node it
			# points at) computes it; this tier only carries it.
			_xtra_ = This._Opt(:NodeExtra, [])
			if NOT isList(_xtra_)  _xtra_ = []  ok
			# THE DUMMIES DEMAND NOTHING, AND THE REAL NODES KEEP WHAT THEY
			# ASKED. The face sends one demand per REAL node; this tier
			# counts nodes WITH the dummies a long edge adds, and on any
			# length mismatch threw the whole list away -- so every
			# picture with one edge spanning two ranks lost its label
			# demands silently. A list the length of the real nodes is
			# padded with zeros for the dummies; only a list of some other
			# length is refused.
			if len(_xtra_) = _nReal_ and _n_ > _nReal_
				for _i_ = _nReal_ + 1 to _n_  _xtra_ + 0  next
			ok
			if len(_xtra_) != _n_
				_xtra_ = []
				for _i_ = 1 to _n_  _xtra_ + 0  next
			ok
			# PINS: positions the layout may not argue with. The face
			# that knows which cells a user has moved sends them in slot
			# units, parallel to the nodes; -999999999 means free (a
			# position no picture reaches, and one Ring can write --
			# 1.0e18 is a parse error here). A batch picture sends none and is laid
			# out exactly as before.
			_apin_ = This._Opt(:Pins, [])
			if NOT isList(_apin_)  _apin_ = []  ok
			# PADDED, not discarded. The node set here is the REAL nodes
			# plus one dummy per rank a long edge crosses, so a vector
			# sized to the real nodes -- which is the only size the face
			# can build -- is shorter than this tier's `n`. Rejecting it
			# for the mismatch threw every pin away and laid the picture
			# out as if none had been set: a feature that silently did
			# nothing. Dummies are never pinned, so the tail is free.
			_apinN_ = []
			for _i_ = 1 to _n_
				if _i_ <= len(_apin_)
					_apinN_ + _apin_[_i_]
				else
					_apinN_ + (0 - 999999999)
				ok
			next
			_apin_ = _apinN_

			# A PIN DECIDES ORDER, NOT ONLY POSITION -- and without this
			# it decided neither that anyone could see. The rank ORDER is
			# settled by the crossing sweep before any coordinate exists,
			# and the coordinate pass only spaces a rank out while
			# preserving that order. So a pinned cell could shift its
			# whole rank sideways and never pass a sibling -- and since
			# _Normalise then refits the bounding box to the canvas, a
			# uniform shift disappears entirely. The engine honoured
			# every pin exactly and the picture was identical, which is
			# the most expensive kind of correct.
			#
			# Dragging a cell between two others has to MEAN that, so a
			# pin now sorts its rank: lay the graph out once free, then
			# order each rank by where its members actually are -- the
			# pin's own value for a pinned cell, the free layout's answer
			# for the rest -- and lay it out again with the pins held.
			# Two layouts of a 100-node graph cost 0.02s together, which
			# is the cheapest honest way to let a position outrank a
			# heuristic.
			_bAnyPin_ = 0
			for _pi_ = 1 to _n_
				if _apin_[_pi_] > (0 - 100000000)  _bAnyPin_ = 1  exit  ok
			next
			# PEER CHILDREN, carried to the engine as it was declared. The
			# notation says whether a parent's children are peers (no
			# child continues it, so it stands at their middle) or a flow
			# (the deeper branch takes its column). The engine decides
			# both; this tier only carries the word, as it carries
			# :NodeExtra and :ClusterAir.
			_aPeers_ = []
			if This._Opt(:PeerChildren, 0) = 1  _aPeers_ = [ 1 ]  ok
			if _bAnyPin_
				_aFree_ = StzEngineGraphLayoutCoords(_csr_[1], _csr_[2],
					_outc_[1], _outc_[2], _order_, _starts_, 1.0, 8, _xtra_, [],
					_aPeers_)
				if len(_aFree_) = _n_
					for _L2_ = 1 to _max_ + 1
						_aKey_ = []
						for _k2_ = _starts_[_L2_] + 1 to _starts_[_L2_ + 1]
							_id2_ = _order_[_k2_] + 1
							_kv_ = _aFree_[_id2_]
							if _apin_[_id2_] > (0 - 100000000)
								_kv_ = _apin_[_id2_]
							ok
							_aKey_ + [ _kv_, _order_[_k2_] ]
						next
						_aKey_ = sort(_aKey_, 1)
						for _k3_ = 1 to len(_aKey_)
							_order_[ _starts_[_L2_] + _k3_ ] = _aKey_[_k3_][2]
						next
					next
				ok
			ok

			_aXe_ = StzEngineGraphLayoutCoords(_csr_[1], _csr_[2],
				_outc_[1], _outc_[2], _order_, _starts_, 1.0, 8, _xtra_,
				_apin_, _aPeers_)
		ok

		# y from the layer; x from the engine when it answered
		@aX = []  @aY = []
		for _i_ = 1 to _n_  @aX + 0  @aY + 0  next
		for _L_ = 1 to _max_ + 1
			_w_ = _starts_[_L_ + 1] - _starts_[_L_]
			_p_ = 1
			for _k_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
				_id_ = _order_[_k_] + 1
				@aX[_id_] = _p_ / (_w_ + 1)
				@aY[_id_] = (_L_ - 1) / (_max_ + 1)
				_p_++
			next
		next
		if len(_aXe_) = _n_
			for _i_ = 1 to _n_  @aX[_i_] = _aXe_[_i_]  next
			@bUnitX = 1

			# A CLUSTER IS DRAWN WITH CHROME -- a padded border and a label
			# above it -- and the placement knows only about node centres.
			# Two clusters sitting one slot apart therefore produce two
			# boxes that touch or overlap, which reads as one box. Half a
			# slot of extra air at every boundary where the cluster changes
			# costs nothing when there are no clusters, and is the
			# difference between two groups and one blur when there are.
			#
			# Applied AFTER placement and only ever as a rightward shift, so
			# the order and the minimum separation both survive it.
			_cmd2_ = This._ClusterMaxDepth()
			_clOf2_ = This._ClusterOf(_n_, 0)
			_bAnyC_ = 0
			_aV10_ = _clOf2_
			_nV10_ = len(_aV10_)
			for _iV10_ = 1 to _nV10_
				_v_ = _aV10_[_iV10_]
				if _v_ > 0  _bAnyC_ = 1  exit  ok
			next
			if _bAnyC_
				# COHESION FIRST. Contiguity puts a cluster's members next
				# to each other in the ORDER; it does not bring them
				# together on the page. Two databases still sat at opposite
				# ends of their rank because each was placed under its own
				# parent, so the box was correct and enormous -- a band, not
				# a group. Each cluster's members in a layer are pulled to
				# minimum separation about their own mean.
				#
				# INWARD ONLY, which is what makes this safe to do after
				# placement: the members' span can only shrink, so every
				# neighbour outside the cluster gains room and none loses
				# it. The order is untouched.
				# INNERMOST DEPTH FIRST, for the same reason compaction
				# runs that way: pulling an outer cluster together moves
				# whole inner blocks and leaves them tight, while the
				# reverse would spread the inner ones back out.
				for _dp2_ = max([ _cmd2_, 1 ]) to 1 step -1
				_clOfD_ = _clOf2_
				if _cmd2_ > 0  _clOfD_ = This._ClusterOf(_n_, _dp2_)  ok
				for _L_ = 1 to _max_ + 1
					_seen_ = []
					for _k_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
						_id_ = _order_[_k_] + 1
						_key_ = _clOfD_[_id_]
						if _key_ = 0  loop  ok
						_dup_ = 0
						_aSk9_ = _seen_
						_nSk9_ = len(_aSk9_)
						for _iSk9_ = 1 to _nSk9_
							_sk_ = _aSk9_[_iSk9_]
							if _sk_ = _key_  _dup_ = 1  exit  ok
						next
						if _dup_  loop  ok
						_seen_ + _key_
						_mem_ = []
						for _k2_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
							_i2_ = _order_[_k2_] + 1
							if _clOfD_[_i2_] = _key_  _mem_ + _i2_  ok
						next
						_mn_ = len(_mem_)
						if _mn_ < 2  loop  ok
						_sum_ = 0
						_aM1_ = _mem_
						_nM1_ = len(_aM1_)
						for _iM1_ = 1 to _nM1_
							_m_ = _aM1_[_iM1_]
							_sum_ += @aX[_m_]
						next
						_mid_ = _sum_ / _mn_
						# AT THE MEMBERS' OWN PITCH, not a flat slot. This
						# stood the members one slot apart whatever they
						# had asked for, so two marks that had given room
						# back were spread to a cell's width -- and the
						# spreading pushed the last member of one subnet
						# onto the first of the next: two names 61px apart
						# under two frames that overlapped. A neighbour's
						# pitch is one slot plus what each of the two
						# demands, signed, which is the engine's own law.
						_aOffs_ = [ 0 ]
						for _mi_ = 2 to _mn_
							_aOffs_ + (_aOffs_[_mi_ - 1] + 1 +
								This._DemandOf(_xtra_, _mem_[_mi_ - 1]) +
								This._DemandOf(_xtra_, _mem_[_mi_]))
						next
						_nSpan_ = _aOffs_[_mn_]
						for _mi_ = 1 to _mn_
							@aX[ _mem_[_mi_] ] = _mid_ - _nSpan_ / 2 + _aOffs_[_mi_]
						next
					next
				next
				next

				# AIR AT EVERY BOUNDARY CROSSED, one helping per level.
				# Two nodes in different OUTER clusters are also in
				# different inner ones, so they get two helpings and the
				# outer boxes separate more than the inner ones do -- which
				# is exactly what nesting has to look like, and it falls
				# out of counting rather than being a second rule.
				_air_ = This._Opt(:ClusterAir, 0.55)
				if NOT isNumber(_air_)  _air_ = 0.55  ok
				if _air_ < 0  _air_ = 0  ok
				for _L_ = 1 to _max_ + 1
					_sh_ = 0
					_prevD_ = []
					for _k_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
						_id_ = _order_[_k_] + 1
						_curD_ = []
						for _dp3_ = 1 to max([ _cmd2_, 1 ])
							if _cmd2_ = 0
								_curD_ + _clOf2_[_id_]
							else
								_curD_ + This._ClusterOf(_n_, _dp3_)[_id_]
							ok
						next
						# ONE HELPING PER BOUNDARY, and the size of it is asked
						# for rather than guessed at. This added 0.55 of a slot
						# per LEVEL crossed, so leaving two nested clusters at
						# once bought 1.1 slots -- 168px on the service diagram,
						# on top of the 52px of padding the frames already carry:
						# 204px of empty paper between a frame and its neighbour,
						# where a clearance is 24. The Principal called that
						# distance good and exaggerated, which is what a rule
						# scaling with the wrong quantity produces.
						#
						# What a boundary needs is that the FRAME clear the
						# foreign node: the deepest padding in the picture plus
						# one clearance. The face knows both in pixels and sends
						# the ratio (:ClusterAir); this tier only carries it, the
						# same contract as :NodeExtra. Nesting is already paid for
						# inside the padding, which grows per level, so the air is
						# charged once per crossing and not once per level.
						if len(_prevD_) > 0
							_bnd_ = 0
							for _dp4_ = 1 to len(_curD_)
								if _curD_[_dp4_] != _prevD_[_dp4_]  _bnd_ = 1  ok
							next
							if _bnd_  _sh_ += _air_  ok
						ok
						@aX[_id_] += _sh_
						_prevD_ = _curD_
					next
				next
				# ...AND NOTHING STANDS CLOSER THAN ITS PITCH. Cohesion
				# recentres each cluster's members on their mean, so the
				# last of one cluster can be carried onto the first of
				# the next; the engine's separation ran before both
				# passes and does not run again. One sweep along each
				# level, left to right, pushes a node out to one slot
				# plus the two demands from the one before it.
				for _L_ = 1 to _max_ + 1
					_prv_ = 0
					for _k_ = _starts_[_L_] + 1 to _starts_[_L_ + 1]
						_id_ = _order_[_k_] + 1
						if _prv_ > 0
							_nMin_ = @aX[_prv_] + 1 + This._DemandOf(_xtra_, _prv_) +
								This._DemandOf(_xtra_, _id_)
							if @aX[_id_] < _nMin_  @aX[_id_] = _nMin_  ok
						ok
						_prv_ = _id_
					next
				next

				# ALIGNMENT IS THE LAST WORD, so it speaks again HERE.
				# The engine ends its coordinate pass with snapAlign, and
				# these two cluster passes -- cohesion and boundary air --
				# then moved whole columns a fraction of a slot. Every
				# chain the snap had made vertical became a near-miss
				# again, and the ROOT showed it worst: Balancer measured
				# 0.35 of a slot off the column it had been snapped onto.
				# Re-running the engine's own rule (never a Ring copy of
				# it -- the duplicated-logic law) restores exactness over
				# whatever the cluster passes chose.
				if @bUnitX
					_aXs_ = []
					for _i_ = 1 to _n_  _aXs_ + @aX[_i_]  next
					_aXs_ = StzEngineGraphLayoutSnapAlign(_csr_[1], _csr_[2],
						_outc_[1], _outc_[2], _order_, _starts_, 1.0,
						_xtra_, _aXs_, _aPeers_)
					if len(_aXs_) = _n_
						for _i_ = 1 to _n_  @aX[_i_] = _aXs_[_i_]  next
					ok
				ok
			ok
		else
			@bUnitX = 0
		ok
		@nLayerCount = _max_ + 1

		# The dummies STAY IN @aX/@aY for now, and that ordering matters:
		# _Normalise fits the bounding box to the canvas, so reading the
		# chains before it would capture RAW coordinates while the nodes
		# ended up normalised -- two frames, and the routes left the picture
		# through its top-left corner. Keeping them also makes _Normalise
		# reserve room for the routes, which is the point of having them.
		# _ExtractRoutes, called after, reads them back and trims.
		@nRealCount = _nReal_
		@aDumEdge = []
		_aDe8_ = _dumEdge_
		_nDe8_ = len(_aDe8_)
		for _iDe8_ = 1 to _nDe8_
			_de_ = _aDe8_[_iDe8_]
			@aDumEdge + [ "" + _aE0_[_de_[1]][:from],
			              "" + _aE0_[_de_[1]][:to], _de_[2] ]
		next

	# The ENGINE lays this out. The face used to carry its own Ring copy of
	# Fruchterman-Reingold: 443 ms for 40 nodes, 3.7 s for 120, 24.5 s for
	# 300 -- while the tier below had already been measured doing 10,000
	# nodes in 152 ms. A second implementation of what the layer beneath
	# already does does not stay equal, and this one had diverged by three
	# orders of magnitude on the path users actually take.
	def _LayoutForce()
		_n_ = len(@aIds)

		# a golden-angle seed: a FORMULA, so the layout reproduces
		_seed_ = []
		for _i_ = 1 to _n_
			_a_ = (_i_ - 1) * 2.399963229728653
			_r_ = 12 * sqrt(_i_)
			_seed_ + (_r_ * cos(_a_))
			_seed_ + (_r_ * sin(_a_))
		next

		# UNDIRECTED for layout: an edge pulls both ends together, so the
		# engine is handed each edge in both directions. Feeding only the
		# in-edges would let a node with no predecessors drift free of the
		# graph it belongs to.
		_aE_ = @oGraph.Edges()
		_eu_ = []  _ev_ = []
		for _e_ = 1 to len(_aE_)
			_u_ = This._IndexOf(_aE_[_e_][:from])
			_v_ = This._IndexOf(_aE_[_e_][:to])
			if _u_ > 0 and _v_ > 0
				_eu_ + (_u_ - 1)  _ev_ + (_v_ - 1)
				_eu_ + (_v_ - 1)  _ev_ + (_u_ - 1)
			ok
		next

		if len(_eu_) = 0
			# no edges: the seed spiral IS the layout, and repulsion alone
			# would only push it apart without saying anything
			@aX = []  @aY = []
			for _i_ = 1 to _n_
				@aX + _seed_[_i_ * 2 - 1]
				@aY + _seed_[_i_ * 2]
			next
			return
		ok

		_csr_ = _StzCsr(_ev_, _eu_, _n_)
		_k_ = sqrt((1000 * 1000) / _n_)
		# GS3: 0 lets the engine take the GPU above its line, 1 keeps the processor
		_mode_ = 0
		if StzLower("" + This._Opt(:Device, :Auto)) = "cpu"  _mode_ = 1  ok
		# an engine built before GS3 has no ForceOn: its layout is the processor's anyway
		try
			_out_ = StzEngineGraphLayoutForceOn(_csr_[1], _csr_[2], _seed_,
				This._Opt(:Iterations, 160), _k_, _mode_)
		catch
			_out_ = StzEngineGraphLayoutForce(_csr_[1], _csr_[2], _seed_,
				This._Opt(:Iterations, 160), _k_)
		done

		@aX = []  @aY = []
		for _i_ = 1 to _n_
			@aX + _out_[_i_ * 2 - 1]
			@aY + _out_[_i_ * 2]
		next

	# Fit the raw layout into the canvas. Without this a caller gets
	# coordinates in whatever range the layout happened to produce, which is
	# not a picture -- and it is why every layout above may emit raw numbers
	# and let ONE place do the fitting.
	# Read each long edge's chain out of the NORMALISED coordinates, then
	# drop the dummies. They exist to be laid out, not to be drawn: a
	# caller asking for Positions() must get its own nodes and nothing
	# else, or every consumer downstream learns to ignore nodes the graph
	# does not contain.
	# clusterKey per node index, 0 for "belongs to none". Dummies are never
	# in a cluster -- a long edge crossing a cluster's ranks must be free to
	# route around it, and pinning it inside would be the opposite of what
	# the constraint is for.
	# clusterKey per node index for the clusters at ONE nesting depth, 0 for
	# "in no cluster at that depth". Pass 0 for "any depth", which is what a
	# flat cluster list means.
	#
	# Depth is what makes nesting expressible at all: a node inside
	# Data-inside-Backend has one key at depth 1 (Backend) and another at
	# depth 2 (Data), and the two constraints are applied separately.
	def _ClusterOf(nCount, nDepth)
		_co_ = []
		for _i_ = 1 to nCount  _co_ + 0  next
		_cls_ = This._Opt(:Clusters, [])
		if NOT isList(_cls_)  return _co_  ok
		_k_ = 0
		_aCl7_ = _cls_
		_nCl7_ = len(_aCl7_)
		for _iCl7_ = 1 to _nCl7_
			_cl_ = _aCl7_[_iCl7_]
			if NOT (isList(_cl_) and len(_cl_) >= 2)  loop  ok
			_k_++
			if nDepth > 0
				_d_ = 1
				if len(_cl_) >= 3 and isNumber(_cl_[3])  _d_ = _cl_[3]  ok
				if _d_ != nDepth  loop  ok
			ok
			_aId6_ = _cl_[2]
			_nId6_ = len(_aId6_)
			for _iId6_ = 1 to _nId6_
				_id_ = _aId6_[_iId6_]
				_ix_ = This._IndexOf("" + _id_)
				if _ix_ >= 1 and _ix_ <= nCount  _co_[_ix_] = _k_  ok
			next
		next
		return _co_

	# The deepest nesting level any cluster declares.
	def _ClusterMaxDepth()
		_m_ = 0
		_cls_ = This._Opt(:Clusters, [])
		if NOT isList(_cls_)  return 0  ok
		_aCl5_ = _cls_
		_nCl5_ = len(_aCl5_)
		for _iCl5_ = 1 to _nCl5_
			_cl_ = _aCl5_[_iCl5_]
			if NOT (isList(_cl_) and len(_cl_) >= 2)  loop  ok
			_d_ = 1
			if len(_cl_) >= 3 and isNumber(_cl_[3])  _d_ = _cl_[3]  ok
			if _d_ > _m_  _m_ = _d_  ok
		next
		return _m_

	# Reorder each layer so a cluster's members sit TOGETHER, keeping the
	# sweep's sense of left-to-right.
	#
	# Groups are placed by their MEAN position in the order the sweep chose,
	# and inside a group the sweep's relative order is untouched -- so the
	# crossing work is respected wherever the constraint does not contradict
	# it. An unclustered node is its own group; merging them into one blob
	# would be a constraint nobody asked for, and would push clusters apart
	# for no reason.
	def _ClusterCompact(paOrder, paStarts, nMax, paClusterOf)
		_cc_ = 0
		_aV4_ = paClusterOf
		_nV4_ = len(_aV4_)
		for _iV4_ = 1 to _nV4_
			_v_ = _aV4_[_iV4_]
			if _v_ > 0  _cc_ = 1  exit  ok
		next
		if _cc_ = 0  return paOrder  ok

		_out_ = []
		for _L_ = 1 to nMax + 1
			_s_ = paStarts[_L_]
			_e_ = paStarts[_L_ + 1]
			_grp_ = []                      # [ key, [members], sumPos, count ]
			for _k_ = _s_ + 1 to _e_
				_v_ = paOrder[_k_] + 1
				_key_ = 0
				if _v_ >= 1 and _v_ <= len(paClusterOf)
					_key_ = paClusterOf[_v_]
				ok
				_at_ = 0
				if _key_ > 0
					for _gi_ = 1 to len(_grp_)
						if _grp_[_gi_][1] = _key_  _at_ = _gi_  exit  ok
					next
				ok
				if _at_ = 0
					_grp_ + [ _key_, [ paOrder[_k_] ], _k_, 1 ]
				else
					_grp_[_at_][2] + paOrder[_k_]
					_grp_[_at_][3] += _k_
					_grp_[_at_][4]++
				ok
			next
			_rank_ = []
			for _gi_ = 1 to len(_grp_)
				_rank_ + [ _grp_[_gi_][3] / _grp_[_gi_][4], _gi_ ]
			next
			_rank_ = sort(_rank_, 1)
			_aR3_ = _rank_
			_nR3_ = len(_aR3_)
			for _iR3_ = 1 to _nR3_
				_r_ = _aR3_[_iR3_]
				_fgA_ = _grp_[ _r_[2] ][2]
				_fgN_ = len(_fgA_)
				for _fgI_ = 1 to _fgN_
					_m_ = _fgA_[_fgI_]
					_out_ + _m_
				next
			next
		next
		return _out_

	def _ExtractRoutes()
		@aBendOf = []
		if len(@aDumEdge) = 0  return  ok
		_aDe2_ = @aDumEdge
		_nDe2_ = len(_aDe2_)
		for _iDe2_ = 1 to _nDe2_
			_de_ = _aDe2_[_iDe2_]
			_pts_ = []
			_aDn1_ = _de_[3]
			_nDn1_ = len(_aDn1_)
			for _iDn1_ = 1 to _nDn1_
				_dn_ = _aDn1_[_iDn1_]
				if _dn_ >= 1 and _dn_ <= len(@aX)
					_pts_ + [ @aX[_dn_], @aY[_dn_] ]
				ok
			next
			if len(_pts_) > 0
				@aBendOf + [ _de_[1], _de_[2], _pts_ ]
			ok
		next
		if @nRealCount > 0 and len(@aX) > @nRealCount
			_kx_ = []  _ky_ = []
			for _i_ = 1 to @nRealCount  _kx_ + @aX[_i_]  _ky_ + @aY[_i_]  next
			@aX = _kx_
			@aY = _ky_
		ok

	def _Normalise()
		_n_ = len(@aX)
		# THE LAYOUT'S OWN COORDINATE, kept before this pass rewrites it
		# into canvas pixels. A live diagram has to turn a cursor
		# position back into a layout position -- a drag only becomes a
		# pin once someone can say which slot the cursor is over -- and
		# that inverse needs the map this pass is about to discard.
		@aXRaw = []
		for _rk_ = 1 to _n_  @aXRaw + @aX[_rk_]  next
		_x0_ = @aX[1]  _x1_ = @aX[1]
		_y0_ = @aY[1]  _y1_ = @aY[1]
		for _i_ = 2 to _n_
			if @aX[_i_] < _x0_  _x0_ = @aX[_i_]  ok
			if @aX[_i_] > _x1_  _x1_ = @aX[_i_]  ok
			if @aY[_i_] < _y0_  _y0_ = @aY[_i_]  ok
			if @aY[_i_] > _y1_  _y1_ = @aY[_i_]  ok
		next
		_mx_ = This._Opt(:Margin, 70)
		_my_ = This._Opt(:Margin, 70)
		_sw_ = _x1_ - _x0_
		_sh_ = _y1_ - _y0_
		@nRawSpanX = _sw_
		@nRawSpanY = _sh_
		for _i_ = 1 to _n_
			if _sw_ > 0.000001
				@aX[_i_] = _mx_ + (@aX[_i_] - _x0_) / _sw_ * (@nW - 2 * _mx_)
			else
				@aX[_i_] = @nW / 2
			ok
			if _sh_ > 0.000001
				@aY[_i_] = _my_ + (@aY[_i_] - _y0_) / _sh_ * (@nH - 2 * _my_)
			else
				@aY[_i_] = @nH / 2
			ok
		next

#-- shared helpers ---------------------------------------------------------

func _StzScaleList(paVals, nLo, nHi)
	_n_ = len(paVals)
	_min_ = paVals[1]  _max_ = paVals[1]
	for _i_ = 2 to _n_
		if paVals[_i_] < _min_  _min_ = paVals[_i_]  ok
		if paVals[_i_] > _max_  _max_ = paVals[_i_]  ok
	next
	_o_ = []
	for _i_ = 1 to _n_
		if _max_ = _min_
			# every node equal: the MIDPOINT, not the low end -- a flat
			# metric should look deliberate, not look like the minimum
			_o_ + ((nLo + nHi) / 2)
		else
			_o_ + (nLo + (paVals[_i_] - _min_) / (_max_ - _min_) * (nHi - nLo))
		ok
	next
	return _o_

