load "../../stzBase.ring"
load "../_narrated.ring"

# Gap-analysis Tier 2: HTTP/2 via vendored nghttp2 (through libcurl).
#
# The HTTP client now negotiates HTTP/2 over TLS (ALPN) when the server
# supports it, falling back to HTTP/1.1 otherwise. StzEngineHttpLastVersion
# reports the negotiated version (1 = HTTP/1.x, 2 = HTTP/2, 3 = HTTP/3).
# Live requests to h2-capable hosts; runs OUTSIDE CI (network required).

Scenario("The engine names a transport that has HTTP/2")
    Given("the HTTP engine version string")
    cEng = StzEngineHttpEngineVersion()
    Then("it names its transport: libcurl, or the Rust one",
        StzFindFirst("libcurl", cEng) > 0 or StzFindFirst("stz_http: Rust", cEng) > 0, TRUE)
    Then("HTTP/2 is built in: nghttp2, or the Rust one",
        StzFindFirst("nghttp2", cEng) > 0 or StzFindFirst("HTTP/2 over TCP", cEng) > 0, TRUE)
EndScenario()

Scenario("An https request to an h2 host negotiates HTTP/2")
    Given("an HTTP client and an h2-capable host")
    o = new stzHttpClient()
    When("GET-ing https://nghttp2.org/")
    o.Get_("https://nghttp2.org/")
    Then("the request succeeded (200)", o.ResponseCode(), 200)
    Then("the negotiated version is HTTP/2",
        StzEngineHttpLastVersion(), 2)
EndScenario()

Scenario("A second h2 host also negotiates HTTP/2")
    Given("an HTTP client and Cloudflare (h2)")
    o2 = new stzHttpClient()
    o2.Get_("https://www.cloudflare.com/")
    Then("the request succeeded (200)", o2.ResponseCode(), 200)
    Then("the negotiated version is HTTP/2",
        StzEngineHttpLastVersion(), 2)
EndScenario()

Summary()
shutdown($_zst_fail)
