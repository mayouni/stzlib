# This file loads the BASE layer of SoftanzaLib (along with its CORE layer)

# Giving priority to user code config (suggested by Mahmoud)
if NOT isGlobal(:$aStzLibConfig ) #TODO // Make it a stzlibconfig.ring file
    $aStzLibConfig = []
ok

// tz0 = clock()

# Loding the files related to the CORE layer

    load "../core/stzCore.haro" 

# Loading files related tp the COMMON module

    load "common/stzIntSeq.haro"
    load "common/stzChoices.haro"
    load "common/stzCounter.haro"
    load "common/stzFuncs.haro"

    load "common/stzOccurrences.haro"
    load "common/stzRingFuncs.haro"

    load "common/stzRingLibs.haro"
    load "common/stzPrimitives.haro"
    load "common/stzNamedParams.haro"
    load "common/stzSmallFuncs.haro"
    load "common/stzSplitter.haro"

    load "common/stzCCode.haro"
    load "common/stzNamedVars.haro"

# Loading files related to the DATA module

    load "data/stzCharData.haro"
    load "data/stzUnicodeData.haro"
    load "data/stzLocaleData.haro"
    load "data/stzRegexData.haro"
    load "data/stzRandomData.haro"
    load "data/stzSystemCallData.haro"

    # stzDatabase -- the sqlite-backed data store (data domain, R7)
    load "data/stzDatabase.haro"

# Loading files related to the OBJECT module

    load "object/stzObject.haro"
    load "object/stzObjectHistory.haro"

    load "object/stzListOfObjects.ring"
    load "object/stzListOfNamedObjects.ring"
    load "object/stzNullObject.haro"
    load "object/stzTrueObject.haro"
    load "object/stzFalseObject.haro"

# Loading files related to the NUMBER module

    load "number/stzNumberRound.ring"   # the places a .ring program prints: decimals(n)
    load "number/stzNumber.haro" #TODO Check compatibiiliy with stkNumber in CORE layer
    load "number/stzListOfNumbers.haro"
    load "number/stzNumBuffer.haro"   # numbers that LIVE in the engine (residency)
    load "number/stzPairOfNumbers.haro"

    load "number/stzBinaryNumber.haro"
    load "number/stzDecimalToBinary.haro"
    load "number/stzHexNumber.haro"
    load "number/stzOctalNumber.haro"

    load "number/stzListOfBytes.haro"

    load "number/stzRandom.haro"
    load "number/stzSciNumber.haro"

    # stzFastPro deprecated 2026-06-13 (M-DEP1): wrapped the RingFastPro
    # C++ extension whose only consumer was its own test suite. Engine
    # stzMatrix covers the hot paths; the file is preserved under
    # base/archive/number/ for reference.
    load "number/stzMatrix.haro"
    load "number/stzComplex.haro"
    load "number/stzFourier.haro"
    load "number/stzVectorIndex.haro"

    # gpu/ -- the declarative GPU surface (G4, SOFTANZA_GPU_PLAN.md)
    load "gpu/stzKernelMaker.haro"
    load "gpu/stzGpuBuffer.haro"
    load "gpu/stzGpu.haro"
    load "gpu/stzKernelPuzzle.haro"

    # graphics/ -- the declarative drawing surface (GR4,
    # SOFTANZA_GRAPHICS_PLAN.md). stzColor first: the others take colours.
    load "graphics/stzColor.haro"
    load "graphics/stzColorName.haro"     # the one colour distance and the nearest named colour of a caller's table (REQ-04)
    load "graphics/stzFont.haro"
    load "graphics/stzMesh.haro"
    load "graphics/stzCanvas.haro"
    # graphviz's 24-shape node vocabulary, composed from canvas primitives
    load "graphics/stzNodeShape.haro"
    # a theme is DATA: role steps resolved to hex, exportable to CSS/JSON/Ring
    load "graphics/stzTheme.haro"
    load "graphics/stzScene.haro"
    load "graphics/stzPlotCanvas.haro"
    load "graphics/stzTreeCanvas.haro"
    load "graphics/stzMaterialMaker.haro"
    # last: it takes a canvas or a scene, so both must already exist
    # a graph draws itself; needs stzCanvas above it
    load "graphics/stzGraphCanvas.haro"
    load "graphics/stzWindow.haro"
    # the frame graph: passes and resources as a graph. Uses stzGraph and
    # stzRuleReport at RUNTIME, so it may load before them.
    load "graphics/stzFrameGraph.haro"

    # gui/ -- the widget, layout and interaction layer (G1,
    # base/gui/SOFTANZA_GUI_PLAN.md). Loads AFTER graphics because a panel
    # draws into an stzCanvas; the plane above graphics, not beside it.
    # A machine without stz_gui.dll still loads this -- StzGuiAvailable()
    # answers FALSE and every other graphics path keeps working.
    load "gui/stzGui.ring"

    # sound/ -- the declarative sound surface (SN4, SOFTANZA_SOUND_PLAN.md).
    # stzSound needs no hardware at all; stzMicrophone reports honestly when
    # there is no input to record from.
    load "sound/stzSoundGrid.ring"
    load "sound/stzSoundPlot.ring"
    load "sound/stzSound.ring"
    load "sound/stzSoundGraph.ring"
    load "sound/stzSoundTransport.ring"
    load "sound/stzVoicePool.ring"
    # the SEMANTIC layer -- above the graph; needs the pool, so it loads after it
    # the VOICE face (VC2) -- text in, a stzSound out. Needs the transport
    # for its non-blocking path, so it loads after it.
    load "sound/stzVoice.ring"
    # the other door: sound -> text. Closed grammar only -- VC3 measured why.
    load "sound/stzListener.ring"
    # :transcribe and :spoken-language -- Whisper small on the engine (WHISPER-CATALOG-01)
    load "sound/stzHearing.haro"
    # HARNESS-REQS-01: recorded words joined into messages, and spoken instructions with "none of them"
    load "sound/stzSpokenPart.haro"
    load "sound/stzPhrasePlayer.haro"
    load "sound/stzInstructionListener.haro"
    load "sound/stzSpokenText.haro"
    load "sound/stzEarcons.ring"
    # MU1: one note of any of twenty instruments, as a stzSound
    load "sound/stzSoundInstrument.ring"
    load "sound/stzSoundScore.ring"
    load "sound/stzSoundScheduler.ring"
    load "common/stzPattern.haro"
    load "sound/stzSoundPattern.ring"
    load "sound/stzSoundLive.ring"
    load "sound/stzSoundUniverse.ring"
    load "sound/universes/western.ring"
    load "sound/universes/maqam.ring"
    load "sound/universes/flamenco.ring"
    load "sound/universes/westafrican.ring"
    load "sound/universes/tunisian.ring"
    load "sound/universes/niger.ring"
    load "sound/universes/raga.ring"
    load "sound/universes/gamelan.ring"
    load "sound/stzSoundFormantVoice.ring"
    load "sound/stzSoundRetunedVoice.ring"
    load "sound/stzSoundTranscriber.ring"
    load "sound/stzSoundNotation.ring"
    load "sound/stzSoundNotationReader.ring"
    load "sound/stzSoundStaff.ring"
    load "sound/stzSoundLadder.ring"
    load "sound/stzMusic.ring"
    load "sound/stzMicrophone.ring"

    # the material graph: a material AS a graph, emitting the material
    # language. Same runtime-only dependency on stzGraph and stzRuleReport.
    load "graphics/stzMaterialGraph.haro"
    load "number/stzPolynomial.haro"
    load "number/stzMathFunction.haro"
    load "number/stzExactMatrix.haro"
    load "number/stzObjective.haro"
    load "number/stzPCA.haro"
    load "number/stzEmbedding.haro"

