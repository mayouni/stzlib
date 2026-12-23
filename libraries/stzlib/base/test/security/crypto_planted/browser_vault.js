const subtle = globalThis.crypto.subtle;

export async function newSigner() {
  return subtle.generateKey(
    { name: 'ECDSA', namedCurve: 'P-521' },
    false,
    ['sign', 'verify']
  );
}

export async function newWrapPair() {
  const alg = { name: 'RSA-OAEP', modulusLength: 3072, hash: 'SHA-256' };
  return subtle.generateKey(alg, false, ['wrapKey', 'unwrapKey']);
}

export function seal(key, iv, bytes) {
  /* AES-CBC was the old mode */
  return subtle.encrypt({ name: 'AES-GCM', iv }, key, bytes);
}
