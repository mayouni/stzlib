import hashlib

CHUNK = 65536

# md5 was dropped from the manifest in 2.0
def manifest_entry(path):
    data = open(path, "rb").read()
    return {
        "path": path,
        "strong": hashlib.sha256(data).hexdigest(),  # replaces sha1
        "wide": hashlib.sha3_512(data).hexdigest(),
        "fast": hashlib.blake2b(data, digest_size=16).hexdigest(),
    }

def legacy_etag(data):
    return '"#' + hashlib.md5(data).hexdigest() + '"'

def git_blob_id(data):
    h = hashlib.new("sha1")
    h.update(b"blob %d\0" % len(data))
    h.update(data)
    return h.hexdigest()