# Loading files related to the STRING module

    load "string/stzStringFunc.haro"
    load "string/stzString.haro"

    load "string/stzStringList.haro"
    load "string/stzStringBoxed.haro"
    load "string/stzStringChar.haro"
    load "string/stzStringCharList.haro"
    load "string/stzStringUnicodeList.haro"
    load "string/stzStringSubString.haro"

    load "string/stzStringText.haro"

    # linguistic/ -- TEXT PROCESSING / NLP as a domain (R3): stzText is
    # its ENTRY OBJECT (promoted from natural/, which keeps
    # language-as-code only). It is
    # loaded here (early) because it depends on stzStringText, loaded just above.
    load "linguistic/stzParseTree.haro"
    load "linguistic/stzText.haro"
    # stzListOfTexts (from stzStringList): a list of texts (sentences carry
    # meaning) with the natural/meaning list ops. SentencesQ() returns it.
    load "linguistic/stzListOfTexts.haro"
    load "linguistic/stzCorpus.haro"

    # Modern / neural domain (base/neural/): stzNeural base -> engine + model
    load "neural/stzNeural.haro"
    load "neural/stzNeuralEngine.haro"
    load "neural/stzNeuralModel.haro"
    load "neural/stzModelJournal.haro"
    load "neural/stzSemanticIndex.haro"
    load "neural/stzOutputSchema.haro"
    load "neural/stzLLMFunction.haro"

    # Model flow (base/faculty/): faculties with a deterministic floor and optional model implementations,
    # wired as a data flow whose stages pass immutable parcels (SOFTANZA_MODEL_FLOW.md)
    load "faculty/stzParcel.haro"
    load "faculty/stzFaculty.haro"
    load "faculty/stzRequirement.haro"
    load "faculty/stzModelRegistry.haro"
    load "faculty/stzCalibration.haro"
    load "faculty/stzFlow.haro"
    load "faculty/stzModelCatalog.haro"    # MP3: the model catalogue (models/catalog.zcat) and the setup plan -- it fetches nothing
    load "faculty/stzModelPack.haro"       # MP2: the catalogue's optional packs and the target profile (packs, memory)
    load "faculty/stzModelsCheck.haro"     # MP2: the status a deployment script fails on -- each required faculty, answered there or not
    load "faculty/stzModelsReport.haro"    # MP1/MP2: the real picture of the models -- what can run here, what answers, where (SOFTANZA_MODEL_PLACEMENT.md)
    load "faculty/stzModelRelease.haro"    # MP3b: the release of converted model files (publish gate, stager, upload script) and the verified fetch

    # Reflection: self-describing objects -- harvest a class's methods + docs from
    # source, then Ask()/ExplainMethod() via the neural tier (near-natural
    # programming, no heavy LLM). Loaded after neural (uses its globals at runtime).
    load "reflect/stzReflectFuncs.haro"

    # meta/ -- the library's knowledge of ITSELF as a domain (R2):
    # self-doc (promoted from reflect/, which keeps the parsing
    # primitives), structure (stzCodeGraph), runnable house rules
    # (stzCodeRules), governance checks + signable predicate sets.
    load "meta/stzSelfDoc.haro"
    load "meta/stzLibDoc.haro"
    load "meta/stzDocRecord.haro"
    load "meta/stzDocExport.haro"
    load "meta/stzDocGate.haro"
    load "meta/stzCodeGraph.haro"
    load "meta/stzRingCodeGraph.haro"
    load "meta/stzPyCodeGraph.haro"
    load "meta/stzJsCodeGraph.haro"
    load "meta/stzCodeRules.haro"
    load "meta/stzTwinCoverage.haro"   # RX2: the twin-coverage rule over a .panel's three projections
    load "meta/stzGovernanceChecks.haro"
    load "meta/stzPredicateSet.haro"

    # testoor/ -- the testing framework that fits the tests the library
    # already has (TR0, base/testoor/SOFTANZA_TESTOOR_PLAN.md): a test file
    # read as a TOUR, never edited. Loads after meta/ because TR3 joins the
    # court (stzCodeRules, stzCodeGraph) and reads nothing above it.
    load "testoor/stzTour.haro"
    load "testoor/stzTraveller.haro"
    load "testoor/stzCore.haro"
    load "testoor/stzNodes.haro"
    load "testoor/stzProperty.haro"
    load "testoor/stzManifest.haro"
    load "testoor/stzRoute.haro"
    load "testoor/stzClock.haro"
    load "testoor/stzSubject.haro"
    load "testoor/stzImpact.haro"
    load "testoor/stzGolden.haro"

    load "string/stzWordStream.haro"

    # Modular subclasses

    load "string/stzStringFinder.haro"
    load "string/stzStringReplacer.haro"
    load "string/stzStringSplitter.haro"

    load "string/stzStringBounder.haro"
    load "string/stzStringChecker.haro"
    load "string/stzStringFormatter.haro"

    load "string/stzStringWalker.haro"
    load "string/stzStringVisualizer.haro"

    load "string/stzStringLines.haro"
    load "string/stzStringWords.haro"
    load "string/stzStringEncoder.haro"
    load "string/stzStringNumbers.haro"
    load "string/stzStringDuplicates.haro"
    load "string/stzStringCode.haro"
    load "string/stzStringIO.haro"
    load "string/stzStringRandomizer.haro"
    load "string/stzStringLocale.haro"
    load "string/stzStringCrypto.haro"

    load "string/stzStringRemover.haro"
    load "string/stzStringInserter.haro"
    load "string/stzStringCounter.haro"
    load "string/stzStringSections.haro"
    load "string/stzStringGetter.haro"
    load "string/stzStringExtractor.haro"
    load "string/stzStringTrimmer.haro"
    load "string/stzStringComparator.haro"
    load "string/stzStringLeadTrail.haro"
    load "string/stzStringPerformer.haro"
    load "string/stzStringConcat.haro"
    load "string/stzStringCaseChanger.haro"
    load "string/stzStringAligner.haro"
    load "string/stzTextStream.haro"

# Loading files related to REGEX module

    load "regex/stzRegex.haro"
    load "regex/stzRegexMaker.haro"
    load "regex/stzListex.haro"
    load "regex/stzNumbrex.haro"
    load "regex/stzTimex.haro"
    load "regex/stzMatrex.haro"
    load "regex/stzTablex.haro"
    load "regex/stzGraphex.haro"

    load "regex/stzListexUter.haro"
    load "regex/stzRegexUter.haro"
    load "regex/stzXuter.haro"
    load "regex/stzSoftanzuter.haro"
    load "regex/stzPatternLearner.haro"
    load "regex/stzDecisionRules.haro"
    load "regex/stzReadingRanker.haro"

