/* quirc's decode.c with one door opened for the fuzz harness: the reader of a QR symbol's PAYLOAD, which is static.
 * A payload is reached only by a symbol whose error correction agrees, so random pictures never get there; whoever
 * prints a hostile symbol does, by computing the correction over lengths of their choice. The vendored file is
 * included, not edited. */
#include "../vendor/quirc/decode.c"

int stz_quirc_payload(const unsigned char *bytes, int bits, int version, struct quirc_data *out) {
    struct datastream ds;
    memset(&ds, 0, sizeof ds);
    memset(out, 0, sizeof *out);
    if (bits > (int)sizeof ds.data * 8) bits = (int)sizeof ds.data * 8;
    memcpy(ds.data, bytes, (size_t)(bits + 7) / 8);
    ds.data_bits = bits;
    out->version = version;
    return decode_payload(out, &ds);
}
