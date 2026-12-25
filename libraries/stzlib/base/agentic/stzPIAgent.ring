# R5 -- stzPIAgent: THE PROGRAMMATIC-INTELLIGENCE AGENT (the convergence)
# (SOFTANZA_INTELLIGENCE_ARCHITECTURE.md 5.6 rung 3 + agentic/ map.)
#
# The PI-agent is ASSEMBLED from what the roadmap already built, NOT
# invented:
#   MIND      = the Softanzuter ladder -- skills fire on the perceived
#               state (reaction), a goal directs the sequence (planning)
#   MEMORY    = stzAgentMemory over a stzKnowledgeGraph (R1)
#   SKILLS    = stzAgentSkill (precondition + plan + verification)
#   GOVERNANCE= stzGovernance (R4b): every act passes MayProceed BEFORE
#               it runs; decisions leave a lineage
#   ACCOUNTABILITY = Why() on every cycle; deterministic, zero-cost,
#               offline (LAW 2/3). stzLLMAgent is the SAME shape with
#               model-backed skills (a later slice).
#
#   oAg = new stzPIAgent("kitchen-bot")
#   oAg.GovernanceQ().DeclareRisk("order-stock", 2)
#   oAg.GovernanceQ().GrantPermission("kitchen-bot", "order-stock")
#   oAg.GovernanceQ().SetAuthority("kitchen-bot", :Delegated)
#   oAg.AddSkill(oRestockSkill.NeedsAction("order-stock"))
#   oAg.Pursue()                # perceive -> decide -> (govern) -> act
#   ? oAg.Why()