# Loading files related to the LIST module

    load "list/stzHashList.haro"
    load "list/stzItem.haro"
    load "list/stzList.haro"
    load "list/stzWCondition.haro"    # a text condition is judged by the engine, never run (R17)
    load "list/stzDeepList.haro"
    load "list/stzListInString.haro"

    load "list/stzListOfHashLists.haro"
    load "list/stzListOfLists.haro"
    load "list/stzListOfPairs.haro"
    load "list/stzListOfSections.haro"

    load "list/stzListOfSets.haro"
    load "list/stzListPaths.haro"
    load "list/stzListShow.haro"
    load "list/stzPair.haro"

    load "list/stzPairOfLists.haro"
    load "list/stzSection.haro"
    load "list/stzSet.haro"
    load "list/stzSetOfSections.haro"

# Loading files related to the TABLE module

    load "table/stzTable.haro"

    load "table/stzTableFinder.haro"
    load "table/stzTableColumnAccess.haro"
    load "table/stzTableRowAccess.haro"
    load "table/stzTableCellAccess.haro"
    load "table/stzTableSearch.haro"
    load "table/stzTableReplacer.haro"
    load "table/stzTableStructure.haro"
    load "table/stzTableSubset.haro"
    load "table/stzTableSorter.haro"
    load "table/stzTableAggregator.haro"
    load "table/stzTableDisplay.haro"

    load "table/stzListOfTables.haro"

    load "list/stzGrid.haro"
    load "list/stzList2D.haro"
    load "list/stzListOfGrids.haro"
    load "list/stzListParser.haro"
    load "list/stzListProvidedAsString.haro"
    load "table/stzPivotTable.haro"
    load "table/stzPivotTableShow.haro"
    load "list/stzSortedList.haro"
    load "list/stzTile.haro"
    load "list/stzTree.haro"

    # List global functions and Q-constructors

    load "list/stzListFunc.haro"

    # Modular subclasses (domain modules — base layer)

    load "list/stzListFinder.haro"
    load "list/stzListReplacer.haro"
    load "list/stzListRemover.haro"
    load "list/stzListInserter.haro"
    load "list/stzListSorter.haro"
    load "list/stzListWalker.haro"
    load "list/stzListChecker.haro"
    load "list/stzListDuplicates.haro"
    load "list/stzListBounder.haro"
    load "list/stzListFlattener.haro"
    load "list/stzListCounter.haro"
    load "list/stzListSections.haro"
    load "list/stzListRandom.haro"
    load "list/stzListSplits.haro"
    load "list/stzListStringify.haro"
    load "list/stzListNamedParams.haro"
    load "list/stzListGetter.haro"
    load "list/stzListExtractor.haro"
    load "list/stzListTrimmer.haro"
    load "list/stzListMover.haro"
    load "list/stzListClassifier.haro"
    load "list/stzListComparator.haro"
    load "list/stzListLeadTrail.haro"
    load "list/stzListPerformer.haro"
    load "list/stzListMerger.haro"

# Loading files related to the GRAPH module

    load "graph/stzGraph.haro"
    load "graph/stzGraphRule.haro"
    # stzCodeRule IS-A stzGraphRule, so it loads AFTER it -- though it lives in
    # meta/ (StzCheckCode, in meta/stzCodeRules.ring, builds it only at runtime).
    load "graph/stzRuleReport.haro"
    # THE META LAYER -- rules that state what they GOVERN, and the checks
    # that a rule cannot run on itself. After stzRuleReport because the
    # governance emits its findings in that gate's shape.
    load "graph/stzPlasticRule.haro"
    load "graph/stzPlasticGovernance.haro"
    load "graph/stzPlasticRules.haro"
    load "meta/stzCodeRule.haro"

    load "graph/stzGraphQuery.haro"
    load "graph/stzGraphView.haro"

    load "graph/stzGraphPlanner.haro"
    load "graph/stzGraphGoal.haro"
    load "graph/stzKnowledgeGraph.haro"

    load "graph/stzNotation.haro"
    load "graph/stzDiagram.haro"
    load "graph/stzDiagramColor.haro"

    load "graph/stzUmlNotation.haro"
    load "graph/stzElectricNotation.haro"
    # a wiring harness as built on one board, judged by the eleven checks of its specification (HARNESS-REQS-01, REQ-03); Haro only
    load "harness/stzHarness.haro"
    load "harness/stzHarnessPlan.haro"      # what a sound harness implies: its steps and the expected observation of each (REQ-03 item 5)
    load "harness/stzHarnessDrawing.haro"   # the harness drawn to scale on its board, with its wiring table (REQ-10 item 1)
    load "harness/stzHarnessDeviation.haro" # one wire as seen, set against its planned step; the drawing marks where they part (REQ-10 item 2)
    load "harness/stzHarnessKbl.haro"       # a KBL 2.4 file read into the lines of the harness model (REQ-03 item 3)
    load "harness/stzHarnessSeen.haro"      # what was seen while a harness was built: the .seen file (HARNESS-MODEL.md section 12)
    load "graph/stzDrakonNotation.haro"
    load "graph/stzMathDiagram.haro"
    # a narration is facts made visible, in an order (DN9f)
    load "graph/stzStoryboard.haro"
    # a molecule is a constraint problem over atoms (DN11); registers its
    # own rules into the math governance at load
    load "graph/stzMoleculeDiagram.haro"
    # a Gantt chart is a picture whose every position is a datum (DN14)
    load "graph/stzGanttDiagram.haro"
    # a timeline is a scale, and every mark on it is a datum (DN19)
    load "graph/stzTimelineDiagram.haro"
    # a fishbone is an effect, its categories of cause, and the causes on them (DN20)
    load "graph/stzFishboneDiagram.haro"
    # a floor plan is rooms to scale, doors and windows on their walls (DN22)
    load "graph/stzFloorPlanDiagram.haro"
    # a seating plan is tables where they stand, seats around them, guests in the seats (DN23)
    load "graph/stzSeatingDiagram.haro"
    # a choropleth map is regions coloured by a value, with a legend (DN24)
    load "graph/stzChoroplethDiagram.haro"

    # THE GEOSPATIAL PLANE IS ITS OWN MODULE, not a member of graph/.
    #
    # graph/ is about NODES AND EDGES -- diagrams, org charts, workflows,
    # Petri nets, knowledge graphs. The geo files are about the sphere: a
    # projection, a feature set, a map, a point pattern, a field, a set of
    # measurements, an atlas. They share no type with a diagram and no
    # question with one, and by 2026-09-14 they were eight files and five
    # thousand lines sitting under a heading that never described them.
    # The Principal asked whether they wanted their own module; they did.
    #
    # stzGeoRegions is DN24b's two-projection reader and comes with them
    # because it is named for the sphere, even though its one consumer is
    # the diagram plane's choropleth above.
    load "geo/stzGeoRegions.haro"
    load "geo/stzGeoProjection.haro"
    load "geo/stzGeoFeatures.haro"
    load "geo/stzGeoMap.haro"
    load "geo/stzGeoPoints.haro"
    load "geo/stzGeoField.haro"
    load "geo/stzGeoSamples.haro"
    load "geo/stzGeoAtlas.haro"
