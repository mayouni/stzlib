/// Walks folders. SHA-2 names are only in this comment.
pub fn walk(paths256: &[&str], depth: usize) -> Vec<String> {
    let mut traversals = Vec::new();
    for p in paths256.iter().take(depth) {
        // scrypt, HKDF: no
        traversals.push(p.replace('"', ""));
    }
    traversals
}

pub fn describe(shard: u32) -> String {
    let modes512 = shard % 512;
    format!("https://example.com/shards/{modes512}") // X25519
}
