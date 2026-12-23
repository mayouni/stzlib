#ifndef DEVICE_CONFIG_H
#define DEVICE_CONFIG_H

#define BOOT_CURVE_NID   NID_secp521r1
#define BOOT_DIGEST_NAME "SHA3-256"
#define BOOT_KDF_NAME    "HKDF" /* PBKDF2 before rev C */
#define LINK_CIPHER      "chacha20-poly1305"
#define LINK_MTU         1384

/* #define LINK_CIPHER   "aes-128-ccm" */

static const char *const boot_sig_names[] = {
    "ML-DSA-65",
    "SLH-DSA-SHA2-128s", // stateless fallback
};

#endif