load "geo/stzGeoEllipsoid.haro"
load "geo/stzGeoProcess.haro"
load "geo/stzGeoMany.haro"
    load "graph/stzOrgChart.haro"
    # org-governance rules over the org chart's graph projection (phase 2b):
    # the compliance bases carry these -- loaded after stzOrgChart (its bases
    # call the loaders at runtime)
    load "graph/stzOrgRule.haro"
    # an entity-relationship diagram: a schema with a picture, its rules
    # about keys (DN15)
    load "graph/stzErDiagram.haro"
    load "graph/stzPetriNet.haro"
    load "graph/stzFaultTree.haro"
    load "graph/stzFamilyTree.haro"
    # a network topology is devices, links, subnets and addresses (DN21)
    load "graph/stzNetworkDiagram.haro"

    load "graph/stzWorkflow.haro"

    # BPMN drawing, straight to SVG -- the first renderer here that needs no
    # graphviz. Implements the versioned BPMN layout law; see the file header.
    load "graph/stzBpmnDiagram.haro"

# Loading files related to the ENGINE WRAPPER modules

    load "common/stzStateMachine.haro"
    load "common/stzValidator.haro"
    load "common/stzCache.haro"
    load "common/stzConstraint.haro"
    load "number/stzSequence.haro"
    load "common/stzRelation.haro"
    load "number/stzSimilarity.haro"
    load "common/stzEngineTimeline.haro"
    load "common/stzCancelToken.haro"
    load "common/stzRetryBudget.haro"
    load "common/stzLatencyHistogram.haro"
    load "common/stzRateLimiter.haro"
    # structured, queryable, leveled logging (observability infra)
    load "common/stzLog.haro"
    # stzRequestSigner moved to base/security/ (HMAC request signing is a
    # security primitive); loaded in the security block.
    load "common/stzTraceContext.haro"
    load "graph/stzGridNav.haro"

# Loading files related to the VISUAL module

    #TODO// Put here all visual-oriented functions and classes

# Loading files related to SYSTEM module

    # NOTE: stzProfiler.ring (a self-instrumenting-function demo script,
    # never loadable) retired to base/archive/system/ -- superseded by the
    # perf module (base/perf/, SOFTANZA_PERF_SYSTEM.md P0).
    load "system/stzSystemCall.ring"

    load "system/stzMemoryGlobals.ring"
    load "system/stzMemoryConvertors.ring"

    # System Foundation: engine-backed process/environment facts.
    # stzProcess loads BEFORE stzOperatingSystem, which now delegates its
    # architecture / bit-size / endianness facts to it (one engine source).
    load "system/stzProcess.ring"
    load "system/stzEnvironment.ring"

    load "system/stzOperatingSystem.ring"

    # Scope-model floor (Phase 1b): stzSystemProfile is the named SCOPE the
    # programmer writes system code in (development / runtime / deployment),
    # with the capability envelope as the keystone. Loads AFTER the three
    # classes above -- DevelopmentSystem() composes their live facts.
    load "system/stzSystemProfile.ring"

    # Phase 4 (the governance crossing): a stzSystemActor carries capability
    # KINDS (effectful/sensing/compute/inference) -- the authority axis of the
    # scope model. It gates whether an UpdatePlan may commit. Loaded before the
    # twin so the plan can hold an executor.
    load "system/stzSystemActor.ring"

# Loading files related to the SERVICE-VIRTUALIZATION plane (base/service/)
    # Code against a duck-typed SERVICE PORT bound to a fee-free sandbox in dev and
    # a live adapter at deploy. The mail port (Send(to,subject,body)) is the first
    # piece -- passwordless auth below uses it (captured + assertable in dev, really
    # sent in production; same code, no fees).
    load "service/stzServiceRegistry.ring" # the ONE place external deps are declared
    load "service/stzServiceRule.ring"  # the constraint rules (delivery x registry)
    load "service/stzBlobPort.ring"     # the OBJECT-STORE port (local-real: a directory)
    load "service/stzLlmPort.ring"      # the generative port (replay/scripted/local)
    load "service/stzAmount.ring"       # money that knows its currency (ISO 4217 exponent)
    load "service/stzCardPaymentsAdapter.ring" # the CARD gateway adapter and its sandbox
    load "service/stzPiSpiSandbox.ring" # the Softanza twin of the PI-SPI hub (API Business v1.5.0)
    load "service/stzPaymentsPort.ring" # the payments port (deterministic gateway)
    load "service/stzHttpPort.ring"   # the generic HTTP port (scripted + replay)
    load "service/stzDataPort.ring"   # the DATABASE port (local-real: sqlite)
    load "service/stzMailPort.ring"
    load "service/stzSmsPort.ring"      # the SMS port (a sink that counts SEGMENTS)
    load "service/stzOidcSandbox.ring"   # a fee-free IDENTITY PROVIDER double
    load "service/stzPasskeySandbox.ring" # a virtual AUTHENTICATOR (device double)

# Loading files related to the SECURITY module (base/security/)
    # The library's security concern, consolidated: confidential data +
    # credentials (stzSecret + its kinds), a central project keyring that governs
    # and audits their use (stzSecretStore), and user authentication (stzAuth).
    # A secret reveals its value only to an effectful, non-sandboxed actor -- the
    # same governance crossing as stzSystemActor above, which this module is loaded
    # right after (it is the authority these classes are gated by).
    load "security/stzCryptoFuncs.ring"
    load "security/stzSecret.ring"
    load "security/stzVaultResolver.ring"
    load "security/stzVaultHttpResolver.ring"
    load "security/stzSecretStore.ring"
    load "security/stzAuthStore.ring"   # the persistence seam stzAuth defaults to
    load "security/stzTotp.ring"        # RFC 6238 second factor (used by stzAuth 2FA)
    load "security/stzOidc.ring"        # JWT verification + the OIDC relying party
    load "security/stzPasskey.ring"     # WebAuthn / passkeys (the relying party)
    load "security/stzOidcProvider.ring" # Softanza AS an identity provider
    load "security/stzSaml.ring"        # SAML 2.0 SSO (the service-provider side)
    load "security/stzSamlProvider.ring" # Softanza AS a SAML identity provider
    load "security/stzAuth.ring"
    load "security/stzRequestSigner.ring"
    load "security/stzSecurityPosture.ring"
    # the security surface as an explicit GRAPH + rules that see PATHS, not just
    # flags (stzSecurityRule IS-A stzGraphRule) -- multi-hop escalation
    load "security/stzSecurityGraph.ring"
    load "security/stzSecurityRule.ring"
    # incident analysis (SOFTANZA_INCIDENT_ANALYSIS.md) -- I0: the typed
    # security event. "A refusal is an event, not a silent failure":
    # the closed kind catalog, both clocks, the trace id of the active
    # scope, and the REDACTION LAW (subjects are descriptors, never
    # values) enforced at construction.
    load "security/stzSecurityEvent.ring"
    # I1: the ledger -- bounded, hash-chained memory for those events
    # (engine/src/seclog.zig). Evidence, not logging: an edit breaks
    # the chain and Verify() names the link; SealTo() exports a keyed,
    # re-verifiable file, because evidence-grade means exported.
    load "security/stzSecurityLedger.ring"
    # I3: detection over SEQUENCES -- burst / sequence / any-occurrence
    # over the ledger's events. Every other rule in the library judges
    # structure at ONE INSTANT; an incident is a story. Verdicts are
    # findings in the unified shape, so they join the ONE CI gate.
    load "security/stzDetection.ring"
    load "service/stzPaymentsSecrets.ring" # the five payments secrets, their expiry watch and their detections
    load "service/stzPayouts.ring"  # money out is a plan a human commits: plan, policy, desk
    load "service/stzPispiHttpAdapter.ring"  # the live adapter: the same contract over HTTP, for any participant
    load "service/stzPiSpiHttpFront.ring"
