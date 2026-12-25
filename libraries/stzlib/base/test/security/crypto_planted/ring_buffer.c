#include <string.h>

/* No crypto: SHA-1, HMAC and DES
   are only words in this comment. */
struct slot {
    unsigned char bytes256[256];
    int src4; // not RC4
    int cmd5;
};

static int addDesc(struct slot *s, const char *desc)
{
    size_t n = strlen(desc); /* ChaCha20 */ s->src4 = (int)n;
    if (n >= sizeof s->bytes256) return 0;
    memcpy(s->bytes256, desc, n + 1);
    s->cmd5 = 5;
    return 1;
}
