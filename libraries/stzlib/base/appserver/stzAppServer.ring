#======================================================#
#  STZAPPSERVER - THE REACTOR-DRIVEN SERVICE HOST      #
#======================================================#

/*--- The computational server paradigm, made real (R7, 2026-07-14)

stzAppServer treats Softanza as a PERSISTENT COMPUTATIONAL ENGINE
rather than a per-request library: the Zig engine (Unicode, NLP,
graphs, neural, sqlite) is resident and warm; the server's only job
is to move requests onto it and results back out.

THE SPINE (SOFTANZA_INTELLIGENCE_ARCHITECTURE.md 5.10): one reactor-
driven host on stzReactor -- the vendored-libuv event loop running on
an engine thread. The engine does async accept + per-connection read
streams + HTTP/1.1 framing; Ring stays synchronous and drains EVENTS:

	oSrv = new stzAppServer()
	oSrv.Get_("/greet", func oReq, oResp { oResp.Text("hello") })
	oSrv.Start(8080, "127.0.0.1")
	oSrv.RunFor(60000)       # serve for a minute (or Run() = forever)
	oSrv.Stop()

No callback ever crosses from libuv into Ring; no libuv call ever
happens off the loop thread. That is the runtime doctrine (5.4) the
pre-engine skeleton violated by riding the Reaxis cooperative poller.

ONE HOST, FOUR TOPOLOGIES (the 5.10 convergence):
- WEB      : Get_/Post/Put_/Delete routes over the HTTP listener
- MBaaS    : Expose(oDb, "table") -> FULL REST CRUD (list/read/create/
             update/delete by id) over data/stzDatabase, injection-safe
             (GET list / GET count / POST insert), sqlite in the engine
- IoT      : ListenRaw(nPort, fHandler) -> raw per-connection byte
             streams (no HTTP framing) for device telemetry
- AGENTS   : HostAgents() attaches an stzAgentHost that SHARES this
             server's reactor -- "the agent host IS the same host",
             made literal. The serve loop interleaves: a bounded slice
             on the socket, then tick whatever is due, so agents no
             longer starve on an idle socket. Timer- and event-driven
             supervision both ride it. /agents is READ-ONLY (control
             is in-process and governed).

COLLAPSE RULINGS (5.10): stzContextPool folded into stzReactorPool
(real threads; the "context" abstraction predates the resident
engine); stzComputeEngine's preloads are subsumed by the engine being
resident by construction. Both classes are now DELETED -- a ruling that
leaves the superseded code loadable has not really been applied.

SCOPE SIGILS: attributes are @-prefixed and method temps are _x_
wrapped -- bare class-head attributes CAPTURE same-named user globals
in Ring 1.27 (verified 2026-07-14: a user global `oClient` was
clobbered at `new stzAppResponse(...)`, then R12 on the attribute).
*/

func StzAppServerQ()
	return new stzAppServer()

# Renders a response for the wire; an answer to a HEAD request keeps its headers, Content-Length included, and loses its body.
func _StzAppServerWire(poResp, pcMethod)
	_cWire_ = poResp.HttpBytes()
	if StzUpper("" + pcMethod) = "HEAD"
		_cWire_ = left(_cWire_, len(_cWire_) - len(poResp.Body()))
	ok
	return _cWire_