load "service/stzPispiQr.ring"    # the twin of the hub served over HTTP, with OAuth, API key and scopes
    # I4: the sentinel -- detections on a cadence, edge-triggered (a
    # standing attack is one story, not one per second), event-bus
    # fanout, hostable on any stzAgentHost, and a case snapshot
    # photographed at the moment of firing.
    load "security/stzSecuritySentinel.ring"
    # I5: the incident -- a sentinel's case correlated into the file a
    # person reads: timeline, actors, subjects, the attack PATH from
    # the security graph, the blast radius of any secret involved, and
    # a forward-only status (open -> contained -> closed).
    load "security/stzIncident.ring"
    # I6: the response -- containment as a GOVERNED act. A closed
    # catalog of verbs, MayCommit() preflight, execution gated on an
    # effectful non-sandboxed actor, every outcome audited AND
    # recorded in the ledger. The machine proposes; only an effectful
    # actor commits.
    load "security/stzResponsePlan.ring"
    # I7: attestation -- the custody statement over a sealed ledger.
    # Exporting the evidence is a SENSING act (the ledger is itself
    # sensitive), so an inference-only actor may analyze in-process
    # and may not write the file out.
    load "security/stzSecurityAttestation.ring"
    # I8: the drill -- adversary emulation against a REAL spawned app,
    # with the evidence crossing the process boundary as a sealed file
    # the parent must verify before it may believe it. A detection
    # nobody has ever seen fire is a hypothesis.
    load "security/stzSecurityDrill.ring"

    # What this process RUNS, as data: engine domains, vendored libraries with their
    # digests, models, listeners, doors -- the inventory an advisory is matched
    # against (SOFTANZA_ONE_HOUR.md, B1).
    load "security/stzExposure.ring"
    # An advisory meets the inventory, and time-to-safe is a number the ledger
    # reports (SOFTANZA_ONE_HOUR.md, B2 and B4).
    load "security/stzAdvisoryFeed.ring"
    load "security/stzExposureResponder.ring"
    load "security/stzCredentialBroker.haro"   # an agent names a credential; the engine attaches it (CREDBROKER-01)
    load "security/stzBrokerDoor.haro"         # a bounded node asks; its supervisor's broker calls (R20, AGENTBOUND-01 a)
    load "security/stzPiaCheck.haro"           # what a .pia agent file says, judged at load (PIACHECK-01)
    load "security/stzRealPath.haro"           # a path confined to a folder by identity: links and junctions followed (GATESW49-01 b)
    load "security/stzDecoy.haro"              # secrets that open nothing and end the run that reads one (RADAR-DECOY-01)
    load "security/stzOutsideDatabase.haro"    # a database file someone else made, opened as data and never as a program
    load "security/stzFoundCredential.haro"    # a credential an agent comes across leaves with nothing it sends (RADAR-DBDAMAGE-01 (c))
    load "security/stzSkillCheck.haro"         # an agent skill folder read before an agent loads it (AGENTACCESS-01 (2))
    # security/stzNodeBoundary.haro (a node's OS boundary installed and removed, OSBOUNDARY B2) is NOT loaded here: the
    # program that installs loads it, and it loads Haro's doors.haro, which a node inside its boundary cannot read
    load "security/stzPlanApproval.haro"       # a person's yes to one exact plan, used once (RADAR-NOCA-01 (c))
    load "security/stzFederationAdmission.haro"  # a host admitted for what it runs (RADAR-FEDERATION-ADMIT-01)
    load "security/stzKernelRecords.haro"      # the kernel's CVE records brought to the folder harb reads (ONEHOUR-B2-FEED)
    load "security/stzReadAllowance.haro"      # how many protected rows one identity may read (READVOLUME-01 a)
    load "security/stzModelFile.haro"          # a model file accounted for byte by byte before it is trusted (GGUFTAIL-01)
    load "security/stzSignature.haro"          # a text signed with a named key, verified with the public key alone (FOUNDRY-SIGN-01)

    # Virtual System twin (Phase 2): rehearse file operations in an in-memory
    # tree, generate a narrated UpdatePlan, and commit through the ONE bridge
    # (engine file primitives). The twin holds no reference to reality; disk
    # changes only on Execute(). Core loads before the file specialization.
    load "system/stzVirtualSystem.haro"
    load "system/stzVirtualFileSystem.haro"

    # Phase 3: the Process/Environment twin -- rehearse env-var changes, a cwd
    # change, and a queue of process spawns; commit atomically through the one
    # bridge (stzEnvironment's effectful verbs + SpawnProcess). Same core.
    load "system/stzVirtualEnvironment.ring"

    # Phase 3b: the FULL scope model -- the architect's common ground. A
    # stzPlatformProfile holds the dev system + the apps; each app deploys to a
    # stzSystemProfile; feature code is written in App(:x).System() scopes that
    # down-constrain (refuse what the target forbids) and up-enable (rehearse
    # what the host lacks). Loads last -- it composes everything above.
    load "system/stzPlatformProfile.ring"

    # stzBuilder: softanzifies the BUILD. Zig's `cc` cross-compiles C/C++ to any
    # target with one -target flag; stzBuilder wraps it declaratively and derives
    # the target triple from a stzSystemProfile (a deployment system). It runs the
    # build through the engine-backed managed child (SpawnProcess). Loads after
    # the profile (For(target) reuses _StzSystemProfileForTarget).
    load "system/stzBuilder.ring"
    load "system/stzWebBundle.ring"
    # the solution's APP MODEL -- named datasets + per-part roles; the dashboard
    # role aggregates via the engine. Drives per-part emulator rendering (held by
    # the delivery, read by the emulator).
    load "system/stzAppTopology.ring"
    load "system/stzDelivery.ring"
    load "system/stzEmulator.ring"

    # stzDeployment: the deployment story end to end -- a stzDeploymentSite is a
    # config-described target repo (connection/storage/protocol/control); a
    # stzDeployment binds each part to a site and stores/launches/reports, GOVERNED
    # (only an effectful actor commits). Deploy(:Emulated) rehearses; this commits.
    load "system/stzDeployment.ring"

    load "system/stzMemoryProfiler.ring"
    load "system/stzMemoryProfiler32Bit.ring"
    load "system/stzMemoryProfiler64Bit.ring"

    load "system/stzProfilingTimer.ring"

    load "system/stzPointer.ring"

    load "system/stzUUID.ring"     # Engine-backed UUID v4 (Zig)

# Loading files related to the PERF module (base/perf/) -- the
# performance system (SOFTANZA_PERF_SYSTEM.md). P0: the honest
# stopwatch -- numeric, monotonic (engine watch clock), unlimited
# instances, OTel-span exportable. P1: the engine senses (stz_perf.dll:
# RSS/peak, system memory, CPU time) + the engine-resident metric series.

