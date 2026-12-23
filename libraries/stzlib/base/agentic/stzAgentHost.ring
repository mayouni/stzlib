# R5 (reactor-runtime slice) -- stzAgentHost: agents as SUPERVISED,
# CANCELLABLE, TRACED, DECOMMISSIONABLE reactor jobs.
# (SOFTANZA_INTELLIGENCE_ARCHITECTURE.md 5.10: "the agent host IS the
#  same host" -- an agent is a long-running service on the SAME libuv
#  loop the R7 delivery plane runs. R4b's DecommissionContract is
#  enforced here: retirement is EARNED.)
#
# The PI-agent's Cycle() is one perceive-decide-act pass; Pursue() runs
# it to fixpoint SYNCHRONOUSLY. The host adds the missing runtime: it
# ticks each supervised agent on its own interval driven by REAL libuv
# timers on the engine loop thread (never a Ring busy-loop), records a
# trace, lets a caller CANCEL an agent (stop ticking) and RETIRE it
# (governed teardown -- refused until its obligations are fulfilled).
#
#   oHost = new stzAgentHost()
#   oHost.Supervise(oKitchenBot, 50)         # TIMER-driven: tick every 50ms
#   oHost.SuperviseOnEvent(oOrderBot, "orders") # EVENT-driven: tick per event
#   oHost.SetRetirementGovernance(oGov)         # R4b decommission gate
#   oHost.RunFor(500)                        # perceive-act on the loop
#   ? oHost.TicksOf("kitchen-bot")
#   oHost.Retire("kitchen-bot")              # only if obligations met
#
# TWO SUPERVISION MODES: Supervise(agent, ms) ticks on a REAL libuv timer;
# SuperviseOnEvent(agent, channel) ticks ONCE PER EVENT emitted on the engine
# event bus (stzEventBus / reactive.zig) -- so the perceive-decide-act loop
# becomes a true EVENT LOOP: the agent reacts to what happens, when it
# happens. Both run on the same loop, traced + cancellable + decommissionable.
#
# RING-TRUE: a supervised agent is stored in a list; list append COPIES
# but a method-call THROUGH THE INDEX (@aAgents[i][2].Cycle()) reaches
# the live copy, whose memory shares the engine KG handle -- so ticks
# persist and reads see them. The caller therefore configures the agent
# FULLY before Supervise() and thereafter reaches it via the host's
# accessors, never the pre-handoff reference.

# ─── THE ENGINE LOOP (2026-08-20) ────────────────────────────────────
#
# UseEngineLoop() hands the SCHEDULING DECISION to the engine (the loop of
# stz_agentslots, stz_softanzuter before 2026-12-20) while every act stays here: the engine decides who
# ticks, in what order, and why; this class pops that schedule and calls
# Cycle(). Zig owns time, Ring stays the scripting language of the loop.
#
# IT IS OPT-IN, and that is not timidity -- it is what makes the gate
# real. The engine REFUSES to schedule an agent that declares neither a
# coverage statement nor a reversibility class (law 18), so switching it
# on for everybody would break every host that has not declared them yet.
# A host that does not call UseEngineLoop() runs exactly the Ring pump it
# always ran, which is why the narrated tests under base/test/agentic
# needed no edit.
#
#   oHost.Declare("kitchen-bot", "covers order intake", :compensable)
#   oHost.SetPriority("kitchen-bot", 9)
#   oHost.UseEngineLoop()          # before or after Supervise, either way
#   oHost.RunFor(200)              # same call, Zig now picks the order
#
# An agent that answers CoverageStatement() and ReversibilityClass() for
# itself needs no Declare(); the host asks the agent first and falls back
# to what was declared here.

# The engine's agent table and loop registry are PROCESS-GLOBAL (64 slots,
# shared by every host in the process). Tests that build hosts repeatedly
# must reset between them, or slot names collide across cases.
func StzResetEngineAgentLoop()
	stzengineagentloopclear()
	stzenginezuterclear()

# What the loop says it schedules -- and what it says it cannot see. Read
# it from the engine rather than from a comment, which is the point.
#
# NOT named StzEngineAgentLoopCoverage(): Ring folds case, so that spelling
# IS the engine's own `stzengineagentloopcoverage` (the per-agent one), and
# defining it here silently stole every call to it -- R20, "extra number of
# parameters", pointing at the CALLER. A Ring wrapper must never spell an
# engine function's name in different case.
func StzAgentLoopCoverageStatement()
	return stzengineagentloopcoveragestatement()

# reversibility words -> the engine's classes. 0 is not a class, it is the
# ABSENCE of one, and registration refuses it.
func StzAgentReversibilityCode(pcClass)
	_c_ = StzLower(ring_trim("" + pcClass))
	if _c_ = "reversible"
		return 1
	but _c_ = "compensable"
		return 2
	but _c_ = "irreversible"
		return 3
	ok
	return 0

func StzAgentHostQ()
	return new stzAgentHost()