# Hosts routes, a REST floor over a database, raw device streams and supervised agents on one resident event loop, served on a localhost-first HTTP listener.
#
# The server is a persistent host rather than a per-request library: Start binds a listener on a
# reactor (an engine thread), and the serve loop (ServeOne, RunFor or Run) drains framed requests,
# runs the matching handler and writes the answer back; no callback ever crosses into the Ring VM.
# One host serves four shapes. WEB: Get_, Post, Put_ and Delete add routes whose handlers receive a
# request and a response. MBaaS: Expose and ExposeWithKey turn a stzDatabase table into list, count
# and read, create, update, delete routes. IoT: ListenRaw opens a raw TCP listener whose handler
# answers with RawWrite. AGENTS: HostAgents attaches an agent host that shares the loop and ticks
# between serve slices, with a read-only view at GET /agents. /health is always answered and
# /metrics appears once Observe attaches a perf monitor. Bind to 127.0.0.1 unless the server must be
# reached from outside, and then call RequireSignedRequests; MountAuth and MountOidcProvider serve a
# login router and an identity provider from the same listener. Use runs middleware before the routes and
# Static serves the files of a folder (GET and HEAD, never outside it). Known gap today, carried as
# a warning on its method: Stop leaves Port and Uptime unreset.
#
#   receiver   o1 = new stzAppServer()
#   example    o1.Get_("/greet", func oReq, oResp { oResp.Text("hello") })
#              o1.Start(0, "127.0.0.1")
#              ? o1.IsRunning()
#              #--> 1
#              o1.Stop()
#   see        stzReactor, stzAppBackend, stzAppRequest, stzAppResponse
class stzAppServer from stzObject

	# Core infrastructure
	@oReactor = ""          # the libuv loop (owned)
	@oRouter = ""
	@nServerId = 0            # HTTP listener id on the reactor
	@nBoundPort = 0
	@cHost = "127.0.0.1"
	@bTrustForwardedFor = 0   # 1 only behind a proxy that sets X-Forwarded-For itself (SECURITY-XFF-01)
	@bRunning = 0

	# IoT raw listeners: [ [ nSid, nPort, fHandler ], ... ]
	@aRawListeners = []

	# MBaaS resources: [ [ cTable, oDb ], ... ]
	@aResources = []

	# Monitoring
	@nRequestCount = 0
	@nStartMs = 0

	# Perf observation (perf P3): a stzPerfMonitor this server records
	# into per request (R + X + errors) and ticks while serving. The
	# stored monitor is a Ring COPY -- harmless by design: metric state
	# is engine-side, so the caller's face reads what this face records.
	@oPerfMon = ""
	# Per-route family face (perf P8, set by ObserveRoutes): held
	# directly so the per-request path hits this face's child cache.
	@oRouteFam = ""

	# Middleware: why the last one that raised did (kept for the operator, never sent)
	@cMiddlewareWhy = ""

	# The errors of the last requests that failed, kept for the operator (RADAR-QUIETERROR-01):
	# [ reference, time in ms, request, reason ], the newest last, 100 at most
	@aKeptErrors = []
	@cOnError = ""
	@bShowErrors = 0

	# Static files: the largest file a request may read into memory, in bytes (10 MB)
	@nStaticMaxBytes = 10485760

	# Hosted agents (R5): an stzAgentHost sharing THIS server's loop
	@oAgentHost = ""
	@nAgentSliceMs = 20       # max ms spent parked on the socket per tick pass

	# Request authentication (for a listener that is NOT on the loopback)
	@oSigner = ""           # an stzRequestSigner holding the shared secret(s)
	@nMaxSkewMs = 30000
	@cAuthWhy = ""

	# The door that says which agent is calling, and what it may ask (RADAR-AGENTDOOR-01)
	@oAgentDoor = ""

	# The mounted USER-authentication router (auth plan phase 6): stzAuth's whole
	# surface -- password, 2FA, passwordless, the authz actor -- as HTTP endpoints.
	@oAuth = ""             # the server's stzAuth (see MountAuth on copy semantics)
	@cAuthPrefix = "/auth"
	@bAuthMounted = 0
	@bSecureCookies = 0   # add Secure to auth cookies (set TRUE behind TLS)

	# The mounted OIDC PROVIDER: this server IS an identity provider for other apps
	@oOp = ""
	@cOpPrefix = "/oidc"
	@bOpMounted = 0

	# Builds a stopped server with an empty route table; nothing listens until a start method is called.
	#
	#   returns    nothing; the server is built
	#   note       Routes, mounts and observation can all be set up before Start
	#   see        Start, Get_
	def init()
		# paren-less: stzAppRouter has no own init(), and the inherited
		# stzObject.init(pObject) wants an argument
		@oRouter = new stzAppRouter

	  #--------------------#
	 #  SERVER LIFECYCLE  #
	#--------------------#

	# Binds an HTTP listener to a host and port, port 0 meaning any free one; raises an error if it cannot bind or already runs.
	#
	#   nPortNum    the port to listen on, 0 for any free port
	#   cHostAddr   the address to bind, "" for 127.0.0.1
	#   returns     1 (TRUE)
	#   note        Bind to 127.0.0.1 unless the server is meant to be reached from other machines,
	#               and then require signed requests
	#   see         Port, Stop, StartTls
	#@ aka  Bind the HTTP listener. nPortNum 0 = ephemeral (see Port()). Raises on bind failure -- no silent half-started server.
	def Start(nPortNum, cHostAddr)
		if @bRunning
			stzraise("stzAppServer is already running on port " + @nBoundPort)
		ok
		if cHostAddr = "" or cHostAddr = ""
			cHostAddr = "127.0.0.1"
		ok
		@cHost = cHostAddr
		This._DeclareCredential()
		@oReactor = new stzReactor()
		_nSid_ = @oReactor.ListenHttp(@cHost, nPortNum)
		if _nSid_ < 1
			stzraise("stzAppServer could not bind " + @cHost + ":" + nPortNum +
			         " (uv error " + _nSid_ + ")")
		ok
		@nServerId = _nSid_
		@nBoundPort = @oReactor.ServerPort(_nSid_)
		@bRunning = 1
		@nStartMs = StzEngineTimeNowMs()
		return 1

	# Binds an HTTPS listener that decrypts each connection before routing; raises an error when a certificate, key or CA file cannot be used.
	#
	#   nPortNum         the port to listen on, 0 for any free port
	#   cHostAddr        the address to bind, "" for 127.0.0.1
	#   cCertPath        the server certificate file
	#   cKeyPath         the private key file
	#   cCaPath          the CA file that checks client certificates, "" for none
	#   bRequireClient   1 to demand a valid client certificate (mutual TLS)
	#   returns          1 (TRUE)
	#   note             The failing path was run with missing files (error -13); the success path
	#                    was read from the body, as no certificate was available
	#   see              StartHttps, SetSecureCookies
	#@ aka  Serve over TLS: the reactor terminates TLS per connection (server cert cCertPath + key cKeyPath) BELOW the router, so every handler runs on the DECRYPTED request and responses are encrypted transparently -- the routing/handler code is byte-for-byte identical to plain Start(). A non-empty cCaPath enables client-cert checks; bRequireClient = TRUE demands a valid client cert (mutual TLS). Same bind s
	def StartTls(nPortNum, cHostAddr, cCertPath, cKeyPath, cCaPath, bRequireClient)
		if @bRunning
			stzraise("stzAppServer is already running on port " + @nBoundPort)
		ok
		if cHostAddr = "" or cHostAddr = ""
			cHostAddr = "127.0.0.1"
		ok
		@cHost = cHostAddr
		This._DeclareCredential()
		@oReactor = new stzReactor()
		_nSid_ = @oReactor.ListenHttpTls(@cHost, nPortNum, cCertPath, cKeyPath, cCaPath, bRequireClient)
		if _nSid_ < 1
			stzraise("stzAppServer could not start TLS on " + @cHost + ":" + nPortNum +
			         " (error " + _nSid_ + "; -13=bad cert, -14=bad key, -17=bad CA)")
		ok
		@nServerId = _nSid_
		@nBoundPort = @oReactor.ServerPort(_nSid_)
		@bRunning = 1
		@nStartMs = StzEngineTimeNowMs()
		return 1

	# Binds a one-way HTTPS listener, with a server certificate and key but no client certificate check.
	#
	#   nPortNum    the port to listen on, 0 for any free port
	#   cHostAddr   the address to bind, "" for 127.0.0.1
	#   cCertPath   the server certificate file
	#   cKeyPath    the private key file
	#   returns     1 (TRUE)
	#   note        Same as StartTls with an empty CA and no client check
	#   see         StartTls
	#@ aka  One-way HTTPS convenience (server cert only, no client cert).
	def StartHttps(nPortNum, cHostAddr, cCertPath, cKeyPath)
		return This.StartTls(nPortNum, cHostAddr, cCertPath, cKeyPath, "", 0)

	# Closes the HTTP and raw listeners and destroys the reactor; does nothing when the server is not running.
	#
	#   returns    the server, so calls can be chained
	#   note       Routes and mounts are kept for the next Start, but Port and Uptime are not reset
	#              (see their notes)
	#   see        Start, IsRunning
	def Stop()
		if NOT @bRunning
			return This
		ok
		@oReactor.ServerStop(@nServerId)
		_nLen_ = len(@aRawListeners)
		for _i_ = 1 to _nLen_
			@oReactor.ServerStop(@aRawListeners[_i_][1])
		next
		@oReactor.Destroy()
		@oReactor = ""
		@nServerId = 0
		@aRawListeners = []
		@bRunning = 0
		return This

	# TRUE if a listener is bound, from a successful start until the next stop.
	#
	#   returns    TRUE or FALSE
	#   see        Start, Stop
	def IsRunning()
		return @bRunning

	# Returns the port the HTTP listener is bound to, the real one when 0 was asked for.
	#
	#   returns    a number; 0 before the first start
	#   note       The value is kept after Stop, so it names the last port used rather than a live
	#              one
	#   see        Start, Host
	def Port()
		return @nBoundPort

	# Returns the address given to the last start.
	#
	#   returns    text; "127.0.0.1" before the first start
	#   see        Port, Start
	def Host()
		return @cHost

	# Returns the seconds since the last start, as a number with decimals.
	#
	#   returns    a number of seconds; 0 before the first start
	#   note       It keeps growing after Stop, because the start time is not cleared
	#   see        RequestCount
	def Uptime()
		if @nStartMs = 0
			return 0
		ok
		return (StzEngineTimeNowMs() - @nStartMs) / 1000

	# Returns how many HTTP requests the server has handled, including malformed ones answered with 400.
	#
	#   returns    a number
	#   note       The counter is never reset, not even by Stop
	#   see        Uptime, IsObserved
	def RequestCount()
		return @nRequestCount

	# Returns the stzReactor that runs the listeners, to read or drive it directly.
	#
	#   returns    an stzReactor; an empty string when the server is not running
	#   see        Start, Stop
	#@ aka  The underlying reactor as a chainable stz object (Q-convention).
	def ReactorQ()
		return @oReactor

	  #-----------------#
	 #  THE SERVE LOOP #
	#-----------------#

	# Waits for one request, HTTP or raw, answers it, and returns; gives up after the timeout.
	#
	#   nTimeoutMs   the longest wait, in milliseconds
	#   returns      TRUE if a request was handled, FALSE on timeout
	#   note         Accept and close events are drained along the way and do not count as work
	#   warning      Raises an error when the server is not running
	#   see          RunFor, Run
	#@ aka  Drain events until ONE data event (an HTTP request or a raw chunk) has been handled, or nTimeoutMs elapses. Returns TRUE if work was done. Accept/closed events are drained silently along the way.
	def ServeOne(nTimeoutMs)
		if NOT @bRunning
			stzraise("stzAppServer.ServeOne() called on a stopped server -- Start() first.")
		ok
		# perf P3: the observed server samples its own senses at the
		# monitor's cadence (Tick is a cheap due-check when not due).
		if @oPerfMon != ""
			@oPerfMon.Tick()
		ok
		_nDeadline_ = StzEngineTimeNowMs() + nTimeoutMs
		while 1
			# HTTP listener (non-blocking drain)
			_aEv_ = @oReactor.ServerPoll(@nServerId)
			if len(_aEv_) > 0
				if This._HandleHttpEvent(_aEv_)
					return 1
				ok
				loop
			ok
			# raw listeners (IoT)
			_bDidWork_ = 0
			_nLen_ = len(@aRawListeners)
			for _i_ = 1 to _nLen_
				_aEvR_ = @oReactor.ServerPoll(@aRawListeners[_i_][1])
				if len(_aEvR_) > 0
					if This._HandleRawEvent(@aRawListeners[_i_], _aEvR_)
						_bDidWork_ = 1
					ok
				ok
			next
			if _bDidWork_
				return 1
			ok
			if StzEngineTimeNowMs() >= _nDeadline_
				return 0
			ok
			# nothing pending: park briefly on the HTTP listener
			_aEv_ = @oReactor.ServerAwait(@nServerId, 10)
			if len(_aEv_) > 0
				if This._HandleHttpEvent(_aEv_)
					return 1
				ok
			ok
		end

	# Serves every request that arrives within a number of milliseconds, ticking hosted agents between slices.
	#
	#   nMs        how long to serve, in milliseconds
	#   returns    the server
	#   note       With agents hosted, each wait on the socket is cut to AgentSlice ms so the agents
	#              keep ticking on an idle socket
	#   see        ServeOne, Run, SetAgentSlice
	#@ aka  Serve every event that arrives within nMs (a bounded Run()).
	def RunFor(nMs)
		_nDeadline_ = StzEngineTimeNowMs() + nMs
		while StzEngineTimeNowMs() < _nDeadline_
			_nLeft_ = _nDeadline_ - StzEngineTimeNowMs()
			if _nLeft_ < 1
				exit
			ok
			if @oAgentHost = ""
				This.ServeOne(_nLeft_)
			else
				_nSlice_ = @nAgentSliceMs
				if _nSlice_ > _nLeft_
					_nSlice_ = _nLeft_
				ok
				This.ServeOne(_nSlice_)
				@oAgentHost.TickDue()
			ok
		end
		return This

	# Serves requests until Stop is called from a handler or the process is killed, ticking hosted agents between slices.
	#
	#   returns    the server, once the server is stopped
	#   note       Not run here because it blocks: described from its body, a loop of ServeOne(1000)
	#              while the server is running
	#   see        RunFor, ServeOne
	#@ aka  Serve forever (until the process is killed or Stop() is called from a handler). The documented blocking entry point.
	def Run()
		while @bRunning
			if @oAgentHost = ""
				This.ServeOne(1000)
			else
				This.ServeOne(@nAgentSliceMs)
				@oAgentHost.TickDue()
			ok
		end
		return This

	  #---------------------#
	 #  ROUTING INTERFACE  #
	#---------------------#

	# Adds a GET route; its handler is called as fHandler(oReq, oResp) with the request and the response.
	#
	#   cPath      the route path, with :name segments for parameters and a trailing * for the rest
	#   fHandler   the function called with the request and the response
	#   returns    the server, so calls can be chained
	#   note       A request whose path matches only a route of another method answers 404
	#   see        Post, Put_, Delete
	def Get_(cPath, fHandler)
		@oRouter.AddRoute("GET", cPath, fHandler)
		return This

	# Adds a POST route; a handler is called as fHandler(oReq, oResp).
	#
	#   cPath      the route path, with :name segments for parameters and a trailing * for the rest
	#   fHandler   the function called with the request and the response
	#   returns    the server, so calls can be chained
	#   see        Get_, Put_, Delete
	def Post(cPath, fHandler)
		@oRouter.AddRoute("POST", cPath, fHandler)
		return This

	# Adds a PUT route; a handler is called as fHandler(oReq, oResp).
	#
	#   cPath      the route path, with :name segments for parameters and a trailing * for the rest
	#   fHandler   the function called with the request and the response
	#   returns    the server, so calls can be chained
	#   see        Get_, Post, Delete
	def Put_(cPath, fHandler)
		@oRouter.AddRoute("PUT", cPath, fHandler)
		return This

	# Adds a DELETE route; a handler is called as fHandler(oReq, oResp).
	#
	#   cPath      the route path, with :name segments for parameters and a trailing * for the rest
	#   fHandler   the function called with the request and the response
	#   returns    the server, so calls can be chained
	#   see        Get_, Post, Put_
	def Delete(cPath, fHandler)
		@oRouter.AddRoute("DELETE", cPath, fHandler)
		return This

	# Records every request into a perf monitor, adds a /metrics page and puts response percentiles and the request rate into /health.
	#
	#   poMonitor   the stzPerfMonitor that receives the timer http.request.ms and the counters
	#               http.requests and http.errors
	#   returns     the server, so calls can be chained
	#   note        The server keeps a copy of the monitor, but its metrics live in the engine, so
	#               the caller's monitor reads the same counts
	#   see         ObserveRoutes, IsObserved
	#@ aka  Observe this server with a perf monitor (perf P3). From this call on, every request records its response time R into the timer 'http.request.ms', its arrival into the counter 'http.requests' (throughput X = its measured rate), and 5xx outcomes into 'http.errors'; GET /metrics serves the monitor's Prometheus exposition, and /health widens with the process senses. The monitor's watched senses (memor
	def Observe(poMonitor)
		if NOT poMonitor.HasMetric("http.request.ms")
			poMonitor.NewTimer("http.request.ms")
		ok
		if NOT poMonitor.HasMetric("http.requests")
			poMonitor.NewCounter("http.requests")
		ok
		if NOT poMonitor.HasMetric("http.errors")
			poMonitor.NewCounter("http.errors")
		ok
		@oPerfMon = poMonitor
		return This

	# TRUE if a perf monitor was attached.
	#
	#   returns    TRUE or FALSE
	#   see        Observe, ObserveRoutes
	def IsObserved()
		return @oPerfMon != ""

	# Does what the observation above does and also times each route, in a family labeled by method, route and status class.
	#
	#   poMonitor   the stzPerfMonitor that receives the metrics, including the family http.route.ms
	#   returns     the server, so calls can be chained
	#   see         Observe
	#@ aka  Per-route observation (perf P8): Observe() PLUS a timer FAMILY 'http.route.ms' labeled [method, route, class] -- one child per route the traffic actually exercises, each with its own percentiles ('class' is the status class: 2xx/4xx/5xx). Cardinality rides the family's bound: unruly path spaces land in the overflow child instead of exploding the registry.
	def ObserveRoutes(poMonitor)
		This.Observe(poMonitor)
		if NOT poMonitor.HasMetric("http.route.ms")
			poMonitor.NewTimerXT("http.route.ms", [ "method", "route", "class" ])
		ok
		@oPerfMon = poMonitor          # re-copy: the family must ride this face
		@oRouteFam = poMonitor.MetricQ("http.route.ms")
		return This

	# Registers a function that runs before the routes, in registration order, for every request whose path lies under a prefix.
	#
	#   cPath         the path prefix, such as /api; it matches whole segments, so /a covers /a and /a/b
	#                 but not /ab, and / or * (and a trailing /*) cover every path
	#   fMiddleware   the name of a function, called as fMiddleware(oReq, oResp); only letters, digits
	#                 and underscore are accepted, so a path or an expression raises here
	#   returns       the server, so calls can be chained
	#   note          Middleware runs after the signature gate and before routing, so it also covers
	#                 the built-in surfaces (the MBaaS floor, /agents, /health, auth, static files). It
	#                 answers by sending a body or by setting a status other than 200: then the later
	#                 middleware and the route do not run. Otherwise the request goes on. The path is
	#                 tested as written and after one percent-decoding, so /%61 cannot slip past a
	#                 middleware registered for /a
	#   warning       A middleware that raises ends the request with a plain 500 that carries no detail
	#                 (MiddlewareWhy keeps the text for the operator); a body it had already sent stays
	#   see           MiddlewareWhy, Static, Get_
	def Use(cPath, fMiddleware)
		if NOT isString(cPath)
			stzraise("stzAppServer.Use: the path must be a text such as /api, / or *.")
		ok
		if NOT This._IsPlainIdentifier(fMiddleware)
			stzraise("stzAppServer.Use: the middleware must be the name of a function (letters, digits and underscore only), not a path or an expression.")
		ok
		_cPrefix_ = This._NormalizePrefix(cPath)
		if _cPrefix_ = ""
			stzraise("stzAppServer.Use: the path must be a prefix such as /api, / or *, without patterns or escapes.")
		ok
		@oRouter.AddMiddleware(_cPrefix_, fMiddleware)
		return This

	# Returns the error text of the last middleware that raised, or an empty text when none did.
	#
	#   returns    a text, for the operator; the client never sees it
	#   see        Use
	def MiddlewareWhy()
		return @cMiddlewareWhy

	# Returns why a request failed, from the reference its visitor was given.
	#
	#   cReference   the reference in the page, and in the header X-Error-Reference of the answer
	#   returns      the error text, or an empty text when the reference is not among the last 100
	#   note         The visitor never reads this text: it can name files, tables and accounts
	#   see          KeptErrors, OnError, ShowErrorsHere
	def ErrorReason(cReference)
		_nKept_ = ring_len(@aKeptErrors)
		for _i_ = _nKept_ to 1 step -1
			if @aKeptErrors[_i_][1] = "" + cReference
				return @aKeptErrors[_i_][4]
			ok
		next
		return ""

	# Returns the errors of the last 100 requests that failed, the newest last.
	#
	#   returns    a list of [ reference, time in milliseconds, method and path, reason ]; a reason is cut at
	#              2000 characters, and the list is empty again when the server starts again
	#   note       They are kept by the object that serves: a copy of the server has its own
	#   see        ErrorReason, OnError
	def KeptErrors()
		return @aKeptErrors

	# Sets the function that receives each error of a request, to write it where the operator keeps a log.
	#
	#   fHandler   the name of a function, called as fHandler(cReference, cRequest, cReason); "" for none
	#   returns    the server, so calls can be chained
	#   note       What fHandler raises is ignored: the visitor has an answer all the same
	#   warning    A reason can hold a path, a query or a name: keep that log as the private thing it is
	#   see        ErrorReason, KeptErrors
	def OnError(fHandler)
		if fHandler != "" and NOT This._IsPlainIdentifier(fHandler)
			stzraise("stzAppServer.OnError: give the name of a function (letters, digits and underscore only).")
		ok
		@cOnError = fHandler
		return This

	# Shows the reason of an error in the page itself, to a visitor of this machine only, while a program is written.
	#
	#   bShow      1 to show it, 0 to stop; a new server does not show it
	#   returns    the server, so calls can be chained
	#   note       It shows nothing when the server listens beyond this machine, when the connection comes from
	#              elsewhere, or when the request says that a proxy passed it on
	#   warning    A proxy on this machine that adds no header to say so makes every visitor look local: never
	#              leave it on behind one
	#   see        ErrorReason, OnError
	def ShowErrorsHere(bShow)
		@bShowErrors = 0
		if bShow = 1  @bShowErrors = 1  ok
		return This

	# Serves the files of a folder under a URL path prefix, for GET and HEAD requests that no route handles.
	#
	#   cPath        the URL path prefix, such as /files, or / for the whole site; a trailing /* is
	#                ignored
	#   cDirectory   the folder to serve; it must exist when this is called, or an error is raised, and
	#                a relative folder is read against the current folder at each request
	#   returns      the server, so calls can be chained
	#   note         A request is answered by the first mount whose prefix covers it and holds the
	#                file; your own routes, the MBaaS floor and the other built-in surfaces are asked
	#                first. The Content-Type comes from the file extension (octet-stream when it is
	#                unknown), the body is the file's bytes untouched with an exact Content-Length, and
	#                a HEAD answer carries the headers and no body. A folder or a missing file
	#                answers 404 (there is no directory listing and no index file), and a file over
	#                10 MB answers 413 without being read. Another method on an existing file
	#                answers 405 with Allow: GET, HEAD
	#   note         Safety: the path is split at its slashes first, each piece is percent-decoded
	#                once, and the request is refused with 400 if a piece in the middle is empty, is . or .., starts
	#                with a dot (no hidden files), ends with a dot or a space, holds a control
	#                character, a NUL, a backslash, a colon, a wildcard, a quote or an angle bracket,
	#                is not valid UTF-8, names a Windows device (CON, NUL, AUX, COM1, LPT1 and the
	#                like, with any extension), or if the whole path passes 2048 bytes. What passes is
	#                never joined into a path as typed: each piece must equal, letter for letter, a
	#                name listed in the folder at that level (folders for all but the last piece, files
	#                for the last), and only the listed name is opened. A symbolic link is listed as
	#                neither, so nothing is served through one, and a short 8.3 name or a stream such
	#                as file.txt:s is not a listed name
	#   warning      A file reached through a junction or a link is refused when the path the system
	#                opens lies outside the folder (StzRealPathUnder), and written to the ledger as
	#                path.escape. A hard link to a file outside the folder is a file like any other and
	#                is served: keep hard links out of a served folder. The listing is read at every
	#                request
	#   see          Use, Get_
	def Static(cPath, cDirectory)
		if NOT isString(cPath) or NOT isString(cDirectory)
			stzraise("stzAppServer.Static: the path and the folder must be texts.")
		ok
		if cPath = ""
			stzraise("stzAppServer.Static: the path must start with a slash, such as /files.")
		ok
		if cPath[1] != "/"
			stzraise("stzAppServer.Static: the path must start with a slash, such as /files.")
		ok
		_cPrefix_ = This._NormalizePrefix(cPath)
		if _cPrefix_ = ""
			stzraise("stzAppServer.Static: the path must be a prefix such as /files, without patterns or escapes.")
		ok
		if ring_trim(cDirectory) = "" or StzDirExists(cDirectory) = 0
			stzraise("stzAppServer.Static: '" + cDirectory + "' is not an existing folder.")
		ok
		@oRouter.AddStaticRoute(_cPrefix_, cDirectory)
		return This

	  #--------------------------------#
	 #  MBaaS: REST OVER stzDatabase  #
	#--------------------------------#

	# Serves a table of an open stzDatabase as a REST resource under /api/ followed by the table name, keyed by an id column.
	#
	#   oDb        the open stzDatabase that holds the table
	#   cTable     the table to expose
	#   returns    the server, so calls can be chained
	#   note       GET lists rows, GET .../count counts, GET/PUT/DELETE .../<id> read, update,
	#              delete one row, POST inserts from a form body; values are SQL-escaped, and a
	#              route you added yourself wins over the same path
	#   warning    A table with no id column answers 500 (no such column: id) on the routes that
	#              address one row
	#   see        ExposeWithKey, Get_
	#@ aka  Expose a table of an open stzDatabase as a REST resource -- the FULL CRUD floor, keyed by the "id" column (override with ExposeWithKey): GET /api/<table> -> {"rows":[[...],...]} (list) GET /api/<table>/count -> {"count":N} GET /api/<table>/<id> -> {"row":[...]} or 404 (read one) POST /api/<table> -> body "col=val&.." inserts; 201 PUT /api/<table>/<id> -> body "col=val&.." updates; {"updated":N} DE
	def Expose(oDb, cTable)
		@aResources + [ cTable, oDb, "id", 0 ]
		return This

	# Does the same as the id-keyed exposure but finds single rows through another key column.
	#
	#   oDb        the open stzDatabase that holds the table
	#   cTable     the table to expose
	#   cKeyCol    the column that names one row, such as uuid
	#   returns    the server, so calls can be chained
	#   see        Expose
	#@ aka  Same, but with a custom primary-key column (e.g. "uuid", "rowid").
	def ExposeWithKey(oDb, cTable, cKeyCol)
		@aResources + [ cTable, oDb, "" + cKeyCol, 0 ]
		return This

	# Serves a table of an open stzDatabase as a REST resource that can only be read, so no route of it changes or removes a row.
	#
	#   oDb        the open stzDatabase that holds the table
	#   cTable     the table to expose
	#   returns    the server, so calls can be chained
	#   note       Only GET is served: the list, .../count and .../<id> answer as they do under Expose,
	#              while POST, PUT and DELETE on the table answer 405 and leave the table untouched; a
	#              route you added yourself still wins over the same path
	#   see        Expose, ExposeReadOnlyWithKey
	def ExposeReadOnly(oDb, cTable)
		@aResources + [ cTable, oDb, "id", 1 ]
		return This

	# Does the same as the read-only exposure but finds single rows through another key column.
	#
	#   oDb        the open stzDatabase that holds the table
	#   cTable     the table to expose
	#   cKeyCol    the column that names one row, such as uuid
	#   returns    the server, so calls can be chained
	#   see        ExposeReadOnly, ExposeWithKey
	def ExposeReadOnlyWithKey(oDb, cTable, cKeyCol)
		@aResources + [ cTable, oDb, "" + cKeyCol, 1 ]
		return This

	  #------------------------------------------------#
	 #  REQUEST AUTHENTICATION (off-loopback listeners) #
	#------------------------------------------------#

	# Refuses with 401 every request that lacks a valid HMAC signature, /health included; raises an error for a skew under 1 ms.
	#
	#   poSigner      the stzRequestSigner that holds the shared secrets
	#   pnMaxSkewMs   the clock-skew window in milliseconds, at least 1
	#   returns       nothing; the server is changed in place
	#   note          The signature covers the method, the path with every other query parameter, and
	#                 the body. It travels in the query parameters _kid, _ts, _nonce and _sig; a
	#                 replayed nonce and a wrong signature are refused too. The server keeps a copy
	#                 of the signer, so its replay ledger is the server's own
	#   see           RequiresSignedRequests, AuthWhy
	#@ aka  Require every request to carry a valid HMAC signature. On the loopback a server can reasonably trust its callers; the moment it binds a real interface it cannot, and an unauthenticated MBaaS floor would accept a POST from anyone who can route to the port. This is the same rule the rest of the library applies -- expression is free, admission is governed -- enforced at the transport edge.
	def RequireSignedRequests(poSigner, pnMaxSkewMs)
		This.RequireSignedRequestsQ(poSigner, pnMaxSkewMs)

	def RequireSignedRequestsQ(poSigner, pnMaxSkewMs)
		if pnMaxSkewMs < 1
			stzraise("stzAppServer.RequireSignedRequests: the skew window must be >= 1ms.")
		ok
		@oSigner = poSigner
		@nMaxSkewMs = pnMaxSkewMs
		return This

	# TRUE if requests must be signed.
	#
	#   returns    TRUE or FALSE
	#   see        RequireSignedRequests
	def RequiresSignedRequests()
		return @oSigner != ""

	# Tells the server it is reached only through a proxy that sets X-Forwarded-For, so the address it appended is kept with a session.
	#
	#   pbOn       1 behind such a proxy, 0 otherwise (the default)
	#   returns    nothing; the server is changed in place
	#   note       the LAST entry of the header is the one the proxy appended; earlier entries come from the caller
	#   warning    set it only when no request can reach the server except through that proxy: a request that
	#              reaches it directly chooses its own recorded address
	#   see        TrustsForwardedFor, MountAuth
	def TrustForwardedFor(pbOn)
		if pbOn = 1
			@bTrustForwardedFor = 1
		else
			@bTrustForwardedFor = 0
		ok

	# TRUE if the server keeps the address a proxy appended to X-Forwarded-For.
	#
	#   returns    1 or 0
	#   see        TrustForwardedFor
	def TrustsForwardedFor()
		return @bTrustForwardedFor

	# Puts a door before every route: a request passes only where a rule of the door opens the way to who sent it.
	#
	#   poDoor     a stzAgentDoor with its agents and its rules
	#   returns    nothing; the server is changed in place
	#   note       the whole server is behind it, /health, the tables, the login pages and the files included,
	#              and a route without a rule answers 403. The server keeps a copy of the door
	#   note       a handler reads who is calling in oReq.Agent()
	#   warning    it does not count as a credential for listening beyond this machine: a rule may open a
	#              route to anyone
	#   see        AgentDoor, stzAgentDoor
	def MountAgentDoor(poDoor)
		if NOT isObject(poDoor)
			stzraise("stzAppServer.MountAgentDoor: give a stzAgentDoor.")
		ok
		@oAgentDoor = poDoor

	# Returns the door this server judges with, or an empty text when it has none.
	#
	#   returns    the stzAgentDoor, or ""
	#   see        MountAgentDoor
	def AgentDoor()
		return @oAgentDoor

	# tells the listener door what this server requires of callers, so it may bind beyond the loopback
	def _DeclareCredential()
		if This.RequiresSignedRequests()
			StzListenerCredential("signed requests")
		but This.AuthIsMounted()
			StzListenerCredential("a mounted login (stzAuth)")
		ok

	  #--------------------------------------#
	 #  USER AUTHENTICATION ROUTER (stzAuth)  #
	#--------------------------------------#

	# Serves an stzAuth as HTTP endpoints under /auth: login, 2FA, logout, session, magic link and one-time code.
	#
	#   poAuth     the stzAuth object to serve
	#   returns    nothing; the server is changed in place
	#   note       The session token travels in an HttpOnly, SameSite=Strict cookie with a CSRF
	#              cookie beside it. The server keeps its own copy of the stzAuth, so register users
	#              before mounting or give it a database store
	#   warning    An argument that is not an object raises an error
	#   see        MountAuthAt, AuthPrefix, SetSecureCookies
	#@ aka  Mount stzAuth as HTTP endpoints (auth plan phase 6) -- the whole surface the earlier phases built, reachable by a browser or a client:
	def MountAuth(poAuth)
		This.MountAuthAtQ(poAuth, "/auth")

	def MountAuthQ(poAuth)
		return This.MountAuthAtQ(poAuth, "/auth")

	# Serves an stzAuth under a chosen path prefix instead of /auth; a missing leading slash is added and an empty prefix means /auth.
	#
	#   poAuth     the stzAuth object to serve
	#   pcPrefix   the path prefix for the endpoints
	#   returns    nothing; the server is changed in place
	#   see        MountAuth, AuthPrefix
	def MountAuthAt(poAuth, pcPrefix)
		This.MountAuthAtQ(poAuth, pcPrefix)

	def MountAuthAtQ(poAuth, pcPrefix)
		if NOT isObject(poAuth)
			stzraise("stzAppServer.MountAuth: an stzAuth object is required.")
		ok
		_p_ = "" + pcPrefix
		if _p_ = ""  _p_ = "/auth"  ok
		if StzFindFirst("/", _p_) != 1
			_p_ = "/" + _p_
		ok
		@oAuth = poAuth
		@cAuthPrefix = _p_
		@bAuthMounted = 1
		return This

	# TRUE if an stzAuth has been mounted.
	#
	#   returns    TRUE or FALSE
	#   see        MountAuth
	def AuthIsMounted()
		return @bAuthMounted

	# Returns the path prefix of the auth endpoints.
	#
	#   returns    text; /auth until another prefix is mounted
	#   see        MountAuthAt
	def AuthPrefix()
		return @cAuthPrefix

	# Adds the Secure attribute to the auth cookies, which a listener behind TLS should always do.
	#
	#   pbOn       1 to add Secure, 0 to leave it out
	#   returns    nothing; the server is changed in place
	#   see        SecureCookies, MountAuth
	#@ aka  Add Secure to the auth cookies -- TRUE whenever the listener is TLS, so the session cookie never travels in clear text.
	def SetSecureCookies(pbOn)
		This.SetSecureCookiesQ(pbOn)

	def SetSecureCookiesQ(pbOn)
		@bSecureCookies = pbOn
		return This

	# TRUE if the auth cookies carry the Secure attribute.
	#
	#   returns    TRUE or FALSE
	#   see        SetSecureCookies
	def SecureCookies()
		return @bSecureCookies

	  #-------------------------------------------#
	 #  OIDC PROVIDER (this server as an IdP)     #
	#-------------------------------------------#

	# Publishes an stzOidcProvider so other apps can sign in with this server: discovery, keys, authorize and token endpoints under /oidc.
	#
	#   poProvider   the stzOidcProvider to publish
	#   returns      nothing; the server is changed in place
	#   note         Discovery always sits at /.well-known/openid-configuration. The authorize step
	#                needs a signed-in user, taken from the session cookie of the mounted auth
	#                router, and answers 401 without one
	#   warning      An argument that is not an object raises an error
	#   see          MountOidcProviderAt, MountAuth
	#@ aka  Publish an stzOidcProvider over HTTP, so other applications can "sign in with" THIS server:
	def MountOidcProvider(poProvider)
		This.MountOidcProviderAtQ(poProvider, "/oidc")

	def MountOidcProviderQ(poProvider)
		return This.MountOidcProviderAtQ(poProvider, "/oidc")

	# Publishes the provider under a chosen path prefix instead of /oidc; a missing leading slash is added.
	#
	#   poProvider   the stzOidcProvider to publish
	#   pcPrefix     the path prefix for the endpoints
	#   returns      nothing; the server is changed in place
	#   see          MountOidcProvider, OidcProviderPrefix
	def MountOidcProviderAt(poProvider, pcPrefix)
		This.MountOidcProviderAtQ(poProvider, pcPrefix)

	def MountOidcProviderAtQ(poProvider, pcPrefix)
		if NOT isObject(poProvider)
			stzraise("stzAppServer.MountOidcProvider: an stzOidcProvider is required.")
		ok
		_p_ = "" + pcPrefix
		if _p_ = ""  _p_ = "/oidc"  ok
		if StzFindFirst("/", _p_) != 1  _p_ = "/" + _p_  ok
		@oOp = poProvider
		@cOpPrefix = _p_
		@bOpMounted = 1
		return This

	# TRUE if an identity provider has been mounted.
	#
	#   returns    TRUE or FALSE
	#   see        MountOidcProvider
	def OidcProviderIsMounted()
		return @bOpMounted

	# Returns the path prefix of the identity-provider endpoints.
	#
	#   returns    text; /oidc until another prefix is mounted
	#   see        MountOidcProviderAt
	def OidcProviderPrefix()
		return @cOpPrefix

	# Returns why the signing gate refused the last request, or an empty string when it let it through.
	#
	#   returns    text
	#   note       Only the signature check sets it: a failed login through the auth router leaves
	#              it unchanged
	#   see        RequireSignedRequests
	#@ aka  Why the last request was refused ("" when none was).
	def AuthWhy()
		return @cAuthWhy

	# TRUE when the request may proceed.
	def _RequestIsAuthorized(oReq)
		if @oSigner = ""
			return 1
		ok
		_cKid_ = "" + oReq.Query("_kid")
		_cSig_ = "" + oReq.Query("_sig")
		if _cKid_ = "" or _cSig_ = ""
			@cAuthWhy = "unsigned request (this listener requires a signature)"
			return 0
		ok
		_cNonce_ = "" + oReq.Query("_nonce")
		_nTs_ = ring_number("" + oReq.Query("_ts"))
		_bOk_ = @oSigner.VerifyNow(_cKid_, oReq.Method(),
		            This._PathWithoutAuth(oReq.Target()), oReq.Body(),
		            _nTs_, _cNonce_, _cSig_, @nMaxSkewMs)
		if _bOk_
			@cAuthWhy = ""
		else
			@cAuthWhy = @oSigner.Why()
		ok
		return _bOk_

	# The path with any query string removed.
	def _BarePath(pcPath)
		_a_ = StzSplit("" + pcPath, "?")
		if len(_a_) = 0
			return "" + pcPath
		ok
		return _a_[1]

	# The path the signature covers: everything EXCEPT the envelope params, so
	# signing is not circular while any real query parameter stays covered.
	def _PathWithoutAuth(pcPath)
		# the query is everything after the FIRST "?", as stzAppRequest reads it: a second one belongs to a value
		_nQ_ = StzFindFirst("?", "" + pcPath)
		if _nQ_ = 0
			return "" + pcPath
		ok
		_aParts_ = [ StzLeft("" + pcPath, _nQ_ - 1), StzMidToEnd("" + pcPath, _nQ_ + 1) ]
		_cKept_ = ""
		_aPairs_ = StzSplit(_aParts_[2], "&")
		_n_ = len(_aPairs_)
		for _i_ = 1 to _n_
			_aKV_ = StzSplit(_aPairs_[_i_], "=")
			if len(_aKV_) = 0
				loop
			ok
			_cK_ = _aKV_[1]
			if _cK_ = "_kid" or _cK_ = "_ts" or _cK_ = "_nonce" or _cK_ = "_sig"
				loop
			ok
			if _cKept_ != ""
				_cKept_ += "&"
			ok
			_cKept_ += _aPairs_[_i_]
		next
		if _cKept_ = ""
			return _aParts_[1]
		ok
		return _aParts_[1] + "?" + _cKept_

	  #-------------------------------------------#
	 #  AGENTS: the agent host IS the same host   #
	#-------------------------------------------#

	# Attaches an agent host that shares this server's event loop; raises an error when the server is not running.
	#
	#   returns    the server, so calls can be chained
	#   note       A second call replaces the host and forgets its agents. The agents tick inside
	#              RunFor, Run and ServeOne loops, and GET /agents shows them read-only
	#   see        SuperviseAgent, AdoptAgentHost, RunFor
	#@ aka  Host agents on THIS server's loop. The agent host shares the server's reactor rather than owning one, so a hosted agent's perceive-decide-act cycle and the HTTP listener are the same libuv loop -- which is what "the agent host is the same host" was always meant to mean.
	def HostAgents()
		if NOT @bRunning
			stzraise("stzAppServer.HostAgents() needs a running server -- Start() first (the agents share ITS loop).")
		ok
		_oH_ = new stzAgentHost()
		_oH_.SetReactor(@oReactor)     # share the loop; do not own one
		@oAgentHost = _oH_
		return This

	# Moves an agent host built elsewhere onto this server's loop, replacing the current host; raises an error when the server is not running.
	#
	#   poHost     the stzAgentHost to adopt
	#   returns    the server, so calls can be chained
	#   note       The server keeps its own copy, so the caller's reference goes stale; an empty
	#              host leaves NumberOfAgents at 0
	#   see        HostAgents
	#@ aka  Adopt a host configured elsewhere (e.g. one carrying a decommission governance declared up front). It is REPARENTED onto this server's loop, and the caller's reference goes stale by the rule above.
	def AdoptAgentHost(poHost)
		if NOT @bRunning
			stzraise("stzAppServer.AdoptAgentHost() needs a running server -- Start() first.")
		ok
		poHost.SetReactor(@oReactor)
		@oAgentHost = poHost
		return This

	# TRUE if an agent host is attached.
	#
	#   returns    TRUE or FALSE
	#   see        HostAgents
	def IsHostingAgents()
		return @oAgentHost != ""

	# Sets the longest wait on the socket before due agents are ticked; raises an error for under 1 ms.
	#
	#   pnMs       the slice, in milliseconds
	#   returns    nothing; the server is changed in place
	#   note       Smaller slices give crisper agent timing and more loop turns
	#   see        AgentSlice, RunFor
	#@ aka  How long a single serve slice may park on the socket before due agents are ticked. Smaller = crisper agent timing, more loop turns.
	def SetAgentSlice(pnMs)
		This.SetAgentSliceQ(pnMs)

	def SetAgentSliceQ(pnMs)
		if pnMs < 1
			stzraise("stzAppServer.SetAgentSliceQ: the slice must be >= 1ms.")
		ok
		@nAgentSliceMs = pnMs
		return This

	# Returns the longest wait on the socket, in milliseconds, before due agents are ticked.
	#
	#   returns    a number; 20 by default
	#   see        SetAgentSlice
	def AgentSlice()
		return @nAgentSliceMs

	# Starts ticking an agent every given number of milliseconds while the server serves; raises an error before HostAgents.
	#
	#   poAgent    the agent to supervise
	#   pnTickMs   the time between ticks, in milliseconds
	#   returns    the server, so calls can be chained
	#   see        SuperviseAgentOnEvent, HostAgents, PauseAgent
	#@ aka  -- supervision, delegated to the live host -------------------------
	def SuperviseAgent(poAgent, pnTickMs)
		This._RequireAgentHost("SuperviseAgent")
		@oAgentHost.Supervise(poAgent, pnTickMs)
		return This

	# Starts ticking an agent each time an event reaches a bus channel; raises an error before HostAgents.
	#
	#   poAgent     the agent to supervise
	#   pcChannel   the name of the event channel that triggers a tick
	#   returns     the server, so calls can be chained
	#   see         SuperviseAgent
	def SuperviseAgentOnEvent(poAgent, pcChannel)
		This._RequireAgentHost("SuperviseAgentOnEvent")
		@oAgentHost.SuperviseOnEvent(poAgent, pcChannel)
		return This

	# Returns how many agents are supervised.
	#
	#   returns    a number; 0 when no host is attached
	#   see        AgentNames, HostAgents
	def NumberOfAgents()
		if @oAgentHost = ""
			return 0
		ok
		return @oAgentHost.NumberOfAgents()

	# Returns the names of the supervised agents, in the order they were added.
	#
	#   returns    a list of text; empty with no host
	#   see        NumberOfAgents
	def AgentNames()
		_out_ = []
		if @oAgentHost = ""
			return _out_
		ok
		_nN_ = @oAgentHost.NumberOfAgents()
		for _i_ = 1 to _nN_
			_out_ + @oAgentHost.NameAt(_i_)
		next
		return _out_

	# Returns how many times an agent has ticked.
	#
	#   returns    a number; 0 for an unknown agent or with no host
	#   see        AgentTrace, AgentIsActive
	def AgentTicks(pcName)
		if @oAgentHost = ""
			return 0
		ok
		return @oAgentHost.TicksOf(pcName)

	# TRUE if the agent is supervised and not paused or retired.
	#
	#   returns    TRUE or FALSE; FALSE for an unknown agent
	#   see        PauseAgent, AgentIsRetired
	def AgentIsActive(pcName)
		if @oAgentHost = ""
			return 0
		ok
		return @oAgentHost.IsActive(pcName)

	# TRUE if the agent was retired.
	#
	#   returns    TRUE or FALSE; FALSE for an unknown agent
	#   see        RetireAgent, AgentIsActive
	def AgentIsRetired(pcName)
		if @oAgentHost = ""
			return 0
		ok
		return @oAgentHost.IsRetired(pcName)

	# Returns one entry per agent tick, [ time in ms, agent name, acted flag, text ].
	#
	#   returns    a list of lists; empty with no host
	#   note       GET /agents/trace serves the same entries as JSON
	#   see        AgentTicks
	def AgentTrace()
		if @oAgentHost = ""
			return []
		ok
		return @oAgentHost.Trace()

	# Stops an agent from ticking; its tick count stays; raises an error before HostAgents.
	#
	#   returns    the server, so calls can be chained
	#   see        ResumeAgent, AgentIsActive
	#@ aka  -- control. IN-PROCESS ONLY, deliberately (see _ServeAgents) -------
	def PauseAgent(pcName)
		This._RequireAgentHost("PauseAgent")
		@oAgentHost.Cancel(pcName)
		return This

	# Lets a paused agent tick again; raises an error before HostAgents.
	#
	#   returns    the server, so calls can be chained
	#   see        PauseAgent
	def ResumeAgent(pcName)
		This._RequireAgentHost("ResumeAgent")
		@oAgentHost.Resume(pcName)
		return This

	# Retires an agent when all the obligations declared for it are fulfilled, and refuses otherwise.
	#
	#   returns    TRUE if retired, FALSE if refused
	#   note       A retired agent stops ticking and AgentIsRetired answers TRUE
	#   warning    Raises an error before HostAgents
	#   see        DeclareAgentDecommission, FulfillAgentObligation, AgentWhy
	#@ aka  Governed teardown: refused until the agent's declared obligations are fulfilled (R4b). Returns FALSE with AgentWhy() explaining the refusal.
	def RetireAgent(pcName)
		This._RequireAgentHost("RetireAgent")
		return @oAgentHost.Retire(pcName)

	# Returns the verdict of the last retirement attempt, such as why it was refused.
	#
	#   returns    text; empty when none was tried
	#   note       For example: refused: obligations pending -- handover
	#   see        RetireAgent
	def AgentWhy()
		if @oAgentHost = ""
			return ""
		ok
		return @oAgentHost.Why()

	# Declares the obligations an agent must fulfil before it may be retired; raises an error before HostAgents.
	#
	#   pacObligations   the list of obligation names
	#   returns          the server, so calls can be chained
	#   see              RetireAgent, FulfillAgentObligation
	def DeclareAgentDecommission(pcName, pacObligations)
		This._RequireAgentHost("DeclareAgentDecommission")
		@oAgentHost.DeclareDecommission(pcName, pacObligations)
		return This

	# Marks one declared decommission obligation of an agent as done; raises an error before HostAgents.
	#
	#   pcObligation   the name of the obligation that is now fulfilled
	#   returns        the server, so calls can be chained
	#   see            DeclareAgentDecommission, RetireAgent
	def FulfillAgentObligation(pcName, pcObligation)
		This._RequireAgentHost("FulfillAgentObligation")
		@oAgentHost.FulfillObligation(pcName, pcObligation)
		return This

	def _RequireAgentHost(pcWhat)
		if @oAgentHost = ""
			stzraise("stzAppServer." + pcWhat + "() needs hosted agents -- call HostAgents() first.")
		ok
		return 1

	  #----------------------------#
	 #  IoT: RAW STREAM LISTENER  #
	#----------------------------#

	# Opens a raw TCP listener, with no HTTP framing, on the server's host; each chunk received calls fHandler(oServer, nSid, nConn, cBytes).
	#
	#   nPortNum   the port to listen on, 0 for any free port
	#   fHandler   the function called with the server, the listener id, the connection id and the
	#              bytes
	#   returns    the listener id, a number
	#   note       Raw chunks are served by the same ServeOne, RunFor and Run loops; reply from the
	#              handler with RawWrite
	#   warning    Raises an error when the server is not running or the port is taken
	#   see        RawPort, RawWrite, ServeOne
	#@ aka  A raw TCP listener (no HTTP framing): fHandler is called as call fHandler(oServer, nSid, nConn, cBytes) for every chunk a device sends; reply with RawWrite(). Requires a running server (the listener joins the same reactor).
	def ListenRaw(nPortNum, fHandler)
		if NOT @bRunning
			stzraise("ListenRaw() needs a running server -- Start() first.")
		ok
		_nSid_ = @oReactor.Listen(@cHost, nPortNum)
		if _nSid_ < 1
			stzraise("stzAppServer could not bind raw listener on port " +
			         nPortNum + " (uv error " + _nSid_ + ")")
		ok
		@aRawListeners + [ _nSid_, @oReactor.ServerPort(_nSid_), fHandler ]
		return _nSid_

	# Returns the port a raw listener is bound to.
	#
	#   nSid       the listener id that ListenRaw returned
	#   returns    a number; -2 for an unknown listener id
	#   warning    Raises error R13 when the server is not running
	#   see        ListenRaw
	def RawPort(nSid)
		return @oReactor.ServerPort(nSid)

	# Writes bytes to a raw connection and can close it after the write.
	#
	#   nSid          the listener id
	#   nConn         the connection id the handler received
	#   cData         the bytes to send
	#   bCloseAfter   1 to close the connection after sending
	#   returns       a number from the engine, 0 in the cases tried, so it is not a delivery flag
	#   note          A write to a connection id that does not exist also answers 0 and sends
	#                 nothing
	#   see           ListenRaw
	def RawWrite(nSid, nConn, cData, bCloseAfter)
		return @oReactor.ServerWrite(nSid, nConn, cData, bCloseAfter)

	  #--------------------#
	 #  REQUEST HANDLING  #
	#--------------------#

	# Returns TRUE when the event was a request that got a response.
	def _HandleHttpEvent(aEv)
		if aEv[1] != :data
			return 0   # accept/closed: connection registry only
		ok
		_nConn_ = aEv[2]
		_cFrom_ = @oReactor.LastCaller()   # before anything polls again
		@nRequestCount++
		# Snapshot the reactor + server id BEFORE dispatch. A handler that
		# re-enters objects (e.g. a Commons route calling into stzPlatform)
		# leaves Ring's object scope pointing elsewhere, so a BARE @nServerId
		# / @oReactor read AFTER `call fHandler()` raises R24 (the trap). Read
		# them into locals up front and the write is safe whatever the
		# handler did. The perf monitor obeys the SAME discipline.
		_oRct_ = @oReactor
		_nSid_ = @nServerId
		_oPerf_ = @oPerfMon
		_oRFam_ = @oRouteFam
		_nT0_ = StzEngineWatchTimestampNs()   # the request bracket opens (perf P3)
		_oResp_ = new stzAppResponse("")
		_bClose_ = 1
		_cTraceHdr_ = ""
		_cReqPath_ = ""
		_cReqMethod_ = ""
		try
			_oReq_ = This.ParseHttpRequest(aEv[3])
			_oReq_.SetCaller(_cFrom_)
			_bClose_ = _oReq_.WantsClose()
			_cReqPath_ = This._BarePath(_oReq_.Path())
			_cReqMethod_ = _oReq_.Method()
			# perf P7: W3C trace identity per request when the observed
			# monitor traces. A valid incoming traceparent joins the
			# caller's trace (child span); otherwise a fresh trace opens
			# here. The response echoes the header so callers correlate.
			if _oPerf_ != ""
				if _oPerf_.IsTracing()
					_cIn_ = _oReq_.Header("traceparent")
					if _cIn_ != "" and StzEngineTraceIsValid(_cIn_) = 1
						_cTraceHdr_ = StzEngineTraceChild(_cIn_)
					else
						_cTraceHdr_ = StzEngineTraceNew()
					ok
					_oResp_.Header("traceparent", _cTraceHdr_)
					# perf P9: the request opens a TRACE SCOPE --
					# anything the handler logs (any stzLog, anywhere)
					# stamps this request's trace id automatically.
					StzEnginePerfTraceScopeSet(_cTraceHdr_)
				ok
			ok
			This._Dispatch(_oReq_, _oResp_)
		catch
			_cWhy_ = "" + cCatchError
			_cRef_ = This._KeepError(_cReqMethod_ + " " + _cReqPath_, _cWhy_)
			_oResp_.Header("X-Error-Reference", _cRef_)
			_oResp_.Status(400, "Bad Request").Text("Bad Request (reference " + _cRef_ + ")")
		done
		if NOT _oResp_.IsSent()
			_oResp_.Text("")   # handler set nothing: empty 200
		ok
		_oRct_.ServerWrite(_nSid_, _nConn_, _StzAppServerWire(_oResp_, _cReqMethod_), _bClose_)
		# Incident I2: the transport VERDICT is a security event. Reading it
		# here rather than at each `Status(401, ...)` site is deliberate --
		# there are nine of those inside this file alone, plus every route a
		# user writes, and a seam that only sees the library's own refusals
		# would miss exactly the ones an application added. One place, after
		# the response is final, sees them all.
		# Only 401 and 403 carry a security meaning: a 404 is a typo, a 500
		# is a bug. The path is the subject; nothing from the request body
		# or its headers is written, so a credential in an Authorization
		# header cannot reach the ledger through this door.
		_nSt_ = _oResp_.StatusCode()
		if _nSt_ = 401
			StzNoteRefusalFrom("http.request.unauthorized", "(anonymous)",
				_cReqMethod_ + " " + _cReqPath_, "the transport gate refused the request",
				"http")
		but _nSt_ = 403
			StzNoteRefusalFrom("http.request.forbidden", "(anonymous)",
				_cReqMethod_ + " " + _cReqPath_, "policy refused the request", "http")
		ok
		# The bracket closes AFTER the write is submitted: R covers
		# parse + gate + route + handler + render + write handoff.
		if _oPerf_ != ""
			_nMs_ = (StzEngineWatchTimestampNs() - _nT0_) / 1000000
			_oPerf_.MetricQ("http.request.ms").Record(_nMs_)
			_oPerf_.MetricQ("http.requests").Increment()
			if _oResp_.StatusCode() >= 500
				_oPerf_.MetricQ("http.errors").Increment()
			ok
			if _cTraceHdr_ != ""
				_oPerf_.RecordTrace(StzEngineTraceId(_cTraceHdr_), _cReqPath_,
					_oResp_.StatusCode(), _nMs_)
			ok
			# perf P8: per-route timing -- one family child per
			# [method, route, status-class] the traffic exercises.
			if _oRFam_ != "" and _cReqPath_ != ""
				_cCls_ = "" + floor(_oResp_.StatusCode() / 100) + "xx"
				_oRFam_.Child([ _cReqMethod_, _cReqPath_, _cCls_ ]).Record(_nMs_)
			ok
		ok
		# perf P9: the request's trace scope closes with its bracket.
		if _cTraceHdr_ != ""
			StzEnginePerfTraceScopeClear()
		ok
		return 1

	def _Dispatch(oReq, oResp)
		try
			# the transport gate runs BEFORE routing: an unsigned caller must
			# not reach a route, the MBaaS floor, or the agent surface.
			if NOT This._RequestIsAuthorized(oReq)
				oResp.Status(401, "Unauthorized").Json([ "error", @cAuthWhy ])
				return
			ok
			# which agent is calling, judged before anything of the application runs
			if isObject(@oAgentDoor)
				_aSeen_ = @oAgentDoor.Judge(oReq, oReq.Caller())
				oReq.SetAgent(_aSeen_["evidence"])
				if _aSeen_["passes"] != 1
					_cDoorText_ = "Forbidden"
					if _aSeen_["status"] = 401  _cDoorText_ = "Unauthorized"  ok
					if _aSeen_["status"] = 400  _cDoorText_ = "Bad Request"  ok
					oResp.Status(_aSeen_["status"], _cDoorText_).Json([ "error", _aSeen_["why"] ])
					return
				ok
			ok
			# Middleware may run user code that re-enters other objects, so everything this
			# method reads from the server afterwards is taken into locals first (the R24 trap
			# described in _HandleHttpEvent).
			_oRouter_ = @oRouter
			_oPerfMon_ = @oPerfMon
			_nRequestCount_ = @nRequestCount
			if This._RunMiddleware(oReq, oResp) = 0
				return
			ok
			_aM_ = _oRouter_.MatchRoute(oReq.Method(), oReq.Path())
			if _aM_[:matched]
				oReq.SetParams(_aM_[:params])
				_fHandler_ = _aM_[:handler]
				call _fHandler_(oReq, oResp)
			but This._ServeResource(oReq, oResp)
				# handled by the MBaaS floor
			but This._ServeAgents(oReq, oResp)
				# handled by the agent-observability surface
			but This._ServeAuth(oReq, oResp)
				# handled by the mounted user-authentication router
			but This._ServeOidcProvider(oReq, oResp)
				# handled by the mounted identity-provider surface
			# compare the path WITHOUT its query: a signed probe arrives as
			# "/health?_kid=..&_sig=..", and an exact match would miss it.
			but oReq.Method() = "GET" and This._BarePath(oReq.Path()) = "/health"
				# perf P3: /health carries the process senses; an OBSERVED
				# server adds its measured R percentiles and throughput.
				_aH_ = [
					"status", "healthy",
					"engine", "softanza-resident",
					"uptime_s", This.Uptime(),
					"requests_served", _nRequestCount_,
					"rss_bytes", StzEnginePerfMemRss(),
					"cpu_ms", StzEnginePerfCpuNs() / 1000000
				]
				if _oPerfMon_ != ""
					_oT_ = _oPerfMon_.MetricQ("http.request.ms")
					_aH_ + "p50_ms"
					_aH_ + _oT_.P50()
					_aH_ + "p95_ms"
					_aH_ + _oT_.P95()
					_aH_ + "p99_ms"
					_aH_ + _oT_.P99()
					_aH_ + "rate_per_s"
					_aH_ + _oPerfMon_.MetricQ("http.requests").RatePerSecond()
				ok
				oResp.Json(_aH_)
			# perf P3: the OBSERVED server speaks Prometheus natively --
			# point a scraper at /metrics and every metric (senses + the
			# request instruments + the app's own) arrives in exposition
			# format. Signed like every other path when signing is on.
			but oReq.Method() = "GET" and This._BarePath(oReq.Path()) = "/metrics" and _oPerfMon_ != ""
				oResp.Text(_oPerfMon_.Prometheus())
			but This._ServeStatic(oReq, oResp)
				# a file of a folder mounted with Static
			else
				oResp.NotFound("Route not found: " + oReq.Method() + " " + oReq.Path())
			ok
		catch
			_cWhy_ = "" + cCatchError
			_cRef_ = This._KeepError(oReq.Method() + " " + This._BarePath(oReq.Path()), _cWhy_)
			_cShown_ = "Internal Server Error (reference " + _cRef_ + ")"
			if This._MayShowErrorTo(oReq) = 1
				_cShown_ += char(10) + _cWhy_
			ok
			oResp.Header("X-Error-Reference", _cRef_)
			if oResp.IsSent()
				oResp.Status(500, "Internal Server Error")	# a page already written stays as it is
			else
				oResp.InternalError(_cShown_)
			ok
		done

	  #-------------------------------------------#
	 #  MIDDLEWARE AND STATIC FILES (internals)  #
	#-------------------------------------------#

	# 1 for a text that is a plain function name: ASCII letters, digits and underscore, not starting with a digit.
	def _IsPlainIdentifier(pcName)
		if NOT isString(pcName)
			return 0
		ok
		_nLen_ = ring_len(pcName)
		if _nLen_ = 0 or _nLen_ > 128
			return 0
		ok
		for _i_ = 1 to _nLen_
			_nA_ = ascii(pcName[_i_])
			_bLetter_ = (_nA_ >= 65 and _nA_ <= 90) or (_nA_ >= 97 and _nA_ <= 122) or (_nA_ = 95)
			_bDigit_ = (_nA_ >= 48 and _nA_ <= 57)
			if _bLetter_ = 0 and (_bDigit_ = 0 or _i_ = 1)
				return 0
			ok
		next
		return 1

	# The non-empty pieces of a path split at its slashes.
	def _NonEmptySegments(pcPath)
		_aRaw_ = StzSplit("" + pcPath, "/")
		_aOut_ = []
		_nLen_ = ring_len(_aRaw_)
		for _i_ = 1 to _nLen_
			if _aRaw_[_i_] != ""
				_aOut_ + _aRaw_[_i_]
			ok
		next
		return _aOut_

	# "/a/b" for a usable prefix, "/" for every path, "" for a prefix that holds a pattern or an escape.
	def _NormalizePrefix(pcPath)
		_cPath_ = "" + pcPath
		if _cPath_ != "" and _cPath_ != "*"
			if _cPath_[1] != "/"
				return ""
			ok
		ok
		_aSegs_ = This._NonEmptySegments(_cPath_)
		_nLen_ = ring_len(_aSegs_)
		if _nLen_ > 0
			if _aSegs_[_nLen_] = "*"
				_nLen_--
			ok
		ok
		_cOut_ = ""
		for _i_ = 1 to _nLen_
			_cSeg_ = _aSegs_[_i_]
			if StzFindFirst("*", _cSeg_) > 0 or StzFindFirst(":", _cSeg_) > 0 or
			   StzFindFirst("?", _cSeg_) > 0 or StzFindFirst("#", _cSeg_) > 0 or
			   StzFindFirst("%", _cSeg_) > 0 or StzFindFirst(char(92), _cSeg_) > 0
				return ""
			ok
			_cOut_ += ("/" + _cSeg_)
		next
		if _cOut_ = ""
			return "/"
		ok
		return _cOut_

	# 1 when every piece of the prefix equals the piece of the path at the same place, letter for letter.
	def _PrefixCovers(paPrefix, paSegs)
		_nPre_ = ring_len(paPrefix)
		if _nPre_ > ring_len(paSegs)
			return 0
		ok
		for _i_ = 1 to _nPre_
			if strcmp(paPrefix[_i_], paSegs[_i_]) != 0
				return 0
			ok
		next
		return 1

	# The value of a hex digit, or -1.
	def _HexVal(pcCh)
		_nA_ = ascii(pcCh)
		if _nA_ >= 48 and _nA_ <= 57
			return _nA_ - 48
		ok
		if _nA_ >= 97 and _nA_ <= 102
			return _nA_ - 87
		ok
		if _nA_ >= 65 and _nA_ <= 70
			return _nA_ - 55
		ok
		return -1

	# One piece of a path decoded once, forgiving: a bad escape stays as typed. For matching prefixes only.
	def _LooseDecode(pcSeg)
		_cSeg_ = "" + pcSeg
		if StzFindFirst("%", _cSeg_) = 0
			return _cSeg_
		ok
		_nLen_ = ring_len(_cSeg_)
		_cOut_ = ""
		_i_ = 1
		while _i_ <= _nLen_
			_cCh_ = _cSeg_[_i_]
			if _cCh_ = "%" and _i_ + 2 <= _nLen_
				_nHi_ = This._HexVal(_cSeg_[_i_ + 1])
				_nLo_ = This._HexVal(_cSeg_[_i_ + 2])
				if _nHi_ >= 0 and _nLo_ >= 0
					_cOut_ += char(_nHi_ * 16 + _nLo_)
					_i_ += 3
					loop
				ok
			ok
			_cOut_ += _cCh_
			_i_++
		end
		return _cOut_

	# 1 when the text is well-formed UTF-8: no overlong form, no surrogate, nothing above U+10FFFF.
	def _IsUtf8(pcText)
		_nLen_ = ring_len(pcText)
		_i_ = 1
		while _i_ <= _nLen_
			_nB_ = ascii(pcText[_i_])
			if _nB_ < 128
				_i_++
				loop
			ok
			_nNeed_ = 0
			_nLow_ = 128
			_nHigh_ = 191
			if _nB_ >= 194 and _nB_ <= 223
				_nNeed_ = 1
			but _nB_ >= 224 and _nB_ <= 239
				_nNeed_ = 2
				if _nB_ = 224  _nLow_ = 160  ok
				if _nB_ = 237  _nHigh_ = 159  ok
			but _nB_ >= 240 and _nB_ <= 244
				_nNeed_ = 3
				if _nB_ = 240  _nLow_ = 144  ok
				if _nB_ = 244  _nHigh_ = 143  ok
			else
				return 0
			ok
			if _i_ + _nNeed_ > _nLen_
				return 0
			ok
			for _j_ = 1 to _nNeed_
				_nC_ = ascii(pcText[_i_ + _j_])
				if _j_ = 1
					if _nC_ < _nLow_ or _nC_ > _nHigh_
						return 0
					ok
				else
					if _nC_ < 128 or _nC_ > 191
						return 0
					ok
				ok
			next
			_i_ += (_nNeed_ + 1)
		end
		return 1

	# One piece of a static path decoded once and checked, or "" when the piece must be refused.
	def _StaticDecodeSegment(pcSeg)
		_cSeg_ = "" + pcSeg
		_nLen_ = ring_len(_cSeg_)
		if _nLen_ = 0 or _nLen_ > 765
			return ""
		ok
		_cOut_ = ""
		_i_ = 1
		while _i_ <= _nLen_
			_nA_ = ascii(_cSeg_[_i_])
			if _nA_ = 37
				if _i_ + 2 > _nLen_
					return ""
				ok
				_nHi_ = This._HexVal(_cSeg_[_i_ + 1])
				_nLo_ = This._HexVal(_cSeg_[_i_ + 2])
				if _nHi_ < 0 or _nLo_ < 0
					return ""
				ok
				_nA_ = _nHi_ * 16 + _nLo_
				_i_ += 3
			else
				_i_++
			ok
			# control characters and NUL, DEL, / \ : * ? " < > |
			if _nA_ < 32 or _nA_ = 127 or _nA_ = 47 or _nA_ = 92 or _nA_ = 58 or
			   _nA_ = 42 or _nA_ = 63 or _nA_ = 34 or _nA_ = 60 or _nA_ = 62 or _nA_ = 124
				return ""
			ok
			_cOut_ += char(_nA_)
		end
		if ring_len(_cOut_) > 255
			return ""
		ok
		# . and .. and every hidden name; a name ending in a dot or a space
		_nFirst_ = ascii(_cOut_[1])
		_nLast_ = ascii(_cOut_[ring_len(_cOut_)])
		if _nFirst_ = 46 or _nLast_ = 46 or _nLast_ = 32
			return ""
		ok
		if This._IsUtf8(_cOut_) = 0
			return ""
		ok
		# Windows devices, with or without an extension
		_aParts_ = StzSplit(_cOut_, ".")
		_cBase_ = StzUpper(ring_trim(_aParts_[1]))
		if _cBase_ = "CON" or _cBase_ = "PRN" or _cBase_ = "AUX" or _cBase_ = "NUL"
			return ""
		ok
		if ring_len(_cBase_) = 4 and (StzLeft(_cBase_, 3) = "COM" or StzLeft(_cBase_, 3) = "LPT")
			_nD_ = ascii(_cBase_[4])
			if _nD_ >= 49 and _nD_ <= 57
				return ""
			ok
		ok
		return _cOut_

	# The path of the file reached by walking the listed names under a folder, or "" when a name is not listed.
	def _StaticResolve(pcFolder, paTail)
		_cCur_ = "" + pcFolder
		_nTail_ = ring_len(paTail)
		for _i_ = 1 to _nTail_
			_cName_ = paTail[_i_]
			if _i_ < _nTail_
				_aNames_ = StzEngineDirListDirs(_cCur_)
			else
				_aNames_ = StzEngineDirListFiles(_cCur_)
			ok
			if NOT isList(_aNames_)
				return ""
			ok
			_bFound_ = 0
			_nNames_ = ring_len(_aNames_)
			for _j_ = 1 to _nNames_
				if strcmp(_aNames_[_j_], _cName_) = 0
					_bFound_ = 1
					exit
				ok
			next
			if _bFound_ = 0
				return ""
			ok
			_cCur_ = _cCur_ + "/" + _cName_
		next
		# BY IDENTITY, NOT ONLY BY NAME (RADAR-GATESW49-01 (b)): a junction is listed as an ordinary folder and a
		# link can sit under a listed name, so the file the system would open is asked for and must lie under the
		# folder's own real path. Refused and written to the security ledger as path.escape.
		if StzRealPathUnder(_cCur_, pcFolder) != 1
			StzNoteRefusal("path.escape", "http", _cCur_, "the file the system opens lies outside the served folder " + pcFolder)
			return ""
		ok
		return _cCur_

	# The Content-Type for a file name, from its extension.
	def _StaticMime(pcName)
		_aSplit_ = StzSplit("" + pcName, ".")
		if ring_len(_aSplit_) < 2
			return "application/octet-stream"
		ok
		_cExt_ = StzLower(_aSplit_[ring_len(_aSplit_)])
		_aMap_ = [
			[ "html", "text/html; charset=utf-8" ], [ "htm", "text/html; charset=utf-8" ],
			[ "css", "text/css; charset=utf-8" ], [ "js", "text/javascript; charset=utf-8" ],
			[ "mjs", "text/javascript; charset=utf-8" ], [ "json", "application/json" ],
			[ "map", "application/json" ], [ "txt", "text/plain; charset=utf-8" ],
			[ "md", "text/markdown; charset=utf-8" ], [ "csv", "text/csv; charset=utf-8" ],
			[ "xml", "application/xml" ], [ "svg", "image/svg+xml" ],
			[ "png", "image/png" ], [ "jpg", "image/jpeg" ], [ "jpeg", "image/jpeg" ],
			[ "gif", "image/gif" ], [ "webp", "image/webp" ], [ "ico", "image/x-icon" ],
			[ "woff", "font/woff" ], [ "woff2", "font/woff2" ], [ "ttf", "font/ttf" ],
			[ "otf", "font/otf" ], [ "pdf", "application/pdf" ], [ "wasm", "application/wasm" ],
			[ "zip", "application/zip" ], [ "mp3", "audio/mpeg" ], [ "mp4", "video/mp4" ],
			[ "webm", "video/webm" ], [ "ogg", "audio/ogg" ]
		]
		_nMap_ = ring_len(_aMap_)
		for _i_ = 1 to _nMap_
			if strcmp(_aMap_[_i_][1], _cExt_) = 0
				return _aMap_[_i_][2]
			ok
		next
		return "application/octet-stream"

	# Notes the error text of a middleware that raised, for the operator.
	def _NoteMiddlewareWhy(pcWhy)
		@cMiddlewareWhy = "" + pcWhy

	# Keeps the reason of a failed request for the operator, and returns the reference its visitor is given.
	def _KeepError(pcRequest, pcReason)
		_cNew_ = StzEngineCryptoRandomHex(6)
		_cKept_ = StzLeft("" + pcReason, 2000)
		_cAsked_ = StzLeft("" + pcRequest, 300)
		@aKeptErrors + [ _cNew_, StzEngineTimeNowMs(), _cAsked_, _cKept_ ]
		if ring_len(@aKeptErrors) > 100
			del(@aKeptErrors, 1)
		ok
		if @cOnError != ""
			_fTell_ = @cOnError
			try
				call _fTell_(_cNew_, _cAsked_, _cKept_)
			catch
				# the visitor is answered all the same
			done
		ok
		return _cNew_

	# 1 when the reason of an error may be read by who sent this request: asked for, and nobody outside this machine.
	def _MayShowErrorTo(poReq)
		if @bShowErrors = 0
			return 0
		ok
		if @cHost != "127.0.0.1" and @cHost != "localhost" and @cHost != "::1"
			return 0
		ok
		_cWho_ = poReq.Caller()
		if _cWho_ != "" and _cWho_ != "127.0.0.1" and _cWho_ != "::1"
			return 0
		ok
		_aBy_ = [ "x-forwarded-for", "forwarded", "x-real-ip", "x-forwarded-host", "x-forwarded-proto", "via" ]
		for _i_ = 1 to 6
			if poReq.Header(_aBy_[_i_]) != ""
				return 0
			ok
		next
		return 1

	# Runs the middleware that covers the request, in order. Returns 1 when the request goes on, 0 when it was answered.
	def _RunMiddleware(poReq, poResp)
		_aMw_ = @oRouter.Middleware()
		_nMw_ = ring_len(_aMw_)
		if _nMw_ = 0
			return 1
		ok
		_aRaw_ = This._NonEmptySegments(poReq.Path())
		_aDec_ = []
		_nRaw_ = ring_len(_aRaw_)
		for _i_ = 1 to _nRaw_
			_aDec_ + This._LooseDecode(_aRaw_[_i_])
		next
		for _i_ = 1 to _nMw_
			_aPre_ = This._NonEmptySegments(_aMw_[_i_][1])
			_bCovers_ = This._PrefixCovers(_aPre_, _aRaw_)
			if _bCovers_ = 0
				_bCovers_ = This._PrefixCovers(_aPre_, _aDec_)
			ok
			if _bCovers_ = 0
				loop
			ok
			_fMw_ = _aMw_[_i_][2]
			_bRaised_ = 0
			try
				if NOT isfunction(_fMw_)
					stzraise("middleware '" + _fMw_ + "' is not a function")
				ok
				call _fMw_(poReq, poResp)
			catch
				_bRaised_ = 1
				_cWhy_ = "" + cCatchError
				This._NoteMiddlewareWhy(_cWhy_)
			done
			if _bRaised_
				poResp.Header("X-Error-Reference", This._KeepError(poReq.Method() + " " + This._BarePath(poReq.Path()), _cWhy_))
				poResp.Status(500, "Internal Server Error")
				if NOT poResp.IsSent()
					poResp.Text("Internal Server Error")
				ok
				return 0
			ok
			if poResp.IsSent() or poResp.StatusCode() != 200
				return 0
			ok
		next
		return 1

	# Answers a request from a static mount. Returns 1 when it was answered, 0 to fall through to Not Found.
	def _ServeStatic(poReq, poResp)
		_aMounts_ = @oRouter.StaticRoutes()
		_nMounts_ = ring_len(_aMounts_)
		if _nMounts_ = 0
			return 0
		ok
		_cPath_ = poReq.Path()
		if ring_len(_cPath_) = 0
			return 0
		ok
		if _cPath_[1] != "/"
			return 0
		ok
		_aRaw_ = StzSplit(_cPath_, "/")
		_aSegs_ = []
		_nRaw_ = ring_len(_aRaw_)
		for _i_ = 2 to _nRaw_
			_aSegs_ + _aRaw_[_i_]
		next
		_nSegs_ = ring_len(_aSegs_)
		_bTrailing_ = 0
		if _nSegs_ > 0
			if _aSegs_[_nSegs_] = ""
				_nSegs_--
				_bTrailing_ = 1
			ok
		ok
		_aDec_ = []
		for _i_ = 1 to _nSegs_
			_aDec_ + This._LooseDecode(_aSegs_[_i_])
		next
		for _m_ = 1 to _nMounts_
			_aPre_ = This._NonEmptySegments(_aMounts_[_m_][1])
			_nPre_ = ring_len(_aPre_)
			if _nSegs_ <= _nPre_
				loop
			ok
			if This._PrefixCovers(_aPre_, _aDec_) = 0
				loop
			ok
			_aTail_ = []
			_bBad_ = 0
			if ring_len(_cPath_) > 2048
				_bBad_ = 1
			ok
			for _j_ = (_nPre_ + 1) to _nSegs_
				if _bBad_
					exit
				ok
				_cPiece_ = This._StaticDecodeSegment(_aSegs_[_j_])
				if _cPiece_ = ""
					_bBad_ = 1
				else
					_aTail_ + _cPiece_
				ok
			next
			if _bBad_
				poResp.Status(400, "Bad Request").Text("Bad Request")
				return 1
			ok
			if _bTrailing_
				loop
			ok
			_cReal_ = This._StaticResolve(_aMounts_[_m_][2], _aTail_)
			if _cReal_ = ""
				loop
			ok
			_cMethod_ = StzUpper("" + poReq.Method())
			if _cMethod_ != "GET" and _cMethod_ != "HEAD"
				poResp.Status(405, "Method Not Allowed").Header("Allow", "GET, HEAD")
				poResp.Text("Method Not Allowed")
				return 1
			ok
			_nSize_ = StzEngineFileSize(_cReal_)
			if _nSize_ < 0
				loop
			ok
			if _nSize_ > @nStaticMaxBytes
				poResp.Status(413, "Payload Too Large").Text("File too large")
				return 1
			ok
			_cData_ = StzEngineFileRead(_cReal_)
			if ring_len(_cData_) != _nSize_
				loop
			ok
			poResp.Status(200, "OK")
			poResp.Header("Content-Type", This._StaticMime(_aTail_[ring_len(_aTail_)]))
			poResp.Header("X-Content-Type-Options", "nosniff")
			poResp.Send(_cData_)
			return 1
		next
		return 0

	# MBaaS floor. Returns TRUE when the path targeted an exposed table.
	def _ServeResource(oReq, oResp)
		if StzFindFirst("/api/", oReq.Path()) != 1
			return 0
		ok
		_cRest_ = StzMidToEnd(oReq.Path(), 6)     # after "/api/"
		# strip any query string ("/api/t?x=1" -> "/api/t")
		_nQ_ = StzFindFirst("?", _cRest_)
		if _nQ_ > 0  _cRest_ = StzLeft(_cRest_, _nQ_ - 1)  ok
		_cSub_ = ""
		_nSlash_ = StzFindFirst("/", _cRest_)
		if _nSlash_ > 0
			_cSub_ = StzMidToEnd(_cRest_, _nSlash_ + 1)
			_cRest_ = StzLeft(_cRest_, _nSlash_ - 1)
		ok
		# resolve the exposed table -> its db + key column
		_oDb_ = ""
		_cKey_ = "id"
		_bReadOnly_ = 0
		_nLen_ = len(@aResources)
		for _i_ = 1 to _nLen_
			if @aResources[_i_][1] = _cRest_
				_oDb_ = @aResources[_i_][2]
				_cKey_ = @aResources[_i_][3]
				_bReadOnly_ = @aResources[_i_][4]
				exit
			ok
		next
		if _oDb_ = ""
			return 0
		ok
		_cTable_ = _cRest_

		# A read-only table serves GET and nothing else: the writing routes
		# below are never reached, so no request can insert, update or delete.
		if _bReadOnly_ = 1 and oReq.Method() != "GET"
			oResp.Status(405, "Method Not Allowed").Json([ "error", "read-only resource" ])
			return 1
		ok

		# ---- COLLECTION routes: /api/<table> (and /count) ------------------
		if _cSub_ = "" or _cSub_ = "count"
			if oReq.Method() = "GET" and _cSub_ = "count"
				# ring_number(), not 0+str (the 0+str coercion is poisoned
				# after any caught raise -- Ring trap).
				oResp.Header("Content-Type", "application/json")
				oResp.Send('{"count":' + ring_number(_oDb_.Value("SELECT COUNT(*) FROM " + _cTable_)) + '}')
				return 1
			but oReq.Method() = "GET"
				# rows are ARRAYS of cells -- serialize directly.
				oResp.Header("Content-Type", "application/json")
				oResp.Send('{"rows":' + This._RowsJson(_oDb_.Rows("SELECT * FROM " + _cTable_)) + '}')
				return 1
			but oReq.Method() = "POST"
				_aPairs_ = This._ParseFormBody(oReq.Body())
				if len(_aPairs_) = 0
					oResp.Status(400, "Bad Request").Json([ "error", "empty form body" ])
					return 1
				ok
				_cCols_ = ""
				_cVals_ = ""
				_nPLen_ = len(_aPairs_)
				for _j_ = 1 to _nPLen_
					if _j_ > 1
						_cCols_ += ", "
						_cVals_ += ", "
					ok
					_cCols_ += _aPairs_[_j_][1]
					_cVals_ += "'" + This._SqlEscape(_aPairs_[_j_][2]) + "'"
				next
				_oDb_.Exec("INSERT INTO " + _cTable_ + " (" + _cCols_ + ") VALUES (" + _cVals_ + ")")
				oResp.Status(201, "Created").Json([ "inserted", 1 ])
				return 1
			ok
			oResp.Status(405, "Method Not Allowed").Json([ "error", "method not allowed" ])
			return 1
		ok

		# ---- ITEM routes: /api/<table>/<id> (read/update/delete one) -------
		# id is SQL-escaped + quoted; SQLite type-affinity matches '5' to an
		# INTEGER key, so this is both injection-safe and correct.
		_cId_ = "'" + This._SqlEscape(_cSub_) + "'"
		_cWhere_ = " WHERE " + _cKey_ + " = " + _cId_
		if oReq.Method() = "GET"
			_aR_ = _oDb_.Rows("SELECT * FROM " + _cTable_ + _cWhere_)
			if len(_aR_) = 0
				oResp.Status(404, "Not Found").Json([ "error", "no " + _cTable_ + " with " + _cKey_ + " " + _cSub_ ])
				return 1
			ok
			oResp.Header("Content-Type", "application/json")
			oResp.Send('{"row":' + This._RowJson(_aR_[1]) + '}')
			return 1
		but oReq.Method() = "PUT"
			_aPairs_ = This._ParseFormBody(oReq.Body())
			if len(_aPairs_) = 0
				oResp.Status(400, "Bad Request").Json([ "error", "empty form body" ])
				return 1
			ok
			# guard: the row must exist (so we can report updated=0 honestly)
			_nBefore_ = ring_number(_oDb_.Value("SELECT COUNT(*) FROM " + _cTable_ + _cWhere_))
			if _nBefore_ = 0
				oResp.Status(404, "Not Found").Json([ "error", "no " + _cTable_ + " with " + _cKey_ + " " + _cSub_ ])
				return 1
			ok
			_cSet_ = ""
			_nPLen_ = len(_aPairs_)
			for _j_ = 1 to _nPLen_
				if _j_ > 1  _cSet_ += ", "  ok
				_cSet_ += _aPairs_[_j_][1] + " = '" + This._SqlEscape(_aPairs_[_j_][2]) + "'"
			next
			_oDb_.Exec("UPDATE " + _cTable_ + " SET " + _cSet_ + _cWhere_)
			oResp.Json([ "updated", _nBefore_ ])
			return 1
		but oReq.Method() = "DELETE"
			_nBefore_ = ring_number(_oDb_.Value("SELECT COUNT(*) FROM " + _cTable_ + _cWhere_))
			_oDb_.Exec("DELETE FROM " + _cTable_ + _cWhere_)
			oResp.Json([ "deleted", _nBefore_ ])
			return 1
		ok
		oResp.Status(405, "Method Not Allowed").Json([ "error", "method not allowed" ])
		return 1

	  #--------------------------------------------#
	 #  THE AGENT SURFACE -- READ-ONLY, BY DESIGN  #
	#--------------------------------------------#

	# GET /agents          -> every hosted agent, with its live tick count
	# GET /agents/trace    -> the perceive-act trace
	# GET /agents/<name>   -> one agent, or 404
	#
	# DELIBERATELY READ-ONLY. Pausing, resuming and retiring an agent are
	# EFFECTS, and this library's rule is that expression is free but admission
	# is governed -- an unauthenticated socket carries no actor, so it may not
	# commit. Control therefore stays in-process (PauseAgent / RetireAgent),
	# where an actor and the R4b decommission contract gate it. A deployment
	# that wants remote control adds its own route behind its own auth, and
	# thereby states who is allowed to do it.
	#
	# Returns TRUE when the path was an /agents path (so _Dispatch stops).
	def _ServeAgents(oReq, oResp)
		if @oAgentHost = ""
			return 0
		ok
		_cPath_ = oReq.Path()
		if _cPath_ != "/agents" and StzFindFirst("/agents/", _cPath_) != 1
			return 0
		ok
		if oReq.Method() != "GET"
			oResp.Status(405, "Method Not Allowed").Json([
				"error", "the agent surface is read-only; control is in-process and governed" ])
			return 1
		ok
		if _cPath_ = "/agents"
			oResp.Header("Content-Type", "application/json")
			oResp.Send('{"agents":' + This._AgentsJson() + "}")
			return 1
		ok
		# split, don't slice: "/agents/" is ASCII but an agent NAME need not be
		_aSeg_ = StzSplit(_cPath_, "/agents/")
		_cName_ = ""
		if len(_aSeg_) >= 2
			_cName_ = _aSeg_[2]
		ok
		if _cName_ = "trace"
			oResp.Header("Content-Type", "application/json")
			oResp.Send('{"trace":' + This._AgentTraceJson() + "}")
			return 1
		ok
		if NOT @oAgentHost.IsSupervising(_cName_)
			oResp.Status(404, "Not Found").Json([ "error", "no agent '" + _cName_ + "'" ])
			return 1
		ok
		oResp.Header("Content-Type", "application/json")
		oResp.Send('{"agent":' + This._OneAgentJson(_cName_) + "}")
		return 1

	def _AgentsJson()
		_cOut_ = "["
		_nN_ = @oAgentHost.NumberOfAgents()
		for _i_ = 1 to _nN_
			if _i_ > 1
				_cOut_ += ","
			ok
			_cOut_ += This._OneAgentJson(@oAgentHost.NameAt(_i_))
		next
		return _cOut_ + "]"

	def _OneAgentJson(pcName)
		return '{"name":' + StzJsonString(pcName) +
		       ',"active":' + This._Bool01(@oAgentHost.IsActive(pcName)) +
		       ',"retired":' + This._Bool01(@oAgentHost.IsRetired(pcName)) +
		       ',"ticks":' + @oAgentHost.TicksOf(pcName) +
		       ',"channel":' + StzJsonString(@oAgentHost.ChannelOf(pcName)) + '}'

	def _AgentTraceJson()
		_aT_ = @oAgentHost.Trace()
		_cOut_ = "["
		_nN_ = len(_aT_)
		for _i_ = 1 to _nN_
			if _i_ > 1
				_cOut_ += ","
			ok
			_cOut_ += ('{"at":' + _aT_[_i_][1] +
			           ',"agent":' + StzJsonString("" + _aT_[_i_][2]) +
			           ',"acted":' + _aT_[_i_][3] +
			           ',"why":' + StzJsonString("" + _aT_[_i_][4]) + '}')
		next
		return _cOut_ + "]"

	def _Bool01(pbVal)
		if pbVal
			return "1"
		ok
		return "0"

	# Kept as a face for any caller outside this file: the body between the
	# quotes of the engine's JSON string literal (RX1); it used to escape the
	# quote and nothing else.
	def _JsonEsc(pcVal)
		_c_ = StzJsonString(pcVal)
		return StzMid(_c_, 2, len(_c_) - 2)

	# one row [cell,cell,...] -> ["cell","cell",...]
	def _RowJson(aRow)
		_cOut_ = "["
		_nLen_ = len(aRow)
		for _i_ = 1 to _nLen_
			if _i_ > 1  _cOut_ += ","  ok
			_cOut_ += StzJsonString("" + aRow[_i_])
		next
		return _cOut_ + "]"

	  #-------------------------------------------#
	 #  THE OIDC PROVIDER SURFACE (this = an IdP) #
	#-------------------------------------------#

	def _ServeOidcProvider(oReq, oResp)
		if NOT @bOpMounted
			return 0
		ok
		_cPath_ = This._BarePath(oReq.Path())
		_cM_ = oReq.Method()

		# discovery lives at the STANDARD well-known path, never behind a prefix
		if _cM_ = "GET" and _cPath_ = "/.well-known/openid-configuration"
			oResp.Header("Content-Type", "application/json").Send(@oOp.DiscoveryJson())
			return 1
		ok
		if StzFindFirst(@cOpPrefix, _cPath_) != 1
			return 0
		ok
		_cSub_ = StzMidToEnd(_cPath_, len(@cOpPrefix) + 1)
		if _cSub_ = ""  _cSub_ = "/"  ok

		if _cM_ = "GET" and _cSub_ = "/jwks"
			oResp.Header("Content-Type", "application/json").Send(@oOp.JwksJson())
			return 1
		ok
		if _cM_ = "GET" and _cSub_ = "/authorize"
			This._OpAuthorize(oReq, oResp)
			return 1
		ok
		if _cM_ = "POST" and _cSub_ = "/token"
			This._OpToken(oReq, oResp, This._ParseFormBody(oReq.Body()))
			return 1
		ok
		return 0

	# the FRONT channel: the browser arrives carrying OUR session cookie.
	def _OpAuthorize(oReq, oResp)
		_u_ = ""
		if @bAuthMounted
			_u_ = @oAuth.UserOfSession(This._CookieValue(oReq, "stzsession"))
		ok
		if _u_ = ""
			oResp.Status(401, "Unauthorized").Json([ "error", "login_required",
			    "error_description", "sign in to this provider first" ])
			return
		ok
		_aR_ = @oOp.Authorize([
		    :clientId = This._UrlDecode("" + oReq.Query("client_id")),
		    :redirectUri = This._UrlDecode("" + oReq.Query("redirect_uri")),
		    :state = This._UrlDecode("" + oReq.Query("state")),
		    :nonce = This._UrlDecode("" + oReq.Query("nonce")),
		    :codeChallenge = This._UrlDecode("" + oReq.Query("code_challenge")) ], _u_)
		if NOT _aR_[:ok]
			# a bad client or an unregistered redirect must NEVER be redirected to
			# -- that is exactly how a code gets delivered to an attacker.
			oResp.Status(400, "Bad Request").Json([ "error", _aR_[:error],
			                                        "error_description", _aR_[:why] ])
			return
		ok
		oResp.Status(302, "Found").Header("Location", _aR_[:redirectTo]).Send("")

	# the BACK channel: the app's own server calls this with its secret.
	def _OpToken(oReq, oResp, aForm)
		_aT_ = @oOp.ExchangeCode(
		    This._UrlDecode(This._FormValue(aForm, "client_id")),
		    This._UrlDecode(This._FormValue(aForm, "client_secret")),
		    This._UrlDecode(This._FormValue(aForm, "code")),
		    This._UrlDecode(This._FormValue(aForm, "redirect_uri")),
		    This._UrlDecode(This._FormValue(aForm, "code_verifier")))
		if NOT _aT_[:ok]
			oResp.Status(400, "Bad Request").Json([ "error", _aT_[:error],
			                                        "error_description", _aT_[:why] ])
			return
		ok
		# a token response must never be cached
		oResp.Header("Cache-Control", "no-store").Json([
		    "access_token", _aT_[:accessToken],
		    "id_token", _aT_[:idToken],
		    "token_type", _aT_[:tokenType],
		    "expires_in", _aT_[:expiresIn] ])

	  #----------------------------------------#
	 #  THE AUTH ROUTER (mounted stzAuth, P6)  #
	#----------------------------------------#

	# Serve the mounted auth endpoints. Returns TRUE when the path was ours.
	def _ServeAuth(oReq, oResp)
		if NOT @bAuthMounted
			return 0
		ok
		_cPath_ = This._BarePath(oReq.Path())
		if StzFindFirst(@cAuthPrefix, _cPath_) != 1
			return 0
		ok
		# the prefix is ASCII, so slicing past it is safe
		_cSub_ = StzMidToEnd(_cPath_, len(@cAuthPrefix) + 1)
		if _cSub_ = ""  _cSub_ = "/"  ok
		_cM_ = oReq.Method()
		_aF_ = This._ParseFormBody(oReq.Body())

		if _cM_ = "POST" and (_cSub_ = "/login" or _cSub_ = "/2fa/verify")
			This._AuthLogin(oReq, oResp, _aF_)
			return 1
		ok
		if _cM_ = "POST" and _cSub_ = "/logout"
			This._AuthLogout(oReq, oResp, _aF_)
			return 1
		ok
		if _cM_ = "GET" and _cSub_ = "/session"
			This._AuthSession(oReq, oResp)
			return 1
		ok
		if _cM_ = "POST" and _cSub_ = "/magic-link"
			@oAuth.RequestMagicLink(This._UrlDecode(This._FormValue(_aF_, "email")))
			# ALWAYS the same answer -- no account enumeration over HTTP either
			oResp.Status(202, "Accepted").Json([ "ok", 1, "sent", 1 ])
			return 1
		ok
		if _cM_ = "GET" and _cSub_ = "/magic-link/redeem"
			This._AuthOpen(oReq, oResp,
			    @oAuth.RedeemMagicLinkWith(This._UrlDecode("" + oReq.Query("token")),
			        This._ClientIp(oReq), "" + oReq.Header("User-Agent")))
			return 1
		ok
		if _cM_ = "POST" and _cSub_ = "/otp"
			@oAuth.RequestEmailOtp(This._UrlDecode(This._FormValue(_aF_, "email")))
			oResp.Status(202, "Accepted").Json([ "ok", 1, "sent", 1 ])
			return 1
		ok
		if _cM_ = "POST" and _cSub_ = "/otp/verify"
			This._AuthOpen(oReq, oResp,
			    @oAuth.VerifyEmailOtpWith(This._UrlDecode(This._FormValue(_aF_, "email")),
			        This._UrlDecode(This._FormValue(_aF_, "code")),
			        This._ClientIp(oReq), "" + oReq.Header("User-Agent")))
			return 1
		ok
		return 0

	# password (+ optional second factor) -> a session cookie.
	def _AuthLogin(oReq, oResp, aForm)
		_u_ = This._UrlDecode(This._FormValue(aForm, "user"))
		_pw_ = This._UrlDecode(This._FormValue(aForm, "password"))
		_code_ = This._UrlDecode(This._FormValue(aForm, "code"))
		# tell an honest client WHICH door it needs, without leaking whether the
		# password was right (the check is on the account, not the credential).
		if @oAuth.RequiresTwoFactor(_u_) and _code_ = ""
			oResp.Status(401, "Unauthorized").Json([ "error", "two-factor required",
			                                         "twofactor", 1 ])
			return
		ok
		This._AuthOpen(oReq, oResp,
		    @oAuth.LoginTwoFactorWith(_u_, _pw_, _code_,
		        This._ClientIp(oReq), "" + oReq.Header("User-Agent")))

	# the ONE place a flow turns a session token into a response: set the cookies
	# on success, answer 401 identically on every failure.
	def _AuthOpen(oReq, oResp, pcToken)
		if pcToken = ""
			oResp.Status(401, "Unauthorized").Json([ "error", "invalid credentials" ])
			return
		ok
		_csrf_ = StzEngineCryptoRandomHex(16)
		This._SetAuthCookie(oResp, "stzsession", pcToken, 1)
		This._SetAuthCookie(oResp, "stzcsrf", _csrf_, 0)   # readable: to be echoed
		oResp.Json([ "ok", 1,
		             "user", @oAuth.UserOfSession(pcToken),
		             "csrf", _csrf_ ])

	# end the session the cookie names. A cookie is AMBIENT authority, so a
	# cookie-authenticated logout must echo the CSRF token; a caller that passes the
	# token explicitly in the body is not ambient and needs no such proof.
	def _AuthLogout(oReq, oResp, aForm)
		_body_ = This._UrlDecode(This._FormValue(aForm, "token"))
		if _body_ != ""
			@oAuth.RevokeSession(_body_)
			oResp.Json([ "ok", 1 ])
			return
		ok
		_tok_ = This._CookieValue(oReq, "stzsession")
		if _tok_ = ""
			oResp.Status(401, "Unauthorized").Json([ "error", "no session" ])
			return
		ok
		if "" + oReq.Header("X-CSRF-Token") != This._CookieValue(oReq, "stzcsrf")
			oResp.Status(403, "Forbidden").Json([ "error", "csrf check failed" ])
			return
		ok
		@oAuth.RevokeSession(_tok_)
		This._ClearAuthCookie(oResp, "stzsession")
		This._ClearAuthCookie(oResp, "stzcsrf")
		oResp.Json([ "ok", 1 ])

	# who the caller is -- and what the AUTHZ layer says they may do (phase 5).
	def _AuthSession(oReq, oResp)
		_tok_ = This._CookieValue(oReq, "stzsession")
		_u_ = @oAuth.UserOfSession(_tok_)
		if _u_ = ""
			oResp.Status(401, "Unauthorized").Json([ "error", "no session" ])
			return
		ok
		_oAct_ = @oAuth.ActorOf(_tok_)
		_caps_ = ""
		if isObject(_oAct_)
			_aK_ = _oAct_.Kinds()
			_nK_ = len(_aK_)
			for _i_ = 1 to _nK_
				if _i_ > 1  _caps_ += ","  ok
				_caps_ += "" + _aK_[_i_]
			next
		ok
		oResp.Json([ "user", _u_,
		             "capabilities", _caps_,
		             "posture", _oAct_.Posture(),
		             "effectful", This._Bool01(@oAuth.SessionIsEffectful(_tok_)),
		             "roles", This._JoinList(@oAuth.RolesOf(_u_)) ])

	  #-- auth router helpers ---------------------------------------------

	# HttpOnly keeps a session cookie out of script; SameSite=Strict keeps it off
	# cross-site requests; Secure (behind TLS) keeps it off clear text.
	def _SetAuthCookie(oResp, pcName, pcValue, pbHttpOnly)
		_c_ = pcName + "=" + pcValue + "; Path=/; SameSite=Strict"
		if pbHttpOnly
			_c_ += "; HttpOnly"
		ok
		if @bSecureCookies
			_c_ += "; Secure"
		ok
		oResp.Header("Set-Cookie", _c_)

	def _ClearAuthCookie(oResp, pcName)
		oResp.Header("Set-Cookie", pcName + "=; Path=/; Max-Age=0; SameSite=Strict")

	# read one cookie out of the request's Cookie header ("" when absent).
	def _CookieValue(oReq, pcName)
		_h_ = "" + oReq.Header("Cookie")
		if _h_ = ""
			return ""
		ok
		_aP_ = StzSplit(_h_, ";")
		_n_ = len(_aP_)
		for _i_ = 1 to _n_
			_aKV_ = StzSplit(ring_trim("" + _aP_[_i_]), "=")
			if len(_aKV_) >= 2 and ring_trim("" + _aKV_[1]) = pcName
				return ring_trim("" + _aKV_[2])
			ok
		next
		return ""

	def _FormValue(aPairs, pcKey)
		_n_ = len(aPairs)
		for _i_ = 1 to _n_
			if aPairs[_i_][1] = pcKey
				return "" + aPairs[_i_][2]
			ok
		next
		return ""

	# The address kept with a session. X-Forwarded-For is written by whoever sends the request, so it is read only when
	# the server was told it sits behind a proxy (TrustForwardedFor), and then only its LAST entry, the one that proxy
	# appended; otherwise no address is kept rather than one the caller chose (SECURITY-XFF-01, 2026-12-20: it was the
	# whole header, from anyone, so a login could be recorded under any address).
	def _ClientIp(oReq)
		if @bTrustForwardedFor != 1
			return ""
		ok
		_f_ = "" + oReq.Header("X-Forwarded-For")
		if _f_ = ""
			return ""
		ok
		_aP_ = StzSplit(_f_, ",")
		_n_ = len(_aP_)
		if _n_ = 0
			return ""
		ok
		return ring_trim("" + _aP_[_n_])

	def _JoinList(paList)
		_out_ = ""
		_n_ = len(paList)
		for _i_ = 1 to _n_
			if _i_ > 1  _out_ += ","  ok
			_out_ += "" + paList[_i_]
		next
		return _out_

	# percent-decoding (+ '+' as space). Byte-wise on purpose: the escapes are
	# ASCII, so decoding bytes reassembles correct UTF-8 for a non-ASCII value.
	def _UrlDecode(pcS)
		_s_ = "" + pcS
		if StzFindFirst("%", _s_) = 0 and StzFindFirst("+", _s_) = 0
			return _s_
		ok
		_out_ = ""
		_n_ = len(_s_)
		_i_ = 1
		while _i_ <= _n_
			_ch_ = _s_[_i_]
			if _ch_ = "+"
				_out_ += " "
				_i_++
			but _ch_ = "%" and _i_ + 2 <= _n_
				_out_ += char(This._HexPair(_s_[_i_ + 1], _s_[_i_ + 2]))
				_i_ += 3
			else
				_out_ += _ch_
				_i_++
			ok
		end
		return _out_

	def _HexPair(pcHi, pcLo)
		return This._HexDigit(pcHi) * 16 + This._HexDigit(pcLo)

	def _HexDigit(pcC)
		_a_ = ascii(pcC)
		if _a_ >= 48 and _a_ <= 57    return _a_ - 48 ok
		if _a_ >= 97 and _a_ <= 102   return _a_ - 87 ok
		if _a_ >= 65 and _a_ <= 70    return _a_ - 55 ok
		return 0

	# SPLIT-ONLY, never a positional slice: StzLeft/StzMidToEnd feed CODEPOINT
	# indices to a BYTE-addressed engine slice, so "dish=<arabic>" came back
	# truncated to half its bytes (verified 2026-07-23) -- every non-ASCII form
	# value POSTed to the MBaaS floor was silently corrupted. Splitting on "="
	# is codepoint-correct AND handles a value that itself contains "=".
	def _ParseFormBody(cBody)
		_aOut_ = []
		if cBody = ""
			return _aOut_
		ok
		_aPairs_ = StzSplit(cBody, "&")
		_nLen_ = len(_aPairs_)
		for _i_ = 1 to _nLen_
			_aKV_ = StzSplit(_aPairs_[_i_], "=")
			if len(_aKV_) >= 2
				_cVal_ = _aKV_[2]
				_nK_ = len(_aKV_)
				for _j_ = 3 to _nK_
					_cVal_ += ("=" + _aKV_[_j_])
				next
				_aOut_ + [ _aKV_[1], _cVal_ ]
			ok
		next
		return _aOut_

	def _SqlEscape(cVal)
		return StzReplace("" + cVal, "'", "''")

	# [[cell,cell],...] -> [["cell","cell"],...] (rows stay ARRAYS)
	def _RowsJson(aRows)
		_cOut_ = "["
		_nLen_ = len(aRows)
		for _i_ = 1 to _nLen_
			if _i_ > 1 _cOut_ += "," ok
			_cOut_ += "["
			_nCells_ = len(aRows[_i_])
			for _j_ = 1 to _nCells_
				if _j_ > 1 _cOut_ += "," ok
				_cOut_ += StzJsonString("" + aRows[_i_][_j_])
			next
			_cOut_ += "]"
		next
		return _cOut_ + "]"

	# IoT raw event. aListener = [ nSid, nPort, fHandler ].
	def _HandleRawEvent(aListener, aEv)
		if aEv[1] != :data
			return 0
		ok
		_fHandler_ = aListener[3]
		call _fHandler_(This, aListener[1], aEv[2], aEv[3])
		return 1

	  #--------------#
	 #  UTILITIES   #
	#--------------#

	# Parses the text of one HTTP/1.1 request into an stzAppRequest; raises an error if the header-ending blank line or request line is missing.
	#
	#   cRawRequest   the whole request, headers and body, with CRLF line ends
	#   returns       an stzAppRequest
	#   note          The method and protocol are put in uppercase, header values are trimmed, and
	#                 the body is everything after the first blank line
	#   see           Start
	#@ aka  Parse one complete HTTP/1.1 request (the engine frames it: full headers + Content-Length body, CRLF line endings).
	def ParseHttpRequest(cRawRequest)
		_cCRLF_ = char(13) + char(10)
		# split, don't slice: a multibyte BODY made StzMidToEnd compute its
		# length in codepoints and apply it as bytes, truncating the tail.
		_aHB_ = StzSplit(cRawRequest, _cCRLF_ + _cCRLF_)
		if len(_aHB_) < 2
			stzraise("Malformed HTTP request (no header terminator)")
		ok
		_cHead_ = _aHB_[1]
		_cBody_ = _aHB_[2]
		_nHB_ = len(_aHB_)
		for _k_ = 3 to _nHB_
			_cBody_ += (_cCRLF_ + _cCRLF_ + _aHB_[_k_])
		next
		_aLines_ = StzSplit(_cHead_, _cCRLF_)
		if len(_aLines_) = 0
			stzraise("Empty request")
		ok
		_aParts_ = @split(_aLines_[1], " ")
		if len(_aParts_) < 3
			stzraise("Invalid request line: " + _aLines_[1])
		ok
		_cMethod_ = StzUpper(_aParts_[1])
		_cPath_ = _aParts_[2]
		_cProtocol_ = StzUpper(_aParts_[3])
		_aHeaders_ = []
		_nLen_ = len(_aLines_)
		for _i_ = 2 to _nLen_
			_nColon_ = StzFindFirst(":", _aLines_[_i_])
			if _nColon_ > 0
				_aHeaders_ + [ trim(StzLeft(_aLines_[_i_], _nColon_ - 1)),
				               trim(StzMidToEnd(_aLines_[_i_], _nColon_ + 1)) ]
			ok
		next
		_oReq_ = new stzAppRequest(_cMethod_, _cPath_, _aHeaders_, _cBody_)
		_oReq_.SetProtocol(_cProtocol_)
		return _oReq_