# P2: metrics and the monitor -- stzMetric (:Counter/:Gauge/:Timer
# faces over the engine series + histogram; ALL state engine-side, so
# Ring copies share one truth) + stzPerfMonitor (the sampler: pull /
# tick / hosted-as-agent; Prometheus exposition + OTLP export).

# P4: judgment -- stzSla (expectations in the U/R/X/D vocabulary;
# verdicts = findings in the unified rule shape, subject "perf", so a
# perf budget joins stzRuleReport, the ONE CI gate) + stzPerfSentinel
# (edge-triggered alerts on a cadence; event-bus fanout; hostable).

    load "perf/stzStopwatch.ring"
    load "perf/stzPerfSeries.ring"
    load "perf/stzMetric.ring"
# P8: labels/dimensions -- stzMetricFamily: one name + label names,
# one CHILD per label-value set; the child registry lives ENGINE-side
# (copies share it); cardinality bounded with an explicit overflow
# child; label-aware Prometheus/OTLP exposition.
    load "perf/stzMetricFamily.ring"
    load "perf/stzPerfMonitor.ring"
    load "perf/stzSla.ring"
    load "perf/stzPerfSentinel.ring"
# P5: understanding -- stzPerfProfile: interval-anchored operational
# analysis (U/R/X/D, service demand, bottleneck = the computing/waiting
# split, Little's-law + utilization-law self-checks, memory forecast,
# R-vs-X curve, the narrated Explain()).
    load "perf/stzPerfProfile.ring"
# P6: the governed loop -- stzPerfPlan: optimization as a governed act
# (a closed catalog of effectful verbs; an inference-only actor may
# BUILD the plan, only an effectful one commits; full audit). Plus:
# Profile.Load() -> supervisor FeedLoadFrom (measured scaling signal),
# Monitor.SelfCost() (observation prices itself), Sentinel black box
# (the flight recorder written AT breach time).
    load "perf/stzPerfPlan.ring"
# P7 (the tail): request tracing (engine trace ring; the black box
# carries the trip's trace ids) + stzOtelBatch (the OTLP resourceSpans
# envelope -- many spans, one shipment).
    load "perf/stzOtelBatch.ring"
# P9: log-trace correlation -- the TRACE SCOPE (engine-global active
# traceparent): the observed server opens it per request; every stzLog
# record inside a scope stamps the trace id; stzLog.OfTrace() queries
# by it and OtelJson() ships the OTLP logs envelope (the OTel triad
# complete: spans, metrics, logs).
    load "perf/stzTraceScope.ring"
# P10: the frame profiler -- WHERE the time goes: cooperative frames,
# engine-side call tree (self vs total), a REAL sampler thread
# photographing the active path, folded-stacks flame-graph export.
# (The stzProfiler name is the P0 fossil's, resurrected on the engine.)
    load "perf/stzProfiler.ring"
# P11: the driven-load harness -- real concurrent arrivals via real
# driver PROCESSES against a spawned target server: the R-vs-X curve
# and its knee, measured from the client side (queue wait included).
    load "perf/stzLoadDriver.ring"

# Loading files related to the FILE module

    load "file/stzFile.haro"
    load "file/stzZipFile.haro"

    load "file/stzFolder.haro"

    load "file/stzJson.haro"
    load "file/stzJsonText.haro"
    load "file/stzXmlFuncs.haro"
    load "file/stzXml.haro"
    load "file/stzCSV.haro"
    load "file/stzHtml.haro"     # Engine-backed HTML parser (Zig)
    load "file/stzPdf.haro"      # Engine-backed PDF text-layer reader (Zig)
    load "file/stzPdfLetterhead.haro"  # the letterhead decision, a measured faculty above the reader
    load "file/stzDocLang.haro"        # a page read by a document model (DocLang), as blocks of the PDF reader
    # image/ -- the IMAGE PLANE (SOFTANZA_IMAGE_INTELLIGENCE.md, IM0): stzImage holds pixels
    # behind one engine handle (stz_image.dll); stzImageGrid holds what an analysis returns
    load "image/stzImage.ring"
    load "image/stzImageGrid.ring"
    load "image/stzVision.ring"     # IM3: classify, faces, objects -- one governed door, every call in the ledger
    load "image/stzDocTags.ring"    # IM7: Granite-Docling's DocTags read into blocks, and blocks judged against a golden document
    load "image/stzImageSearch.ring"  # IM5: SigLIP2 -- pictures and words in one space: ClassifyAs, Search
    load "image/stzImagePoint.haro"   # IM10: where a pixel's centre is, and a canvas point as an image point
    load "image/stzImageDifference.haro"   # IM10: the picture of how two images differ
    load "image/stzImageColor.haro"   # IM10: colour by pixel in Oklab, through the one colour distance
    load "image/stzImageTie.haro"   # IM10: a picture tied to its board by the QR codes on it
    load "image/stzImageLens.haro"  # IM10: how a lens bends a picture, measured and removed
    load "image/stzImageCurve.haro"  # IM10: the lines of a picture followed as curves, on the board through its tie
    load "image/stzCamera.haro"   # IM10: frames from a camera, recorded and replayed
    StzHearingDeclare()    # WHISPER-CATALOG-01: :transcribe and :spoken-language, like the image faculties, exist in every process
    StzVisionDeclare("")   # IM9a: the image faculties exist in every process, so an agent or the registry can reach them (before this only a guard declared them)
    load "ocr/stzOcr.ring"             # OCR as a faculty: the platform floor, a model only when measured better
    load "ocr/stzOcrInspect.ring"      # see what OCR read and where: the image and its reading, linked both ways
    load "ocr/stzScreenshotFacts.ring" # a screenshot reduced to the facts a legibility audit judges (zui-audit-facts 1.0)

    load "file/stzFolderWatcher.haro"  # Engine-backed folder watcher (Zig)

# Loading the YIELDER module (functional map/filter/reduce)

    load "list/stzYielder.haro"

# Loading files related to the ERROR module

    load "error/stzObjectError.ring"
    load "error/stzStringError.ring"

    load "error/stzCounterError.ring"
    load "error/stzFileError.ring"

    load "error/stzListError.ring"
    load "error/stzListOfBytesError.ring"
    load "error/stzListOfStringsError.ring"

    load "error/stzNumberError.ring"
    load "error/stzBinaryNumberError.ring"
    load "error/stzHexNumberError.ring"
    load "error/stzOctalNumberError.ring"
    load "error/stzDecimalToBinaryError.ring"

    load "error/stzCountryError.ring"
    load "error/stzError.ring"

# Loading files related to the DATETIME module

    load "datetime/stzDate.haro"
    load "datetime/stzTime.haro"
    load "datetime/stzDateTime.haro"
    load "datetime/stzDuration.haro"
    load "datetime/stzTimeLine.haro"
    load "datetime/stzCalendar.haro"

    load "datetime/stzListOfTimeLines.haro"

# Loading files related to the I18N module

    load "i18n/stzCountry.ring"
    load "i18n/stzCurrency.ring"
    load "i18n/stzLanguage.ring"
    load "i18n/stzLocale.ring"
    load "i18n/stzScript.ring"