# Holds an agent that perceives its memory, decides under governance, acts through verified skills and can say why.
#
# A stzPIAgent is assembled from parts that already exist: a stzAgentMemory over a knowledge graph,
# stzAgentSkill objects (precondition, action, check) and a stzGovernance record. Cycle runs one
# pass over the skills: a skill whose precondition does not hold is skipped, a governed skill asks
# MayProceed first and is refused if it does not pass, and an admitted skill is applied and
# verified. Pursue repeats Cycle to a fixpoint, bounded at 20 rounds. It is deterministic and
# offline. GiveWorkbench binds the safe world: the agent's ring functions then rehearse file writes
# in memory, and GenerateUpdatePlan is the one export toward reality.
#
#   receiver   o1 = new stzPIAgent("kitchen-bot") o2 = new stzAgentSkill("restock")
#   example    o2.SetWhen(func m { return m.Fact("stock", "level", "low") })
#              o2.SetDoes(func m { m.Learn("stock", "level", "ordered") return 1 })
#              o1.AddSkill(o2)
#              o1.MemoryQ().Learn("stock", "level", "low")
#              ? o1.Cycle()
#              #--> 1
#              ? o1.MemoryQ().Fact("stock", "level", "ordered")
#              #--> 1
#              ? o1.Trace()[1][:decision]
#              #--> ran
#   see        stzAgentSkill, stzAgentMemory, stzGovernance, stzAgentHost
class stzPIAgent from stzObject

	@tName = ""
	@oMem = ""
	@oGov = ""
	@aSkills = []       # [ skill, governedAction("" = ungoverned) ]
	@aTrace = []        # per-cycle [ skill, decision, verified, why ]
	@cWhy = ""
	@oMind = ""         # a stzSoftanzuter, when the agent was given one (GiveMind)
	@nHasMind = 0
	@xPerceived = ""    # what the mind's readers read at each cycle (Perceive)
	@aThinking = []     # the report of the last thinking step
	@aGuards = []       # the detections that guard the agent's acts (Guard; stzAgentGuard.haro)
	@aActs = []         # the acts that ran, oldest first, as StzAgentActRow gives them
	@nWorkbench = 0     # the safe-world twin's ID -- an id, never the
	# Builds an agent with a name, an empty memory, a governance record and no skills.
	#
	#   pcName     the agent's name, also the actor named in governance decisions
	#   returns    nothing; the object is built
	#   see        AddSkill, Cycle
	#@ aka  object: an id survives Ring's copy-on-assign (the engine-wrapper copy law, in pure Ring)
	def init(pcName)
		@tName = "" + pcName
		@oMem = new stzAgentMemory(pcName)
		@oGov = new stzGovernance(pcName)

	# Returns the name the agent was built with.
	#
	#   returns    a text
	#   see        init
	def Name_()
		return @tName

	# Returns the agent's memory, where the skills perceive and learn.
	#
	#   returns    a stzAgentMemory
	#   see        stzAgentMemory
	#@ aka  Q-convention: these return chainable OBJECTS -> Q suffix
	def MemoryQ()
		return @oMem

	# Returns the agent's governance record: risks, permissions, authority and decisions.
	#
	#   returns    a stzGovernance
	#   see        AddGovernedSkill, DecisionLog
	def GovernanceQ()
		return @oGov

	# Gives the agent a mind: a Softanzuter that thinks over the memory before each pass over the skills.
	#
	#   poMind     a stzSoftanzuter with its readers and rules added
	#   returns    nothing; use GiveMindQ to chain
	#   note       the agent keeps its own copy, so add the mind's readers and rules before giving it; what the
	#              mind concludes is written into the memory with the weakest source and the oldest time of the
	#              facts it rests on, and is taken out again when its ground goes (stzAgentMind.haro)
	#   see        Perceive, Thinking, Cycle
	def GiveMind(poMind)
		@oMind = poMind
		@nHasMind = 1

		def GiveMindQ(poMind)
			This.GiveMind(poMind)
			return This

	# TRUE if the agent was given a mind.
	#
	#   returns    1 or 0
	#   see        GiveMind
	def HasMind()
		return @nHasMind

	# Returns the agent's mind, to read its thoughts after a cycle.
	#
	#   returns    a stzSoftanzuter; an empty text when the agent has no mind
	#   see        GiveMind, Thinking
	def MindQ()
		return @oMind

	# Hands the agent what its mind's readers read at each cycle from now on, such as a person's line.
	#
	#   pxInput    the input; an empty text when there is nothing to read
	#   returns    nothing; use PerceiveQ to chain
	#   see        GiveMind, Cycle
	def Perceive(pxInput)
		@xPerceived = pxInput

		def PerceiveQ(pxInput)
			This.Perceive(pxInput)
			return This

	# Returns the report of the last thinking step: what the mind settled and what the memory kept of it.
	#
	#   returns    a hash list [ :settled, :rounds, :kept, :dropped, :notkept, :failures, :refusals ]; an empty
	#              list before the first cycle or when the agent has no mind
	#   see        GiveMind, StzMindSettleIntoMemory
	def Thinking()
		return @aThinking

	# Guards the agent's acts with a detection: an act that would make it fire is refused before it runs.
	#
	#   poDetection   a stzDetection of the burst, sequence or any shape, whose kinds are this agent's actions
	#   returns       nothing; use GuardQ to chain
	#   note          before a governed skill acts, once governance and the target gate have answered, the agent
	#                 judges its acts inside the detection's window together with the act about to be taken; when
	#                 the detection fires, that act is refused, in the trace and the security ledger, and the acts
	#                 before it stand. The agent keeps a copy, so set the detection up before giving it
	#   warning       raises an error for the unusual shape, for a detection that watches nothing, and for a burst
	#                 or a sequence with no window (StzAgentGuardCheck)
	#   see           Guards, Acts, RememberAct
	def Guard(poDetection)
		StzAgentGuardCheck(poDetection)
		@aGuards + poDetection

		def GuardQ(poDetection)
			This.Guard(poDetection)
			return This

	# Returns the names of the detections that guard the agent's acts, in the order they were given.
	#
	#   returns    a list of texts; [ ] when the agent has no guard
	#   see        Guard
	def Guards()
		_aOut_ = []
		_n_ = len(@aGuards)
		for _i_ = 1 to _n_
			_aOut_ + @aGuards[_i_].Name()
		next
		return _aOut_

	# Returns the acts the agent took, oldest first, as its guards read them.
	#
	#   returns    a list of hash lists [ :kind, :actor, :atWall, :skill, :target ]: the action, the agent, the wall
	#              time in milliseconds, the skill and the target it acted on
	#   note       only governed skills that ran are acts; the last thousand are kept (StzAgentActsKept)
	#   see        Guard, RememberAct
	def Acts()
		return @aActs

	# Gives the agent an act it took before, at its wall time, so an agent restored from its saved state keeps its history for its guards.
	#
	#   pcAction    the governed action
	#   pnWallMs    when it was taken, in milliseconds since the epoch, the clock of StzAgentGuardNow
	#   returns     nothing
	#   see         Acts, Guard
	def RememberAct(pcAction, pnWallMs)
		@aActs = StzAgentActsWith(@aActs, StzAgentActRow(pcAction, @tName, pnWallMs, "", ""))

	# Returns what happened to each skill on every cycle so far, in order.
	#
	#   returns    a list of hash lists [ :skill, :decision, :verified, :why ]; decision is skipped,
	#              refused or ran, and thought for the mind's step, whose skill is named (mind)
	#   note       the trace grows with every cycle and is never cleared
	#   see        DecisionLog, Cycle
	def Trace()
		return @aTrace

	# Returns the sentence that sums up the last Pursue.
	#
	#   returns    a text; empty before the first Pursue
	def Why()
		return @cWhy

	# Opens a rehearsal workbench for the agent, if it has none, so that its file writes land in memory.
	#
	#   returns    nothing; use GiveWorkbenchQ to chain
	#   note       during Cycle the workbench is the ambient one, reached by a ring function through
	#              StzActiveWorkbenchQ; calling it again keeps the same workbench
	#   see        WorkbenchQ, GenerateUpdatePlan
	#@ aka  THE BINDING OF THE SAFE WORLD (ruling 3.2). A workbench-holding agent's ring: functions rehearse their file writes into an stzVirtualFileSystem instead of touching disk; the tick's ONLY export toward reality is GenerateUpdatePlan(), which a COMMITTING ACTOR executes under stzUpdatePlan's three gates (scope, capability, governance). `Agents That Cannot Hurt You`, made a method call.
	def GiveWorkbench()
		if @nWorkbench = 0
			@nWorkbench = StzOpenAgentWorkbench()
			StzAgentWorkbenchQ(@nWorkbench).SetActor(@tName)
		ok

		def GiveWorkbenchQ()
			This.GiveWorkbench()
			return This

	# TRUE if the agent was given a workbench.
	#
	#   returns    TRUE or FALSE
	#   see        GiveWorkbench, WorkbenchQ
	def HasWorkbench()
		if @nWorkbench > 0
			return 1
		ok
		return 0

	# Returns a face onto the agent's workbench.
	#
	#   returns    a stzAgentWorkbench
	#   note       the face reaches the one live workbench, so changes through it are the agent's
	#              own
	#   warning    raises an error naming the agent when it holds no workbench
	#   see        GiveWorkbench, HasWorkbench
	def WorkbenchQ()
		if @nWorkbench = 0
			stzraise("stzPIAgent.WorkbenchQ: '" + @tName + "' holds no " +
				"workbench -- GiveWorkbench() first.")
		ok
		return StzAgentWorkbenchQ(@nWorkbench)

	# Returns the agent's rehearsed file changes as an update plan, its only export toward reality.
	#
	#   returns    a stzUpdatePlan
	#   note       the plan is executed by a committing actor, never by the agent
	#   warning    raises the no-workbench error when the agent holds none
	#   see        WorkbenchQ, GiveWorkbench
	#@ aka  the tick's only export toward reality
	def GenerateUpdatePlan()
		return This.WorkbenchQ().GenerateUpdatePlan()

	# Adds a skill that runs whenever its precondition holds, without asking governance.
	#
	#   poSkill    a stzAgentSkill
	#   returns    nothing; use AddSkillQ to chain
	#   see        AddGovernedSkill, Cycle
	#@ aka  a skill may declare the governed action it performs; if it does, the agent asks stzGovernance.MayProceed BEFORE running it
	def AddSkill(poSkill)
		@aSkills + [ poSkill, "" ]

		def AddSkillQ(poSkill)
			This.AddSkill(poSkill)
			return This

	# Adds a skill whose action must first pass the governance gate, which asks about the action by its lower-case name.
	#
	#   poSkill    a stzAgentSkill
	#   pcAction   the governed action the skill performs
	#   returns    nothing; use AddGovernedSkillQ to chain
	#   note       the gate refuses an action with no declared risk tier, and each refusal is traced
	#   see        AddSkill, GovernanceQ
	def AddGovernedSkill(poSkill, pcAction)
		@aSkills + [ poSkill, StzLower("" + pcAction) ]

		def AddGovernedSkillQ(poSkill, pcAction)
			This.AddGovernedSkill(poSkill, pcAction)
			return This

	# Returns how many skills the agent holds.
	#
	#   returns    a number
	#   see        AddSkill, AddGovernedSkill
	def NumberOfSkills()
		return len(@aSkills)

	# Runs one pass over all skills: tests each precondition, asks governance for governed ones, then applies and verifies.
	#
	#   returns    a number, how many skills ran and were verified
	#   note       a skill whose precondition stays true fires again on every cycle
	#   see        Pursue, Trace
	#@ aka  ONE perceive-decide-act cycle over all skills. Each skill: perceive: PreconditionHolds over memory decide: (if governed) MayProceed -- else skip, refusal traced act: Apply, VERIFY, record Returns the number of skills that ran AND verified.
	def Cycle()
		# an agent that read a decoy secret runs nothing until a person releases it (stzDecoy)
		if StzDecoyHolds(@tName) = 1
			@aTrace + [ :skill = "(decoy)", :decision = "refused", :verified = 0, :why = StzDecoyHoldWhy(@tName) ]
			return 0
		ok
		# The AMBIENT workbench: while THIS agent's skills fire, a ring:
		# function's file writes land in this agent's twin. The previous
		# ambient is restored on the way out, so cycles nested across
		# agents stay correct -- and an agent WITHOUT a workbench leaves
		# the ambient untouched rather than clearing someone else's.
		_nPrevWb_ = $nStzActiveAgentWorkbench
		if @nWorkbench > 0
			$nStzActiveAgentWorkbench = @nWorkbench
		ok
		# The AMBIENT caller (IM9a), restored the same way: while this agent's skills fire, a faculty it asks
		# through the registry, and the model door under it, file their ledger records under this agent's name.
		_cPrevCaller_ = $tStzCaller
		$tStzCaller = @tName
		# a skill that raises must not leave this agent's name and workbench behind for the next caller (SECURITY-AMBIENT-01):
		# the loop runs under try, both globals are restored on every exit, and the error is raised again unchanged
		_cErr_ = ""
		try
			# THINK BEFORE ACTING: the mind settles over the memory as it stands, and what it concludes is
			# in the memory, with its source, before any skill looks at it
			if @nHasMind = 1
				@aThinking = StzMindSettleIntoMemory(@oMind, @oMem, @xPerceived)
				@aTrace + [ :skill = "(mind)", :decision = "thought",
					:verified = @aThinking[:kept], :why = StzMindThinkingWhy(@aThinking) ]
			ok
			_nActed_ = 0
			_nS_ = len(@aSkills)
			for _i_ = 1 to _nS_
				# the skill before this one read a decoy: the cycle ends, whatever that skill made of the error
				if StzDecoyHolds(@tName) = 1  exit  ok
				_oSk_ = @aSkills[_i_][1]
				_cAction_ = @aSkills[_i_][2]
				if _oSk_.PreconditionHolds(@oMem) = 0
					# a precondition that calls a Ring function the application no longer allows is a
					# refusal, not a skip (SECURITY-ALLOWANCE-WITHDRAWAL-01)
					_cRefusedWhy_ = ""
					if isMethod(_oSk_, "refusal")
						_cRefusedWhy_ = _oSk_.Refusal()
					ok
					if _cRefusedWhy_ != ""
						@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
							:verified = 0, :why = _cRefusedWhy_ ]
					else
						@aTrace + [ :skill = _oSk_.Name_(), :decision = "skipped",
							:verified = 0, :why = "precondition not met" ]
					ok
					loop
				ok
				_cActTarget_ = ""
				# GOVERNANCE GATE: a governed skill needs MayProceed -- and, when it
				# names a target (pia 3, SPILLWAY part B), StzMayProceedTo, which
				# resolves the target from memory and admits it BEFORE the act
				if _cAction_ != ""
					_aTs_ = []
					if isMethod(_oSk_, "targetspec")
						_aTs_ = _oSk_.TargetSpec()
					ok
					if len(_aTs_) > 0
						if StzMayProceedTo(@oGov, @tName, _cAction_, _aTs_, @oMem) = 0
							@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
								:verified = 0, :why = StzTargetGateWhy() ]
							loop
						ok
						# SG, THE GUARD OF ACTS (stzAgentGuard.haro): an irreversible act names its target, and an act that would
						# complete a pattern this agent is guarded against is refused -- after governance and the target gate, before any decision
						# and before it, what set the act off: untrusted text does not (stzTriggerAdmission.haro)
						_cGuardWhy_ = ""
						if isMethod(_oSk_, "whenclause")
							_cGuardWhy_ = StzTriggerRefusal(_cAction_, _oSk_.WhenClause(), @oMem)
						ok
						if _cGuardWhy_ = ""
							_cGuardWhy_ = StzAgentGuardRefusal(@oGov, @tName, _cAction_, 1, @aGuards, @aActs)
						ok
						if _cGuardWhy_ != ""
							@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
								:verified = 0, :why = _cGuardWhy_ ]
							StzNoteRefusal("agent.act", @tName, StzLower(_cAction_), _cGuardWhy_)
							loop
						ok
						_cActTarget_ = StzTargetGateValue()
						_oSk_.SetTargetValue(_cActTarget_)
						@oGov.RecordDecision(@tName + "-" + _oSk_.Name_(),
							"skill fired on met precondition; target " + _aTs_[1] + " '" +
							StzTargetGateValue() + "'", @tName, _cAction_)
					else
						if @oGov.MayProceed(@tName, _cAction_) = 0
							@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
								:verified = 0, :why = @oGov.Why() ]
							loop
						ok
						# SG, THE GUARD OF ACTS (stzAgentGuard.haro): an irreversible act names its target, and an act that would
						# complete a pattern this agent is guarded against is refused -- after governance, before any decision
						# and before it, what set the act off: untrusted text does not (stzTriggerAdmission.haro)
						_cGuardWhy_ = ""
						if isMethod(_oSk_, "whenclause")
							_cGuardWhy_ = StzTriggerRefusal(_cAction_, _oSk_.WhenClause(), @oMem)
						ok
						if _cGuardWhy_ = ""
							_cGuardWhy_ = StzAgentGuardRefusal(@oGov, @tName, _cAction_, 0, @aGuards, @aActs)
						ok
						if _cGuardWhy_ != ""
							@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
								:verified = 0, :why = _cGuardWhy_ ]
							StzNoteRefusal("agent.act", @tName, StzLower(_cAction_), _cGuardWhy_)
							loop
						ok
						@oGov.RecordDecision(@tName + "-" + _oSk_.Name_(),
							"skill fired on met precondition", @tName, _cAction_)
					ok
				ok
				# TARGET ADMISSION (SPILLWAY part C): a sink asks StzAdmitTarget against this
				# memory as it stands now; a sink's refusal is this skill's, traced, not the cycle's
				_xPrevMem_ = $xStzCallerMemory
				$xStzCallerMemory = @oMem
				_cTgt_ = ""
				try
					_aR_ = _oSk_.Apply(@oMem)
				catch
					# the prefix before the marker is ASCII, so its position is a byte position too
					_nTg_ = StzFindFirst("target-admission:", cCatchError)
					if _nTg_ = 0
						_nTg_ = StzFindFirst(StzFoundCredentialMark(), cCatchError)
					ok
					if _nTg_ = 0
						$xStzCallerMemory = _xPrevMem_
						raise(cCatchError)
					ok
					_cTgt_ = ring_trim(StzReplace(right(cCatchError, ring_len(cCatchError) - _nTg_ + 1), char(10), ""))
				done
				$xStzCallerMemory = _xPrevMem_
				if _cTgt_ != ""
					@aTrace + [ :skill = _oSk_.Name_(), :decision = "refused",
						:verified = 0, :why = _cTgt_ ]
					loop
				ok
				_cDecision_ = "ran"
				if HasKey(_aR_, :refused)
					_cDecision_ = "refused"
				ok
				@aTrace + [ :skill = _oSk_.Name_(),
					:decision = _cDecision_, :verified = _aR_[:verified],
					:why = _aR_[:why] ]
				# SG: a governed act that ran joins the record its guards read
				if _cAction_ != "" and _cDecision_ = "ran"
					@aActs + StzAgentActRow(_cAction_, @tName, StzAgentGuardNow(), _oSk_.Name_(), _cActTarget_)
					if len(@aActs) > StzAgentActsKept()
						del(@aActs, 1)
					ok
				ok
				if _aR_[:verified] = 1
					_nActed_++
				ok
			next
		catch
			_cErr_ = cCatchError
		done
		$nStzActiveAgentWorkbench = _nPrevWb_
		$tStzCaller = _cPrevCaller_
		# held in this cycle: a refusal in the trace, not an error that stops the agent's host
		if StzDecoyHolds(@tName) = 1
			@aTrace + [ :skill = "(decoy)", :decision = "refused", :verified = 0, :why = StzDecoyHoldWhy(@tName) ]
			return _nActed_
		ok
		if _cErr_ != ""
			raise(_cErr_)
		ok
		return _nActed_

	# Repeats Cycle until a cycle verifies nothing or 20 rounds are done.
	#
	#   returns    a number, the total of skill-firings that were verified
	#   note       a skill that leaves its own precondition true runs to the 20-round limit; the
	#              sentence for it is kept for Why
	#   see        Cycle, Why
	#@ aka  run cycles until the world stops changing (fixpoint) or the cap is hit -- the Softanzuter cascade at the agent level
	def Pursue()
		_nTotal_ = 0
		_nRound_ = 0
		while _nRound_ < 20
			_nRound_++
			_nActed_ = This.Cycle()
			_nTotal_ += _nActed_
			if _nActed_ = 0
				exit
			ok
		end
		@cWhy = "pursued " + _nRound_ + " round(s); " + _nTotal_ +
			" skill-firing(s) verified"
		$tStzLastWhyB = @cWhy
		return _nTotal_

	# Returns the governed decisions taken so far: every trace row that ran or was refused.
	#
	#   returns    a list of hash lists [ :skill, :decision, :verified, :why ]
	#   note       skipped rows, where a precondition did not hold, are left out
	#   see        Trace, GovernanceQ
	#@ aka  the audit witness: every governed decision the agent took
	def DecisionLog()
		_aOut_ = []
		_n_ = len(@aTrace)
		for _i_ = 1 to _n_
			if @aTrace[_i_][:decision] = "ran" or @aTrace[_i_][:decision] = "refused"
				_aOut_ + @aTrace[_i_]
			ok
		next
		return _aOut_
