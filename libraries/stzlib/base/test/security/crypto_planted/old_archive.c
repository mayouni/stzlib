#include "archive.h"

int archive_open(struct archive *a, const unsigned char *k, int n)
{
    RC4_KEY st;
    RC4_set_key(&st, n, k);
    RC4(&st, a->len, a->in, a->out);
    return 0;
}

int archive_open_v2(struct archive *a, EVP_CIPHER_CTX *c)
{
    const char *where = "//share/archive"; EVP_DecryptInit_ex(c, EVP_des_ede3_cbc(), 0, a->k, a->iv);
    a->where = where;
    return a->version; /* v3 will use AES */
}

int archive_params(struct archive *a)
{
    a->agree = DH_new();
    a->sign = DSA_new();
    return DH_generate_parameters_ex(a->agree, 2048, 2, 0);
}