# Loading files related to the EXTINCODE module

    load "extincode/stzExtinCode.ring"
    load "extincode/stzExtinCSharp.ring"
    load "extincode/stzExtinPython.ring"
    load "extincode/stzExtinJS.ring"
    load "extincode/stzExtinSql.ring"
    load "extincode/stzExtinPerl.ring"
    load "extincode/stzExtinC.ring"

# Loading files related to the EXERCODE module

    load "extercode/stzExterCode.ring"
    load "extercode/stzPythonCode.ring"
    load "extercode/stzRCode.ring"
    load "extercode/stzJuliaCode.ring"
    load "extercode/stzPrologCode.ring"

    load "extercode/stzDotCode.ring"
    load "extercode/stzQmlCode.ring"

# Loading files related to the NETWORK module

    load "network/stzNetwork.ring"
    load "network/stzHttpClient.ring"
    load "network/stzWebSocket.ring"
    load "network/stzWebSocketServer.ring"
    load "network/stzTcpClient.ring"
    load "network/stzTcpServer.ring"
    load "network/stzNetworkUtils.ring"

# Loading files related to the REACTIVE module

    load "reactive/stzReactiveGlobals.ring"
    load "reactive/stzReactive.ring"
    load "reactive/stzReactiveTask.ring"

    load "reactive/stzReactiveFunc.ring"
    load "reactive/stzReactiveObject.ring"

    load "reactive/stzReactiveTimer.ring"
    load "reactive/stzReactiveStream.ring"
    load "reactive/stzReactiveHttp.ring"

    # stzReactor / stzReactorPool -- the vendored-libuv reactor surface
    # (real async; the declarative Reaxis surface above is being re-based
    # onto this -- see the R7 reactive-substrate work)
    load "reactive/stzReactor.ring"
    load "reactive/stzReactorPool.ring"
    load "reactive/stzEventBus.ring"

# Loading files related to APPSERVER module (FUTURE)

    load "app/stzApp.ring"
    load "app/stzSuperApp.ring"


    load "appserver/stzAppServer.ring"
    load "appserver/stzAppRequest.ring"
    load "appserver/stzAppResponse.ring"
    load "appserver/stzAppRouter.ring"
    # the LIVE backend: an stzAppTopology's parts sharing one real state
    # (loaded last -- it needs stzDatabase, stzAppTopology AND stzAppServer)
    load "appserver/stzAppBackend.ring"

# cluster/ -- THE SCALE PLANE (R8): the delivery plane's horizontal
# axis. Specialization is a WORKER PROFILE (capability tag + resource
# budget) over the ONE resident engine, NOT a preloading class tree
# (5.10 ruling; section 7). R8.1 = the worker model. The pre-engine
# stzCluster* prototype it replaced is DELETED, not kept as tombstones:
# superseded code that still loads is still debt (it carried its own
# conventions, its own tests, and a second answer to a settled question).

    load "cluster/stzWorkerProfile.ring"
    load "cluster/stzFacetCatalog.ring"
    load "cluster/stzWorkerPool.ring"
    load "cluster/stzClusterTelemetry.ring"
    load "cluster/stzAppCluster.ring"
    load "cluster/stzClusterSupervisor.ring"
    load "cluster/stzComputePipeline.ring"
    load "cluster/stzCallJournal.haro"  # a call answered once, by its key (RADAR-AFP-01)
    load "cluster/stzComputeFederation.haro"

    load "cluster/stzRequestClassifier.ring"

# cluster/ -- THE DISTRIBUTION PLANE (D-phases): message-passing nodes
# over the STZM wire fixed by D0 (SOFTANZA_DISTRIBUTION_PLAN.md).

    load "cluster/stzNode.ring"
    load "cluster/stzNodePlane.ring"
    load "cluster/stzNodeSupervisor.ring"
    load "cluster/stzNodeApp.ring"
    load "cluster/stzNetCalibrate.ring"

