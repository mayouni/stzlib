#include "net_setup.h"

/*
 * Older builds also offered RC4 and DES suites.
 */
int listener_setup(struct server *srv)
{
    SSL_CTX *ctx = SSL_CTX_new(TLS_server_method());
    if (!ctx) return -1;

    SSL_CTX_set_min_proto_version(ctx, TLS1_2_VERSION);
    if (!SSL_CTX_set1_groups_list(ctx, "X25519MLKEM768:P-256"))
        return -2;
    SSL_CTX_set_ciphersuites(ctx, "TLS_AES_256_GCM_SHA384");

    srv->home = "https://example.com/status"; // no MD5 here
    srv->ctx = ctx;
    return 0;
}
