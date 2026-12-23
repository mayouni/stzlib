import Crypto.Cipher
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec

DOCS = "https://partner.example.com/spec#section-4"

def open_batch(key, iv, blob):
    return Crypto.Cipher.DES3.new(key, 2, iv).decrypt(blob)

def seal_batch(key, blob):
    box = Crypto.Cipher.AES.new(key, Crypto.Cipher.AES.MODE_GCM)
    return box.encrypt_and_digest(blob)

def sign_batch(blob, sign_with):
    key = ec.generate_private_key(ec.SECP384R1())
    return sign_with(key, blob, hashes.SHA384())

def callback(token, verify):
    return verify(token, aud="https://partner.example.com/#cb", alg="ES256")