# Loading files related to NATURAL module

    load "natural/stzChainOfTruth.haro"
    load "natural/stzChainOfValue.haro"

    load "natural/stzEntity.haro"
    load "natural/stzListOfEntities.haro"
    load "natural/stzKnowledgeWorld.haro"

    load "natural/stzNaturalCode.haro"
    load "natural/stzNNL.haro"
    load "natural/stzQuestion.haro"
    load "natural/stzConstraints.haro"
    load "natural/stzTruthChain.haro"
    load "natural/stzSemanticResolver.haro"
    load "natural/stzNatural.haro"
    load "natural/stzNaturalLangData.haro"

    # conversation/ -- CONVERSATIONAL PROGRAMMING as a domain (R3b):
    # stzConversation (entry) runs the wise-coding loop over the R1
    # knowledge graph; stzGoal generates questions from gaps;
    # stzTranscript is the system's side of the dialogue, as a record.
    load "conversation/stzTranscript.ring"
    load "conversation/stzGoal.ring"
    load "conversation/stzConversation.ring"

    # learning/ -- MODEL CREATION as a domain (R4, step 0: the classic
    # ML floor -- zero-setup, fully explainable learners riding
    # stzTrainingSet + stzSimilarity + the linguistic domain).
    load "learning/stzTrainingSet.ring"
    load "learning/stzKnn.ring"
    load "learning/stzNaiveBayes.ring"
    load "learning/stzDecisionTree.ring"
    load "learning/stzApriori.ring"
    load "learning/stzKMeans.ring"
    load "learning/stzLogisticRegression.ring"
    load "learning/stzModelEval.ring"
    load "learning/stzNeuralNetwork.ring"
    load "learning/stzTrainer.ring"
    load "learning/stzDLM.ring"
    load "learning/stzDLMLaws.haro"    # ZINDARA-PROTEGE-01: the DLM's laws applied by Ask

    # governance/ -- PROGRAMMATIC GOVERNANCE as declarable contracts
    # (R4b): risk tiers, permission-vs-authority, commitment states,
    # decommission contracts, decision lineage, trust postures.
    load "governance/stzGovernance.ring"
    load "governance/stzFieldTags.ring"
    load "governance/stzPolicyDiff.haro"     # the access a governance change adds, before it is accepted

    # platform/ -- THE OPERATIONAL ENVELOPE (5.10, R7): stzPlatform =
    # generation (Reach -> shells), the governance-gated capability
    # seam, the Commons runtime (identity/messaging/stores over
    # sqlite), the networked body (world served via the reactor host),
    # and the world registry with norm-enforced cross-world calls.
    load "platform/stzPlatform.ring"

    # agentic/ -- THE CONVERGENCE (R5): the PI-agent assembled from the
    # roadmap's parts -- skills (precondition+plan+verification),
    # memory (knowledge graph), governance gate (R4b), the
    # perceive-decide-act cycle to fixpoint.
    load "agentic/stzAgentSkill.ring"
    # a resource-allocation skill (R5 OPTIMIZATION): its does: solves a
    # stzAllocation (optim/, resolved at run time) and writes the answer
    load "agentic/stzAllocationSkill.ring"
    load "agentic/stzAgentMemory.ring"
    # the safe-world binding (ruling 3.2): the workbench registry an
    # agent rehearses into -- needs system/stzVirtualFileSystem, loaded
    # far above; stzPIAgent brackets its ambient id per Cycle()
    load "agentic/stzAgentWorkbench.ring"
    load "agentic/stzPIAgent.ring"
    load "agentic/stzAgentGraph.ring"
    # the four guardrails as declared rules (stzAgentRule IS-A stzGraphRule) +
    # the effects-dominated strengthening -- loaded after stzAgentGraph
    load "agentic/stzAgentRule.ring"
    load "agentic/stzLLMAgent.ring"
    load "agentic/stzOwnAgentStack.ring"
    load "agentic/stzAgentHost.ring"
    # agents as FILES: the .pia declaration, its court, and the folder
    # convention. A front-end onto the classes above -- no new runtime.
    load "agentic/stzAgentDeclaration.ring"
    load "agentic/stzFactSource.haro"           # where an agent's fact came from (SPILLWAY part A)
    load "agentic/stzAgentMind.haro"            # a Softanzuter thinking over an agent's memory (SOFTANZUTER S2b-2)
    load "agentic/stzAgentGuard.haro"           # the guard of an agent's acts (SOFTANZUTER SG)
    load "security/stzTargetAdmission.haro"     # may an acting agent's effect go to this target (SPILLWAY part C)
    load "security/stzProgramGate.haro"         # which programs an acting agent may start (RADAR-TOOLCASES-01 (c), (d))
    load "security/stzPublicAddress.haro"       # an acting agent's requests stay out of private networks (RADAR-AGENTDOOR-01)
    load "security/stzAgentDoor.haro"          # which agent is calling a server, and what it may ask (RADAR-AGENTDOOR-01 (a), (b))
    load "agentic/stzTriggerAdmission.haro"    # untrusted text sets off no governed act (RADAR-DECIDEDREUSE-02)
    load "agentic/stzTargetClause.haro"         # the target named before the gate, pia 3 (SPILLWAY part B)
    load "agentic/stzActingFunction.haro"       # a function that acts stands only behind its gate (SECURITY-SLOTGATE-01)
    load "agentic/stzAgentFolderRules.haro"     # what holds for every agent of a folder (RADAR-FOLDERRULES-01)
    load "agentic/stzAgentFolder.ring"
    # the roster: the estate's own PowerShell mechanisms as ring:
    # functions behind softanza/roster/*.pia (prompt 46). A front-end
    # onto the classes above, same as the two files just loaded.
    load "agentic/stzAgentRoster.ring"

    # education/ -- THE SOFTANZA LEARNING SYSTEM (plane stzlib-education,
    # base/education/CHARTER.md): a program is a folder, a chapter is a
    # narration whose every cell RUNS, an exercise is a promise checked by
    # running it in a fresh process, and progress is written only by the
    # checker. Composes natural/, conversation/, graph/ and meta/ above --
    # no new runtime, no new format (manifests are .zknw facts).
    load "education/stzEducation.ring"
    load "education/stzProgram.ring"
    load "education/stzSkill.ring"
    load "education/stzChapter.ring"
    load "education/stzExercise.ring"
    load "education/stzProtege.haro"
    load "education/stzProject.ring"
    load "education/stzOverlay.ring"
    load "education/stzLearner.ring"
    load "education/stzCohort.ring"
    load "education/stzTutor.ring"
    load "education/stzEduReader.ring"

    # math/ -- THE MATHEMATICS PLANE (plane stzlib-math, base/math/CHARTER.md):
    # a figure is DECLARED, COMPUTED by the engine, then SOLVED by the math
    # diagram system -- one domain file per figure kind, loaded after
    # graph/stzMathDiagram.ring, and one entry object, stzMathFigure
    load "math/stzPlanePath.haro"
    load "math/stzOdeSolver.haro"     # a system of ODEs, Dormand-Prince 5(4) in the engine (M7 row 5, RUST-ODE-SEAM-01)
    load "math/stzEstimator.haro"     # a linear estimator that can say it is lost (RADAR-ESTIMATOR-01)
    load "math/stzMathNotation.haro"
    load "math/stzFunctionFigure.haro"
    load "math/stzNumberLineFigure.haro"
    load "math/stzFractionFigure.haro"
    load "math/stzMatrixFigure.haro"
    load "math/stzComplexPlaneFigure.haro"
    load "math/stzBoxPlotFigure.haro"
    load "math/stzSurfaceFigure.haro"
    load "math/stzStemPlotFigure.haro"
    load "math/stzResidualPlotFigure.haro"
    load "math/stzCodedTableFigure.haro"
    load "math/stzMathFigure.haro"
    load "math/stzMathMotion.haro"
    load "math/stzMathStories.haro"
    load "math/stzMathClaim.haro"
    load "math/stzTukey.haro"
    load "math/stzTukeyStory.haro"

    # refine/ -- REFINEMENT PROGRAMMING (R6): stzPolyCode comes home --
    # code carries typed refinement points; a change is a typed proposal
    # through the gate, with cascade preview + reversibility.
    load "refine/stzRefinableCode.ring"
    # P6 of Testoor: a refinement kept only on the evidence of the tours it reaches
    load "refine/stzVerifiedRefinement.haro"

    load "linguistic/stzAdverb.haro"
    load "linguistic/stzPlural.haro"
    load "linguistic/stzSingular.haro"
    load "linguistic/stzOrdinal.haro"

# Loading files related to STATS module

    load "stats/stzDataSet.haro"
    load "stats/stzBarPlot.haro"
    load "stats/stzHBarPlot.haro"
    load "stats/stzMBarPlot.haro"
    load "stats/stzSurfacePlot.haro"
    load "stats/stzScatterPlot.haro"
    load "stats/stzHistogram.haro"
    load "stats/stzHypothesis.haro"
    load "stats/stzDataWrangler.haro"
    load "stats/stzCoeffExtractor.haro"
    load "stats/stzLinearSolver.haro"
    load "stats/stzStochasticSolver.haro"

    # SPC -- the Shewhart, EWMA and CUSUM control charts, their unbiasing
    # constants, and the capability indices. Guarded against the published
    # worked examples of the NIST/SEMATECH e-Handbook by
    # base/test/stats/spc_narrated.haro.
    load "stats/stzSpcFactors.haro"
    load "stats/stzControlChart.haro"
    load "stats/stzRunsRules.haro"
    load "stats/stzAttributeChart.haro"
    load "stats/stzProcessCapability.haro"

    # optim/ -- DECISION PROGRAMMING (R4 step 5, section 5.5): the
    # modelling DSL over the solver floor. Three surfaces onto ONE AST --
    # the entry object, the *.zopt format, and the sentence -- and two
    # execution tiers, of which the engine floor is built and the HiGHS
    # upgrade is deliberately not vendored yet.
    load "optim/stzOptimExpr.ring"
    load "optim/stzOptimModel.ring"
    load "optim/stzOptimFile.ring"
    load "optim/stzOptimSentence.ring"
    # the sub-solver seam (R5 OPTIMIZATION): an allocation read from the
    # knowledge and solved by stzOptimModel; stzGraphPlanner hands its
    # :allocate steps to it, stzAllocationSkill writes it under governance
    load "optim/stzAllocation.ring"
    # the multi-objective solver MOVED HERE from stats/ with R4 step 5:
    # NSGA-II is a decision procedure, and it belongs beside the model it
    # will eventually take (section 5.5's own cleanup list).
    load "optim/stzMultiObjectiveSolver.ring"

// tz1 = clock()
// ? "Softanza laoding time:"
// ? (tz1 - tz0) / clockspersecond() + NL