# Supervises agents as cancellable, traced, quarantinable and decommissionable jobs ticked on a timer or on events.
#
# A host owns a reactor, or shares one. It ticks each supervised agent through its Cycle, on its own
# timer or once per event of a bus channel, and records a trace. Cancel is a pause anyone can undo;
# Quarantine is a containment act that only an effectful actor can lift with Release; Retire is
# permanent and earned, refused until the declared decommission obligations are fulfilled.
# SetActionBudget caps the acts an agent may take in a window and quarantines a runaway.
# UseEngineLoop hands the scheduling decision to the engine, which refuses an agent that states
# neither what it covers nor how reversible it is. UseAgentsFrom mounts agents written as files. The
# host keeps a copy of each agent: configure it fully before Supervise and reach it afterwards
# through AgentQ.
#
#   receiver   o1 = new stzAgentHost()
#   example    o1.Supervise(new stzPIAgent("kitchen-bot"), 20)
#              ? o1.NumberOfAgents()
#              #--> 1
#   see        stzPIAgent, stzReactor, stzSecurityLedger
class stzAgentHost from stzObject

	@oReactor    = ""
	@bOwnsReactor = 0
	@oGov        = ""      # optional decommission-gate governance
	@aAgents     = []        # [ name, oAgent, tickMs, active, nextMs, ticks, retired ]
	@aTrace      = []        # [ atMs, name, acted, why ]
	@cWhy        = ""
	@bEngineLoop = 0         # Zig owns the tick when this is on
	@aDeclared   = []        # [ name, coverage, revClass, priority ]
	@cLoopWhy    = ""        # the engine's last refusal, verbatim
	@oFolder     = ""        # the agents/ folder, when one was mounted
	@aQuarantine = []        # [ name, reason, atMs ] -- containment's :QuarantinePart
	@aBudgets    = []        # [ name, maxActs, windowMs, windowStart, acts ] -- R7

	# Builds a host that owns a new reactor and supervises no agent yet.
	#
	#   returns    nothing; the object is built
	#   see        SetReactor, Supervise, Shutdown
	def init()
		@oReactor = new stzReactor()
		@bOwnsReactor = 1

	# Shares another host's reactor, such as an app server's loop, instead of owning one; a reactor the host owned is destroyed.
	#
	#   poReactor   the stzReactor to share
	#   returns     the host itself, so calls chain
	#   note        Shutdown leaves a shared reactor alone
	#   see         ReactorQ, Shutdown
	#@ aka  Share another host's loop (e.g. an stzAppServer's) instead of owning one -- "the agent host is the same host".
	def SetReactor(poReactor)
		if @bOwnsReactor and @oReactor != ""
			@oReactor.Destroy()
		ok
		@oReactor = poReactor
		@bOwnsReactor = 0
		return This

	# Returns the reactor the host waits on between ticks.
	#
	#   returns    the stzReactor, or an empty text after Shutdown
	#   see        SetReactor, Shutdown
	def ReactorQ()
		return @oReactor

	# Returns the host's last explanation: what a mount, a rescan, a run to quiet, a retirement or a quarantine did.
	#
	#   returns    a text; empty until something is recorded
	#   see        Retire, Quarantine, RescanAgents
	def Why()
		return @cWhy

	# Sets the governance whose decommission contracts gate Retire.
	#
	#   poGov      the stzGovernance that holds the decommission contracts
	#   returns    the host itself, so calls chain
	#   note       once a governance is set, an agent with no declared contract cannot retire
	#   warning    the host keeps a COPY of the governance, so declare and fulfil obligations
	#              through the host and never on the original
	#   see        DeclareDecommission, Retire
	#@ aka  The governance whose decommission contract gates Retire(). NOTE: the stored @oGov is a COPY (governance is pure Ring lists -- no shared engine handle), so the decommission contract MUST be declared and fulfilled THROUGH THE HOST (below), which mutates this live copy. Fulfilling on the caller's original would leave the host's copy stale (the Ring aliasing doctrine).
	def SetRetirementGovernance(poGov)
		@oGov = poGov
		return This

	def _EnsureGov()
		if @oGov = ""
			@oGov = new stzGovernance("agent-host")
		ok

	# Declares what an agent must fulfil before it may retire.
	#
	#   pcName           the agent's name
	#   pacObligations   the obligations to fulfil, as a list of text
	#   returns          the host itself, so calls chain
	#   note             creates a governance named agent-host when none was set, which makes Retire
	#                    require a contract for every agent
	#   see              FulfillObligation, Retire
	#@ aka  Declare an agent's decommission obligations (retirement is earned only once all are fulfilled).
	def DeclareDecommission(pcName, pacObligations)
		This._EnsureGov()
		@oGov.DeclareDecommission(pcName, pacObligations)
		return This

	# Marks one decommission obligation of an agent as fulfilled.
	#
	#   pcName         the agent's name
	#   pcObligation   the obligation to mark, as text
	#   returns        the host itself, so calls chain
	#   note           retirement is earned once every declared obligation is fulfilled
	#   see            DeclareDecommission, Retire
	#@ aka  Fulfill one obligation (mutates the host's live governance copy).
	def FulfillObligation(pcName, pcObligation)
		This._EnsureGov()
		@oGov.FulfillObligation(pcName, pcObligation)
		return This

	# Returns the retirement governance the host holds.
	#
	#   returns    the stzGovernance, or an empty text when none was set
	#   see        SetRetirementGovernance
	def GovernanceQ()
		return @oGov

	# Registers an agent to be ticked on a timer, once every given number of milliseconds.
	#
	#   poAgent    an agent that answers Name_ and Cycle, fully configured
	#   nTickMs    the milliseconds between ticks, at least 1
	#   returns    the host itself, so calls chain
	#   note       with the engine loop adopted the agent is registered with it at once, and the
	#              engine may refuse
	#   warning    an interval below 1 raises an error; the host keeps a COPY of the agent, so
	#              configure it fully first and reach it afterwards through AgentQ
	#   see        SuperviseOnEvent, RunFor, AgentQ
	#@ aka  -- supervision -----------------------------------------------------
	def Supervise(poAgent, nTickMs)
		if nTickMs < 1
			stzraise("stzAgentHost.Supervise: tick interval must be >= 1ms.")
		ok
		# row: name, agent, tickMs, active, nextDue, ticks, retired,
		#      channel(""=timer), lastEventCount, channelGeneration,
		#      engineSlot(-1 = not registered with the Zig loop)
		@aAgents + [ poAgent.Name_(), poAgent, nTickMs, 1,
		             StzEngineTimeNowMs(), 0, 0, "", 0, 0, -1 ]
		if @bEngineLoop = 1
			This._RegisterWithLoop(len(@aAgents))
		ok
		return This

	# Registers an agent to be ticked once per event emitted on a channel of the engine event bus, not on a timer.
	#
	#   poAgent     an agent that answers Name_ and Cycle, fully configured
	#   pcChannel   the event bus channel to follow, created when absent
	#   returns     the host itself, so calls chain
	#   note        events emitted before the call are not replayed. The bus holds at most 64
	#               channels for the whole process: when the channel cannot be made, the agent is
	#               NOT registered, Why says so and the trace records the refusal -- destroy the
	#               channels you no longer need (stzEventBus.DestroyChannel)
	#   see         Supervise, ChannelOf, IsSupervising
	#@ aka  EVENT-DRIVEN supervision (R5 reactor-runtime): tick the agent once per EVENT emitted on pcChannel (the engine event bus, stzEventBus), not on a timer. The perceive-decide-act loop becomes a true event loop -- the agent reacts to what happens, when it happens. Past events are NOT replayed (the baseline is the channel's current count at registration).
	def SuperviseOnEvent(poAgent, pcChannel)
		_nMade_ = stzengine_reactive_create_channel("" + pcChannel)   # ensure it exists
		_nBase_ = stzengine_reactive_event_count("" + pcChannel)
		if _nBase_ < 0
			# FOUNDRY-BUSBOUND-01: an agent registered on a channel the bus could
			# not make was ticked 0 times, silently. Refuse it and say why.
			if _nMade_ = -3
				@cWhy = "refused '" + poAgent.Name_() + "' on channel '" + pcChannel +
				        "': the event bus is full (64 channels per process, " +
				        string(stzengine_reactive_channel_count()) + " in use); destroy " +
				        "channels no longer needed"
			else
				@cWhy = "refused '" + poAgent.Name_() + "' on channel '" + pcChannel +
				        "': the bus could not make it (status " + string(_nMade_) +
				        "; a name is 1 to 64 bytes)"
			ok
			@aTrace + [ StzEngineTimeNowMs(), poAgent.Name_(), 0, @cWhy ]
			return This
		ok
		@aAgents + [ poAgent.Name_(), poAgent, 0, 1,
		             0, 0, 0, "" + pcChannel, _nBase_,
		             stzengine_reactive_channel_generation("" + pcChannel), -1 ]
		if @bEngineLoop = 1
			This._RegisterWithLoop(len(@aAgents))
		ok
		return This

	# Returns the channel an agent is supervised on.
	#
	#   pcName     the agent's name
	#   returns    a text; empty for a timer-supervised or unknown agent
	#   see        SuperviseOnEvent, IsSupervising
	#@ aka  The channel an agent is event-supervised on ("" if timer-supervised).
	def ChannelOf(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return ""  ok
		return @aAgents[_n_][8]

	# Returns how many agents the host has registered, whether active, cancelled, quarantined or retired.
	#
	#   returns    a number
	#   see        NameAt, IsSupervising
	def NumberOfAgents()
		return len(@aAgents)

	# Returns the name of the nth supervised agent, so an observer can list agents without holding them.
	#
	#   pnIndex    the position, 1 is the first agent supervised
	#   returns    a text; empty when the position is out of range
	#   see        NumberOfAgents, AgentQ
	#@ aka  The nth supervised agent's NAME -- enumeration for an observer (the appserver's /agents surface) that must not hold the agent itself.
	def NameAt(pnIndex)
		if pnIndex < 1 or pnIndex > len(@aAgents)
			return ""
		ok
		return @aAgents[pnIndex][1]

	# TRUE if an agent of that name was registered, retired or not.
	#
	#   pcName     the agent's name
	#   returns    TRUE or FALSE
	#   see        NumberOfAgents, IsActive
	def IsSupervising(pcName)
		return This._IndexOf(pcName) > 0

	# TRUE if the agent is registered and not cancelled, quarantined or retired; the answer is the number 1 or 0.
	#
	#   pcName     the agent's name
	#   returns    1 or 0; 0 for an unknown agent
	#   warning    Resume on a retired agent sets this back to 1 although it never ticks again, so
	#              read IsRetired too
	#   see        IsRetired, IsQuarantined, Cancel
	def IsActive(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return 0  ok
		return @aAgents[_n_][4]

	# Returns how many cycles the host has run for an agent.
	#
	#   pcName     the agent's name
	#   returns    a number; 0 for an unknown agent
	#   see        Trace, TickDue
	def TicksOf(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return 0  ok
		return @aAgents[_n_][6]

	# Returns the live supervised agent, the copy to read and not the reference given to Supervise.
	#
	#   pcName     the agent's name
	#   returns    the agent object, or an empty text for an unknown name
	#   see        Supervise, NameAt
	#@ aka  The live supervised agent (reach it here, not via a stale ref).
	def AgentQ(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return ""  ok
		return @aAgents[_n_][2]

	# Returns the tick trace, one row per cycle the host ran.
	#
	#   returns    a list of [ time in ms, agent name, firings, why ] rows
	#   note       the why reads tick N or event N (the engine loop can also say mail or nudge); a
	#              remade event channel adds a row of its own
	#   see        TicksOf, TickDue
	def Trace()
		return @aTrace

	# Mounts every valid agent file of a folder on this host, each on the schedule its own file declares.
	#
	#   pcPath     the folder that holds the agent files
	#   returns    a number, how many agents were mounted
	#   note       a file the folder will not admit is not mounted and is reported through
	#              AgentLoadRefusals; Why says how many were mounted and refused; UseAgentsFromQ
	#              does the same and returns the host, so calls chain
	#   see        RescanAgents, AgentLoadRefusals
	#@ aka  -- agents as FILES (the agents/ folder) -----------------------------
	def UseAgentsFrom(pcPath)
		@oFolder = StzAgentFolderQ(pcPath)
		@oFolder.ReadAgents()
		_n_ = @oFolder.MountOn(This)
		@cWhy = "mounted " + _n_ + " agent(s) from '" + pcPath + "'; " +
			len(@oFolder.Refusals()) + " refusal(s)"
		return _n_

		def UseAgentsFromQ(pcPath)
			This.UseAgentsFrom(pcPath)
			return This

	# Returns the folder object mounted by UseAgentsFrom.
	#
	#   returns    the stzAgentFolder, or an empty text when none was mounted
	#   see        UseAgentsFrom, IsUsingAgentFolder
	def AgentFolderQ()
		return @oFolder

	# TRUE if an agent folder was mounted; the answer is the number 1 or 0.
	#
	#   returns    1 or 0
	#   see        UseAgentsFrom, AgentFolderQ
	def IsUsingAgentFolder()
		if @oFolder = ""
			return 0
		ok
		return 1

	# Returns every file the folder would not admit, as findings in the unified rule shape.
	#
	#   returns    a list of [ :rule, :subject, :where, :severity, :message ] findings; [ ] with no
	#              folder or no refusal
	#   see        CiteAgentLoadRefusals, UseAgentsFrom
	def AgentLoadRefusals()
		if @oFolder = ""
			return []
		ok
		return @oFolder.Refusals()

	# Returns the refusals of the folder as readable text, one line each.
	#
	#   returns    a text; empty with no folder or no refusal
	#   see        AgentLoadRefusals
	def CiteAgentLoadRefusals()
		if @oFolder = ""
			return ""
		ok
		return @oFolder.CiteRefusals()

	# Re-reads the folder: supervises what arrived and cancels what vanished, and only reports a file that changed under a running agent.
	#
	#   returns    a list [ :added, :changed, :removed ] of file names
	#   note       a vanished agent is cancelled and not retired, because retirement is earned;
	#              swapping a live agent is never done quietly
	#   warning    raises an error when no folder was mounted: call UseAgentsFrom first
	#   see        UseAgentsFrom, Cancel
	#@ aka  Returns [ :added, :changed, :removed ] -- the file names that moved.
	def RescanAgents()
		if @oFolder = ""
			stzraise("stzAgentHost.RescanAgents: no agent folder -- call " +
				"UseAgentsFrom(path) first.")
		ok
		_a_ = @oFolder.Rescan()
		_ac_ = @oFolder.Names()
		_n_ = len(_ac_)
		for _i_ = 1 to _n_
			if This.IsSupervising(_ac_[_i_]) = 0
				_oAg_ = @oFolder.AgentQ(_ac_[_i_])
				_aS_ = @oFolder.ScheduleOf(_ac_[_i_])
				This.Declare(_ac_[_i_], "" + _oAg_.CoverageStatement(),
					"" + _oAg_.ReversibilityClass())
				if _aS_[:mode] = "event"
					This.SuperviseOnEvent(_oAg_, _aS_[:channel])
				else
					This.Supervise(_oAg_, _aS_[:timer])
				ok
			ok
		next
		# what vanished stops ticking; it is CANCELLED, not retired --
		# retirement is earned and a deleted file earns nothing
		_m_ = len(@aAgents)
		for _i_ = 1 to _m_
			_cN_ = @aAgents[_i_][1]
			if @aAgents[_i_][4] = 1 and @oFolder.Has(_cN_) = 0
				This.Cancel(_cN_)
			ok
		next
		@cWhy = "rescanned '" + @oFolder.Path() + "': " +
			len(_a_[:added]) + " added, " + len(_a_[:changed]) +
			" changed, " + len(_a_[:removed]) + " removed"
		return _a_

	# Declares an agent's coverage statement and reversibility class, which the engine loop demands before it schedules anything.
	#
	#   pcName            the agent's name
	#   pcCoverage        one sentence saying what the agent covers
	#   pcReversibility   reversible, compensable or irreversible
	#   returns           nothing; use DeclareQ to chain
	#   note              needed only for an agent that does not answer CoverageStatement and
	#                     ReversibilityClass itself (law 18); DeclareQ does the same and returns the
	#                     host, so calls chain, and a second call for the same name replaces the
	#                     first
	#   see               SetPriority, UseEngineLoop
	#@ aka  -- the engine loop (Zig owns the tick) -----------------------------
	def Declare(pcName, pcCoverage, pcReversibility)
		This.DeclareQ(pcName, pcCoverage, pcReversibility)

	def DeclareQ(pcName, pcCoverage, pcReversibility)
		_cN_ = "" + pcName
		_n_ = This._DeclIndex(_cN_)
		if _n_ = 0
			@aDeclared + [ _cN_, "" + pcCoverage, "" + pcReversibility, 0 ]
		else
			@aDeclared[_n_][2] = "" + pcCoverage
			@aDeclared[_n_][3] = "" + pcReversibility
		ok
		return This

	# Sets an agent's priority for the engine loop: a higher number runs first in a pass, and ties run in the order registered.
	#
	#   pcName       the agent's name
	#   pnPriority   the priority, a number
	#   returns      nothing; use SetPriorityQ to chain
	#   note         it works before the agent is supervised
	#   see          PriorityOf
	#@ aka  Higher runs first in a pass. Ties break on registration order, so the order is total and reproducible whether or not priorities are set.
	def SetPriority(pcName, pnPriority)
		This.SetPriorityQ(pcName, pnPriority)

	def SetPriorityQ(pcName, pnPriority)
		_cN_ = "" + pcName
		_n_ = This._DeclIndex(_cN_)
		if _n_ = 0
			@aDeclared + [ _cN_, "", "", pnPriority ]
		else
			@aDeclared[_n_][4] = pnPriority
		ok
		return This

	# Returns the priority set for an agent.
	#
	#   pcName     the agent's name
	#   returns    a number; 0 when none was set
	#   see        SetPriority
	def PriorityOf(pcName)
		_n_ = This._DeclIndex("" + pcName)
		if _n_ = 0  return 0  ok
		return @aDeclared[_n_][4]

	# Adopts the engine loop as this host's pump: the engine decides who ticks and in what order, Ring still runs the cycles.
	#
	#   returns    nothing; use UseEngineLoopQ to chain
	#   note       opt-in; UseEngineLoopQ does the same and returns the host, so calls chain; agents
	#              already supervised are registered now, so the order of calls does not matter
	#   warning    raises an error carrying the engine's refusal when it will not schedule an agent,
	#              but the host then stays in engine mode with that agent unscheduled, so the agent
	#              never ticks until UseRingLoop is called
	#   see        UseRingLoop, Declare, EngineLoopWhy
	#@ aka  Adopt the Zig loop as this host's pump. Agents already supervised are registered now, so the call order does not matter -- and a refusal raises HERE, carrying the engine's own diagnostic.
	def UseEngineLoop()
		This.UseEngineLoopQ()

	def UseEngineLoopQ()
		@bEngineLoop = 1
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if @aAgents[_i_][11] < 0
				This._RegisterWithLoop(_i_)
			ok
		next
		return This

	# Returns the host to the Ring pump it ran before the engine loop was adopted.
	#
	#   returns    the host itself, so calls chain
	#   see        UseEngineLoop, IsUsingEngineLoop
	def UseRingLoop()
		@bEngineLoop = 0
		return This

	# TRUE if the engine loop is this host's pump; the answer is the number 1 or 0.
	#
	#   returns    1 or 0
	#   see        UseEngineLoop, UseRingLoop
	def IsUsingEngineLoop()
		return @bEngineLoop

	# Returns the engine's last refusal, verbatim: it names its code, its subject and what to do.
	#
	#   returns    a text; empty until the engine refuses
	#   see        UseEngineLoop, Declare
	#@ aka  The engine's last refusal, verbatim. A refusal names its code, its subject and what to do -- do not paraphrase it.
	def EngineLoopWhy()
		return @cLoopWhy

	# Returns the engine slot an agent occupies.
	#
	#   pcName     the agent's name
	#   returns    a number; -1 when the Ring pump drives it, after retirement, or for an unknown
	#              name
	#   see        UseEngineLoop, Retire
	#@ aka  The engine slot an agent occupies (-1 when the Ring pump is driving).
	def EngineSlotOf(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return -1  ok
		return @aAgents[_n_][11]

	def _DeclIndex(pcName)
		_nLen_ = len(@aDeclared)
		for _i_ = 1 to _nLen_
			if @aDeclared[_i_][1] = pcName  return _i_  ok
		next
		return 0

	def _IndexOfSlot(pnSlot)
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if @aAgents[_i_][11] = pnSlot  return _i_  ok
		next
		return 0

	# Ask the AGENT first, fall back to what the host declared. An agent
	# that answers for itself needs no Declare() -- and one that answers
	# neither reaches the engine with an empty coverage statement and is
	# refused there, which is where the rule lives.
	def _CoverageFor(poAgent, pcName)
		if ismethod(poAgent, "CoverageStatement")
			_c_ = "" + poAgent.CoverageStatement()
			if ring_trim(_c_) != ""  return _c_  ok
		ok
		_n_ = This._DeclIndex(pcName)
		if _n_ = 0  return ""  ok
		return @aDeclared[_n_][2]

	def _ReversibilityFor(poAgent, pcName)
		if ismethod(poAgent, "ReversibilityClass")
			_n1_ = StzAgentReversibilityCode(poAgent.ReversibilityClass())
			if _n1_ > 0  return _n1_  ok
		ok
		_n_ = This._DeclIndex(pcName)
		if _n_ = 0  return 0  ok
		return StzAgentReversibilityCode(@aDeclared[_n_][3])

	# ONE RULE, TWO LAYERS, SAME WORDS. The graph rule `no-llm-effectful`
	# states it for a composed agent graph; the engine states it at
	# registration. This method only reports what the agent SAYS it is --
	# an stzLLMAgent answers Kind()="llm_actor" and HoldsEffectful()=0 by
	# construction, so it can never trip the rule, and an agent that claims
	# both is refused by the engine in the graph rule's own sentence.
	def _KindAndEffect(poAgent)
		_nKind_ = 0
		_nEff_  = 0
		if ismethod(poAgent, "Kind")
			if StzLower(ring_trim("" + poAgent.Kind())) = "llm_actor"
				_nKind_ = 1
			ok
		ok
		if ismethod(poAgent, "HoldsEffectful")
			if poAgent.HoldsEffectful()  _nEff_ = 1  ok
		ok
		if _nEff_ = 0 and ismethod(poAgent, "Capabilities")
			_ac_ = poAgent.Capabilities()
			if isList(_ac_)
				_nC_ = len(_ac_)
				for _i_ = 1 to _nC_
					if StzLower(ring_trim("" + _ac_[_i_])) = "effectful"
						_nEff_ = 1
						exit
					ok
				next
			ok
		ok
		return [ _nKind_, _nEff_ ]

	def _RegisterWithLoop(pnIndex)
		_cName_ = @aAgents[pnIndex][1]
		_oAgent_ = @aAgents[pnIndex][2]

		_nSlot_ = stzenginezuterfind(_cName_)
		if _nSlot_ < 0
			_nSlot_ = stzenginezutercreate(_cName_)
		ok
		if _nSlot_ < 0
			stzraise("stzAgentHost.UseEngineLoop: the engine holds 64 agent slots " +
				"and they are all taken -- '" + _cName_ + "' has nowhere to live.")
		ok

		_aKE_ = This._KindAndEffect(_oAgent_)
		_nTrig_ = 0
		if @aAgents[pnIndex][8] != ""  _nTrig_ = 1  ok
		_nInterval_ = @aAgents[pnIndex][3]
		if _nTrig_ = 1  _nInterval_ = 0  ok

		_rc_ = stzengineagentloopregister(_nSlot_, _aKE_[1],
			This._ReversibilityFor(_oAgent_, _cName_), _nTrig_, _aKE_[2],
			This.PriorityOf(_cName_), _nInterval_,
			This._CoverageFor(_oAgent_, _cName_))

		if _rc_ != 0
			@cLoopWhy = stzengineagentlooplastrefusal()
			stzraise("stzAgentHost: the engine loop REFUSED to schedule '" +
				_cName_ + "'. " + @cLoopWhy)
		ok
		@aAgents[pnIndex][11] = _nSlot_
		return This

	def _ReasonWord(pnReason)
		if pnReason = 1  return "tick"  ok
		if pnReason = 2  return "event" ok
		if pnReason = 3  return "mail"  ok
		return "nudge"

	# The engine pump: report what the loop cannot see, let Zig DECIDE,
	# then DO what it decided, in the order it decided.
	def _TickDueEngine()
		_nNow_ = StzEngineTimeNowMs()

		# 1. the bus lives in ANOTHER DLL, so the loop is told rather than
		#    looking (agentloop.zig's coverage statement says exactly this).
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if @aAgents[_i_][8] != "" and @aAgents[_i_][11] >= 0
				stzengineagentloopnoteevents(@aAgents[_i_][11],
					stzengine_reactive_event_count(@aAgents[_i_][8]),
					stzengine_reactive_channel_generation(@aAgents[_i_][8]))
			ok
		next

		# 2. Zig decides who runs, and in what order
		stzengineagentlooptick(_nNow_)

		# 3. Ring does it
		_nActed_ = 0
		while stzengineagentloopnext() = 1
			_nIdx_ = This._IndexOfSlot(stzengineagentloopcurrentslot())
			if _nIdx_ = 0  loop  ok
			if @aAgents[_nIdx_][7]      loop  ok
			if NOT @aAgents[_nIdx_][4]  loop  ok
			_nA_ = @aAgents[_nIdx_][2].Cycle()
			@aAgents[_nIdx_][6] = @aAgents[_nIdx_][6] + 1
			@aTrace + [ _nNow_, @aAgents[_nIdx_][1], _nA_,
			            This._ReasonWord(stzengineagentloopcurrentreason()) +
			            " " + @aAgents[_nIdx_][6] ]
			_nActed_ += _nA_
			This._Account(@aAgents[_nIdx_][1], _nA_, _nNow_)
		end
		return _nActed_

	# Runs one cycle of every active agent that is due: a timer agent when its interval has elapsed, an event agent once per new event.
	#
	#   returns    a number, the skill firings run this pass
	#   note       the same call on either pump; every act is counted against its agent's budget,
	#              and an agent over it is quarantined in the middle of the pass
	#   see        RunFor, RunToQuiet, SetActionBudget
	#@ aka  -- the perceive-act runtime ---------------------------------------
	def TickDue()
		# ONE CALL, TWO PUMPS. The Ring API does not change when the engine
		# loop is adopted -- RunFor / RunToQuiet / TickDue are the same
		# calls; only who decides the ORDER moves.
		if @bEngineLoop = 1
			return This._TickDueEngine()
		ok
		_nActed_ = 0
		_nNow_ = StzEngineTimeNowMs()
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if NOT @aAgents[_i_][4]  loop  ok         # inactive
			if @aAgents[_i_][7]      loop  ok         # retired
			if @aAgents[_i_][8] != ""
				# EVENT-DRIVEN: one Cycle per new event on the channel (catch
				# up if several arrived since the last pass).
				_nCur_ = stzengine_reactive_event_count(@aAgents[_i_][8])

				# A NEW GENERATION MEANS A NEW CHANNEL WEARING THE SAME NAME.
				#
				# The bus counter restarts at zero when a channel is destroyed
				# and remade -- and ClearAll(), which the bus offers for test
				# isolation, is PROCESS-GLOBAL, so it resets channels this host
				# is watching. The stored baseline was then higher than the live
				# count, the catch-up loop below never ran, and the agent went
				# deaf: silently, and for good if the old count was high.
				# Measured: after a reset and three fresh events, an agent
				# ticked once instead of three times.
				#
				# Watching for the COUNT to drop does not fix it -- by the time
				# anyone polls, the fresh channel may already have passed the
				# remembered value, and the dip is never seen. The generation is
				# unique for the life of the process, so this comparison is
				# exact rather than a race.
				_nGen_ = stzengine_reactive_channel_generation(@aAgents[_i_][8])
				if _nGen_ != @aAgents[_i_][10]
					@aAgents[_i_][10] = _nGen_
					@aAgents[_i_][9] = 0
					@aTrace + [ _nNow_, @aAgents[_i_][1], 0,
					            "channel remade -- baseline resynced" ]
				ok

				while @aAgents[_i_][9] < _nCur_
					@aAgents[_i_][9] = @aAgents[_i_][9] + 1
					_nE_ = @aAgents[_i_][2].Cycle()
					@aAgents[_i_][6] = @aAgents[_i_][6] + 1
					@aTrace + [ _nNow_, @aAgents[_i_][1], _nE_,
					            "event " + @aAgents[_i_][6] ]
					_nActed_ += _nE_
					This._Account(@aAgents[_i_][1], _nE_, _nNow_)
					# a runaway quarantined mid-catch-up stops HERE
					if NOT @aAgents[_i_][4]  exit  ok
				end
			else
				# TIMER-DRIVEN: tick once when the interval has elapsed.
				if _nNow_ < @aAgents[_i_][5]  loop  ok
				# LIVE path: method-call through the index reaches the stored
				# agent, whose memory shares the engine KG handle.
				_nA_ = @aAgents[_i_][2].Cycle()
				@aAgents[_i_][6] = @aAgents[_i_][6] + 1
				@aAgents[_i_][5] = _nNow_ + @aAgents[_i_][3]
				@aTrace + [ _nNow_, @aAgents[_i_][1], _nA_,
				            "tick " + @aAgents[_i_][6] ]
				_nActed_ += _nA_
				This._Account(@aAgents[_i_][1], _nA_, _nNow_)
			ok
		next
		return _nActed_

	# Drives the loop for a number of milliseconds, ticking due agents and waiting on a real timer between ticks.
	#
	#   nMs        how long to run, in milliseconds
	#   returns    the host itself, so calls chain
	#   see        TickDue, RunToQuiet
	#@ aka  Drive the loop for nMs, ticking due agents. The inter-tick wait is a REAL libuv timer awaited on the engine loop thread (falls back to a Ring sleep only when no reactor DLL is present -- LAW 2).
	def RunFor(nMs)
		_nDeadline_ = StzEngineTimeNowMs() + nMs
		while StzEngineTimeNowMs() < _nDeadline_
			This.TickDue()
			_nWait_ = This._NextWait(_nDeadline_)
			if _nWait_ <= 0  exit  ok
			This._Wait(_nWait_)
		end
		return This

	# Runs rounds until a whole pass fires nothing, or until 200 rounds, whichever comes first.
	#
	#   returns    the host itself, so calls chain
	#   note       Why says how many rounds ran
	#   warning    an agent that fires on every cycle never goes quiet and stops at the 200-round
	#              cap, yet Why still reads ran to quiet
	#   see        RunFor, TickDue
	#@ aka  Run until every supervised agent reaches fixpoint (a full pass with zero firings) or the cap is hit -- the cascade at host level.
	def RunToQuiet()
		_nRound_ = 0
		while _nRound_ < 200
			_nRound_++
			if This.TickDue() = 0
				# a settling pass: confirm quiet once more after the
				# slowest interval, else we might miss a not-yet-due tick
				if This._AllQuiet()
					exit
				ok
			ok
			_nW_ = This._MinInterval()
			This._Wait(_nW_)
		end
		@cWhy = "ran " + _nRound_ + " round(s) to quiet"
		return This

	# Stops ticking an agent without retiring it: a pause anyone can undo.
	#
	#   pcName     the agent's name
	#   returns    the host itself, so calls chain
	#   note       a quarantine is a containment act, and a cancel is an operator's pause
	#   warning    raises an error for an agent that is not supervised
	#   see        Resume, Quarantine, Retire
	#@ aka  -- cancellation + governed decommission ---------------------------
	def Cancel(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0
			stzraise("stzAgentHost.Cancel: not supervising '" + pcName + "'.")
		ok
		@aAgents[_n_][4] = 0
		if @bEngineLoop = 1 and @aAgents[_n_][11] >= 0
			stzengineagentlooppause(@aAgents[_n_][11], 1)
		ok
		return This

	# Makes a cancelled agent tick again, from now.
	#
	#   pcName     the agent's name
	#   returns    the host itself, so calls chain
	#   warning    raises an error for an unknown agent and for a quarantined one, which only
	#              Release lifts; on a retired agent it sets IsActive back to 1 although the agent
	#              never ticks again
	#   see        Cancel, Release
	def Resume(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0
			stzraise("stzAgentHost.Resume: not supervising '" + pcName + "'.")
		ok
		if This.IsQuarantined(pcName)
			stzraise("stzAgentHost.Resume: '" + pcName + "' is QUARANTINED (" +
				This.QuarantineOf(pcName)[:reason] + ") -- Release it, as an effectful actor, first.")
		ok
		@aAgents[_n_][4] = 1
		@aAgents[_n_][5] = StzEngineTimeNowMs()
		if @bEngineLoop = 1 and @aAgents[_n_][11] >= 0
			stzengineagentlooppause(@aAgents[_n_][11], 0)
		ok
		return This

	# Caps the acts, which are skill firings, that an agent may take in a sliding window; an agent over the cap is quarantined.
	#
	#   pcName       the agent as supervised
	#   pnMaxActs    how many acts the window allows, at least 1
	#   pnWindowMs   the window length, in milliseconds, at least 1
	#   returns      the host itself, so calls chain
	#   note         threat model R7, OWASP ASI08: both pumps account, and the reason names how far
	#                over it went (action_budget_narrated)
	#   warning      raises an error for an agent that is not supervised and for a value below 1;
	#                setting it again starts a fresh window
	#   see          ActionBudgetOf, Quarantine, Release
	#@ aka  -- THE ACTION BUDGET (threat-model R7, OWASP ASI08) ----------------
	def SetActionBudget(pcName, pnMaxActs, pnWindowMs)
		if This._IndexOf(pcName) = 0
			stzraise("stzAgentHost.SetActionBudget: not supervising '" + pcName + "'.")
		ok
		if pnMaxActs < 1 or pnWindowMs < 1
			stzraise("stzAgentHost.SetActionBudget: a budget is at least 1 act in at least 1 ms.")
		ok
		_c_ = StzLower("" + pcName)
		_i_ = This._BudgetIndex(_c_)
		if _i_ > 0
			@aBudgets[_i_] = [ _c_, pnMaxActs, pnWindowMs, StzEngineTimeNowMs(), 0 ]
		else
			@aBudgets + [ _c_, pnMaxActs, pnWindowMs, StzEngineTimeNowMs(), 0 ]
		ok
		return This

	# Returns the budget of an agent and the acts counted in the current window.
	#
	#   pcName     the agent's name, matched without regard to case
	#   returns    a list [ :max, :windowMs, :acts ]; [ ] when the agent has no budget
	#   note       the count starts again when the window ends or when Release lifts a quarantine
	#   see        SetActionBudget
	#@ aka  [ :max, :windowMs, :acts ] -- the acts counted in the current window
	def ActionBudgetOf(pcName)
		_i_ = This._BudgetIndex(StzLower("" + pcName))
		if _i_ = 0  return []  ok
		return [ :max = @aBudgets[_i_][2], :windowMs = @aBudgets[_i_][3], :acts = @aBudgets[_i_][5] ]

	def _BudgetIndex(pcName)
		_n_ = len(@aBudgets)
		for _i_ = 1 to _n_
			if @aBudgets[_i_][1] = pcName  return _i_  ok
		next
		return 0

	def _Account(pcName, pnActs, pnNow)
		# the cycle that just ended read a decoy secret (stzDecoy)
		if StzDecoyHolds(pcName) = 1 and NOT This.IsQuarantined(pcName)
			This.Quarantine(pcName, StzDecoyHoldWhy(pcName))
			return
		ok
		if len(@aBudgets) = 0 or pnActs <= 0  return  ok
		_i_ = This._BudgetIndex(StzLower("" + pcName))
		if _i_ = 0  return  ok
		if pnNow - @aBudgets[_i_][4] >= @aBudgets[_i_][3]
			@aBudgets[_i_][4] = pnNow       # a new window
			@aBudgets[_i_][5] = 0
		ok
		@aBudgets[_i_][5] = @aBudgets[_i_][5] + pnActs
		if @aBudgets[_i_][5] > @aBudgets[_i_][2]
			_cWhy_ = "exceeded its action budget: " + @aBudgets[_i_][5] + " acts in " +
				@aBudgets[_i_][3] + " ms, allowed " + @aBudgets[_i_][2]
			StzNoteRefusal("agent.budget.exceeded", "" + pcName, "agent:" + pcName, _cWhy_)
			This.Quarantine(pcName, _cWhy_)
		ok

	# Stops an agent and keeps the reason; it stays stopped until an effectful actor releases it.
	#
	#   pcName     the agent's name
	#   pcReason   why it is contained, as text
	#   returns    the host itself, so calls chain
	#   note       writes agent.quarantined to the ledger when one is open; Resume refuses while it
	#              holds (quarantine_part_narrated)
	#   warning    raises an error for an agent that is not supervised
	#   see        IsQuarantined, Release, QuarantineOf
	#@ aka  -- QUARANTINE (containment's :QuarantinePart) ----------------------
	def Quarantine(pcName, pcReason)
		if This._IndexOf(pcName) = 0
			stzraise("stzAgentHost.Quarantine: not supervising '" + pcName + "'.")
		ok
		This.Cancel(pcName)
		This._DropQuarantine(pcName)
		@aQuarantine + [ StzLower("" + pcName), "" + pcReason, StzEngineTimeNowMs() ]
		StzNoteRefusal("agent.quarantined", "" + pcName, "agent:" + pcName, "" + pcReason)
		@cWhy = "quarantined '" + pcName + "': " + pcReason
		return This

	# TRUE if the agent is under quarantine.
	#
	#   pcName     the agent's name, matched without regard to case
	#   returns    TRUE or FALSE
	#   see        Quarantine, QuarantineOf
	def IsQuarantined(pcName)
		return len(This.QuarantineOf(pcName)) > 0

	# Returns why and when an agent was quarantined.
	#
	#   pcName     the agent's name, matched without regard to case
	#   returns    a list [ :reason, :at ]; [ ] when it is not quarantined
	#   see        Quarantine, IsQuarantined
	#@ aka  [ :reason, :at ] or [] when the agent is not quarantined
	def QuarantineOf(pcName)
		_c_ = StzLower("" + pcName)
		_n_ = len(@aQuarantine)
		for _i_ = 1 to _n_
			if @aQuarantine[_i_][1] = _c_
				return [ :reason = @aQuarantine[_i_][2], :at = @aQuarantine[_i_][3] ]
			ok
		next
		return []

	# Lifts a quarantine and resumes the agent, on the word of an effectful, non-sandboxed actor only.
	#
	#   pcName     the agent to release
	#   poActor    the actor that releases it, an object that must be effectful and not sandboxed
	#   returns    the host itself, so calls chain
	#   note       a released agent starts a fresh budget window
	#   warning    an actor that is not allowed, a language-model actor or a text, raises an error
	#              and the refusal reaches the ledger; it also resumes an agent that was merely
	#              cancelled and records agent.released although nothing was quarantined
	#   see        Quarantine, Resume
	def Release(pcName, poActor)
		if NOT (isObject(poActor) and poActor.IsEffectful() and poActor.Posture() != "sandboxed")
			_cWho_ = "(anonymous)"
			if isObject(poActor)  _cWho_ = "" + poActor.Name()  ok
			StzNoteRefusal("capability.refused", _cWho_, "agent:" + pcName,
				"releasing a quarantined agent is an effect -- the actor may not")
			stzraise("Refused: only an effectful, non-sandboxed actor may release '" + pcName + "' from quarantine.")
		ok
		This._DropQuarantine(pcName)
		DecoyLetGo(pcName)
		# a released agent starts a FRESH budget window -- the count that
		# tripped it must not trip it again on its first act
		_iB_ = This._BudgetIndex(StzLower("" + pcName))
		if _iB_ > 0
			@aBudgets[_iB_][4] = StzEngineTimeNowMs()
			@aBudgets[_iB_][5] = 0
		ok
		This.Resume(pcName)
		StzNoteGrant("agent.released", "" + poActor.Name(), "agent:" + pcName)
		return This

	def _DropQuarantine(pcName)
		_c_ = StzLower("" + pcName)
		_aNew_ = []
		_n_ = len(@aQuarantine)
		for _i_ = 1 to _n_
			if @aQuarantine[_i_][1] != _c_
				_aNew_ + @aQuarantine[_i_]
			ok
		next
		@aQuarantine = _aNew_

	# Retires an agent for good when every decommission obligation it declared is fulfilled; it never ticks again.
	#
	#   pcName     the agent's name
	#   returns    TRUE when retired, FALSE when refused, with Why saying what is pending
	#   note       with no governance at all any agent retires at once; a retired agent frees its
	#              engine slot
	#   warning    raises an error for an agent that is not supervised; with a governance set, an
	#              agent that declared no contract is refused
	#   see        DeclareDecommission, FulfillObligation, IsRetired
	#@ aka  DECOMMISSION (R4b): retirement is EARNED. When a governance is wired, the agent may retire ONLY once every declared obligation is fulfilled (MayRetire). A retired agent stops ticking permanently. Returns TRUE on retirement, FALSE (with Why()) on refusal.
	def Retire(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0
			stzraise("stzAgentHost.Retire: not supervising '" + pcName + "'.")
		ok
		if @oGov != ""
			if @oGov.MayRetire(pcName) = 0
				@cWhy = @oGov.Why()
				return 0
			ok
		ok
		@aAgents[_n_][4] = 0
		@aAgents[_n_][7] = 1
		if @bEngineLoop = 1 and @aAgents[_n_][11] >= 0
			stzengineagentloopderegister(@aAgents[_n_][11])
			@aAgents[_n_][11] = -1
		ok
		@cWhy = "retired '" + pcName + "'"
		return 1

	# TRUE if the agent was retired; the answer is the number 1 or 0.
	#
	#   pcName     the agent's name
	#   returns    1 or 0; 0 for an unknown agent
	#   see        Retire, IsActive
	def IsRetired(pcName)
		_n_ = This._IndexOf(pcName)
		if _n_ = 0  return 0  ok
		return @aAgents[_n_][7]

	# Destroys the reactor the host owns; a reactor shared through SetReactor is left alone.
	#
	#   returns    the host itself, so calls chain
	#   see        SetReactor, ReactorQ
	#@ aka  -- teardown --------------------------------------------------------
	def Shutdown()
		if @bOwnsReactor and @oReactor != ""
			@oReactor.Destroy()
			@oReactor = ""
		ok
		return This

	#-- internals -------------------------------------------------------

	def _IndexOf(pcName)
		_cN_ = "" + pcName
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if @aAgents[_i_][1] = _cN_  return _i_  ok
		next
		return 0

	def _Wait(nMs)
		if nMs < 1  nMs = 1  ok
		if @oReactor != ""
			_nId_ = @oReactor.SubmitTimer(nMs)
			if _nId_ > 0
				@oReactor.AwaitTimer(_nId_, nMs + 1000)
				return
			ok
		ok
		sleep(nMs / 1000)

	# Ms until the earliest next due tick of an active agent, clamped to
	# the run deadline. Returns 0 when nothing more is due before then.
	def _NextWait(nDeadline)
		_nNow_ = StzEngineTimeNowMs()
		# On the engine path the due times live in Zig, so column 5 is not
		# the thing to read -- wait the shortest declared interval instead
		# and let the loop decide what that pass actually owes.
		if @bEngineLoop = 1
			_nW_ = This._MinInterval()
			if (_nNow_ + _nW_) > nDeadline  return nDeadline - _nNow_  ok
			return _nW_
		ok
		_nBest_ = nDeadline
		_bAny_ = 0
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if NOT @aAgents[_i_][4]  loop  ok
			if @aAgents[_i_][7]      loop  ok
			_bAny_ = 1
			if @aAgents[_i_][5] < _nBest_
				_nBest_ = @aAgents[_i_][5]
			ok
		next
		if NOT _bAny_  return 0  ok
		_nW_ = _nBest_ - _nNow_
		if _nW_ < 1  _nW_ = 1  ok
		if (_nNow_ + _nW_) > nDeadline  return nDeadline - _nNow_  ok
		return _nW_

	def _MinInterval()
		_nMin_ = 1000
		_nLen_ = len(@aAgents)
		for _i_ = 1 to _nLen_
			if @aAgents[_i_][4] and NOT @aAgents[_i_][7]
				if @aAgents[_i_][3] < _nMin_  _nMin_ = @aAgents[_i_][3]  ok
			ok
		next
		return _nMin_

	def _AllQuiet()
		# a pass ran with zero firings; treat as quiet (obligations, if
		# any, are the governed teardown gate -- not a liveness signal).
		return 1
